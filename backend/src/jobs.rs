use crate::{
    api::AppState,
    engine::{DiceEvaluation, Distribution},
    model::Job,
    store,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub(crate) mod sqlite;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Lease that a claim, a progress update, a match checkpoint, and each
/// heartbeat grant a running job.
pub const LEASE: Duration = Duration::from_secs(120);
/// Lease renewal interval of running analysis jobs.
pub const HEARTBEAT: Duration = Duration::from_secs(20);
// At least one renewal must fit into every lease.
const _: () = assert!(HEARTBEAT.as_secs() * 2 <= LEASE.as_secs());

/// Error of a job the user cancelled. Cancelling uses the existing `failed`
/// state, as a database restore or an advancing match already do when they
/// stop a job; the desktop client recognizes this text and labels it as cancelled.
pub const CANCELLED_ERROR: &str = "Cancelled by user";
/// The stored error of a job whose saved engine profile names a NeonGammon
/// release this build does not run, such as a 5.0.0 job queued in NeonDojo 2.x.
/// The desktop recognizes it and shows a translated message.
pub const NEONGAMMON_PROFILE_UNSUPPORTED_ERROR: &str = "This job was saved for a NeonGammon \
     version that this NeonDojo release does not include (jobs from NeonDojo 2.x use NeonGammon \
     5.0.0). Start it again.";

/// The text stored for a failed job: the full error chain, or the fixed
/// [`NEONGAMMON_PROFILE_UNSUPPORTED_ERROR`] when the saved NeonGammon profile is unsupported.
fn failure_text(error: &anyhow::Error) -> String {
    if error
        .chain()
        .any(|cause| cause.is::<crate::engines::UnsupportedNeonGammonProfile>())
    {
        return NEONGAMMON_PROFILE_UNSUPPORTED_ERROR.to_owned();
    }
    format!("{error:#}")
}

/// Error of an unfinished job found in the restored snapshot.
pub const RESTORE_INTERRUPTED_ERROR: &str = "Interrupted by database restore";

/// Cancellation tokens of the jobs this process is running, so that cancelling
/// a running job stops its engine work at once instead of at the next lease
/// renewal. The database state stays authoritative: once a job is cancelled,
/// its lease token no longer matches and any later write is rejected.
#[derive(Default)]
pub(crate) struct RunningJobs(std::sync::Mutex<Running>);

#[derive(Default)]
struct Running {
    jobs: std::collections::HashMap<(Uuid, Uuid), Stop>,
    /// A claim registered during a drain also pauses for restore.
    draining: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StopReason {
    Failed(&'static str),
    Restore,
}

/// Stops one running job and records why; the first reason wins.
#[derive(Clone, Default)]
struct Stop {
    token: CancellationToken,
    reason: std::sync::Arc<std::sync::OnceLock<StopReason>>,
}

impl Stop {
    fn stop(&self, reason: StopReason) {
        let _ = self.reason.set(reason);
        self.token.cancel();
    }
}

/// A reclaimed job may have two tasks briefly. Dropping either task removes
/// only its own registration, including when the worker aborts it.
struct RegisteredClaim<'a> {
    registry: &'a RunningJobs,
    claim: (Uuid, Uuid),
    stop: Stop,
}

impl Drop for RegisteredClaim<'_> {
    fn drop(&mut self) {
        self.registry.lock().jobs.remove(&self.claim);
    }
}

/// Keeps [`RunningJobs`] draining until it is dropped, when the restore that
/// created it has finished or failed.
pub(crate) struct Drain<'a> {
    jobs: &'a RunningJobs,
    /// How many running jobs the drain stopped when it began.
    pub(crate) interrupted: usize,
}

impl Drop for Drain<'_> {
    fn drop(&mut self) {
        self.jobs.lock().draining = false;
    }
}

impl RunningJobs {
    fn lock(&self) -> std::sync::MutexGuard<'_, Running> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn register(&self, id: Uuid, lease: Uuid) -> RegisteredClaim<'_> {
        let stop = Stop::default();
        let mut running = self.lock();
        if running.draining {
            stop.stop(StopReason::Restore);
        }
        let claim = (id, lease);
        running.jobs.insert(claim, stop.clone());
        RegisteredClaim {
            registry: self,
            claim,
            stop,
        }
    }

    pub(crate) fn cancel(&self, id: Uuid) {
        self.cancel_with_reason(id, CANCELLED_ERROR);
    }

    pub(crate) fn cancel_with_reason(&self, id: Uuid, reason: &'static str) {
        for ((job, _), stop) in &self.lock().jobs {
            if *job == id {
                stop.stop(StopReason::Failed(reason));
            }
        }
    }

    /// Pause every running job, including jobs that register before the
    /// returned guard is dropped.
    pub(crate) fn drain_for_restore(&self) -> Drain<'_> {
        let mut running = self.lock();
        running.draining = true;
        for stop in running.jobs.values() {
            stop.stop(StopReason::Restore);
        }
        Drain {
            jobs: self,
            interrupted: running.jobs.len(),
        }
    }
}

/// Cancel a queued or running job. Returns `None` when the job does not exist
/// and `Some(false)` when it has already finished. Results a match job saved
/// for completed games stay with the job, as after any other failure.
pub(crate) async fn cancel(state: &AppState, id: Uuid) -> Result<Option<(bool, Job)>> {
    let cancelled = sqlite::cancel(state.library(), id).await?;
    let Some((true, job)) = cancelled else {
        return Ok(cancelled);
    };
    state.notify_job_status(id);
    state.running_jobs.cancel(id);
    state.wake.notify_one();
    Ok(Some((true, job)))
}

/// Runs queued benchmarks and up to the configured number of analysis jobs at
/// the same time. Each job runs in its own task and keeps its own lease,
/// heartbeat and checkpoints. Stopping the worker aborts running tasks and
/// proactively releases the leases this worker owns back to `'queued'` so the
/// next runtime can resume them immediately without waiting for lease expiry.
/// A running benchmark cannot resume partial times, so it fails instead.
pub async fn worker(state: AppState, stop: CancellationToken) {
    worker_with(state, stop, |state, claimed| async move {
        run_claimed(&state, claimed).await
    })
    .await;
}

async fn worker_with<F>(
    state: AppState,
    stop: CancellationToken,
    run: impl Fn(AppState, Claimed) -> F + Clone + Send + 'static,
) where
    F: std::future::Future<Output = Result<bool>> + Send + 'static,
{
    let mut running = JoinSet::new();
    let mut benchmark = None;
    let mut owned_claims = std::collections::HashMap::new();
    while !stop.is_cancelled() {
        if let Err(error) = fill(
            &state,
            &stop,
            &mut running,
            &mut benchmark,
            &mut owned_claims,
            run.clone(),
        )
        .await
        {
            tracing::error!(%error, "Job worker error");
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            Some(finished) = running.join_next_with_id(), if !running.is_empty() => {
                let id = match &finished {
                    Ok((id, _)) => *id,
                    Err(error) => error.id(),
                };
                if benchmark.is_some_and(|(task, _)| task == id) {
                    benchmark = None;
                }
                owned_claims.remove(&id);
                match finished {
                    Ok((_, Ok(true))) => continue,
                    Ok((_, Ok(false))) => {},
                    Ok((_, Err(error))) => tracing::error!(%error, "Job worker error"),
                    // A panicking job releases its slot; its lease expires.
                    Err(error) => tracing::error!(%error, "Job task failed"),
                }
            }
            _ = state.wake.notified() => {},
            _ = tokio::time::sleep(Duration::from_secs(5)) => {},
        }
    }
    running.shutdown().await;
    if let Some((_, token)) = benchmark {
        release_benchmark(&state, token).await;
    }
    let claims: Vec<(Uuid, Uuid)> = owned_claims.into_values().collect();
    if !claims.is_empty() {
        match tokio::time::timeout(Duration::from_secs(5), release_leases_in(&state, claims)).await
        {
            Ok(Ok(released)) if !released.is_empty() => {
                for job_id in &released {
                    state.notify_job_status(*job_id);
                }
                tracing::info!(
                    released = released.len(),
                    "Released running analysis job leases on shutdown"
                );
            }
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(%error, "Could not release running analysis job leases on shutdown");
            }
            Err(_) => {
                tracing::warn!("Timed out releasing running analysis job leases on shutdown");
            }
        }
    }
}

/// Fail the benchmark this worker claimed before it stopped, so the next
/// start can measure again without waiting out the lease.
async fn release_benchmark(state: &AppState, token: Uuid) {
    match tokio::time::timeout(
        Duration::from_secs(5),
        crate::benchmarks::release_in(state, token),
    )
    .await
    {
        Ok(Ok(Some(id))) => {
            state.notify_benchmark_update(id);
            tracing::info!(%id, "Stopped the running benchmark on shutdown");
        }
        Ok(Ok(None)) => {}
        Ok(Err(error)) => {
            tracing::warn!(%error, "Could not stop the running benchmark on shutdown");
        }
        Err(_) => tracing::warn!("Timed out stopping the running benchmark on shutdown"),
    }
}

/// Starts work until all slots are busy. A benchmark takes one slot and has
/// priority: while it is queued or running, no new analysis job starts.
async fn fill<F>(
    state: &AppState,
    stop: &CancellationToken,
    running: &mut JoinSet<Result<bool>>,
    benchmark: &mut Option<(tokio::task::Id, Uuid)>,
    owned_claims: &mut std::collections::HashMap<tokio::task::Id, (Uuid, Uuid)>,
    run: impl Fn(AppState, Claimed) -> F + Clone + Send + 'static,
) -> Result<()>
where
    F: std::future::Future<Output = Result<bool>> + Send + 'static,
{
    if benchmark.is_some() {
        return Ok(());
    }
    let slots = crate::settings::load_analysis_job_slots_in(state).await?;
    if crate::benchmarks::needs_worker(state).await? {
        // Wait for all in-flight analysis/rollout jobs to drain before spawning
        // the exclusive benchmark so it does not contend with active jobs.
        // Returning early prevents new analysis jobs from claiming slots.
        if !stop.is_cancelled()
            && running.is_empty()
            && let Some(access) = state
                .backup
                .try_background(crate::database_backup::BackgroundWork::Benchmark)
        {
            let state = state.clone();
            let stop = stop.clone();
            let token = Uuid::new_v4();
            let task = running.spawn(async move {
                let _access = access;
                if stop.is_cancelled() {
                    return Ok(false);
                }
                crate::benchmarks::run_with_token(&state, token).await
            });
            *benchmark = Some((task.id(), token));
        }
        return Ok(());
    }
    while !stop.is_cancelled() && running.len() < slots {
        // A restore drains these jobs: one claimed while it starts is stopped
        // when it registers.
        let Some(access) = state.backup.try_job() else {
            break;
        };
        // A library keeps the leases of these tasks however long a renewal
        // waits for its writer.
        let owned = owned_claims.values().map(|&(_, token)| token).collect();
        let Some(claimed) = claim_keeping(state, owned).await? else {
            break;
        };
        let claim_key = (claimed.job.id, claimed.token);
        let state = state.clone();
        let run = run.clone();
        let task = running.spawn(async move {
            let _access = access;
            run(state, claimed).await
        });
        owned_claims.insert(task.id(), claim_key);
    }
    Ok(())
}

/// Runs one queued benchmark or analysis job to completion.
#[cfg(test)]
pub(crate) async fn run_one(state: &AppState) -> Result<bool> {
    if let Some(_access) = state
        .backup
        .try_background(crate::database_backup::BackgroundWork::Benchmark)
        && crate::benchmarks::run_one(state).await?
    {
        return Ok(true);
    }
    let Some(_access) = state.backup.try_job() else {
        return Ok(false);
    };
    let Some(claimed) = claim(state).await? else {
        return Ok(false);
    };
    run_claimed(state, claimed).await
}

struct Claimed {
    job: Job,
    token: Uuid,
}

pub(crate) async fn release_leases_in(
    state: &AppState,
    claims: Vec<(Uuid, Uuid)>,
) -> Result<Vec<Uuid>> {
    sqlite::release_leases(state.library(), claims).await
}

/// Claim the oldest queued job, after recovering expired leases.
#[cfg(test)]
async fn claim(state: &AppState) -> Result<Option<Claimed>> {
    claim_keeping(state, Vec::new()).await
}

/// [`claim`], except that on a library the jobs whose lease token is in
/// `owned`, held by live tasks of this worker, are not recovered even when
/// their lease expired.
async fn claim_keeping(state: &AppState, owned: Vec<Uuid>) -> Result<Option<Claimed>> {
    let token = Uuid::new_v4();
    let (expired, job) = {
        let claim = sqlite::claim(state.library(), token, owned).await?;
        (claim.expired, claim.job)
    };
    for &id in &expired {
        state.notify_job_status(id);
    }
    if let Some(ref job) = job {
        state.notify_job_status(job.id);
    }
    Ok(job.map(|job| Claimed { job, token }))
}

async fn run_claimed(state: &AppState, claimed: Claimed) -> Result<bool> {
    let Claimed { job, token } = claimed;
    // Keep the large engine future out of the claim and heartbeat stack frames.
    let execution = Box::pin(execute(state, &job, token));
    run_claimed_with(state, &job, token, execution).await
}

async fn run_claimed_with(
    state: &AppState,
    job: &Job,
    token: Uuid,
    execution: impl std::future::Future<Output = Result<Value>>,
) -> Result<bool> {
    let result = execute_with_heartbeat(state, job, token, execution).await;
    let (status, data, error) = match result {
        Ok(None) => {
            if !release_leases_in(state, vec![(job.id, token)])
                .await?
                .is_empty()
            {
                state.notify_job_status(job.id);
            }
            return Ok(true);
        }
        Ok(Some(data)) => ("completed", Some(data), None),
        Err(error) => ("failed", None, Some(failure_text(&error))),
    };
    let changed = { sqlite::finish(state.library(), job.id, token, status, data, error).await? };
    if changed {
        state.notify_job_status(job.id);
    }
    Ok(true)
}

async fn execute_with_heartbeat(
    state: &AppState,
    job: &Job,
    token: Uuid,
    execution: impl std::future::Future<Output = Result<Value>>,
) -> Result<Option<Value>> {
    let claim = state.running_jobs.register(job.id, token);
    // The job future is large; keep it on the heap rather than in this frame.
    let work = Box::pin(with_heartbeat(
        state.library(),
        job.id,
        token,
        execution,
        HEARTBEAT,
    ));
    // Dropping the work on cancellation terminates its engine processes. A
    // job stopped before it registered never starts its work.
    tokio::select! {
        biased;
        () = claim.stop.token.cancelled() => match claim.stop.reason.get() {
            Some(StopReason::Restore) => Ok(None),
            Some(StopReason::Failed(reason)) => Err(anyhow::anyhow!(*reason)),
            None => Err(anyhow::anyhow!(CANCELLED_ERROR)),
        },
        result = work => result.map(Some),
    }
}

pub(crate) async fn with_heartbeat(
    leases: &crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    execution: impl std::future::Future<Output = Result<Value>>,
    interval: Duration,
) -> Result<Value> {
    // A library renewal waits for the writer without a deadline: the claim
    // stays this task's while its token and status hold, however long another
    // write keeps the writer (see `jobs::sqlite`).
    // Keep polling the work while renewal waits for its row lock. A checkpoint
    // can own that lock until its transaction commits; awaiting renewal inside
    // an execution-select branch would stop polling the commit and deadlock.
    let heartbeat = async {
        // The claim granted the lease just before; each renewal extends it by
        // LEASE from a time no earlier than when it was sent.
        let mut renewed = std::time::Instant::now();
        loop {
            tokio::time::sleep(interval).await;
            let attempt = std::time::Instant::now();
            match sqlite::renew(leases, id, token).await {
                Ok(held) => {
                    ensure!(held, "Job lease was lost");
                    renewed = attempt;
                }
                // A busy pool or a dropped connection says nothing about the
                // lease. The database still fences every write by its token.
                Err(error)
                    if is_transient_error(&error)
                        && may_retry_renewal(renewed.elapsed(), interval) =>
                {
                    tracing::warn!(job = %id, %error, "Retrying the job lease renewal");
                }
                Err(error) => return Err(error),
            }
        }
    };
    tokio::select! {
        result = execution => result,
        result = heartbeat => result,
    }
}

/// Whether a failed renewal may wait for another attempt: that attempt, one
/// interval later, must still fall within the lease of the last renewal.
fn may_retry_renewal(since_renewal: Duration, interval: Duration) -> bool {
    since_renewal + interval < LEASE
}

async fn execute(state: &AppState, job: &Job, token: Uuid) -> Result<Value> {
    let configured_engine = {
        sqlite::claimed_engine_snapshot(state.library(), job.id, token)
            .await?
            .engine()?
    };
    if job.kind == "rollout" {
        return crate::position_rollouts::execute(state, job, token, configured_engine).await;
    }
    if job.kind == "match" {
        return crate::match_jobs::execute(state, job, token, &configured_engine).await;
    }
    let position_id = job
        .position_uuid
        .context("Position job has no position target")?;
    let position = {
        state
            .library()
            .read(move |db| store::matches_sqlite::get_position(db, position_id))
            .await?
    }
    .context("Position no longer exists")?;
    let cube_enabled =
        { store::matches_sqlite::evaluation_cube_rule(state.library(), &position).await? }
            .native_cube_enabled()?;
    let configured_engine =
        configured_engine.for_checker_rules(cube_enabled, &position.gnubg_match_id)?;
    if job.kind == "analysis" {
        return Ok(serde_json::to_value(
            configured_engine
                .analyze(
                    &position.position_id,
                    &position.gnubg_match_id,
                    job.plies,
                    None,
                )
                .await?,
        )?);
    }
    // 21 unordered pairs; doubles have weight 1 and other pairs weight 2.
    let dice: Vec<[i32; 2]> = (1..=6).flat_map(|a| (a..=6).map(move |b| [a, b])).collect();
    let total = dice.len();
    let analyses = configured_engine
        .analyze_rolls(
            &position.position_id,
            &position.gnubg_match_id,
            job.plies,
            &dice,
            |evaluated| progress(state, job.id, token, (evaluated * 100 / total) as i32),
        )
        .await?;
    Ok(serde_json::to_value(roll_distribution(
        &dice, analyses, job.plies,
    )?)?)
}

/// Shared by saved dice jobs and temporary side-by-side comparisons.
pub(crate) fn roll_distribution(
    dice: &[[i32; 2]],
    analyses: Vec<crate::engine::Analysis>,
    plies: i32,
) -> Result<Distribution> {
    ensure!(analyses.len() == 21, "Dice equity needs all 21 rolls");
    let mut engine = String::new();
    let mut rolls = Vec::with_capacity(dice.len());
    for ([a, b], analysis) in dice.iter().copied().zip(analyses) {
        engine = analysis.engine;
        let best = analysis
            .candidates
            .into_iter()
            .next()
            .context("No evaluated candidate")?;
        let weight = if a == b { 1 } else { 2 };
        rolls.push(DiceEvaluation {
            dice: [a, b],
            weight,
            probability: f64::from(weight) / 36.0,
            best,
        });
    }
    ensure!(rolls.len() == 21, "Dice equity needs all 21 rolls");
    let mean_equity = rolls.iter().map(|r| r.best.equity * r.probability).sum();
    let mut distribution = Distribution {
        engine,
        plies,
        mean_equity,
        rolls,
    };
    distribution.plies = distribution.checker_plies();
    Ok(distribution)
}

pub(crate) fn is_transient_error(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<rusqlite::Error>()
        .is_some_and(|error| {
            matches!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
            )
        })
}

pub(crate) async fn progress(state: &AppState, id: Uuid, token: Uuid, progress: i32) -> Result<()> {
    let updated = { sqlite::progress(state.library(), id, token, progress).await };
    match updated {
        Ok(()) => {
            state.notify_job_progress(id);
            Ok(())
        }
        Err(error) if is_transient_error(&error) => {
            tracing::warn!(
                job = %id,
                progress,
                %error,
                "Ignoring transient database error in job progress update"
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
