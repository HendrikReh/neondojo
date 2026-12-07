//! Moves the existing library entry together with the versioned play checkpoint.
use super::{PlayPhase, PlaySession, Saved, library, present_with_results};
use crate::{api::AppState, domain_error::DomainError};

pub(super) fn require_active(session: &PlaySession) -> Result<(), DomainError> {
    if session.paused {
        return Err(DomainError::conflict(
            "Resume the paused match before playing",
        ));
    }
    Ok(())
}

pub(super) async fn transition(
    state: &AppState,
    saved: Saved,
    pausing: bool,
) -> Result<PlaySession, DomainError> {
    let mut session = saved.state;
    let undo_depth = saved.undo_stack.len();
    if pausing {
        require_active(&session)?;
        if session.money_session_ended
            || (matches!(session.phase, PlayPhase::MatchOver) && session.match_length != 0)
        {
            return Err(DomainError::invalid("This match has already finished"));
        }
    } else if !session.paused {
        return Err(DomainError::conflict("This match is not paused"));
    }
    // Prepare the archive before opening the write transaction in case the
    // match was detached from the library and needs re-archiving on pause.
    let prepared = if pausing {
        Some(library::PreparedSync::prepare(&session, &saved.sgf).await?)
    } else {
        None
    };
    let (match_id, invalidated_jobs) = {
            let done = super::sqlite::transition(
                state.library(),
                session.clone(),
                saved.paused_from_database_id,
                pausing,
                prepared,
            )
            .await?;
            (done.match_id, done.invalidated_jobs)
        };
    session.library_match_id = Some(match_id);
    if !invalidated_jobs.is_empty() {
        for job_id in invalidated_jobs {
            state
                .running_jobs
                .cancel_with_reason(job_id, library::MATCH_ADVANCED_JOB_ERROR);
            state.notify_job_status(job_id);
        }
        state.wake.notify_one();
    }
    state.wake_browse_match(match_id);
    session.version += 1;
    session.paused = pausing;
    session.project_take_back(undo_depth);
    let session = present_with_results(session, saved.sgf).await?;
    super::neongammon::schedule_warmup(&session, state);
    Ok(session)
}

