use super::*;
use crate::domain_error::DomainError;

#[cfg(any(test, feature = "postgres-reference"))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
struct SavedRow {
    state: sqlx::types::Json<StoredPlaySession>,
    gnubg_path: String,
    sgf: String,
    native_id: String,
    paused_from_database_id: Option<Uuid>,
}

pub(super) struct Saved {
    pub(super) state: PlaySession,
    pub(super) undo_stack: Vec<PlayCheckpoint>,
    pub(super) gnubg_path: String,
    pub(super) sgf: String,
    pub(super) native_id: String,
    pub(super) paused_from_database_id: Option<Uuid>,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) const SAVED_STATE: &str = "state || jsonb_build_object('library_match_id', library_match_id, 'paused', paused_from_database_id IS NOT NULL)";

pub(super) async fn saved(state: &AppState, id: Uuid) -> Result<Saved, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => super::sqlite::saved(library, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let row: SavedRow = sqlx::query_as(&format!(
        "SELECT {SAVED_STATE} AS state,gnubg_path,sgf,native_id,paused_from_database_id FROM play_sessions WHERE id=$1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(anyhow::Error::from)?
    .ok_or_else(DomainError::missing)?;
            let StoredPlaySession {
                mut session,
                undo_stack,
            } = row.state.0;
            session.project_take_back(undo_stack.len());
            Ok(Saved {
                state: session,
                undo_stack,
                gnubg_path: row.gnubg_path,
                sgf: row.sgf,
                native_id: row.native_id,
                paused_from_database_id: row.paused_from_database_id,
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn persist_session(
    state: &AppState,
    session: &PlaySession,
    undo_stack: &[PlayCheckpoint],
    sgf: &str,
    native_id: &str,
    version: i64,
    sync: bool,
) -> Result<PlaySession, DomainError> {
    persist_session_with_report(
        state, session, undo_stack, sgf, native_id, version, sync, None,
    )
    .await
}

pub(super) async fn persist_session_rewind(
    state: &AppState,
    session: &PlaySession,
    undo_stack: &[PlayCheckpoint],
    sgf: &str,
    native_id: &str,
    version: i64,
) -> Result<PlaySession, DomainError> {
    persist_session_with_report_and_prepare(
        state,
        session,
        undo_stack,
        sgf,
        native_id,
        version,
        Some(library::SyncMode::Rewind),
        None,
        library::PreparedSync::prepare,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn persist_session_with_report(
    state: &AppState,
    session: &PlaySession,
    undo_stack: &[PlayCheckpoint],
    sgf: &str,
    native_id: &str,
    version: i64,
    sync: bool,
    completed_report: Option<&PlaySession>,
) -> Result<PlaySession, DomainError> {
    persist_session_with_report_and_prepare(
        state,
        session,
        undo_stack,
        sgf,
        native_id,
        version,
        sync.then_some(library::SyncMode::AppendOnly),
        completed_report,
        library::PreparedSync::prepare,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn persist_session_with_report_and_prepare<'a, F, Fut>(
    state: &AppState,
    session: &'a PlaySession,
    undo_stack: &[PlayCheckpoint],
    sgf: &'a str,
    native_id: &str,
    version: i64,
    sync_mode: Option<library::SyncMode>,
    completed_report: Option<&PlaySession>,
    prepare: F,
) -> Result<PlaySession, DomainError>
where
    F: FnOnce(&'a PlaySession, &'a str) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<library::PreparedSync>>,
{
    // Normalize, replay, and hash the archived SGF before opening the write transaction.
    let prepared = match sync_mode {
        Some(mode) => Some((prepare(session, sgf).await?, mode)),
        None => None,
    };
    persist_session_with_prepared(
        state,
        session,
        undo_stack,
        sgf,
        native_id,
        version,
        prepared,
        completed_report,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn persist_session_with_prepared(
    state: &AppState,
    session: &PlaySession,
    undo_stack: &[PlayCheckpoint],
    sgf: &str,
    native_id: &str,
    version: i64,
    prepared: Option<(library::PreparedSync, library::SyncMode)>,
    completed_report: Option<&PlaySession>,
) -> Result<PlaySession, DomainError> {
    let (current, linked, invalidated_jobs) = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let persisted = super::sqlite::persist(
                library,
                session.clone(),
                undo_stack.to_vec(),
                sgf.to_owned(),
                native_id.to_owned(),
                version,
                prepared,
                completed_report.cloned(),
            )
            .await?;
            (
                persisted.session,
                persisted.linked,
                persisted.invalidated_jobs,
            )
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(_) => {
            persist_on_postgres(
                state,
                session,
                undo_stack,
                sgf,
                native_id,
                version,
                prepared,
                completed_report,
            )
            .await?
        }
    };
    if !invalidated_jobs.is_empty() {
        for job_id in invalidated_jobs {
            state
                .running_jobs
                .cancel_with_reason(job_id, library::MATCH_ADVANCED_JOB_ERROR);
            state.notify_job_status(job_id);
        }
        state.wake.notify_one();
    }
    if let Some(match_id) = linked {
        state.wake_browse_match(match_id);
    }
    present_with_results(current, sgf.to_owned()).await
}

/// The session write of [`persist_session_with_prepared`] on PostgreSQL:
/// the presented session before its results, its library match and the
/// match jobs it failed.
#[allow(clippy::too_many_arguments)]
#[cfg(any(test, feature = "postgres-reference"))]
async fn persist_on_postgres(
    state: &AppState,
    session: &PlaySession,
    undo_stack: &[PlayCheckpoint],
    sgf: &str,
    native_id: &str,
    version: i64,
    prepared: Option<(library::PreparedSync, library::SyncMode)>,
    completed_report: Option<&PlaySession>,
) -> Result<(PlaySession, Option<Uuid>, Vec<Uuid>), DomainError> {
    let mut tx = state
        .reference_pool()
        .begin()
        .await
        .map_err(anyhow::Error::from)?;
    let linked = library::lock_match(&mut tx, session.id, &[])
        .await?
        .map(|(id, _)| id);
    let mut current = session.clone();
    current.library_match_id = linked;
    current.project_take_back(undo_stack.len());
    if let Some(report) = completed_report {
        let mut captured = report.clone();
        captured.library_match_id = linked;
        reports::archive(&mut tx, &captured, sgf).await?;
    }
    if current.review.is_some()
        && (matches!(current.phase, PlayPhase::MatchOver) || reports::money_finished(&current))
    {
        let (report_id, report_version) = reports::archive(&mut tx, &current, sgf).await?;
        current.study_report_id = Some(report_id);
        current.study_report_version = Some(report_version);
        current.review_game_no = (current.match_length == 0).then_some(current.game_no);
    }
    let stored = StoredPlaySessionRef {
        session: &current,
        undo_stack,
    };
    let updated=sqlx::query("UPDATE play_sessions SET state=$1,sgf=$2,native_id=$3,version=version+1,updated_at=now() WHERE id=$4 AND version=$5")
        .bind(sqlx::types::Json(&stored)).bind(sgf).bind(native_id).bind(session.id).bind(version)
        .execute(&mut *tx).await.map_err(anyhow::Error::from)?.rows_affected();
    if updated != 1 {
        return Err(DomainError::conflict(
            "Session changed; reload before playing",
        ));
    }
    let rewind = prepared
        .as_ref()
        .is_some_and(|(_, mode)| *mode == library::SyncMode::Rewind);
    if rewind {
        reports::prune_after_rewind(&mut tx, &current).await?;
    }
    let mut invalidated_jobs = Vec::new();
    if let Some(match_id) = linked {
        if let Some((prepared, mode)) = prepared {
            let outcome = library::sync(
                &mut tx,
                &current,
                prepared,
                library::ArchiveTarget::Existing(match_id),
                mode,
            )
            .await?;
            invalidated_jobs = outcome.invalidated_jobs;
        } else {
            library::update_mode_metadata(&mut tx, &current, match_id).await?;
        }
    }
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok((current, linked, invalidated_jobs))
}

pub(super) async fn recent_sessions(
    state: &AppState,
) -> Result<Vec<(PlaySession, String)>, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => super::sqlite::recent_sessions(library).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let rows: Vec<(sqlx::types::Json<StoredPlaySession>, String)> = sqlx::query_as(&format!(
        "SELECT {SAVED_STATE},sgf FROM play_sessions ORDER BY updated_at DESC,id DESC LIMIT 100"
    ))
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;
            Ok(rows
                .into_iter()
                .map(|(stored, sgf)| {
                    let StoredPlaySession {
                        mut session,
                        undo_stack,
                    } = stored.0;
                    session.project_take_back(undo_stack.len());
                    (session, sgf)
                })
                .collect())
        }
    }
}

pub(super) async fn insert_saved_session(
    state: &AppState,
    session: &mut PlaySession,
    pinned_path: &str,
) -> Result<(), DomainError> {
    let sgf = "";
    #[cfg(any(test, feature = "postgres-reference"))]
    let native_id = "";
    let prepared = library::PreparedSync::prepare(session, sgf).await?;
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let match_id = super::sqlite::insert_saved_session(
                library,
                session.clone(),
                pinned_path.to_owned(),
                prepared,
            )
            .await?;
            session.library_match_id = Some(match_id);
            state.wake_browse_match(match_id);
            Ok(())
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let target_db = library::archive_database_id(pool, session).await?;
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            library::lock_database(&mut tx, target_db).await?;
            sqlx::query(
        "INSERT INTO play_sessions(id,state,gnubg_path,sgf,native_id) VALUES($1,$2,$3,$4,$5)",
    )
    .bind(session.id)
    .bind(sqlx::types::Json(&*session))
    .bind(pinned_path)
    .bind(sgf)
    .bind(native_id)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
            let outcome = library::sync(
                &mut tx,
                session,
                prepared,
                library::ArchiveTarget::NewIn(target_db),
                library::SyncMode::AppendOnly,
            )
            .await?;
            session.library_match_id = Some(outcome.match_id);
            sqlx::query("UPDATE play_sessions SET state=$2 WHERE id=$1")
                .bind(session.id)
                .bind(sqlx::types::Json(&*session))
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            if let Some(match_id) = session.library_match_id {
                state.wake_browse_match(match_id);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn persist_session_prepares_before_opening_transaction() {
        let source = include_str!("repo.rs");
        let start = source
            .find("async fn persist_session_with_report_and_prepare")
            .expect("prepare wrapper must exist");
        let end = source[start..]
            .find("async fn persist_session_with_prepared")
            .expect("tx writer must follow prepare wrapper");
        let prepare_fn = &source[start..start + end];
        assert!(
            !prepare_fn.contains(".begin("),
            "prepare wrapper must complete before opening a DB transaction"
        );
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn persist_session_runs_normalize_and_replay_outside_db_transaction(
        pool: sqlx::PgPool,
    ) -> anyhow::Result<()> {
        let state = AppState::new(pool.clone(), Engine::new("/unused".into()));
        let id = Uuid::new_v4();
        let mut session: PlaySession = serde_json::from_value(crate::play::test_session_json(
            id,
            json!({
                "version": 0,
                "position": {
                    "id": id, "match_uuid": id, "ordinal": 0, "game_no": 1, "ply": 0,
                    "player": 0, "dice": [3, 1], "board": vec![0; 26],
                    "position_id": "", "gnubg_match_id": "", "notation": ""
                }
            }),
        ))?;
        insert_saved_session(&state, &mut session, "/unused")
            .await
            .expect("insert saved session");
        let match_id = session.library_match_id.expect("linked library match");
        session.version = 1;
        let sgf = "(;GM[6]FF[4]PW[Human]PB[GNUbg]MI[length:5][game:0][ws:0][bs:0];W[31hefe])";

        let observed_open_tx = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let observed_clone = std::sync::Arc::clone(&observed_open_tx);
        let pool_check = pool.clone();

        let saved = persist_session_with_report_and_prepare(
            &state,
            &session,
            &[],
            sgf,
            "",
            0,
            Some(library::SyncMode::AppendOnly),
            None,
            move |session, sgf| {
                let pool_check = pool_check.clone();
                let observed_clone = observed_clone.clone();
                async move {
                    // Confirm no DB transaction is open on this test database and
                    // no row lock is held on play_sessions or matches while parsing.
                    let in_tx: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM pg_stat_activity
                         WHERE datname = current_database()
                           AND pid <> pg_backend_pid()
                           AND state LIKE '%in transaction%'",
                    )
                    .fetch_one(&pool_check)
                    .await?;
                    observed_clone.store(in_tx > 0, std::sync::atomic::Ordering::SeqCst);

                    let mut lock_check = pool_check.begin().await?;
                    let _: Uuid = sqlx::query_scalar(
                        "SELECT id FROM play_sessions WHERE id=$1 FOR UPDATE NOWAIT",
                    )
                    .bind(session.id)
                    .fetch_one(&mut *lock_check)
                    .await?;
                    let _: Uuid =
                        sqlx::query_scalar("SELECT id FROM matches WHERE id=$1 FOR UPDATE NOWAIT")
                            .bind(match_id)
                            .fetch_one(&mut *lock_check)
                            .await?;
                    lock_check.rollback().await?;

                    library::PreparedSync::prepare(session, sgf).await
                }
            },
        )
        .await
        .expect("persist session with off-tx prepare");

        assert!(
            !observed_open_tx.load(std::sync::atomic::Ordering::SeqCst),
            "normalize_and_replay_native must run with no DB transaction open"
        );
        assert_eq!(saved.version, 1);
        let positions: i64 =
            sqlx::query_scalar("SELECT count(*) FROM positions WHERE match_uuid=$1")
                .bind(match_id)
                .fetch_one(&pool)
                .await?;
        assert_eq!(positions, 1);
        Ok(())
    }
}
