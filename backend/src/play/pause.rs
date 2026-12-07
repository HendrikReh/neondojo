//! Moves the existing library entry together with the versioned play checkpoint.
use super::{PlayPhase, PlaySession, Saved, library, present_with_results};
use crate::{api::AppState, domain_error::DomainError};
#[cfg(any(test, feature = "postgres-reference"))]
use uuid::Uuid;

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
    let (match_id, invalidated_jobs) = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let done = super::sqlite::transition(
                library,
                session.clone(),
                saved.paused_from_database_id,
                pausing,
                prepared,
            )
            .await?;
            (done.match_id, done.invalidated_jobs)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(_) => {
            transition_on_postgres(
                state,
                &session,
                saved.paused_from_database_id,
                pausing,
                prepared,
            )
            .await?
        }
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

/// The write of [`transition`] on PostgreSQL: the session's library match
/// and the match jobs it failed.
#[cfg(any(test, feature = "postgres-reference"))]
async fn transition_on_postgres(
    state: &AppState,
    session: &PlaySession,
    paused_from: Option<Uuid>,
    pausing: bool,
    prepared: Option<library::PreparedSync>,
) -> Result<(Uuid, Vec<Uuid>), DomainError> {
    let paused_db = library::PAUSED_MATCHES_DATABASE_ID;
    let default_origin = library::archive_database_id(state.reference_pool(), session).await?;
    let destinations = if let Some(origin) = paused_from {
        let unsorted = crate::databases::default_database_id(state.reference_pool())
            .await
            .map_err(anyhow::Error::from)?;
        if session.is_human_vs_human() {
            vec![origin, unsorted]
        } else {
            vec![origin, library::BOT_DATABASE_ID, unsorted]
        }
    } else {
        Vec::new()
    };
    let mut databases = destinations.clone();
    databases.push(paused_db);
    let mut tx = state
        .reference_pool()
        .begin()
        .await
        .map_err(anyhow::Error::from)?;
    let linked = library::lock_match(&mut tx, session.id, &databases).await?;
    let (destination, origin) = if pausing {
        (paused_db, Some(linked.map_or(default_origin, |(_, db)| db)))
    } else {
        let (id, _) =
            linked.ok_or_else(|| DomainError::conflict("The paused library match is missing"))?;
        // All eligible destinations are locked before checking for independent copies.
        let destination: Uuid = sqlx::query_scalar(
            "SELECT db.id
             FROM unnest($2::uuid[]) WITH ORDINALITY AS candidate(id, priority)
             JOIN databases db ON db.id=candidate.id AND NOT db.collection_only
             JOIN matches source ON source.id=$1
             WHERE NOT EXISTS (
                 SELECT 1 FROM matches copy
                 WHERE copy.database_id=db.id AND copy.sha256=source.sha256
             )
             ORDER BY candidate.priority LIMIT 1",
        )
        .bind(id)
        .bind(&destinations)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(|| DomainError::conflict("Move an independent copy out of the previous database, Bot Matches or Unsorted before resuming"))?;
        (destination, None)
    };

    let updated = sqlx::query(
        "UPDATE play_sessions SET paused_from_database_id=$3,
             state=jsonb_set(state,'{version}',to_jsonb(version+1)),
             version=version+1, updated_at=now() WHERE id=$1 AND version=$2",
    )
    .bind(session.id)
    .bind(session.version)
    .bind(origin)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    if updated.rows_affected() != 1 {
        return Err(DomainError::conflict(
            "Session changed; reload before pausing or resuming",
        ));
    }

    let mut invalidated_jobs = Vec::new();
    let match_id = if let Some((id, _)) = linked {
        sqlx::query("UPDATE matches SET database_id=$2 WHERE id=$1")
            .bind(id)
            .bind(destination)
            .execute(&mut *tx)
            .await
            .map_err(|error| {
                if error
                    .as_database_error()
                    .is_some_and(|error| error.is_unique_violation())
                {
                    DomainError::conflict(
                        "The destination database already contains a copy of this match",
                    )
                } else {
                    anyhow::Error::from(error).into()
                }
            })?;
        id
    } else if let Some(prepared) = prepared {
        let outcome = library::sync(
            &mut tx,
            session,
            prepared,
            library::ArchiveTarget::NewIn(paused_db),
            library::SyncMode::AppendOnly,
        )
        .await?;
        invalidated_jobs = outcome.invalidated_jobs;
        outcome.match_id
    } else {
        return Err(DomainError::conflict("The paused library match is missing"));
    };
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok((match_id, invalidated_jobs))
}
