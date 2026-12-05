//! Schema migrations and adoption of databases built before the baseline.
//!
//! `migrations/0001_schema.sql` consolidates the former migrations 0001-0084.
//! A database migrated with those files records them in `_sqlx_migrations`,
//! which SQLx would reject as missing or changed. Before migrating, such a
//! database is adopted: once its history matches the former files exactly,
//! the records are replaced by the baseline record in one transaction. The
//! schema itself is already identical, so no table or row changes.
//!
//! NeonDojo 1.0.0 shipped migrations 0001-0083. A database from that release
//! first receives the former 0084 in the same transaction, then the baseline
//! record.

use anyhow::{Context, Result, bail};
use futures_util::TryStreamExt;
use sqlx::{
    Executor, PgPool,
    migrate::{Migrate, MigrateError, Migrator},
};
use std::collections::{HashMap, HashSet};
use tokio_util::sync::CancellationToken;

/// The embedded migrations: the baseline followed by later changes.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

const BASELINE_VERSION: i64 = 1;
/// The last former migration contained in the baseline.
const LAST_CONSOLIDATED_VERSION: i64 = 84;
const LEGACY_CHECKSUMS: &str = include_str!("schema_migrations/legacy_checksums.txt");
/// The last former migration in NeonDojo 1.0.0.
const RELEASED_1_0_VERSION: i64 = 83;
/// The former migrations after 1.0.0, applied when adopting its databases.
const AFTER_RELEASE_1_0: &[(i64, &str)] = &[(
    84,
    include_str!("schema_migrations/0084_virtual_player_profiles.sql"),
)];

/// Adopts a database migrated with the former files, then applies pending
/// migrations. Game cube rules left unknown by migration 0095 are read
/// afterwards in the background by [`replay_game_cube_rules`].
pub fn run(
    pool: &PgPool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'static>> {
    let pool = pool.clone();
    Box::pin(async move {
        adopt_consolidated_history(pool.clone())
            .await
            .context("Adopting the consolidated migration history")?;
        let mut conn = pool
            .acquire()
            .await
            .context("Acquiring migration connection")?;
        apply_embedded_migrations(&mut conn)
            .await
            .context("Applying migrations")?;
        drop(conn);
        Ok(())
    })
}

/// Runs [`MIGRATOR`] against a concrete [`sqlx::PgConnection`] without going
/// through `Migrator::run`'s generic `Acquire`/`Migrate` RPIT future, which
/// trips rustc's higher-ranked `Send` inference inside `CoreRuntime::start`.
async fn apply_embedded_migrations(conn: &mut sqlx::PgConnection) -> Result<(), MigrateError> {
    if MIGRATOR.locking {
        conn.lock().await?;
    }
    conn.ensure_migrations_table().await?;
    if let Some(version) = conn.dirty_version().await? {
        return Err(MigrateError::Dirty(version));
    }
    let mut applied_migrations = conn.list_applied_migrations().await?;
    // The desktop preview shipped the provider column at 0101 before main
    // assigned that version. Adopt only the byte-identical migration.
    if let Some(provider) = MIGRATOR.iter().find(|m| m.version == 106)
        && let Some(preview) = applied_migrations
            .iter_mut()
            .find(|m| m.version == 101 && m.checksum == provider.checksum)
    {
        sqlx::query(
            "UPDATE public._sqlx_migrations SET version=$1 WHERE version=101 AND checksum=$2",
        )
        .bind(provider.version)
        .bind(provider.checksum.as_ref())
        .execute(&mut *conn)
        .await?;
        preview.version = provider.version;
    }
    if !MIGRATOR.ignore_missing {
        let known: HashSet<i64> = MIGRATOR.iter().map(|m| m.version).collect();
        for applied in &applied_migrations {
            if !known.contains(&applied.version) {
                return Err(MigrateError::VersionMissing(applied.version));
            }
        }
    }
    let applied_map: HashMap<i64, _> = applied_migrations
        .into_iter()
        .map(|m| (m.version, m))
        .collect();
    for migration in MIGRATOR.iter() {
        if migration.migration_type.is_down_migration() {
            continue;
        }
        match applied_map.get(&migration.version) {
            Some(applied) => {
                if migration.checksum != applied.checksum {
                    return Err(MigrateError::VersionMismatch(migration.version));
                }
            }
            None => {
                conn.apply(migration).await?;
            }
        }
    }
    if MIGRATOR.locking {
        conn.unlock().await?;
    }
    Ok(())
}

/// Counts from one replay of legacy game cube rules.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CubeRuleReplay {
    /// Matches whose pending games all received a rule.
    pub resolved: usize,
    /// Matches whose saved source could not supply a rule for every pending
    /// game. Their remaining games stay unknown until a later start.
    pub unresolved: usize,
}

/// Replays the game cube rules that migration 0095, or the restore of an
/// older archive, left unknown. Each match is parsed outside any transaction
/// and written in its own short one, so a large backlog neither holds locks
/// on every pending match nor loses finished matches when a later one fails.
/// Concurrent replays and repeated runs keep all analysis rows intact.
pub async fn resolve_game_cube_rules(
    pool: &PgPool,
    stop: &CancellationToken,
) -> Result<CubeRuleReplay> {
    let matches: Vec<uuid::Uuid> = sqlx::query_scalar("SELECT DISTINCT g.match_uuid FROM match_games g JOIN matches m ON m.id=g.match_uuid LEFT JOIN matches origin ON m.collection_only AND origin.id=m.source_match_id WHERE g.cube_enabled IS NULL AND coalesce(origin.sgf,m.sgf)<>'' ORDER BY g.match_uuid")
        .fetch_all(pool).await?;
    let mut replay = CubeRuleReplay::default();
    for id in matches {
        if stop.is_cancelled() {
            break;
        }
        // The saved source is immutable, so it is read and parsed unlocked.
        let source: Option<String> = sqlx::query_scalar("SELECT coalesce(origin.sgf,m.sgf) FROM matches m LEFT JOIN matches origin ON m.collection_only AND origin.id=m.source_match_id WHERE m.id=$1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
        let Some(source) = source else { continue };
        let parsed = tokio::task::spawn_blocking(move || {
            crate::import::sgf::parse_sgf_with_context(&source).map(|(_, games)| {
                games
                    .into_iter()
                    .map(|g| g.cube_enabled)
                    .collect::<Vec<_>>()
            })
        })
        .await?;
        let rules = match parsed {
            Ok(rules) => rules,
            Err(error) => {
                tracing::debug!(match_id = %id, %error, "Could not read game cube rules from stored source");
                replay.unresolved += 1;
                continue;
            }
        };
        let mut tx = pool.begin().await?;
        let exists: Option<i32> =
            sqlx::query_scalar("SELECT 1 FROM matches WHERE id=$1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if exists.is_none() {
            continue;
        }
        // Only games still unknown change; a concurrent replay that got here
        // first leaves nothing for this one to repair.
        let updated = sqlx::query("UPDATE match_games g SET cube_enabled=r.enabled FROM unnest($2::boolean[]) WITH ORDINALITY r(enabled,n) WHERE g.match_uuid=$1 AND g.game_no=r.n AND g.cube_enabled IS NULL")
            .bind(id).bind(&rules).execute(&mut *tx).await?.rows_affected();
        if updated > 0 && rules.contains(&false) {
            sqlx::query("SELECT repair_legacy_retained_checker_labels($1)")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM decision_index_matches WHERE match_id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "DELETE FROM imported_analysis_projections p \
                 USING imported_analyses ia \
                 WHERE p.imported_analysis_id=ia.id AND ia.match_uuid=$1",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        let pending: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM match_games WHERE match_uuid=$1 AND cube_enabled IS NULL)",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        if pending {
            tracing::debug!(match_id = %id, games = rules.len(), "Stored source has fewer games than the match");
            replay.unresolved += 1;
        } else if updated > 0 {
            replay.resolved += 1;
        }
    }
    Ok(replay)
}

/// Runs [`resolve_game_cube_rules`] for a started backend or a finished
/// restore and reports the outcome. Requests are served meanwhile; games
/// whose rule is still unknown are treated as partial until it is read.
pub(crate) async fn replay_game_cube_rules(state: &crate::api::AppState) {
    match resolve_game_cube_rules(&state.pool, &state.shutdown).await {
        Ok(replay) => {
            if replay.resolved > 0 {
                tracing::info!(
                    matches = replay.resolved,
                    "Read game cube rules from saved sources"
                );
                // Browse indexes drop the rows of matches whose rules changed.
                state.wake_browse_full();
            }
            if replay.unresolved > 0 {
                tracing::warn!(
                    matches = replay.unresolved,
                    "Saved sources do not give every game's cube rule; those games stay unknown"
                );
            }
        }
        Err(error) => tracing::warn!(
            error = format!("{error:#}"),
            "Could not read game cube rules from saved sources; the next start retries"
        ),
    }
}

fn baseline_checksum() -> &'static [u8] {
    MIGRATOR
        .iter()
        .find(|migration| migration.version == BASELINE_VERSION)
        .map(|migration| migration.checksum.as_ref())
        .unwrap_or_default()
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(text.get(index..index + 2)?, 16).ok())
        .collect()
}

/// Version and checksum of each former migration in the baseline.
fn consolidated_history() -> Vec<(i64, Vec<u8>)> {
    LEGACY_CHECKSUMS
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let (version, checksum) = line.split_once(' ')?;
            Some((version.parse().ok()?, decode_hex(checksum)?))
        })
        .collect()
}

/// The applied history with the baseline record expanded to the former
/// migrations it consolidates. Backup fingerprints use this form, so backups
/// written before and after the consolidation stay restorable.
pub(crate) fn expanded_history(applied: Vec<(i64, Vec<u8>)>) -> Vec<(i64, Vec<u8>)> {
    let baseline = baseline_checksum();
    let mut history = Vec::with_capacity(applied.len() + LAST_CONSOLIDATED_VERSION as usize);
    for (version, checksum) in applied {
        if version == BASELINE_VERSION && checksum == baseline {
            history.extend(consolidated_history());
        } else {
            history.push((version, checksum));
        }
    }
    history
}

async fn adopt_consolidated_history(pool: PgPool) -> Result<()> {
    let mut tx = pool.begin().await?;
    let exists: bool =
        sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations') IS NOT NULL")
            .fetch_one(&mut *tx)
            .await?;
    if !exists {
        return Ok(());
    }
    // Serialize concurrent startups; the loser sees the adopted history.
    sqlx::query("LOCK TABLE public._sqlx_migrations IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let applied: Vec<(i64, Vec<u8>, bool)> = sqlx::query_as(
        "SELECT version, checksum, success FROM public._sqlx_migrations
         WHERE version <= $1 ORDER BY version",
    )
    .bind(LAST_CONSOLIDATED_VERSION)
    .fetch_all(&mut *tx)
    .await?;
    let baseline = baseline_checksum();
    match applied.as_slice() {
        // A new database, or one already on the baseline: SQLx takes over.
        [] => return Ok(()),
        [(BASELINE_VERSION, checksum, _)] if checksum.as_slice() == baseline => return Ok(()),
        _ => {}
    }
    let expected = consolidated_history();
    let records = |through: i64| {
        let expected = expected.iter().filter(|(version, _)| *version <= through);
        applied.len() == expected.clone().count()
            && applied.iter().zip(expected).all(
                |((version, checksum, success), (want_version, want_checksum))| {
                    *success && version == want_version && checksum == want_checksum
                },
            )
    };
    if records(RELEASED_1_0_VERSION) {
        for (version, sql) in AFTER_RELEASE_1_0 {
            let mut results = (&mut *tx).execute_many(*sql);
            while results
                .try_next()
                .await
                .with_context(|| format!("Applying the former migration {version:04}"))?
                .is_some()
            {}
        }
    } else if !records(LAST_CONSOLIDATED_VERSION) {
        let latest = applied.last().map_or(0, |(version, _, _)| *version);
        bail!(
            "The database records migrations up to {latest:04} that differ from the former \
             migrations 0001-{LAST_CONSOLIDATED_VERSION:04} and from NeonDojo 1.0.0. Update it \
             with a NeonDojo version from before the schema consolidation first, then start \
             this version again."
        );
    }
    sqlx::query("DELETE FROM public._sqlx_migrations WHERE version <= $1")
        .bind(LAST_CONSOLIDATED_VERSION)
        .execute(&mut *tx)
        .await?;
    let description = MIGRATOR
        .iter()
        .find(|migration| migration.version == BASELINE_VERSION)
        .map(|migration| migration.description.to_string())
        .unwrap_or_default();
    sqlx::query(
        "INSERT INTO public._sqlx_migrations(version, description, success, checksum, execution_time)
         VALUES($1, $2, true, $3, 0)",
    )
    .bind(BASELINE_VERSION)
    .bind(description)
    .bind(baseline)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!("Adopted the consolidated migration history");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consolidated_history_lists_every_former_migration() {
        let history = consolidated_history();
        let versions: Vec<i64> = history.iter().map(|(version, _)| *version).collect();
        assert_eq!(
            versions,
            (1..=LAST_CONSOLIDATED_VERSION).collect::<Vec<_>>()
        );
        assert!(history.iter().all(|(_, checksum)| checksum.len() == 48));
    }

    #[test]
    fn baseline_follows_the_consolidated_versions() {
        assert_eq!(baseline_checksum().len(), 48);
        assert!(MIGRATOR.iter().all(|migration| {
            migration.version == BASELINE_VERSION || migration.version > LAST_CONSOLIDATED_VERSION
        }));
    }

    #[test]
    fn migrations_after_1_0_are_the_recorded_former_files() {
        use sha2::{Digest, Sha384};
        let history = consolidated_history();
        let after: Vec<i64> = history
            .iter()
            .map(|(version, _)| *version)
            .filter(|version| *version > RELEASED_1_0_VERSION)
            .collect();
        assert_eq!(
            after,
            AFTER_RELEASE_1_0
                .iter()
                .map(|(version, _)| *version)
                .collect::<Vec<_>>()
        );
        for (version, sql) in AFTER_RELEASE_1_0 {
            let recorded = history.iter().find(|(v, _)| v == version).unwrap();
            assert_eq!(Sha384::digest(sql.as_bytes()).as_slice(), recorded.1);
        }
    }

    #[test]
    fn expanded_history_replaces_only_the_baseline_record() {
        let later = (85, vec![7; 48]);
        let expanded = expanded_history(vec![(1, baseline_checksum().to_vec()), later.clone()]);
        let mut expected = consolidated_history();
        expected.push(later.clone());
        assert_eq!(expanded, expected);
        let unknown = vec![(1, vec![0; 48]), later];
        assert_eq!(expanded_history(unknown.clone()), unknown);
    }

    const CUBEFUL: &str = "(;FF[4]GM[6];W[31hefe])";
    const CUBELESS: &str = "(;FF[4]GM[6]RU[NoCube];W[31hefe])";

    /// A match whose game rules migration 0095 marked for replay.
    async fn pending(pool: &PgPool, sgf: &str) -> uuid::Uuid {
        // A distinct comment keeps equal fixtures apart as separate imports.
        let sgf = sgf.replacen("GM[6]", &format!("GM[6]GC[{}]", uuid::Uuid::new_v4()), 1);
        let id = crate::historical_schema::insert_historical_match(pool, "pending.sgf", &sgf).await;
        sqlx::query("UPDATE match_games SET cube_enabled=NULL WHERE match_uuid=$1")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
        id
    }

    async fn rules(pool: &PgPool, id: uuid::Uuid) -> Vec<Option<bool>> {
        sqlx::query_scalar(
            "SELECT cube_enabled FROM match_games WHERE match_uuid=$1 ORDER BY game_no",
        )
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn replay_resolves_each_match_and_keeps_unreadable_rules_unknown(pool: PgPool) {
        let cubeless = pending(&pool, CUBELESS).await;
        let unreadable = pending(&pool, CUBEFUL).await;
        sqlx::query("UPDATE matches SET sgf='not an SGF' WHERE id=$1")
            .bind(unreadable)
            .execute(&pool)
            .await
            .unwrap();
        // The source holds one game; the library recorded a second.
        let short = pending(&pool, CUBEFUL).await;
        sqlx::query("INSERT INTO match_games(match_uuid,game_no,position_count,white_score,black_score,crawford,cube_enabled) VALUES($1,2,0,0,0,false,NULL)")
            .bind(short)
            .execute(&pool)
            .await
            .unwrap();
        let stop = CancellationToken::new();

        let replay = resolve_game_cube_rules(&pool, &stop).await.unwrap();
        assert_eq!(
            replay,
            CubeRuleReplay {
                resolved: 1,
                unresolved: 2
            }
        );
        assert_eq!(rules(&pool, cubeless).await, [Some(false)]);
        assert_eq!(rules(&pool, unreadable).await, [None]);
        assert_eq!(rules(&pool, short).await, [Some(true), None]);

        let again = resolve_game_cube_rules(&pool, &stop).await.unwrap();
        assert_eq!(
            again,
            CubeRuleReplay {
                resolved: 0,
                unresolved: 2
            }
        );
        assert_eq!(rules(&pool, cubeless).await, [Some(false)]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn replay_commits_each_match_before_the_next(pool: PgPool) {
        let mut ids = [
            pending(&pool, CUBELESS).await,
            pending(&pool, CUBELESS).await,
        ];
        ids.sort();
        let [first, second] = ids;
        // Another writer holds the second match; the first must not wait for it.
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM matches WHERE id=$1 FOR UPDATE")
            .bind(second)
            .execute(&mut *blocker)
            .await
            .unwrap();
        let replay = tokio::spawn({
            let pool = pool.clone();
            async move { resolve_game_cube_rules(&pool, &CancellationToken::new()).await }
        });
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while rules(&pool, first).await != [Some(false)] {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the first match stayed uncommitted while the replay waited for the second");
        assert!(!replay.is_finished());
        assert_eq!(rules(&pool, second).await, [None]);
        blocker.commit().await.unwrap();
        let replay = replay.await.unwrap().unwrap();
        assert_eq!(
            replay,
            CubeRuleReplay {
                resolved: 2,
                unresolved: 0
            }
        );
        assert_eq!(rules(&pool, second).await, [Some(false)]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_stopping_backend_leaves_the_rest_for_the_next_start(pool: PgPool) {
        let id = pending(&pool, CUBELESS).await;
        let stop = CancellationToken::new();
        stop.cancel();
        assert_eq!(
            resolve_game_cube_rules(&pool, &stop).await.unwrap(),
            CubeRuleReplay::default()
        );
        assert_eq!(rules(&pool, id).await, [None]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn migrating_does_not_wait_for_the_replay(pool: PgPool) {
        let id = pending(&pool, CUBELESS).await;
        run(&pool).await.unwrap();
        assert_eq!(rules(&pool, id).await, [None]);
    }
}
