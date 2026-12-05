use super::neongammon::{
    CheckerScope, CubeScope, NeonGammonCheckerCandidate, NeonGammonCubeDecision,
    NeonGammonCubeEvaluation, NeonGammonDifficulty, NeonGammonOpponentCube,
    NeonGammonRolloutRequest, NeonGammonSnapshot, RolloutEvaluation,
};
use super::{EngineCost, context};
use crate::engine::cpu::{CpuPermit, HostCpuBudget, Workload};
use anyhow::{Context as _, Result, ensure};
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};

// One worker for playing, one for evaluations a person waits for, and one for
// everything else, each behind its own lock. A game retains its general worker,
// but each exchange reserves threads separately so a waiting play or
// interactive request can run between evaluations. Benchmarks still exclude
// all other engine work through the shared engine gate.
static GENERAL: Mutex<Option<Worker>> = Mutex::const_new(None);
static PLAY: Mutex<Option<Worker>> = Mutex::const_new(None);
static INTERACTIVE: Mutex<Option<Worker>> = Mutex::const_new(None);
/// Installation checks run one at a time, each in its own runtime. They wait
/// for none of these workers, so a game analysis does not delay a new match, the
/// engine list or the submission of another analysis.
static PROBE: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub package_version: String,
    pub artifact_fingerprint: String,
}

#[derive(Clone, Debug)]
pub(super) struct CheckerRequest {
    pub board: [i32; 26],
    pub dice: [i32; 2],
    pub context: context::Context,
    pub scope: CheckerScope,
}

#[derive(Clone, Debug)]
pub(super) struct CubeRequest {
    pub board: [i32; 26],
    pub context: context::Context,
    pub scope: CubeScope,
}

#[derive(Clone, Debug)]
pub(super) struct OpponentCheckerRequest {
    pub board: [i32; 26],
    pub dice: [i32; 2],
    pub context: context::Context,
    pub difficulty: NeonGammonDifficulty,
    pub seed: u64,
}

#[derive(Clone, Debug)]
pub(super) struct OpponentCubeRequest {
    pub board: [i32; 26],
    pub context: context::Context,
    pub difficulty: NeonGammonDifficulty,
    pub seed: u64,
}

#[derive(Clone, Debug)]
pub(super) struct ResignationRequest {
    pub board: [i32; 26],
    pub dice: [i32; 2],
    pub context: context::Context,
    pub level: i32,
}

#[derive(Clone, Debug)]
pub(super) struct ResignationResponse {
    pub accept: bool,
    pub continuation: f64,
    pub offered: f64,
}

#[derive(Clone, Debug)]
pub(super) enum Request {
    Identity,
    BeginBatch,
    EndBatch,
    Checker(CheckerRequest),
    CheckerBatch(Vec<CheckerRequest>),
    Cube(CubeRequest),
    CubeBatch(Vec<CubeRequest>),
    OpponentChecker(OpponentCheckerRequest),
    OpponentCube(OpponentCubeRequest),
    Resignation(ResignationRequest),
    Rollout(NeonGammonRolloutRequest),
}

#[derive(Clone, Debug)]
pub(super) enum Response {
    Identity(Identity),
    Checker(Vec<NeonGammonCheckerCandidate>),
    CheckerBatch(Vec<Vec<NeonGammonCheckerCandidate>>),
    CubeEvaluation(NeonGammonCubeEvaluation),
    CubeDecision(NeonGammonCubeDecision),
    CubeBatch(Vec<NeonGammonCubeEvaluation>),
    OpponentChecker([i32; 26]),
    OpponentCube(NeonGammonOpponentCube),
    Resignation(ResignationResponse),
    Rollout(RolloutEvaluation),
}

async fn acquire_threads(
    profile: &NeonGammonSnapshot,
    workload: Workload,
) -> Result<CpuPermit<'static>> {
    HostCpuBudget::host()
        .await
        .acquire(profile.threads, workload)
        .await
}

#[derive(Clone, Copy)]
pub(super) enum Slot {
    General,
    Play,
    /// Hints, Coach and Tutor evaluations, and Study answers.
    Interactive,
}

impl Slot {
    fn workload(self) -> Workload {
        match self {
            Self::General => Workload::Background,
            Self::Play | Self::Interactive => Workload::Foreground,
        }
    }

    fn worker(self) -> &'static Mutex<Option<Worker>> {
        match self {
            Self::General => &GENERAL,
            Self::Play => &PLAY,
            Self::Interactive => &INTERACTIVE,
        }
    }
}

/// A cached worker belongs to the runtime that started it.
async fn reap_other_runtime(slot: &mut Option<Worker>) -> Result<()> {
    let current = tokio::runtime::Handle::current().id();
    if slot
        .as_ref()
        .is_some_and(|worker| worker.runtime_id != current)
        && let Some(worker) = slot.take()
    {
        worker.shutdown().await?;
    }
    Ok(())
}

struct Worker {
    transport: Transport,
    profile: NeonGammonSnapshot,
    runtime_id: tokio::runtime::Id,
}

/// The engine in process; tests substitute a scripted fake. The worker is
/// discarded after an error.
enum Transport {
    /// Empty while a request runs on a blocking thread: a cancelled request
    /// leaves the worker without a runtime.
    Native(Option<Box<super::native::Runtime>>),
    #[cfg(all(test, unix))]
    Fake(Box<tests::FakeTransport>),
}

/// Stops a native rollout when its request is dropped: cancelled, timed out
/// or failed.
struct CancelOnDrop(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Worker {
    async fn checkout(slot: &mut Option<Self>, profile: &NeonGammonSnapshot) -> Result<Self> {
        match slot.take() {
            Some(worker)
                if worker.profile == *profile
                    && worker.runtime_id == tokio::runtime::Handle::current().id() =>
            {
                Ok(worker)
            }
            previous => {
                if let Some(previous) = previous {
                    previous.shutdown().await?;
                }
                Self::initialize(profile).await
            }
        }
    }

    async fn start_initialized(profile: &NeonGammonSnapshot) -> Result<(Self, Identity)> {
        let runtime_id = tokio::runtime::Handle::current().id();
        #[cfg(all(test, unix))]
        if let Some((fake, identity)) = tests::FakeTransport::initialize(profile)? {
            return Ok((
                Self {
                    transport: Transport::Fake(Box::new(fake)),
                    profile: profile.clone(),
                    runtime_id,
                },
                identity,
            ));
        }
        let owned_profile = profile.clone();
        let (runtime, identity) =
            tokio::task::spawn_blocking(move || super::native::Runtime::initialize(&owned_profile))
                .await
                .context("NeonGammon (native) stopped unexpectedly")?
                .map_err(|error| anyhow::anyhow!("NeonGammon: {error:#}"))?;
        Ok((
            Self {
                transport: Transport::Native(Some(Box::new(runtime))),
                profile: profile.clone(),
                runtime_id,
            },
            identity,
        ))
    }

    async fn initialize(profile: &NeonGammonSnapshot) -> Result<Self> {
        let (worker, identity) = Self::start_initialized(profile).await?;
        validate_identity(profile, &identity)?;
        Ok(worker)
    }

    /// Ends the worker. A request still running on a blocking thread
    /// finishes there without a worker to return to.
    async fn shutdown(self) -> Result<()> {
        drop(self);
        Ok(())
    }

    async fn exchange(&mut self, request: Request) -> Result<(Response, Option<EngineCost>)> {
        self.exchange_reporting(request, |_| async { Ok(()) }).await
    }

    async fn exchange_reporting<F, Fut>(
        &mut self,
        request: Request,
        mut progress: F,
    ) -> Result<(Response, Option<EngineCost>)>
    where
        F: FnMut(u32) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let total = match &request {
            Request::Rollout(req) => Some(u64::from(req.trials)),
            _ => None,
        };
        let terminal_checker = terminal_checker(&request);
        let (response, cost, last) = match &mut self.transport {
            Transport::Native(runtime) => {
                native_exchange(runtime, request, total, &mut progress).await?
            }
            #[cfg(all(test, unix))]
            Transport::Fake(fake) => fake.exchange(request, total, &mut progress).await?,
        };
        let rollout_trials = match &response {
            Response::Rollout(eval) => Some(eval.trials),
            _ => None,
        };
        ensure!(
            total.is_none_or(|total| last == total)
                || (terminal_checker && last == 0 && rollout_trials == Some(0)),
            "Incomplete rollout progress"
        );
        Ok((response, cost))
    }

    async fn validated_exchange(
        &mut self,
        request: Request,
    ) -> Result<(Response, Option<EngineCost>)> {
        let (response, cost) = self.exchange(request.clone()).await?;
        // Reject invalid semantic results before either a single request or a
        // game block can reuse this worker.
        validate_response(&self.profile, &request, &response)?;
        Ok((response, cost))
    }

    /// The limit starts once the CPU seats are reserved: waiting behind other
    /// analyses is not engine work.
    async fn batch_exchange(
        self,
        request: Request,
        timeout: Duration,
        timed_out: &'static str,
    ) -> Result<(Self, (Response, Option<EngineCost>))> {
        let _threads = acquire_threads(&self.profile, Workload::Background).await?;
        // The worker is dropped before its reservation if an exchange fails,
        // times out or is cancelled.
        let mut worker = self;
        let result = tokio::time::timeout(timeout, worker.validated_exchange(request))
            .await
            .context(timed_out)??;
        Ok((worker, result))
    }
}

/// One request to the native runtime on a blocking thread, with progress checks.
/// Dropping the request cancels a rollout; other work runs to its end on its
/// thread, without a worker to return to.
async fn native_exchange<F, Fut>(
    slot: &mut Option<Box<super::native::Runtime>>,
    request: Request,
    total: Option<u64>,
    progress: &mut F,
) -> Result<(Response, Option<EngineCost>, u64)>
where
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    let mut runtime = slot.take().context("NeonGammon worker is unavailable")?;
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(cancel.clone());
    let (frames, mut received) = tokio::sync::mpsc::unbounded_channel::<(u64, u64)>();
    let mut task = tokio::task::spawn_blocking(move || {
        let report = |done, total| {
            let _ = frames.send((done, total));
        };
        runtime
            .dispatch(&request, &report, &cancel)
            .map(|(response, cost)| (runtime, response, cost))
    });
    let mut last = 0;
    let outcome = loop {
        tokio::select! {
            // Frames sent before the result are handled before it.
            biased;
            Some((done, reported)) = received.recv() => {
                ensure!(
                    total == Some(reported) && done <= reported && done > last,
                    "Invalid rollout progress frame"
                );
                last = done;
                progress(u32::try_from(done)?).await?;
            }
            joined = &mut task => break joined.context("NeonGammon (native) stopped unexpectedly")?,
        }
    };
    let (runtime, response, cost) =
        outcome.map_err(|error| anyhow::anyhow!("NeonGammon: {error:#}"))?;
    *slot = Some(runtime);
    Ok((response, cost, last))
}

/// Exclusive game-scoped ownership. Callers keep provisional results private
/// until finish succeeds and hold the shared engine gate throughout this scope.
/// Dropping an unfinished block reaps its worker rather than caching it.
pub(crate) struct VerifiedBatch<'a> {
    worker: Option<Worker>,
    cache: MutexGuard<'a, Option<Worker>>,
}

impl<'a> VerifiedBatch<'a> {
    pub(super) async fn begin(profile: &NeonGammonSnapshot) -> Result<Self> {
        Self::begin_in(&GENERAL, profile).await
    }

    async fn begin_in(
        slot: &'a Mutex<Option<Worker>>,
        profile: &NeonGammonSnapshot,
    ) -> Result<Self> {
        let mut cache = slot.lock().await;
        // Time the start and initialization, not the wait for CPU behind other analyses.
        let _threads = acquire_threads(profile, Workload::Background).await?;
        let worker = tokio::time::timeout(Duration::from_secs(120), async {
            reap_other_runtime(&mut cache).await?;
            let mut worker = Worker::checkout(&mut cache, profile).await?;
            worker.validated_exchange(Request::BeginBatch).await?;
            Ok::<_, anyhow::Error>(worker)
        })
        .await
        .context("NeonGammon batch initialization timed out")??;
        Ok(Self {
            worker: Some(worker),
            cache,
        })
    }

    pub(super) async fn request_costed(
        &mut self,
        request: Request,
        timeout: Duration,
    ) -> Result<(Response, Option<EngineCost>)> {
        let worker = self.worker.take().context("NeonGammon batch was aborted")?;
        ensure!(
            matches!(
                request,
                Request::Checker(_)
                    | Request::Cube(_)
                    | Request::CheckerBatch(_)
                    | Request::CubeBatch(_)
            ),
            "Unsupported NeonGammon game operation"
        );
        // Removing ownership also poisons the block if this individual future
        // is cancelled while its caller still retains the batch object.
        let (worker, result) = worker
            .batch_exchange(
                request,
                timeout,
                "NeonGammon evaluation timed out; worker terminated",
            )
            .await?;
        self.worker = Some(worker);
        Ok(result)
    }

    pub(super) async fn finish(mut self) -> Result<()> {
        let worker = self.worker.take().context("NeonGammon batch was aborted")?;
        let (worker, _) = worker
            .batch_exchange(
                Request::EndBatch,
                Duration::from_secs(120),
                "NeonGammon final integrity check timed out; worker terminated",
            )
            .await?;
        *self.cache = Some(worker);
        Ok(())
    }
}

/// Each running duel owns its workers across a series (or single match). Equal
/// immutable profiles share one worker, including a single integrity boundary.
pub(crate) struct DuelWorkers<'a> {
    profiles: [Option<&'a NeonGammonSnapshot>; 2],
    slots: [Mutex<Option<Worker>>; 2],
}

impl<'a> DuelWorkers<'a> {
    pub(crate) fn new(profiles: [Option<&'a NeonGammonSnapshot>; 2]) -> Self {
        Self {
            profiles,
            slots: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) async fn begin_game(&self) -> Result<DuelBatches<'_>> {
        self.begin_game_sides(false).await
    }

    pub(crate) async fn begin_game_sides(&self, swapped: bool) -> Result<DuelBatches<'_>> {
        let shared = self.profiles[0].is_some() && self.profiles[0] == self.profiles[1];
        let mut batches = [None, None];
        for (side, &profile) in self.profiles.iter().enumerate() {
            if let Some(profile) = profile
                && !(shared && side == 1)
            {
                batches[side] = Some(VerifiedBatch::begin_in(&self.slots[side], profile).await?);
            }
        }
        Ok(DuelBatches {
            batches,
            shared,
            swapped,
        })
    }

    pub(crate) async fn shutdown(self) -> Result<()> {
        for slot in self.slots {
            if let Some(worker) = slot.into_inner() {
                worker.shutdown().await?;
            }
        }
        Ok(())
    }
}

pub(crate) struct DuelBatches<'a> {
    batches: [Option<VerifiedBatch<'a>>; 2],
    shared: bool,
    swapped: bool,
}

impl<'a> DuelBatches<'a> {
    pub(crate) fn for_side(&mut self, side: usize) -> Result<&mut VerifiedBatch<'a>> {
        let index = if self.shared {
            0
        } else if self.swapped {
            1usize
                .checked_sub(side)
                .context("Invalid NeonGammon duel side")?
        } else {
            side
        };
        self.batches
            .get_mut(index)
            .and_then(Option::as_mut)
            .context("Missing verified NeonGammon duel worker")
    }

    pub(crate) async fn finish(self) -> Result<()> {
        for batch in self.batches.into_iter().flatten() {
            batch.finish().await?;
        }
        Ok(())
    }
}

/// Ends the cached process-global NeonGammon workers started on the current
/// Tokio runtime, so an embedded restart keeps no idle engines.
pub(crate) async fn shutdown_workers() {
    let current = tokio::runtime::Handle::current().id();
    for slot in [&GENERAL, &PLAY, &INTERACTIVE] {
        let mut guard = slot.lock().await;
        if guard
            .as_ref()
            .is_some_and(|worker| worker.runtime_id == current)
            && let Some(worker) = guard.take()
        {
            drop(guard);
            if let Err(error) = worker.shutdown().await {
                tracing::warn!(%error, "Failed to shut down cached NeonGammon worker");
            }
        }
    }
}

pub(super) async fn request(
    profile: &NeonGammonSnapshot,
    payload: Request,
    timeout: Duration,
    slot: Slot,
) -> Result<Response> {
    Ok(request_costed(profile, payload, timeout, slot).await?.0)
}

/// A single request together with the engine cost the worker measured.
pub(super) async fn request_costed(
    profile: &NeonGammonSnapshot,
    payload: Request,
    timeout: Duration,
    slot: Slot,
) -> Result<(Response, Option<EngineCost>)> {
    ensure!(
        matches!(
            payload,
            Request::Identity | Request::Checker(_) | Request::Cube(_) | Request::Resignation(_)
        ) || matches!(
            (slot, &payload),
            (
                Slot::Play,
                Request::OpponentChecker(_) | Request::OpponentCube(_)
            )
        ),
        "Unsupported NeonGammon single-request operation"
    );
    match slot.workload() {
        // A person waits for these, so the limit covers the whole request. Only
        // other foreground evaluations hold their worker and CPU seats.
        Workload::Foreground => crate::engine::with_shared_access_timeout(timeout, async {
            let mut cache = slot.worker().lock().await;
            let _threads = acquire_threads(profile, Workload::Foreground).await?;
            exchange_cached(&mut cache, profile, payload).await
        })
        .await
        .context("NeonGammon request timed out, including the wait for its worker, CPU budget and engine access")?,
        // Background work waits behind other analyses for as long as they run.
        // The limit covers only this request's engine work.
        Workload::Background => {
            crate::engine::with_shared_access(async {
                let mut cache = slot.worker().lock().await;
                let _threads = acquire_threads(profile, Workload::Background).await?;
                tokio::time::timeout(timeout, exchange_cached(&mut cache, profile, payload))
                    .await
                    .context("NeonGammon request timed out; worker terminated")?
            })
            .await
        }
    }
}

async fn exchange_cached(
    cache: &mut Option<Worker>,
    profile: &NeonGammonSnapshot,
    payload: Request,
) -> Result<(Response, Option<EngineCost>)> {
    reap_other_runtime(cache).await?;
    // Own the worker while awaiting so cancellation discards it.
    let mut worker = Worker::checkout(cache, profile).await?;
    let result = worker.validated_exchange(payload).await?;
    *cache = Some(worker);
    Ok(result)
}

fn terminal_checker(request: &Request) -> bool {
    matches!(
        request,
        Request::Rollout(req) if req.checker && req.board[1..].iter().all(|n| *n <= 0)
    )
}

pub(super) async fn rollout<F, Fut>(
    profile: &NeonGammonSnapshot,
    request: NeonGammonRolloutRequest,
    progress: F,
) -> Result<RolloutEvaluation>
where
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    let allow_beaver = request.beaver;
    let count = if request.checker { 1 } else { 3 };
    let trials = u64::from(request.trials);
    let payload = Request::Rollout(request);
    let terminal = terminal_checker(&payload);
    let min_threads = u32::try_from(super::EngineId::NeonGammonNative.min_threads()).unwrap_or(2);
    let mut rollout_profile = profile.clone();
    rollout_profile.threads = HostCpuBudget::host()
        .await
        .clamp_background_threads(profile.threads, min_threads);
    crate::engine::with_shared_access(async {
        let mut cache = GENERAL.lock().await;
        let _threads = acquire_threads(&rollout_profile, Workload::Background).await?;
        // Thirty minutes of rollout work; waiting for the worker and CPU is not counted.
        tokio::time::timeout(Duration::from_secs(1800), async {
            reap_other_runtime(&mut cache).await?;
            let mut worker = Worker::checkout(&mut cache, &rollout_profile).await?;
            let (response, _) = worker.exchange_reporting(payload, progress).await?;
            let Response::Rollout(result) = response else {
                anyhow::bail!("Invalid rollout response");
            };
            ensure!(
                (u64::from(result.trials) == trials
                    || (terminal && result.trials == 0 && result.errors == [Some(0.)]))
                    && (result.equities.len() == count
                        || (count == 3 && allow_beaver && result.equities.len() == 4))
                    && result.errors.len() == result.equities.len()
                    && result
                        .errors
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && *v >= 0.),
                "Invalid rollout result"
            );
            for equity in &result.equities {
                super::validate_evaluation(*equity, &result.probabilities)?;
            }
            *cache = Some(worker);
            Ok(result)
        })
        .await
        .context("NeonGammon rollout timed out; worker terminated")?
    })
    .await
}

// Installation checks have their own runtime so queue submission does not wait
// for a running rollout to release the general worker.
pub(super) async fn probe(profile: &NeonGammonSnapshot) -> Result<Identity> {
    crate::engine::with_shared_access(async {
        tokio::time::timeout(Duration::from_secs(120), async {
            let _single = PROBE.lock().await;
            let min_threads =
                u32::try_from(super::EngineId::NeonGammonNative.min_threads()).unwrap_or(2);
            let budget = HostCpuBudget::host().await;
            let mut probe_profile = profile.clone();
            probe_profile.threads = profile
                .threads
                .clamp(min_threads, budget.foreground_reserve().max(min_threads));
            let _threads = budget
                .acquire(probe_profile.threads, Workload::Foreground)
                .await?;
            let (worker, identity) = Worker::start_initialized(&probe_profile).await?;
            worker.shutdown().await?;
            Ok(identity)
        })
        .await
        .context("NeonGammon installation check timed out, including the wait for another check and the CPU budget")?
    })
    .await
}

/// Start a genuinely cold worker while respecting the same application gate.
/// The old worker ends before the new one is initialized.
pub(super) async fn restart(profile: &NeonGammonSnapshot) -> Result<()> {
    crate::engine::with_shared_access(async {
        let mut cache = GENERAL.lock().await;
        let _threads = acquire_threads(profile, Workload::Background).await?;
        tokio::time::timeout(Duration::from_secs(120), async {
            reap_other_runtime(&mut cache).await?;
            if let Some(previous) = cache.take() {
                previous.shutdown().await?;
            }
            let worker = Worker::initialize(profile).await?;
            *cache = Some(worker);
            Ok(())
        })
        .await
        .context("NeonGammon restart timed out")?
    })
    .await
}

/// Prepare the exact saved play profile. Checkout validates the identity and
/// thread budget on a cold start.
pub(super) async fn warm_play(profile: &NeonGammonSnapshot) -> Result<()> {
    crate::engine::with_shared_access(async {
        let mut cache = PLAY.lock().await;
        tokio::time::timeout(Duration::from_secs(120), async {
            reap_other_runtime(&mut cache).await?;
            if cache
                .as_ref()
                .is_some_and(|worker| worker.profile == *profile)
            {
                return Ok(());
            }
            let _threads = acquire_threads(profile, Workload::Foreground).await?;
            let worker = Worker::checkout(&mut cache, profile).await?;
            *cache = Some(worker);
            Ok(())
        })
        .await
        .context("NeonGammon play warm-up timed out")?
    })
    .await
}

fn validate_checker_candidates(
    req: &CheckerRequest,
    candidates: &[NeonGammonCheckerCandidate],
) -> Result<()> {
    ensure!(
        !candidates.is_empty(),
        "NeonGammon returned no checker candidates"
    );
    for candidate in candidates {
        super::validate_evaluation(candidate.equity, &candidate.probabilities)?;
        context::from_neongammon(&candidate.board, 0)?;
        if candidate.board == req.board {
            ensure!(
                candidate.notation.is_empty(),
                "Invalid forced-pass notation"
            );
            let absolute = context::from_neongammon(&req.board, 0)?;
            crate::backgammon::apply_checker_turn(&absolute, 0, req.dice, &[])?;
        } else {
            ensure!(
                !candidate.notation.is_empty(),
                "NeonGammon omitted checker notation"
            );
        }
    }
    if let CheckerScope::Played(forced) = req.scope {
        ensure!(
            candidates.iter().any(|candidate| candidate.board == forced),
            "NeonGammon omitted the played candidate"
        );
    }
    Ok(())
}

fn validate_cube_evaluation(cube: &NeonGammonCubeEvaluation) -> Result<()> {
    for equity in [cube.no_double, cube.take, cube.pass] {
        super::validate_evaluation(equity, &cube.probabilities)?;
    }
    Ok(())
}

fn validate_response(
    profile: &NeonGammonSnapshot,
    request: &Request,
    response: &Response,
) -> Result<()> {
    match (request, response) {
        (Request::Identity | Request::BeginBatch | Request::EndBatch, Response::Identity(id)) => {
            validate_identity(profile, id)
        }
        (Request::Checker(req), Response::Checker(candidates)) => {
            validate_checker_candidates(req, candidates)
        }
        (Request::CheckerBatch(rows), Response::CheckerBatch(values)) => {
            ensure!(
                !rows.is_empty() && rows.len() <= 64,
                "Invalid NeonGammon batch size"
            );
            ensure!(
                rows.len() == values.len(),
                "Incomplete NeonGammon batch response"
            );
            for (row, candidates) in rows.iter().zip(values) {
                validate_checker_candidates(row, candidates)?;
            }
            Ok(())
        }
        (
            Request::Cube(CubeRequest {
                scope: CubeScope::Decision,
                ..
            }),
            Response::CubeDecision(decision),
        ) => decision.validate(),
        (
            Request::Cube(CubeRequest {
                scope: CubeScope::Evaluation,
                ..
            }),
            Response::CubeEvaluation(cube),
        ) => validate_cube_evaluation(cube),
        (Request::CubeBatch(rows), Response::CubeBatch(values)) => {
            ensure!(
                !rows.is_empty() && rows.len() <= 64,
                "Invalid NeonGammon batch size"
            );
            ensure!(
                rows.len() == values.len(),
                "Incomplete NeonGammon batch response"
            );
            for (row, cube) in rows.iter().zip(values) {
                ensure!(
                    matches!(row.scope, CubeScope::Evaluation),
                    "Invalid NeonGammon batch action"
                );
                validate_cube_evaluation(cube)?;
            }
            Ok(())
        }
        (Request::OpponentChecker(_), Response::OpponentChecker(board)) => {
            context::from_neongammon(board, 0)?;
            Ok(())
        }
        (Request::OpponentCube(_), Response::OpponentCube(_)) => Ok(()),
        (Request::Resignation(_), Response::Resignation(res)) => {
            ensure!(
                res.continuation.is_finite() && res.offered.is_finite(),
                "NeonGammon returned invalid resignation equity"
            );
            Ok(())
        }
        _ => anyhow::bail!("Mismatched NeonGammon response for request"),
    }
}

pub(super) fn validate_identity(profile: &NeonGammonSnapshot, identity: &Identity) -> Result<()> {
    ensure!(
        identity.package_version == profile.package_version
            && identity.artifact_fingerprint == profile.artifact_fingerprint,
        "NeonGammon installation differs from the immutable job snapshot"
    );
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "process_tests.rs"]
pub(super) mod tests;

#[cfg(all(test, unix))]
#[path = "native_tests.rs"]
mod native_tests;
