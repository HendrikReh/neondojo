//! Durable confirmed work and read-only adaptive job estimates.
use crate::domain_error::DomainError;
use crate::{api::AppState, jobs::JobStore, model::Job, store};
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemainingTimeState {
    Queued,
    Waiting,
    Estimated,
    Reestimating,
    Unavailable,
    Finishing,
    Completed,
    Failed,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemainingTimeBasis {
    Benchmark,
    Observed,
}
#[derive(Debug, Serialize)]
pub struct AnalysisRemainingTime {
    pub job_id: Uuid,
    pub status: String,
    pub state: RemainingTimeState,
    pub basis: Option<RemainingTimeBasis>,
    pub remaining_ms: Option<f64>,
    pub total_moves: i64,
    pub completed_moves: i64,
    pub timed_moves: i64,
    pub measured_elapsed_ms: f64,
    pub current_game_elapsed_ms: f64,
    pub sampled_at: DateTime<Utc>,
    pub attempt: i32,
}
/// What a remaining-time estimate reads of a job.
pub(crate) struct Sample {
    pub(crate) job_id: Uuid,
    pub(crate) status: String,
    pub(crate) attempt: i32,
    pub(crate) total_games: i32,
    pub(crate) completed_games: i32,
    pub(crate) ready: bool,
    pub(crate) total_moves: i64,
    pub(crate) completed_moves: i64,
    pub(crate) timed_moves: i64,
    pub(crate) measured_elapsed_ms: f64,
    pub(crate) benchmark_average_move_ms: Option<f64>,
    pub(crate) current_game_elapsed_ms: f64,
    pub(crate) active: bool,
    pub(crate) sampled_at: DateTime<Utc>,
}
impl Sample {
    fn estimate(self) -> AnalysisRemainingTime {
        let observed = (self.timed_moves > 0 && self.measured_elapsed_ms > 0.0)
            .then(|| self.measured_elapsed_ms / self.timed_moves as f64);
        let rate = observed
            .or(self.benchmark_average_move_ms)
            .filter(|r| r.is_finite() && *r > 0.0);
        let basis = rate.map(|_| {
            if observed.is_some() {
                RemainingTimeBasis::Observed
            } else {
                RemainingTimeBasis::Benchmark
            }
        });
        let remaining = rate
            .map(|r| {
                r * (self.total_moves - self.completed_moves).max(0) as f64
                    - self.current_game_elapsed_ms
            })
            .filter(|r| r.is_finite() && *r > 0.0);
        let state = match self.status.as_str() {
            "queued" => RemainingTimeState::Queued,
            "completed" => RemainingTimeState::Completed,
            "failed" => RemainingTimeState::Failed,
            _ if self.completed_games >= self.total_games => RemainingTimeState::Finishing,
            _ if !self.ready => RemainingTimeState::Unavailable,
            _ if !self.active => RemainingTimeState::Waiting,
            _ if rate.is_none() => RemainingTimeState::Unavailable,
            _ if remaining.is_none() => RemainingTimeState::Reestimating,
            _ => RemainingTimeState::Estimated,
        };
        let live = matches!(
            state,
            RemainingTimeState::Waiting
                | RemainingTimeState::Estimated
                | RemainingTimeState::Reestimating
                | RemainingTimeState::Unavailable
        );
        AnalysisRemainingTime {
            job_id: self.job_id,
            status: self.status,
            state,
            basis: if live { basis } else { None },
            remaining_ms: if live { remaining } else { None },
            total_moves: self.total_moves,
            completed_moves: self.completed_moves,
            timed_moves: self.timed_moves,
            measured_elapsed_ms: self.measured_elapsed_ms,
            current_game_elapsed_ms: self.current_game_elapsed_ms,
            sampled_at: self.sampled_at,
            attempt: self.attempt,
        }
    }
}
pub(crate) async fn load_remaining_time(
    state: &AppState,
    id: Uuid,
) -> Result<AnalysisRemainingTime, DomainError> {
    let job = crate::api::job_in(state, id)
        .await?
        .ok_or_else(DomainError::missing)?;
    crate::play::require_job_review_available_in(state, &job).await?;
    if job.kind != "match" {
        return Err(DomainError::invalid("This job is not a match analysis"));
    }
    let source = store::get_match_on(state, job.match_uuid.ok_or_else(DomainError::missing)?)
        .await?
        .ok_or_else(DomainError::missing)?;
    if !source.source_available {
        return Err(DomainError::invalid(
            "The source match was removed; analyze the saved position instead",
        ));
    }
    {
            // PostgreSQL's statement_timestamp().
            let now = Utc::now();
            let sample = state.library()
                .read(move |db| crate::match_jobs::sqlite::remaining_time_sample(db, id, now))
                .await?
                .ok_or_else(DomainError::missing)?;
            Ok(sample.estimate())
        }
}


pub(crate) async fn initialize<'a>(
    store: impl Into<JobStore<'a>>,
    job: &Job,
    token: Uuid,
    engine: &crate::engines::AnalysisEngine,
    version: &str,
    total_moves: i32,
    completed_moves: i32,
) -> Result<()> {
    let store = store.into();
    // The engine is the job's own snapshot engine.
    let engine_id = engine.id().id();
    // Benchmarks measure GNUbg single-threaded.
    let benchmark = match engine.resolved_binary().await {
        Ok(path) if engine.gnubg_threads().is_none_or(|threads| threads == 1) => {
            crate::benchmarks::estimate::matching_benchmark(
                store,
                engine_id,
                &path,
                version,
                job.plies,
                engine.move_filter(),
            )
            .await?
        }
        _ => None,
    };
    {
            return crate::match_jobs::sqlite::initialize_timing(
                store,
                job,
                token,
                total_moves,
                completed_moves,
                benchmark.map(|benchmark| (benchmark.id, benchmark.average_move_ms)),
            )
            .await;
        }
}
pub(crate) async fn start_game<'a>(
    store: impl Into<JobStore<'a>>,
    job: &Job,
    token: Uuid,
) -> Result<()> {
    {
            return crate::match_jobs::sqlite::start_game(store, job, token).await;
        }
}
/// Persist only a monotonic duration; wall-clock timestamps are ownership/start
/// metadata and never become elapsed analysis time. Run concurrently with work
/// so a checkpoint's row lock cannot prevent that checkpoint from committing.
/// Sample the running game's elapsed time every `interval` until the job's
/// lease is lost. A sample that fails, for example because no database
/// connection is free, is only logged: the estimate misses one sample, and the
/// lease heartbeat decides whether the job still owns its lease.
pub(crate) async fn sample_until_lease_lost<'a>(
    store: impl Into<JobStore<'a>>,
    job: &Job,
    token: Uuid,
    started: std::time::Instant,
    interval: std::time::Duration,
) -> Result<()> {
    let store = store.into();
    loop {
        tokio::time::sleep(interval).await;
        match sample_game(store, job, token, started.elapsed().as_secs_f64() * 1000.0).await {
            Ok(true) => {}
            Ok(false) => anyhow::bail!("Job lease was lost"),
            Err(error) => {
                tracing::warn!(job = %job.id, error = %format!("{error:#}"), "Skipping an analysis time sample");
            }
        }
    }
}

/// Save the running game's elapsed time. Returns `false` when the job no
/// longer owns its lease.
pub(crate) async fn sample_game<'a>(
    store: impl Into<JobStore<'a>>,
    job: &Job,
    token: Uuid,
    elapsed_ms: f64,
) -> Result<bool> {
    {
            return crate::match_jobs::sqlite::sample_game(store, job, token, elapsed_ms).await;
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

}
