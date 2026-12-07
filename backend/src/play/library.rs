//! A live session owns one library match. Deletion detaches it until explicitly saved again.
use super::{PlaySession, named_export};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};
use uuid::Uuid;

pub const BOT_DATABASE_ID: Uuid = Uuid::from_u128(3);
pub const PAUSED_MATCHES_DATABASE_ID: Uuid = Uuid::from_u128(4);
pub(super) const MATCH_ADVANCED_JOB_ERROR: &str =
    "Match advanced during analysis; analyze the current match again";

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn lock_database(tx: &mut Transaction<'_, Postgres>, database_id: Uuid) -> Result<()> {
    sqlx::query_scalar::<_, Uuid>("SELECT id FROM databases WHERE id=$1 FOR UPDATE")
        .bind(database_id)
        .fetch_one(&mut **tx)
        .await?;
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn archive_database_id(pool: &PgPool, session: &PlaySession) -> Result<Uuid> {
    if session.is_human_vs_human() {
        Ok(crate::databases::default_database_id(pool).await?)
    } else {
        Ok(BOT_DATABASE_ID)
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Lock ownership in the same order as database/match management, before the
/// session CAS (whose FK may otherwise deadlock with deleting its match).
#[cfg(any(test, feature = "postgres-reference"))]
pub async fn lock_match(
    tx: &mut Transaction<'_, Postgres>,
    session_id: Uuid,
    additional_databases: &[Uuid],
) -> crate::api::ApiResult<Option<(Uuid, Uuid)>> {
    let owner: Option<(Uuid, Uuid)> = sqlx::query_as("SELECT m.id,m.database_id FROM matches m JOIN play_sessions s ON s.library_match_id=m.id WHERE s.id=$1")
        .bind(session_id).fetch_optional(&mut **tx).await.map_err(anyhow::Error::from)?;
    let mut databases = additional_databases.to_vec();
    databases.extend(owner.map(|(_, db)| db));
    if !databases.is_empty() {
        sqlx::query("SELECT id FROM databases WHERE id=ANY($1) ORDER BY id FOR UPDATE")
            .bind(&databases)
            .fetch_all(&mut **tx)
            .await
            .map_err(anyhow::Error::from)?;
    }
    let Some((id, db)) = owner else {
        return Ok(None);
    };
    let actual: Option<Uuid> =
        sqlx::query_scalar("SELECT database_id FROM matches WHERE id=$1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(anyhow::Error::from)?;
    if actual.is_some_and(|actual| actual != db) {
        return Err(crate::api::ApiError(
            axum::http::StatusCode::CONFLICT,
            "Library match moved; retry the play action".into(),
        ));
    }
    Ok(actual.map(|db| (id, db)))
}

fn source(session: &PlaySession, sgf: &str) -> String {
    let shell = format!(
        "(;GM[6]FF[4]CA[UTF-8]PW[Human]PB[GNUbg]MI[length:{}][game:0][ws:0][bs:0])",
        session.match_length
    );
    let mut source = named_export(
        if sgf.is_empty() { &shell } else { sgf },
        &session.human_name,
        session.human_player,
        session.player_name(1 - session.human_player),
    );
    // Distinguish otherwise identical empty/short matches for ordinary copy/import deduplication.
    if let Some(root) = source.find(';') {
        source.insert_str(root + 1, &format!("BTSESSION[{}]", session.id));
    }
    super::forfeit::annotate(session, source)
}

fn setup_turn_patches(
    trees: &[Vec<crate::import::sgf::Node>],
) -> Vec<(usize, usize, &'static str)> {
    let mut patches = Vec::new();
    for (tree_index, nodes) in trees.iter().enumerate() {
        for (index, node) in nodes.iter().enumerate() {
            if !["AE", "AW", "AB"].iter().any(|key| node.contains_key(*key)) {
                continue;
            }
            let player = nodes[index..].iter().find_map(|node| {
                if node.contains_key("W") {
                    Some("W")
                } else if node.contains_key("B") {
                    Some("B")
                } else {
                    None
                }
            });
            if let Some(player) = player
                && node
                    .get("PL")
                    .and_then(|value| value.first())
                    .map(String::as_str)
                    != Some(player)
            {
                patches.push((tree_index, index, player));
            }
        }
    }
    patches
}

fn apply_setup_turn_patches(
    trees: &mut [Vec<crate::import::sgf::Node>],
    patches: Vec<(usize, usize, &'static str)>,
) {
    for (tree_index, node_index, player) in patches {
        trees[tree_index][node_index].insert("PL".into(), vec![player.into()]);
    }
}

// GNUbg 1.05.002 loses SETBOARD's fPlayer on export and writes PL[W]
// even for Black. Archive a strict, interoperable SGF rather than requiring
// every ordinary library consumer to know this native exporter quirk.
pub(super) fn normalize_native_setup_turn(source: String) -> Result<String> {
    let mut trees = crate::import::sgf::parse_trees(&source)?;
    let patches = setup_turn_patches(&trees);
    if patches.is_empty() {
        return Ok(source);
    }
    let (_, native_context) = crate::import::sgf::replay_trees(&trees, true, None)?;
    apply_setup_turn_patches(&mut trees, patches);
    let (_, strict_context) = crate::import::sgf::replay_trees(&trees, false, None)?;
    ensure!(
        native_context == strict_context,
        "Native setup normalization changed a decision context"
    );
    Ok(crate::import::sgf::serialize_trees(&trees))
}

/// Parses `source` once, fixes GNUbg 1.05.002's `SETBOARD` `PL[W]` quirk when
/// present (verifying decision-context equivalence), and returns both the
/// normalized SGF and the replayed match.
pub(super) fn normalize_and_replay_native(
    source: String,
    native_setup_turn: bool,
    source_moves: Option<&mut Vec<crate::import::sgf::SourceMove>>,
) -> Result<(String, crate::import::ImportedMatch)> {
    let mut trees = crate::import::sgf::parse_trees(&source)?;
    let patches = setup_turn_patches(&trees);
    if patches.is_empty() {
        let (imported, _) =
            crate::import::sgf::replay_trees(&trees, native_setup_turn, source_moves)?;
        return Ok((source, imported));
    }
    let (_, native_context) = crate::import::sgf::replay_trees(&trees, true, None)?;
    apply_setup_turn_patches(&mut trees, patches);
    let (imported, strict_context) = crate::import::sgf::replay_trees(&trees, false, source_moves)?;
    ensure!(
        native_context == strict_context,
        "Native setup normalization changed a decision context"
    );
    Ok((crate::import::sgf::serialize_trees(&trees), imported))
}

pub(super) enum ArchiveTarget {
    Existing(Uuid),
    NewIn(Uuid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SyncMode {
    AppendOnly,
    Rewind,
}

/// Normalized, replayed, and hashed library archive payload computed outside
/// any database transaction.
pub(super) struct PreparedSync {
    pub(super) sgf: String,
    pub(super) imported: crate::import::ImportedMatch,
    pub(super) source_moves: Vec<crate::import::sgf::SourceMove>,
    pub(super) hash: String,
}

impl PreparedSync {
    /// Builds, normalizes, replays, and hashes the archived SGF off the async
    /// runtime before any database transaction is opened.
    pub(super) async fn prepare(session: &PlaySession, sgf: &str) -> Result<Self> {
        // The archived source needs no database state.
        let source = source(session, sgf);
        tokio::task::spawn_blocking(move || {
            let mut source_moves = Vec::new();
            let (sgf, imported) =
                normalize_and_replay_native(source, false, Some(&mut source_moves))?;
            let hash = format!("{:x}", Sha256::digest(sgf.as_bytes()));
            anyhow::Ok(Self {
                sgf,
                imported,
                source_moves,
                hash,
            })
        })
        .await?
    }
}

pub(super) struct SyncOutcome {
    pub(super) match_id: Uuid,
    pub(super) invalidated_jobs: Vec<Uuid>,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn sync(
    tx: &mut Transaction<'_, Postgres>,
    session: &PlaySession,
    prepared: PreparedSync,
    target: ArchiveTarget,
    mode: SyncMode,
) -> Result<SyncOutcome> {
    let PreparedSync {
        sgf,
        imported,
        source_moves,
        hash,
    } = prepared;
    let id = match target {
        ArchiveTarget::Existing(id) => id,
        ArchiveTarget::NewIn(_) => Uuid::new_v4(),
    };
    let result = result_state(session);
    let filename = filename(session);
    if let ArchiveTarget::NewIn(database) = target {
        let (play_mode, play_human_side) = play_side(session)?;
        sqlx::query("INSERT INTO matches(id,filename,format,sha256,white,black,match_length,position_count,original,sgf,database_id,created_at,played_on,result_state,white_score,black_score,play_mode,play_human_side) SELECT $1,$2,'sgf',$3,$4,$5,$6,0,$7,$8,$9,created_at,created_at::date,$10,$11,$12,$14,$15 FROM play_sessions WHERE id=$13")
            .bind(id).bind(filename).bind(&hash).bind(&imported.players[0]).bind(&imported.players[1]).bind(session.match_length).bind(sgf.as_bytes()).bind(&sgf).bind(database).bind(result).bind(session.scores[0]).bind(session.scores[1]).bind(session.id).bind(play_mode).bind(play_human_side).execute(&mut **tx).await?;
    }
    update_mode_metadata(tx, session, id).await?;
    let old_source: String = sqlx::query_scalar("SELECT sgf FROM matches WHERE id=$1")
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
    let mut invalidated_jobs = Vec::new();
    if old_source != sgf {
        // A worker must not append checkpoints for a superseded source. Preserve
        // completed history and position analyses, fence in-flight match jobs.
        invalidated_jobs = sqlx::query_scalar(
            "WITH invalidated AS (
                 UPDATE jobs
                 SET status='failed',error=$2,lease_token=NULL,lease_until=NULL,updated_at=now()
                 WHERE match_uuid=$1 AND kind='match' AND status IN ('queued','running')
                 RETURNING id,progress,error,total_games,completed_games
             ),
             events AS (
                 INSERT INTO job_events(job_id,event,data)
                 SELECT id,'failed',jsonb_build_object('status','failed','progress',progress,'error',error,'total_games',total_games,'completed_games',completed_games)
                 FROM invalidated
             )
             SELECT id FROM invalidated",
        )
        .bind(id)
        .bind(MATCH_ADVANCED_JOB_ERROR)
        .fetch_all(&mut **tx)
        .await?;
        if !invalidated_jobs.is_empty() {
            sqlx::query(
                "UPDATE match_analysis_timing SET active_started_at=NULL,active_elapsed_ms=0 WHERE job_id=ANY($1)",
            )
            .bind(&invalidated_jobs)
            .execute(&mut **tx)
            .await?;
        }
    }
    let stored: Vec<crate::model::Position> =
        sqlx::query_as("SELECT * FROM positions WHERE match_uuid=$1 ORDER BY ordinal")
            .bind(id)
            .fetch_all(&mut **tx)
            .await?;
    check_stored(&stored, &imported.positions, mode)?;
    if mode == SyncMode::Rewind && imported.positions.len() < stored.len() {
        // Delete only tail positions so surviving position UUIDs, notes, and
        // analyses stay intact; the AFTER DELETE trigger refreshes the fingerprint.
        sqlx::query("DELETE FROM positions WHERE match_uuid=$1 AND ordinal>=$2")
            .bind(id)
            .bind(imported.positions.len() as i32)
            .execute(&mut **tx)
            .await?;
    }
    // Each statement refreshes the played-record fingerprint of the whole
    // match (migration 0086); insert the new decisions in batches, as imports do.
    let new: Vec<_> = imported
        .positions
        .iter()
        .enumerate()
        .skip(stored.len())
        .collect();
    for batch in new.chunks(500) {
        let mut insert = QueryBuilder::<Postgres>::new(
            "INSERT INTO positions(id,match_uuid,ordinal,game_no,ply,player,dice,board,position_id,gnubg_match_id,notation) ",
        );
        insert.push_values(batch, |mut row, (ordinal, p)| {
            row.push_bind(Uuid::new_v4())
                .push_bind(id)
                .push_bind(*ordinal as i32)
                .push_bind(p.game_no)
                .push_bind(p.ply)
                .push_bind(p.player)
                .push_bind(p.dice.to_vec())
                .push_bind(&p.board)
                .push_bind(&p.position_id)
                .push_bind(&p.match_id)
                .push_bind(&p.notation);
        });
        insert.push(" ON CONFLICT(match_uuid,ordinal) DO NOTHING");
        // Variable row counts produce different SQL and would churn the cache.
        insert.build().persistent(false).execute(&mut **tx).await?;
    }
    if mode == SyncMode::Rewind {
        if let Some(max_game_no) = imported.games.iter().map(|game| game.game_no).max() {
            sqlx::query("DELETE FROM match_games WHERE match_uuid=$1 AND game_no>$2")
                .bind(id)
                .bind(max_game_no)
                .execute(&mut **tx)
                .await?;
        } else {
            sqlx::query("DELETE FROM match_games WHERE match_uuid=$1")
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        crate::move_catalog::trim_moves(tx, id, &imported.games, &source_moves).await?;
    }
    for game in &imported.games {
        sqlx::query("INSERT INTO match_games(match_uuid,game_no,position_count,white_score,black_score,crawford,cube_enabled) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(match_uuid,game_no) DO UPDATE SET position_count=EXCLUDED.position_count,white_score=EXCLUDED.white_score,black_score=EXCLUDED.black_score,crawford=EXCLUDED.crawford,cube_enabled=EXCLUDED.cube_enabled")
            .bind(id).bind(game.game_no).bind(game.position_count).bind(game.white_score).bind(game.black_score).bind(game.crawford).bind(game.cube_enabled).execute(&mut **tx).await?;
    }
    sqlx::query("UPDATE matches SET sha256=$2,original=$3,sgf=$4,white=$5,black=$6,position_count=$7,metadata_version=metadata_version+CASE WHEN result_state IS DISTINCT FROM $8 OR white_score IS DISTINCT FROM $9 OR black_score IS DISTINCT FROM $10 THEN 1 ELSE 0 END,result_state=$8,white_score=$9,black_score=$10,source_revision=source_revision+CASE WHEN sgf<>$4 THEN 1 ELSE 0 END WHERE id=$1")
        .bind(id).bind(hash).bind(sgf.as_bytes()).bind(&sgf).bind(&imported.players[0]).bind(&imported.players[1]).bind(imported.positions.len() as i32).bind(result).bind(session.scores[0]).bind(session.scores[1]).execute(&mut **tx).await?;
    crate::move_catalog::insert_moves(tx, id, &source_moves).await?;
    if matches!(target, ArchiveTarget::NewIn(_)) {
        sqlx::query(
            "UPDATE play_sessions SET library_match_id=$2,library_archived=true WHERE id=$1",
        )
        .bind(session.id)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(SyncOutcome {
        match_id: id,
        invalidated_jobs,
    })
}

/// The result state a synced match records.
pub(super) fn result_state(session: &PlaySession) -> &'static str {
    if super::review_gate::finished(session) {
        "completed"
    } else {
        "ongoing"
    }
}

/// The file name of a session's library match.
pub(super) fn filename(session: &PlaySession) -> String {
    if session.is_human_vs_human() {
        format!("Match {}.sgf", session.id)
    } else {
        format!("Bot match {}.sgf", session.id)
    }
}

/// The play mode and human side a new library match records. Bot matches
/// record both so only the human side is catalogued under platform
/// 'neondojo'. Human vs Human matches leave both NULL so both human players
/// are catalogued like imported matches.
pub(super) fn play_side(session: &PlaySession) -> Result<(Option<super::PlayMode>, Option<i16>)> {
    Ok(if session.is_human_vs_human() {
        (None, None)
    } else {
        (
            Some(session.play_mode),
            Some(i16::try_from(session.human_player)?),
        )
    })
}

/// Refuse a source that rewrites a stored decision, or that removes stored
/// decisions in append-only mode or adds decisions in rewind mode.
pub(super) fn check_stored(
    stored: &[crate::model::Position],
    imported: &[crate::import::ImportedPosition],
    mode: SyncMode,
) -> Result<()> {
    match mode {
        SyncMode::AppendOnly => {
            ensure!(
                stored.len() <= imported.len(),
                "Native play source removed existing decisions"
            );
        }
        SyncMode::Rewind => {
            ensure!(
                imported.len() <= stored.len(),
                "Native play rewind added unexpected decisions"
            );
        }
    }
    for (ordinal, (old, new)) in stored.iter().zip(imported).enumerate() {
        ensure!(
            old.ordinal == ordinal as i32
                && old.game_no == new.game_no
                && old.ply == new.ply
                && old.player == new.player
                && old.dice == new.dice
                && old.board == new.board
                && old.position_id == new.position_id
                && old.gnubg_match_id == new.match_id
                && old.notation == new.notation,
            "Native play source rewrote an existing decision"
        );
    }
    Ok(())
}

/// Whether a session's match was played with any assistance.
pub(super) fn assisted(session: &PlaySession) -> bool {
    session.learning_used
        || session.play_mode != super::PlayMode::Competition
        || session
            .pending_decision
            .iter()
            .chain(session.decisions.iter())
            .any(|d| d.assisted || d.revealed || d.warning)
}
#[cfg(any(test, feature = "postgres-reference"))]
/// This context belongs to the match, including library copies and detachments.
#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn update_mode_metadata(
    tx: &mut Transaction<'_, Postgres>,
    session: &PlaySession,
    id: Uuid,
) -> Result<()> {
    let assisted = assisted(session);
    if session.is_human_vs_human() {
        sqlx::query("UPDATE matches SET play_assisted=play_assisted OR $2 WHERE id=$1")
            .bind(id)
            .bind(assisted)
            .execute(&mut **tx)
            .await?;
    } else {
        sqlx::query(
            "UPDATE matches SET play_mode=$2,play_assisted=play_assisted OR $3 WHERE id=$1",
        )
        .bind(id)
        .bind(session.play_mode)
        .bind(assisted)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn sync_does_not_parse_or_replay_inside_transaction() {
        let source = include_str!("library.rs");
        let sync_start = source
            .find("pub(super) async fn sync(")
            .expect("sync function must exist");
        let sync_end = source[sync_start..]
            .find("pub(super) async fn update_mode_metadata(")
            .expect("update_mode_metadata function must follow sync");
        let sync_body = &source[sync_start..sync_start + sync_end];
        assert!(
            sync_body.contains("prepared: PreparedSync"),
            "library::sync must require PreparedSync computed before opening a transaction"
        );
        assert!(
            !sync_body.contains("normalize_and_replay_native"),
            "library::sync must not call normalize_and_replay_native inside an open transaction"
        );
        assert!(
            !sync_body.contains("spawn_blocking"),
            "library::sync must not run spawn_blocking work inside an open transaction"
        );
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn sync_inserts_positions_in_batched_statements(pool: sqlx::PgPool) {
        use super::*;
        use serde_json::json;

        let sgf = include_str!("../../tests/fixtures/WC2014.gnubg.sgf");
        let session_id = Uuid::new_v4();
        let session: PlaySession = serde_json::from_value(json!({
            "opponent": "bot",
            "manual_dice": false,
            "can_take_back": false,
            "take_back_count": 0,
            "paused": false,
            "engine_snapshots": {
                "rules": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null },
                "bot": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null },
                "analysis": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null }
            },
            "library_match_id": null,
            "learning_used": false,
            "game_learning_used": false,
            "money_session_ended": false,
            "match_forfeited": false,
            "review": null,
            "play_mode": "competition",
            "tutor_threshold": 0.04,
            "error_thresholds": { "questionable": 0.005, "error": 0.02, "blunder": 0.08, "large_blunder": 0.12 },
            "training_auto_analysis": false,
            "analysis_plies": 1,
            "pending_decision": null,
            "decisions": [],
            "id": session_id,
            "version": 1,
            "human_player": 0,
            "human_name": "Human",
            "match_length": 11,
            "bearoff_direction": "clockwise",
            "engine": {"id": "gnubg", "version": "fixture", "plies": 1},
            "position": {
                "id": session_id, "match_uuid": session_id, "ordinal": 0, "game_no": 1,
                "ply": 0, "player": 0, "dice": [], "board": [], "position_id": "",
                "gnubg_match_id": "", "notation": ""
            },
            "phase": "match_over",
            "can_double": false,
            "legal_moves": [],
            "history": [],
            "scores": [11, 10],
            "game_no": 1,
            "winner": 0,
            "opening": null
        }))
        .unwrap();
        sqlx::query(
            "INSERT INTO play_sessions(id,version,state,gnubg_path,sgf,native_id)
             VALUES($1,1,$2,'/missing/native',$3,'saved')",
        )
        .bind(session_id)
        .bind(sqlx::types::Json(&session))
        .bind(sgf)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::raw_sql(
            "CREATE TABLE position_insert_statements(no serial, inserted bigint);
             CREATE FUNCTION count_position_inserts() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN INSERT INTO position_insert_statements(inserted) SELECT count(*) FROM inserted; RETURN NULL; END $$;
             CREATE TRIGGER count_position_inserts AFTER INSERT ON positions
                 REFERENCING NEW TABLE AS inserted FOR EACH STATEMENT EXECUTE FUNCTION count_position_inserts();",
        )
        .execute(&pool)
        .await
        .unwrap();

        let prepared = PreparedSync::prepare(&session, sgf).await.unwrap();
        let target_db = archive_database_id(&pool, &session).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        lock_database(&mut tx, target_db).await.unwrap();
        let outcome = sync(
            &mut tx,
            &session,
            prepared,
            ArchiveTarget::NewIn(target_db),
            SyncMode::AppendOnly,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let archived: String = sqlx::query_scalar("SELECT sgf FROM matches WHERE id=$1")
            .bind(outcome.match_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        let imported = crate::import::parse_sgf(&archived).unwrap();
        assert!(imported.games.len() > 1);
        let statements: Vec<i64> =
            sqlx::query_scalar("SELECT inserted FROM position_insert_statements ORDER BY no")
                .fetch_all(&pool)
                .await
                .unwrap();
        let batches: Vec<i64> = imported
            .positions
            .chunks(500)
            .map(|c| c.len() as i64)
            .collect();
        assert_eq!(statements, batches);
    }
}
