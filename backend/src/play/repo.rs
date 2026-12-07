use super::*;
use crate::domain_error::DomainError;


pub(super) struct Saved {
    pub(super) state: PlaySession,
    pub(super) undo_stack: Vec<PlayCheckpoint>,
    pub(super) gnubg_path: String,
    pub(super) sgf: String,
    pub(super) native_id: String,
    pub(super) paused_from_database_id: Option<Uuid>,
}


pub(super) async fn saved(state: &AppState, id: Uuid) -> Result<Saved, DomainError> {
    super::sqlite::saved(state.library(), id).await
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
    let (current, linked, invalidated_jobs) = {
            let persisted = super::sqlite::persist(
                state.library(),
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


pub(super) async fn recent_sessions(
    state: &AppState,
) -> Result<Vec<(PlaySession, String)>, DomainError> {
    super::sqlite::recent_sessions(state.library()).await
}

pub(super) async fn insert_saved_session(
    state: &AppState,
    session: &mut PlaySession,
    pinned_path: &str,
) -> Result<(), DomainError> {
    let sgf = "";
    let prepared = library::PreparedSync::prepare(session, sgf).await?;
    {
            let match_id = super::sqlite::insert_saved_session(
                state.library(),
                session.clone(),
                pinned_path.to_owned(),
                prepared,
            )
            .await?;
            session.library_match_id = Some(match_id);
            state.wake_browse_match(match_id);
            Ok(())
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

}
