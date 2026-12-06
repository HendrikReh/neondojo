//! Store-level play writes for the library parity scenarios, which play
//! without an engine: a saved session and the SGF its native engine would
//! have written.

use super::{
    PlaySession, insert_saved_session, persist_session_rewind, persist_session_with_report,
};
use crate::{api::AppState, domain_error::DomainError};
use uuid::Uuid;

/// Save a new session with its library match; the match.
pub(crate) async fn insert(
    state: &AppState,
    mut session: PlaySession,
) -> Result<Option<Uuid>, DomainError> {
    insert_saved_session(state, &mut session, "/unused").await?;
    Ok(session.library_match_id)
}

/// Save `session` with the native `sgf` over the session row at `version`,
/// syncing its library match when `sync`, and archiving the report of
/// `completed` first.
pub(crate) async fn persist(
    state: &AppState,
    session: &PlaySession,
    sgf: &str,
    version: i64,
    sync: bool,
    completed: Option<&PlaySession>,
) -> Result<PlaySession, DomainError> {
    persist_session_with_report(state, session, &[], sgf, "native", version, sync, completed).await
}

/// Rewind `session` to the native `sgf` over the session row at `version`.
pub(crate) async fn rewind(
    state: &AppState,
    session: &PlaySession,
    sgf: &str,
    version: i64,
) -> Result<PlaySession, DomainError> {
    persist_session_rewind(state, session, &[], sgf, "native", version).await
}
