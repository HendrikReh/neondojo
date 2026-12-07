use super::{AppState, MatchAnalysisEngine};
use crate::domain_error::DomainError;
use crate::{model::*, store};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionJobKind {
    Analysis,
    Dice,
}

#[derive(Debug, Clone, Deserialize)]
pub struct JobRequest {
    /// Database UUID of the imported position, not its GNUbg ID.
    pub position_id: Uuid,
    /// A ranked candidate analysis or a distribution over 21 weighted rolls.
    pub kind: PositionJobKind,
    /// Provider for this job; omitted uses the saved analysis engine.
    pub engine_id: Option<MatchAnalysisEngine>,
    /// Verified search depth of the selected engine. Omitted uses saved analysis depth.
    #[serde(default)]
    pub plies: Option<i32>,
}

pub(crate) async fn submit_position_job(
    state: &AppState,
    request: JobRequest,
) -> Result<Job, DomainError> {
    crate::play::require_position_review_available_in(state, request.position_id).await?;
    let engine_id = request.engine_id.as_ref().map(MatchAnalysisEngine::id);
    let (settings, snapshot) =
        crate::settings::snapshot_for_analysis(state, request.plies, engine_id)
            .await
            .map_err(|e| DomainError::invalid(format!("Engine unavailable: {e:#}")))?;
    let plies = request.plies.unwrap_or(settings.analysis_plies);
    if !crate::configuration::engine_depths(&snapshot.engine_id, "analysis").contains(&plies) {
        return Err(DomainError::invalid(
            "Depth is not verified for the selected engine",
        ));
    }
    let position = position_in(state, request.position_id)
        .await?
        .ok_or_else(DomainError::missing)?;
    if snapshot
        .provider()
        .is_some_and(crate::engines::EngineId::is_neongammon)
    {
        crate::engines::validate_match_id_away(&position.gnubg_match_id)
            .map_err(|e| DomainError::invalid(format!("{e:#}")))?;
    }
    let kind = match request.kind {
        PositionJobKind::Analysis => "analysis",
        PositionJobKind::Dice => "dice",
    };
    let job = {
            crate::jobs::sqlite::create_position_job(
                state.library(),
                request.position_id,
                kind,
                plies,
                snapshot,
            )
            .await?
        };
    state.notify_job_status(job.id);
    state.wake.notify_one();
    Ok(job)
}


/// A position on the store `state` runs on.
pub(crate) async fn position_in(state: &AppState, id: Uuid) -> anyhow::Result<Option<Position>> {
    {
            state.library()
                .read(move |db| store::matches_sqlite::get_position(db, id))
                .await
        }
}

/// A job on the store `state` runs on.
pub(crate) async fn job_in(state: &AppState, id: Uuid) -> anyhow::Result<Option<Job>> {
    {
            state.library()
                .read(move |db| crate::jobs::sqlite::get_job(db, id))
                .await
        }
}

pub(crate) async fn get_job_by_id(state: &AppState, id: Uuid) -> Result<Job, DomainError> {
    let job = job_in(state, id).await?.ok_or_else(DomainError::missing)?;
    crate::play::require_job_review_available_in(state, &job)
        .await
        .map_err(DomainError::from)?;
    Ok(job)
}


pub(crate) async fn cancel_job_by_id(state: &AppState, id: Uuid) -> Result<Job, DomainError> {
    get_job_by_id(state, id).await?;
    match crate::jobs::cancel(state, id).await? {
        Some((true, job)) => Ok(job),
        Some((false, _)) => Err(DomainError::conflict("The job has already finished")),
        None => Err(DomainError::missing()),
    }
}



#[derive(Debug, Clone, Serialize)]
pub struct JobStatusBatch {
    pub jobs: Vec<Job>,
    pub missing: Vec<Uuid>,
    pub restricted: Vec<Uuid>,
}

pub(crate) async fn get_job_status_batch(
    state: &AppState,
    ids: Vec<Uuid>,
) -> Result<JobStatusBatch, DomainError> {
    if ids.len() > 100 {
        return Err(DomainError::invalid(
            "At most 100 job IDs can be read at once",
        ));
    }
    let mut missing: BTreeSet<Uuid> = ids.iter().copied().collect();
    let mut jobs = Vec::new();
    let mut restricted = Vec::new();
    let rows = {
            let ids = ids.clone();
            state.library()
                .read(move |db| crate::jobs::sqlite::jobs_with_review_status(db, &ids))
                .await?
        };
    for row in rows {
        missing.remove(&row.job.id);
        if row.restricted {
            restricted.push(row.job.id);
        } else {
            jobs.push(row.job);
        }
    }
    Ok(JobStatusBatch {
        jobs,
        missing: missing.into_iter().collect(),
        restricted,
    })
}


impl AppState {
    /// Streams durable persisted [`JobEvent`]s for `id` strictly after `after`,
    /// woken by in-process job-event notifications until a terminal event,
    /// job deletion, or runtime shutdown.
    pub fn watch_job_events(
        &self,
        id: Uuid,
        mut after: i64,
    ) -> impl Stream<Item = JobEvent> + Send + 'static + use<> {
        let state = self.clone();
        let mut notifications = self.subscribe_job_updates();
        let mut restore = self.backup.subscribe_restore();
        async_stream::stream! {
            loop {
                if state.shutdown.is_cancelled() || restore.has_changed().unwrap_or(false) {
                    return;
                }
                // The replay sees commits covered by queued hints. Keep listening
                // for any commits made while the replay queries run.
                notifications = notifications.resubscribe();
                match events_in(&state, id, after).await {
                    Ok(events) => {
                        let count = events.len();
                        for event in events {
                            after = event.id;
                            let terminal = event.event == "completed" || event.event == "failed";
                            yield event;
                            if terminal { return; }
                        }
                        if count == 100 { continue; }
                        match job_in(&state, id).await {
                            Ok(None) => return,
                            Ok(Some(job)) if matches!(job.status.as_str(), "completed" | "failed") => {
                                // Completion may have committed between the replay and status reads.
                                let last = last_event_in(&state, id).await;
                                match last {
                                    Ok(Some(last)) if last > after => continue,
                                    Ok(_) => return,
                                    Err(error) => tracing::warn!(%error, "SSE final event lookup failed"),
                                }
                            }
                            Ok(Some(_)) => {}
                            Err(error) => tracing::warn!(%error, "SSE job lookup failed"),
                        }
                    }
                    Err(error) => { tracing::warn!(%error, "SSE database read failed"); return; }
                }
                tokio::select! {
                    _ = state.shutdown.cancelled() => return,
                    _ = restore.changed() => return,
                    _ = crate::job_events::wait(&mut notifications, id) => {},
                }
            }
        }
    }
}

/// The next 100 events of a job on the store `state` runs on.
async fn events_in(state: &AppState, id: Uuid, after: i64) -> anyhow::Result<Vec<JobEvent>> {
    {
            state.library()
                .read(move |db| crate::jobs::sqlite::events(db, id, after))
                .await
        }
}

/// The id of a job's last event on the store `state` runs on.
async fn last_event_in(state: &AppState, id: Uuid) -> anyhow::Result<Option<i64>> {
    {
            state.library()
                .read(move |db| crate::jobs::sqlite::last_event(db, id))
                .await
        }
}

pub(crate) async fn watch_job_events_checked(
    state: &AppState,
    id: Uuid,
    after: i64,
) -> Result<impl Stream<Item = JobEvent> + Send + 'static + use<>, DomainError> {
    if after < 0 {
        return Err(DomainError::invalid("Invalid Last-Event-ID"));
    }
    let _job = get_job_by_id(state, id).await?;
    Ok(state.watch_job_events(id, after))
}

