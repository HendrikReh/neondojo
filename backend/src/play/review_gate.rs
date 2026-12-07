use super::*;


/// [`require_review_available`] on the store `state` runs on.
pub(crate) async fn require_review_available_in(state: &AppState, match_id: Uuid) -> ApiResult<()> {
    {
            state.library()
                .read(move |db| require_review_available_sqlite(db, match_id))
                .await
        }
}

/// [`require_review_available_in`] inside a library read or write.
pub(crate) fn require_review_available_sqlite(
    db: &rusqlite::Connection,
    match_id: Uuid,
) -> ApiResult<()> {
    if review_blocked(db, match_id)? {
        return Err(ApiError::invalid(
            "Complete the competition match before requesting analysis",
        ));
    }
    Ok(())
}

/// [`finished_session_sql`] on a library. SQLite's `->>` keeps a JSON number
/// a number, so `match_length` is compared as text the way PostgreSQL reads it.
macro_rules! finished_session_sqlite {
    ($session:literal) => {
        concat!(
            "(",
            $session,
            ".state->>'phase' = 'match_over' OR (CAST(",
            $session,
            ".state->>'match_length' AS TEXT) = '0' AND ",
            $session,
            ".state->>'phase' = 'game_over'))"
        )
    };
}
pub(crate) use finished_session_sqlite;

/// [`active_competition_sql`] on a library.
macro_rules! active_competition_sqlite {
    ($session:literal) => {
        concat!(
            "(coalesce(",
            $session,
            ".state->>'play_mode', 'competition') = 'competition' AND NOT ",
            $crate::play::finished_session_sqlite!($session),
            ")"
        )
    };
}
pub(crate) use active_competition_sqlite;

/// [`active_competition_sqlite`] for a `play_sessions` row named `live`.
pub(crate) const ACTIVE_COMPETITION_SQLITE: &str = active_competition_sqlite!("live");

/// [`review_blocked_sql`] on a library.
pub(crate) fn review_blocked(db: &rusqlite::Connection, match_id: Uuid) -> anyhow::Result<bool> {
    Ok(db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM play_sessions live
             WHERE live.library_match_id = ?1 AND {ACTIVE_COMPETITION_SQLITE})"
        ),
        [crate::sqlite_store::codec::Id(match_id)],
        |row| row.get(0),
    )?)
}

/// Whether a session's result is final: the match is over, or a money game is.
/// SQL reads the same rule from `finished_session_sql!`.
pub(super) fn finished(session: &PlaySession) -> bool {
    matches!(session.phase, PlayPhase::MatchOver) || super::reports::money_finished(session)
}







/// [`require_position_review_available`] on the store `state` runs on.
pub(crate) async fn require_position_review_available_in(
    state: &AppState,
    position_id: Uuid,
) -> ApiResult<()> {
    {
            let match_id: Option<Uuid> = state.library()
                .read(move |db| -> anyhow::Result<_> {
                    use rusqlite::OptionalExtension as _;
                    Ok(db
                        .query_row(
                            "SELECT match_uuid FROM positions WHERE id = ?1",
                            [crate::sqlite_store::codec::Id(position_id)],
                            |row| row.get::<_, crate::sqlite_store::codec::Id>(0),
                        )
                        .optional()?
                        .map(Uuid::from))
                })
                .await?;
            match match_id {
                Some(match_id) => require_review_available_in(state, match_id).await,
                None => Ok(()),
            }
        }
}

/// [`require_job_review_available`] on the store `state` runs on.
pub(crate) async fn require_job_review_available_in(
    state: &AppState,
    job: &crate::model::Job,
) -> ApiResult<()> {
    if let Some(match_id) = job.match_uuid {
        require_review_available_in(state, match_id).await?;
    }
    if let Some(position_id) = job.position_uuid {
        require_position_review_available_in(state, position_id).await?;
    }
    Ok(())
}
