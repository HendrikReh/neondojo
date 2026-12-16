use super::super::{AnalysisEngine, NeonGammonEngine};
use super::*;
use neongammon_engine::cube::CubeOwner;
use std::os::unix::fs::PermissionsExt;

fn default_context() -> context::Context {
    context::Context {
        cube_value: 1,
        cube_owner: CubeOwner::Centered,
        away1: 0,
        away2: 0,
        is_crawford: false,
        jacoby: true,
        player: 0,
        dice: [0, 0],
        pending_double: false,
        beaver: false,
        max_cube_value: 0,
    }
}

fn sample_checker_request() -> Request {
    Request::Checker(CheckerRequest {
        board: neongammon_engine::STARTING_BOARD,
        dice: [3, 1],
        context: default_context(),
        scope: CheckerScope::Played([0; 26]),
    })
}

fn sample_cube_decision_request() -> Request {
    Request::Cube(CubeRequest {
        board: [0; 26],
        context: default_context(),
        scope: CubeScope::Decision,
    })
}

fn sample_rollout_request(checker: bool, beaver: bool) -> NeonGammonRolloutRequest {
    NeonGammonRolloutRequest {
        checker,
        board: crate::engines::context::to_neongammon(&crate::backgammon::initial_board(), 0),
        context: default_context(),
        cube_enabled: true,
        beaver,
        max_cube_value: 0,
        decision_plies: 1,
        bearoff_db: false,
        trials: 36,
        truncation_plies: 2,
        seed: 42,
    }
}

async fn request(
    profile: &NeonGammonSnapshot,
    payload: Request,
    timeout: Duration,
) -> Result<Response> {
    super::request(profile, payload, timeout, Slot::General).await
}

static TEST_LOCK: Mutex<()> = Mutex::const_new(());

/// Serializes tests that use the process-global workers. A test must leave
/// every worker slot empty: tests run on separate runtimes in a nondeterministic
/// order, so a cached worker would otherwise reach whichever test runs next.
/// A leak fails the test that caused it. A failing test's workers are
/// discarded so the failure does not spread.
struct Serial {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for Serial {
    fn drop(&mut self) {
        let mut leaked = Vec::new();
        for (name, slot) in [
            ("general", &GENERAL),
            ("play", &PLAY),
            ("interactive", &INTERACTIVE),
        ] {
            match slot.try_lock() {
                Ok(mut worker) => {
                    if worker.take().is_some() {
                        leaked.push(name);
                    }
                }
                Err(_) => leaked.push(name),
            }
        }
        if !leaked.is_empty() && !std::thread::panicking() {
            panic!("The test left NeonGammon worker slots occupied: {leaked:?}");
        }
    }
}

async fn serial() -> Serial {
    Serial {
        _lock: TEST_LOCK.lock().await,
    }
}

fn serial_blocking() -> Serial {
    Serial {
        _lock: TEST_LOCK.blocking_lock(),
    }
}

/// The fingerprint of a profile whose engine fails initialization.
const UNSTARTABLE: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

/// A NeonGammon engine that passes validation but cannot start.
pub(crate) fn unstartable_engine(plies: i32) -> crate::settings::EngineSnapshot {
    crate::settings::EngineSnapshot {
        engine_id: "neongammon".into(),
        gnubg_path: "/missing/gnubg".into(),
        engine_version: None,
        gnubg_threads: None,
        gnubg_move_filter: None,
        neongammon: Some(NeonGammonSnapshot {
            artifact_fingerprint: UNSTARTABLE.into(),
            ..NeonGammonSnapshot::native(plies, 2)
        }),
        tachiai: None,
        puretd: None,
    }
}

/// Occupies the general worker, as a game analysis does, until dropped.
pub(crate) struct GeneralWorkerHeld {
    _general: MutexGuard<'static, Option<Worker>>,
    _serial: Serial,
}

pub(crate) async fn hold_general_worker() -> GeneralWorkerHeld {
    let serial = serial().await;
    GeneralWorkerHeld {
        _general: GENERAL.lock().await,
        _serial: serial,
    }
}

/// The process-global workers, for a test outside this module that runs
/// NeonGammon through them, such as a rollout. End the test with
/// [`release`](WorkersHeld::release), which shuts the cached workers down.
pub(crate) struct WorkersHeld {
    _serial: Serial,
}

pub(crate) async fn hold_workers() -> WorkersHeld {
    WorkersHeld {
        _serial: serial().await,
    }
}

impl WorkersHeld {
    pub(crate) async fn release(self) {
        shutdown_workers().await;
    }
}

/// The scripted engines of the [`FakeWorker`]s, by the fingerprint of their
/// profile: the directory each reports to and its mode.
static FAKES: std::sync::Mutex<Vec<(String, std::path::PathBuf, String)>> =
    std::sync::Mutex::new(Vec::new());
/// The started fake engines that have not been dropped.
static LIVE: std::sync::Mutex<std::collections::BTreeSet<u64>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
static NEXT_FAKE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn operation_name(request: &Request) -> &'static str {
    match request {
        Request::Identity => "identity",
        Request::BeginBatch => "begin_batch",
        Request::EndBatch => "end_batch",
        Request::Checker(_) => "checker",
        Request::CheckerBatch(_) => "checker_batch",
        Request::Cube(_) => "cube",
        Request::CubeBatch(_) => "cube_batch_nply",
        Request::OpponentChecker(_) => "opponent_checker",
        Request::OpponentCube(_) => "opponent_cube",
        Request::Resignation(_) => "resignation",
        Request::Rollout(r) if r.checker => "rollout_checker",
        Request::Rollout(_) => "rollout_cube",
    }
}

/// A scripted engine in place of the native one. It reports to the
/// directory of its [`FakeWorker`]: `pid` names the instance, `operations`
/// lists the requests, `started` and `checker_started` mark the first
/// evaluation and the first checker request, `profile_threads` the threads
/// of its initialization; `checker_release` lets a gated checker request finish.
pub(crate) struct FakeTransport {
    id: u64,
    root: Option<std::path::PathBuf>,
    mode: String,
    identity: Identity,
}

impl Drop for FakeTransport {
    fn drop(&mut self) {
        LIVE.lock().unwrap().remove(&self.id);
    }
}

impl FakeTransport {
    /// Initialize the fake for `profile`, if it has one.
    pub(super) fn initialize(profile: &NeonGammonSnapshot) -> Result<Option<(Self, Identity)>> {
        let (root, mode) = if profile.artifact_fingerprint == UNSTARTABLE {
            (None, "unstartable".to_owned())
        } else {
            let fakes = FAKES.lock().unwrap();
            let Some((_, root, mode)) = fakes
                .iter()
                .find(|(fingerprint, ..)| *fingerprint == profile.artifact_fingerprint)
            else {
                return Ok(None);
            };
            (Some(root.clone()), mode.clone())
        };
        let id = NEXT_FAKE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        LIVE.lock().unwrap().insert(id);
        let identity = Identity {
            package_version: profile.package_version.clone(),
            artifact_fingerprint: profile.artifact_fingerprint.clone(),
        };
        let fake = Self {
            id,
            root,
            mode: mode.clone(),
            identity: identity.clone(),
        };
        fake.write("pid", &id.to_string());
        fake.log("initialize");
        anyhow::ensure!(mode != "unstartable", "Cannot start NeonGammon (fixture)");
        fake.write("profile_threads", &profile.threads.to_string());
        Ok(Some((fake, identity)))
    }

    fn path(&self, name: &str) -> Option<std::path::PathBuf> {
        self.root.as_ref().map(|root| root.join(name))
    }

    /// The fixture's directory outlives the engines of a passing test.
    fn write(&self, name: &str, text: &str) {
        if let Some(path) = self.path(name) {
            let _ = std::fs::write(path, text);
        }
    }

    fn log(&self, operation: &str) {
        use std::io::Write;
        if let Some(path) = self.path("operations")
            && let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
        {
            let _ = writeln!(log, "{operation}");
        }
    }

    pub(super) async fn exchange<F, Fut>(
        &mut self,
        request: Request,
        total: Option<u64>,
        progress: &mut F,
    ) -> Result<(Response, Option<EngineCost>, u64)>
    where
        F: FnMut(u32) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let operation = operation_name(&request);
        self.log(operation);
        let mode = self.mode.clone();
        self.write("started", "ready");
        let mut last = 0;
        if mode.starts_with("batch_") {
            return self
                .batch(&mode, operation, &request)
                .await
                .map(|(result, cost)| (result, cost, last));
        }
        let result = if mode.starts_with("rollout_") {
            frame(progress, &mut last, total, 1, 36).await?;
            match mode.as_str() {
                "rollout_duplicate" => frame(progress, &mut last, total, 1, 36).await?,
                "rollout_bad_total" => frame(progress, &mut last, total, 2, 35).await?,
                "rollout_missing_final" => {
                    frame(progress, &mut last, total, 36, 36).await?;
                    anyhow::bail!("NeonGammon (fixture) stopped without a result");
                }
                "rollout_block" => tokio::time::sleep(Duration::from_secs(60)).await,
                "rollout_dropped_beaver" => {
                    frame(progress, &mut last, total, 36, 36).await?;
                    return Ok((
                        Response::Rollout(RolloutEvaluation {
                            equities: vec![-0.5, -1.35, 1.0, -2.0],
                            errors: vec![Some(0.015), Some(0.032), None, Some(0.0)],
                            trials: 36,
                            probabilities: vec![0.3, 0.02, 0.0, 0.7, 0.15, 0.01],
                        }),
                        None,
                        last,
                    ));
                }
                _ => frame(progress, &mut last, total, 36, 36).await?,
            }
            Response::Rollout(RolloutEvaluation {
                equities: vec![0.2],
                errors: vec![Some(0.03)],
                trials: 36,
                probabilities: vec![0.6, 0.1, 0.0, 0.4, 0.1, 0.0],
            })
        } else {
            match mode.as_str() {
                "block" => {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    Response::Identity(self.identity.clone())
                }
                "bad_checker" => Response::Checker(vec![NeonGammonCheckerCandidate {
                    board: [0; 26],
                    notation: "1/off".into(),
                    equity: 0.0,
                    probabilities: vec![],
                }]),
                "bad_cube" => Response::CubeEvaluation(NeonGammonCubeEvaluation {
                    jacoby_cash: None,
                    no_double: 0.0,
                    take: 0.0,
                    pass: 1.0,
                    probabilities: vec![0.6, 0.9, 0.0, 0.4, 0.0, 0.0],
                }),
                "bad_resignation" => Response::Resignation(ResignationResponse {
                    accept: true,
                    continuation: f64::NAN,
                    offered: 1.0,
                }),
                "bad_identity" => Response::Identity(Identity {
                    package_version: "changed".into(),
                    artifact_fingerprint: "changed".into(),
                }),
                _ => Response::Identity(self.identity.clone()),
            }
        };
        Ok((result, None, last))
    }

    async fn batch(
        &self,
        mode: &str,
        operation: &str,
        request: &Request,
    ) -> Result<(Response, Option<EngineCost>)> {
        if mode == "batch_end_block" && operation == "end_batch" {
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
        let result = match request {
            Request::Checker(_) | Request::CheckerBatch(_) => {
                self.write("checker_started", "ready");
                if mode == "batch_block" {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                }
                if mode == "batch_gated" {
                    while !self
                        .path("checker_release")
                        .is_some_and(|path| path.exists())
                    {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
                anyhow::ensure!(
                    mode != "batch_bad_error",
                    "Invalid NeonGammon response (fixture)"
                );
                let make_checker = |row: &CheckerRequest| {
                    let dice = f64::from(row.dice[0] + row.dice[1]);
                    let board = match row.scope {
                        CheckerScope::Played(b) => b,
                        _ => [0; 26],
                    };
                    let mut candidate = NeonGammonCheckerCandidate {
                        board,
                        notation: "8/5 6/5".into(),
                        equity: dice / 10.0,
                        probabilities: vec![0.6, 0.1, 0.01, 0.4, 0.1, 0.01],
                    };
                    if mode == "batch_bad_checker" {
                        candidate.probabilities.clear();
                    }
                    vec![candidate]
                };
                match request {
                    Request::Checker(req) => Response::Checker(make_checker(req)),
                    Request::CheckerBatch(rows) => {
                        let mut out: Vec<_> = rows.iter().map(make_checker).collect();
                        if mode == "batch_short" {
                            out.pop();
                        }
                        Response::CheckerBatch(out)
                    }
                    _ => unreachable!(),
                }
            }
            Request::Cube(_) if mode == "batch_costed" => {
                Response::CubeDecision(NeonGammonCubeDecision {
                    jacoby_cash: None,
                    no_double: 0.25,
                    take: 0.5,
                    pass: 1.0,
                })
            }
            Request::CubeBatch(rows) => Response::CubeBatch(
                rows.iter()
                    .map(|_| NeonGammonCubeEvaluation {
                        jacoby_cash: None,
                        no_double: 0.25,
                        take: 0.5,
                        pass: 1.0,
                        probabilities: vec![0.6, 0.1, 0.01, 0.4, 0.1, 0.01],
                    })
                    .collect(),
            ),
            _ => {
                let mut identity = self.identity.clone();
                if (mode == "batch_bad_end" && operation == "end_batch")
                    || (mode == "batch_bad_begin" && operation == "begin_batch")
                {
                    identity.artifact_fingerprint = "changed".into();
                }
                Response::Identity(identity)
            }
        };
        let cost = (mode == "batch_costed").then(|| {
            let (cpu_us, wall_us) = match operation {
                "checker" => (31, 29),
                "cube" => (7, 5),
                _ => (999, 888),
            };
            EngineCost { cpu_us, wall_us }
        });
        Ok((result, cost))
    }
}

/// A progress frame from the fake, checked as the native ones are.
async fn frame<F, Fut>(
    progress: &mut F,
    last: &mut u64,
    total: Option<u64>,
    done: u64,
    reported: u64,
) -> Result<()>
where
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    anyhow::ensure!(
        total == Some(reported) && done <= reported && done > *last,
        "Invalid rollout progress frame"
    );
    *last = done;
    progress(u32::try_from(done)?).await
}

/// A profile served by a scripted engine in `mode` instead of the native one.
pub(crate) struct FakeWorker {
    directory: tempfile::TempDir,
    pub(crate) profile: NeonGammonSnapshot,
}

impl FakeWorker {
    pub(crate) fn new(mode: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let fingerprint = format!(
            "fa{:062x}",
            NEXT_FAKE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        FAKES.lock().unwrap().push((
            fingerprint.clone(),
            directory.path().to_path_buf(),
            mode.into(),
        ));
        Self {
            profile: NeonGammonSnapshot {
                artifact_fingerprint: fingerprint,
                ..NeonGammonSnapshot::native(2, 2)
            },
            directory,
        }
    }

    /// The instance last started for this profile.
    pub(crate) fn pid(&self) -> String {
        std::fs::read_to_string(self.directory.path().join("pid")).unwrap()
    }

    async fn wait_started(&self) {
        self.wait_file("started").await;
    }

    async fn wait_file(&self, name: &str) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !self.directory.path().join(name).is_file() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("Fake worker did not receive its request");
    }
}

impl Drop for FakeWorker {
    fn drop(&mut self) {
        let fingerprint = &self.profile.artifact_fingerprint;
        FAKES
            .lock()
            .unwrap()
            .retain(|(registered, ..)| registered != fingerprint);
    }
}

/// Waits until the engine instance `pid` has been dropped, not cached.
pub(crate) async fn assert_reaped(pid: &str) {
    let id: u64 = pid.parse().unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while LIVE.lock().unwrap().contains(&id) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("The engine survived or was cached");
}

const SINGLE_GAME: &str = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";

#[tokio::test]
async fn duel_games_reuse_equal_profiles_and_return_only_decision_costs() {
    let fake = FakeWorker::new("batch_costed");
    let workers = DuelWorkers::new([Some(&fake.profile); 2]);
    for _ in 0..2 {
        let mut game = workers.begin_game().await.unwrap();
        for (side, payload, cpu_us, wall_us) in [
            (0, sample_checker_request(), 31, 29),
            (1, sample_cube_decision_request(), 7, 5),
        ] {
            let (_, cost) = game
                .for_side(side)
                .unwrap()
                .request_costed(payload, Duration::from_secs(5))
                .await
                .unwrap();
            assert_eq!(cost, Some(EngineCost { cpu_us, wall_us }));
        }
        game.finish().await.unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(fake.directory.path().join("operations")).unwrap(),
        "initialize\nbegin_batch\nchecker\ncube\nend_batch\nbegin_batch\nchecker\ncube\nend_batch\n"
    );
    drop(workers);
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn duel_game_verifies_both_profiles_and_reaps_workers_on_failure_or_cancellation() {
    let a = FakeWorker::new("batch_healthy");
    for mode in ["batch_bad_end", "batch_block"] {
        let mut b = FakeWorker::new(mode);
        b.profile.plies = 3;
        let workers = DuelWorkers::new([Some(&a.profile), Some(&b.profile)]);
        let mut game = workers.begin_game().await.unwrap();
        if mode == "batch_block" {
            {
                let request = game
                    .for_side(1)
                    .unwrap()
                    .request_costed(sample_checker_request(), Duration::from_secs(60));
                tokio::pin!(request);
                tokio::select! {
                    _ = &mut request => panic!("Second worker should still be evaluating"),
                    _ = b.wait_file("checker_started") => {}
                }
            }
            drop(game);
        } else {
            assert!(game.finish().await.is_err());
        }
        drop(workers);
        assert_reaped(&a.pid()).await;
        assert_reaped(&b.pid()).await;
    }
}

#[tokio::test]
async fn duel_workers_reuse_across_swapped_series_matches_and_shutdown_cleanly() {
    let a = FakeWorker::new("batch_costed");
    let mut b = FakeWorker::new("batch_costed");
    b.profile.plies = 3;
    let workers = DuelWorkers::new([Some(&a.profile), Some(&b.profile)]);
    let checker = sample_checker_request();
    let cube = sample_cube_decision_request();
    for swapped in [false, true, false, true] {
        let mut game = workers.begin_game_sides(swapped).await.unwrap();
        // Side 0 plays checker, side 1 evaluates cube. When swapped, side 0 is `b` and side 1 is `a`.
        game.for_side(0)
            .unwrap()
            .request_costed(checker.clone(), Duration::from_secs(5))
            .await
            .unwrap();
        game.for_side(1)
            .unwrap()
            .request_costed(cube.clone(), Duration::from_secs(5))
            .await
            .unwrap();
        game.finish().await.unwrap();
    }
    let a_pid = a.pid();
    let b_pid = b.pid();
    workers.shutdown().await.unwrap();
    assert_reaped(&a_pid).await;
    assert_reaped(&b_pid).await;
    assert_eq!(
        std::fs::read_to_string(a.directory.path().join("operations")).unwrap(),
        "initialize\nbegin_batch\nchecker\nend_batch\nbegin_batch\ncube\nend_batch\nbegin_batch\nchecker\nend_batch\nbegin_batch\ncube\nend_batch\n"
    );
    assert_eq!(
        std::fs::read_to_string(b.directory.path().join("operations")).unwrap(),
        "initialize\nbegin_batch\ncube\nend_batch\nbegin_batch\nchecker\nend_batch\nbegin_batch\ncube\nend_batch\nbegin_batch\nchecker\nend_batch\n"
    );
}

#[tokio::test]
async fn shutdown_workers_drains_and_reaps_cached_slots() {
    let _serial = serial().await;
    let general = FakeWorker::new("healthy");
    let play = FakeWorker::new("healthy");
    let interactive = FakeWorker::new("healthy");
    for (slot, fake) in [
        (Slot::General, &general),
        (Slot::Play, &play),
        (Slot::Interactive, &interactive),
    ] {
        super::request(
            &fake.profile,
            Request::Identity,
            Duration::from_secs(5),
            slot,
        )
        .await
        .unwrap();
    }
    let pids = [general.pid(), play.pid(), interactive.pid()];
    shutdown_workers().await;
    assert!(GENERAL.lock().await.is_none());
    assert!(PLAY.lock().await.is_none());
    assert!(INTERACTIVE.lock().await.is_none());
    for pid in pids {
        assert_reaped(&pid).await;
    }
}

#[tokio::test]
async fn ordinary_requests_cannot_cache_worker_with_open_batch() {
    let _serial = serial().await;
    let fake = FakeWorker::new("batch_healthy");
    let result = request(&fake.profile, Request::BeginBatch, Duration::from_secs(5)).await;
    let cached = GENERAL.lock().await.take();
    let was_cached = cached.is_some();
    drop(cached);
    if fake.directory.path().join("pid").exists() {
        assert_reaped(&fake.pid()).await;
    }
    assert!(
        result.is_err(),
        "An ordinary request started an unowned batch"
    );
    assert!(!was_cached, "Cached a worker with an unfinished batch");
}

#[tokio::test]
async fn game_rejects_final_integrity_failure_without_caching_worker() {
    let _serial = serial().await;
    for mode in ["batch_bad_begin", "batch_bad_end"] {
        let fake = FakeWorker::new(mode);
        let engine = super::super::NeonGammonEngine::new(fake.profile.clone()).unwrap();
        let result = engine.analyze_game(SINGLE_GAME, 1, 2).await;
        let cached = GENERAL.lock().await.take();
        let was_cached = cached.is_some();
        drop(cached);
        assert_reaped(&fake.pid()).await;
        assert!(
            result.is_err(),
            "Released a game before its final integrity check"
        );
        assert!(
            !was_cached,
            "Cached a worker after failed final verification"
        );
    }
}

#[tokio::test]
async fn complete_games_have_exclusive_integrity_boundaries() {
    let _serial = serial().await;
    let fake = FakeWorker::new("batch_healthy");
    let engine = super::super::NeonGammonEngine::new(fake.profile.clone()).unwrap();
    let (first, second) = tokio::join!(
        engine.analyze_game(SINGLE_GAME, 1, 2),
        engine.analyze_game(SINGLE_GAME, 1, 2)
    );
    engine.version().await.unwrap();
    let operations = std::fs::read_to_string(fake.directory.path().join("operations")).unwrap();
    drop(GENERAL.lock().await.take());
    assert_reaped(&fake.pid()).await;
    assert_eq!(first.unwrap().decisions.len(), 1);
    assert_eq!(second.unwrap().decisions.len(), 1);
    assert_eq!(
        operations,
        "initialize\nbegin_batch\nchecker_batch\nend_batch\nbegin_batch\nchecker_batch\nend_batch\nidentity\n"
    );
}

#[tokio::test]
async fn rolls_preserve_order_and_progress_in_verified_batch() {
    let _serial = serial().await;
    let rolls: Vec<_> = (1..=6).flat_map(|a| (a..=6).map(move |b| [a, b])).collect();
    let fake = FakeWorker::new("batch_healthy");
    let engine = NeonGammonEngine::new(fake.profile.clone()).unwrap();
    let mut progress = Vec::new();
    let analyses = engine
        .analyze_rolls("4HPwATDgc/ABMA", "cAkHAAAAAAAE", 2, &rolls, |n| {
            progress.push(n);
            std::future::ready(Ok(()))
        })
        .await
        .unwrap();
    assert_eq!(progress, (1..=21).collect::<Vec<_>>());
    for (roll, analysis) in rolls.iter().zip(analyses) {
        assert_eq!(
            analysis.candidates[0].equity,
            f64::from(roll[0] + roll[1]) / 10.0
        );
    }
    let operations = std::fs::read_to_string(fake.directory.path().join("operations")).unwrap();
    assert_eq!(
        operations
            .lines()
            .filter(|op| *op == "checker_batch")
            .count(),
        1
    );
    assert_eq!(operations.lines().last(), Some("end_batch"));
    drop(GENERAL.lock().await.take());
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn invalid_batch_frames_and_typed_results_discard_worker() {
    let _serial = serial().await;
    for mode in ["batch_bad_checker", "batch_bad_error", "batch_short"] {
        let fake = FakeWorker::new(mode);
        let engine = super::super::NeonGammonEngine::new(fake.profile.clone()).unwrap();
        assert!(engine.analyze_game(SINGLE_GAME, 1, 2).await.is_err());
        assert!(GENERAL.lock().await.is_none());
        assert_reaped(&fake.pid()).await;
    }
}

#[tokio::test]
async fn cancelling_game_discards_active_batch() {
    let _serial = serial().await;
    let fake = FakeWorker::new("batch_block");
    let engine = super::super::NeonGammonEngine::new(fake.profile.clone()).unwrap();
    let task = tokio::spawn(async move { engine.analyze_game(SINGLE_GAME, 1, 2).await });
    tokio::time::timeout(Duration::from_secs(5), async {
        while !fake.directory.path().join("checker_started").is_file() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(GENERAL.lock().await.is_none());
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn game_timeout_discards_active_batch() {
    let _serial = serial().await;
    for mode in ["batch_block", "batch_end_block"] {
        let fake = FakeWorker::new(mode);
        let engine = super::super::NeonGammonEngine::new(fake.profile.clone()).unwrap();
        // Start the engine before measuring the active batch timeout.
        // Startup can exceed the short limit on a busy test machine.
        request(&fake.profile, Request::Identity, Duration::from_secs(5))
            .await
            .unwrap();
        let pid = fake.pid();
        let error = engine
            .analyze_game_with_limit(SINGLE_GAME, 1, 2, Some(Duration::from_millis(250)))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("game analysis timed out"));
        assert!(GENERAL.lock().await.is_none());
        assert_reaped(&pid).await;
    }
}

#[tokio::test]
async fn cancelling_one_request_prevents_finishing_retained_batch() {
    let _serial = serial().await;
    let fake = FakeWorker::new("batch_block");
    let mut batch = VerifiedBatch::begin(&fake.profile).await.unwrap();
    let cancelled = tokio::time::timeout(
        Duration::from_millis(100),
        batch.request_costed(sample_checker_request(), Duration::from_secs(30)),
    )
    .await;
    assert!(cancelled.is_err());
    assert!(batch.finish().await.is_err());
    assert!(GENERAL.lock().await.is_none());
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn invalid_typed_payload_is_rejected_and_worker_reaped() {
    let _serial = serial().await;
    for (mode, req) in [
        ("bad_checker", sample_checker_request()),
        (
            "bad_cube",
            Request::Cube(CubeRequest {
                board: [0; 26],
                context: default_context(),
                scope: CubeScope::Evaluation,
            }),
        ),
        ("bad_identity", Request::Identity),
        (
            "bad_resignation",
            Request::Resignation(ResignationRequest {
                board: [0; 26],
                dice: [0, 0],
                context: default_context(),
                level: 1,
            }),
        ),
    ] {
        let fake = FakeWorker::new(mode);
        let result = request(&fake.profile, req, Duration::from_secs(5)).await;
        let cached = GENERAL.lock().await.take();
        let was_cached = cached.is_some();
        drop(cached);
        assert_reaped(&fake.pid()).await;
        assert!(result.is_err(), "Accepted invalid {mode} payload");
        assert!(!was_cached, "Cached worker after invalid {mode} payload");
    }
}

#[test]
fn only_decision_only_cube_responses_may_omit_probabilities() {
    let fake = FakeWorker::new("clean");
    let profile = &fake.profile;
    let decision = Response::CubeDecision(NeonGammonCubeDecision {
        jacoby_cash: None,
        no_double: 0.2,
        take: 0.3,
        pass: 1.0,
    });
    let full = Response::CubeEvaluation(NeonGammonCubeEvaluation {
        jacoby_cash: None,
        no_double: 0.2,
        take: 0.3,
        pass: 1.0,
        probabilities: vec![0.6, 0.1, 0.01, 0.4, 0.1, 0.01],
    });
    let eval_req = Request::Cube(CubeRequest {
        board: [0; 26],
        context: default_context(),
        scope: CubeScope::Evaluation,
    });
    let decision_req = sample_cube_decision_request();
    validate_response(profile, &eval_req, &full).unwrap();
    assert!(validate_response(profile, &eval_req, &decision).is_err());
    validate_response(profile, &decision_req, &decision).unwrap();
    assert!(validate_response(profile, &decision_req, &full).is_err());
    assert!(
        validate_response(
            profile,
            &decision_req,
            &Response::CubeDecision(NeonGammonCubeDecision {
                jacoby_cash: None,
                no_double: 0.2,
                take: f64::NAN,
                pass: 1.0,
            })
        )
        .is_err()
    );
}

#[tokio::test]
async fn timeout_discards_and_reaps_active_worker() {
    let _serial = serial().await;
    let fake = FakeWorker::new("block");
    // Enter the process-wide gate first, so the short deadline expires while
    // the worker is active and not while another test's benchmark owns the gate.
    let result = crate::engine::with_shared_access(request(
        &fake.profile,
        Request::Identity,
        Duration::from_millis(250),
    ))
    .await;
    assert!(result.unwrap_err().to_string().contains("timed out"));
    assert!(GENERAL.lock().await.is_none());
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn cancelled_request_discards_and_reaps_active_worker() {
    let _serial = serial().await;
    let fake = FakeWorker::new("block");
    let profile = fake.profile.clone();
    let task =
        tokio::spawn(
            async move { request(&profile, Request::Identity, Duration::from_secs(30)).await },
        );
    fake.wait_started().await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(GENERAL.lock().await.is_none());
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn healthy_worker_is_reused_for_matching_snapshot() {
    let _serial = serial().await;
    let fake = FakeWorker::new("healthy");
    request(&fake.profile, Request::Identity, Duration::from_secs(5))
        .await
        .unwrap();
    let pid = fake.pid();
    request(&fake.profile, Request::Identity, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(fake.pid(), pid);
    drop(GENERAL.lock().await.take());
    assert_reaped(&pid).await;
}

#[tokio::test]
async fn installation_probe_leaves_verified_worker_available() {
    let _serial = serial().await;
    let cached = FakeWorker::new("healthy");
    let check = FakeWorker::new("healthy");
    request(&cached.profile, Request::Identity, Duration::from_secs(5))
        .await
        .unwrap();
    let pid = cached.pid();
    probe(&check.profile).await.unwrap();
    assert_reaped(&check.pid()).await;
    request(&cached.profile, Request::Identity, Duration::from_secs(5))
        .await
        .unwrap();
    let reused = cached.pid();
    drop(GENERAL.lock().await.take());
    assert_reaped(&reused).await;
    assert_eq!(reused, pid, "An isolated probe evicted a healthy worker");
}

#[tokio::test]
async fn warm_play_survives_probes_analysis_profiles_and_cold_benchmark() {
    let _serial = serial().await;
    let game = FakeWorker::new("healthy");
    let analysis = FakeWorker::new("healthy");
    let check = FakeWorker::new("healthy");
    let limit = Duration::from_secs(5);
    warm_play(&game.profile).await.unwrap();
    let pid = game.pid();
    warm_play(&game.profile).await.unwrap();
    assert_eq!(game.pid(), pid);
    let operations = std::fs::read_to_string(game.directory.path().join("operations")).unwrap();
    assert_eq!(operations, "initialize\n");

    probe(&check.profile).await.unwrap();
    assert_reaped(&check.pid()).await;
    let mut profile = analysis.profile.clone();
    profile.threads = 4;
    for depth in [2, 1] {
        profile.plies = depth;
        let batch = VerifiedBatch::begin(&profile).await.unwrap();
        batch.finish().await.unwrap();
    }
    restart(&profile).await.unwrap();
    super::request(&game.profile, Request::Identity, limit, Slot::Play)
        .await
        .unwrap();
    assert_eq!(game.pid(), pid, "Other work displaced the playing worker");

    drop(PLAY.lock().await.take());
    drop(GENERAL.lock().await.take());
    assert_reaped(&pid).await;
    assert_reaped(&analysis.pid()).await;
}

#[tokio::test]
async fn invalid_play_response_is_reaped_without_losing_analysis_worker() {
    let _serial = serial().await;
    let game = FakeWorker::new("bad_identity");
    let analysis = FakeWorker::new("healthy");
    let limit = Duration::from_secs(5);
    request(&analysis.profile, Request::Identity, limit)
        .await
        .unwrap();
    let analysis_pid = analysis.pid();
    warm_play(&game.profile).await.unwrap();
    assert!(
        super::request(&game.profile, Request::Identity, limit, Slot::Play)
            .await
            .is_err()
    );
    assert!(PLAY.lock().await.is_none());
    assert_reaped(&game.pid()).await;
    request(&analysis.profile, Request::Identity, limit)
        .await
        .unwrap();
    assert_eq!(analysis.pid(), analysis_pid);
    drop(GENERAL.lock().await.take());
    assert_reaped(&analysis_pid).await;
}

#[tokio::test]
async fn restart_discards_cached_worker_and_initializes_a_fresh_one() {
    let _serial = serial().await;
    let fake = FakeWorker::new("healthy");
    request(&fake.profile, Request::Identity, Duration::from_secs(5))
        .await
        .unwrap();
    let previous_pid = fake.pid();
    crate::engine::benchmark_exclusive(async {
        tokio::time::timeout(Duration::from_secs(5), restart(&fake.profile)).await
    })
    .await
    .expect("Restart deadlocked inside the benchmark gate")
    .unwrap();
    let current_pid = fake.pid();
    let cached = GENERAL.lock().await.take();
    let is_cached = cached.is_some();
    drop(cached);
    assert_reaped(&previous_pid).await;
    assert_reaped(&current_pid).await;
    assert_ne!(previous_pid, current_pid, "Restart reused the old worker");
    assert!(is_cached, "Restart did not initialize a reusable worker");
}

#[test]
fn cached_worker_is_replaced_after_originating_runtime_shuts_down() {
    let _serial = serial_blocking();
    let fake = FakeWorker::new("healthy");
    let first = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    first
        .block_on(request(
            &fake.profile,
            Request::Identity,
            Duration::from_secs(5),
        ))
        .unwrap();
    let old_pid = fake.pid();
    drop(first);

    let second = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    second.block_on(async {
        request(&fake.profile, Request::Identity, Duration::from_secs(5))
            .await
            .expect("A worker bound to a stopped runtime must be replaced");
        let new_pid = fake.pid();
        assert_ne!(old_pid, new_pid);
        assert_reaped(&old_pid).await;
        let worker = GENERAL.lock().await.take().unwrap();
        worker.shutdown().await.unwrap();
        assert_reaped(&new_pid).await;
    });
}

#[test]
fn restart_reaps_worker_from_a_stopped_runtime() {
    let _serial = serial_blocking();
    let fake = FakeWorker::new("healthy");
    let first = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    first
        .block_on(request(
            &fake.profile,
            Request::Identity,
            Duration::from_secs(5),
        ))
        .unwrap();
    let old_pid = fake.pid();
    drop(first);

    let second = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    second.block_on(async {
        restart(&fake.profile)
            .await
            .expect("Restart must reap a worker registered with a stopped runtime");
        let new_pid = fake.pid();
        assert_ne!(old_pid, new_pid);
        assert_reaped(&old_pid).await;
        let worker = GENERAL.lock().await.take().unwrap();
        worker.shutdown().await.unwrap();
        assert_reaped(&new_pid).await;
    });
}

#[tokio::test]
async fn installation_checks_finish_while_an_analysis_block_holds_the_general_worker() {
    let _serial = serial().await;
    let analysis = FakeWorker::new("batch_healthy");
    let check = FakeWorker::new("healthy");
    let batch = VerifiedBatch::begin(&analysis.profile).await.unwrap();
    let engine = AnalysisEngine::NeonGammon(NeonGammonEngine::new(check.profile.clone()).unwrap());
    let checks = async { tokio::join!(probe(&check.profile), engine.check_installation()) };
    let (first, second) = tokio::time::timeout(Duration::from_secs(5), checks)
        .await
        .expect("An installation check waited for the analysis block");
    first.unwrap();
    second.unwrap();
    assert_reaped(&check.pid()).await;
    batch.finish().await.unwrap();
    assert!(
        GENERAL.lock().await.is_some(),
        "A check took the worker of the analysis block"
    );
    drop(GENERAL.lock().await.take());
    assert_reaped(&analysis.pid()).await;
}

#[tokio::test]
async fn interactive_requests_keep_their_worker_beside_an_analysis_and_a_game() {
    let _serial = serial().await;
    let analysis = FakeWorker::new("batch_healthy");
    let game = FakeWorker::new("healthy");
    let hint = FakeWorker::new("healthy");
    let engine = AnalysisEngine::NeonGammon(NeonGammonEngine::new(hint.profile.clone()).unwrap())
        .interactive();
    let AnalysisEngine::NeonGammon(engine) = engine else {
        unreachable!("The engine changed with its worker")
    };
    let batch = VerifiedBatch::begin(&analysis.profile).await.unwrap();
    warm_play(&game.profile).await.unwrap();
    let mut pids = Vec::new();
    for _ in 0..2 {
        tokio::time::timeout(Duration::from_secs(5), engine.version())
            .await
            .expect("An interactive request waited for the analysis block")
            .unwrap();
        pids.push(hint.pid());
    }
    assert_eq!(pids[0], pids[1], "An interactive request started cold");
    batch.finish().await.unwrap();
    restart(&analysis.profile).await.unwrap();
    for slot in [&GENERAL, &PLAY, &INTERACTIVE] {
        assert!(slot.lock().await.is_some(), "A worker was displaced");
    }
    engine.version().await.unwrap();
    assert_eq!(hint.pid(), pids[0], "A cold benchmark displaced the worker");
    for slot in [&GENERAL, &PLAY, &INTERACTIVE] {
        drop(slot.lock().await.take());
    }
    for fake in [&analysis, &game, &hint] {
        assert_reaped(&fake.pid()).await;
    }
}

#[tokio::test]
async fn interactive_requests_wait_for_an_exclusive_benchmark() {
    let _serial = serial().await;
    let hint = FakeWorker::new("healthy");
    let limit = Duration::from_millis(300);
    crate::engine::benchmark_exclusive(async {
        let profile = hint.profile.clone();
        let blocked = tokio::spawn(async move {
            super::request(&profile, Request::Identity, limit, Slot::Interactive).await
        });
        assert!(blocked.await.unwrap().is_err(), "Overlapped a benchmark");
        assert!(!hint.directory.path().join("pid").exists());
    })
    .await;
    let limit = Duration::from_secs(5);
    super::request(&hint.profile, Request::Identity, limit, Slot::Interactive)
        .await
        .unwrap();
    drop(INTERACTIVE.lock().await.take());
    assert_reaped(&hint.pid()).await;
}

#[tokio::test]
async fn moves_finish_while_an_analysis_block_holds_the_general_worker() {
    let _serial = serial().await;
    let analysis = FakeWorker::new("batch_healthy");
    let game = FakeWorker::new("healthy");
    let batch = VerifiedBatch::begin(&analysis.profile).await.unwrap();
    let started = std::time::Instant::now();
    super::request(
        &game.profile,
        Request::Identity,
        Duration::from_secs(5),
        Slot::Play,
    )
    .await
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "A move waited for the analysis block"
    );
    // Other background work waits for the block, however long it runs, and
    // its time limit starts only afterwards.
    let general = request(
        &analysis.profile,
        Request::Identity,
        Duration::from_millis(300),
    );
    tokio::pin!(general);
    assert!(
        tokio::time::timeout(Duration::from_millis(600), general.as_mut())
            .await
            .is_err(),
        "General work overlapped a game block"
    );
    batch.finish().await.unwrap();
    general
        .await
        .expect("General work failed after waiting for the game block");
    assert!(
        GENERAL.lock().await.is_some(),
        "The finished block lost its worker"
    );
    drop(PLAY.lock().await.take());
    drop(GENERAL.lock().await.take());
    assert_reaped(&game.pid()).await;
    assert_reaped(&analysis.pid()).await;
}

#[tokio::test]
async fn a_move_ends_at_its_deadline_including_the_wait_for_the_play_worker() {
    let _serial = serial().await;
    let game = FakeWorker::new("healthy");
    // Another move owns the play worker for longer than this move's deadline.
    let held = PLAY.lock().await;
    let started = std::time::Instant::now();
    let error = super::request(
        &game.profile,
        Request::Identity,
        Duration::from_millis(300),
        Slot::Play,
    )
    .await
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("including the wait for its worker"),
        "{error:#}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "The deadline did not include the wait"
    );
    assert!(
        !game.directory.path().join("pid").exists(),
        "A move started a worker after its deadline"
    );
    drop(held);
    assert!(PLAY.lock().await.is_none());
}

#[tokio::test]
async fn play_request_deadline_includes_exclusive_benchmark_wait() {
    let _serial = serial().await;
    let game = FakeWorker::new("healthy");
    warm_play(&game.profile).await.unwrap();
    let pid = game.pid();
    let profile = game.profile.clone();
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (release, done) = tokio::sync::oneshot::channel();
    let benchmark = tokio::spawn(crate::engine::benchmark_exclusive(async move {
        entered.send(()).unwrap();
        done.await.unwrap();
        // Benchmark-owned requests still reuse the task's engine access.
        super::request(
            &game.profile,
            Request::Identity,
            Duration::from_secs(5),
            Slot::Play,
        )
        .await
        .map(|_| game)
    }));
    ready.await.unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        super::request(
            &profile,
            Request::Identity,
            Duration::from_millis(60),
            Slot::Play,
        ),
    )
    .await;
    release.send(()).unwrap();
    let game = benchmark.await.unwrap().unwrap();
    let operations = std::fs::read_to_string(game.directory.path().join("operations")).unwrap();
    assert_eq!(
        game.pid(),
        pid,
        "Waiting for the gate displaced the play worker"
    );
    drop(PLAY.lock().await.take());
    assert_reaped(&pid).await;
    let error = result
        .expect("Play request never reached its deadline")
        .unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error:#}");
    assert_eq!(operations, "initialize\nidentity\n");
}

#[tokio::test]
#[ignore = "requires isolated timing of an exclusive benchmark with a synthetic worker"]
async fn benchmark_play_request_gate_wait() {
    let _serial = serial().await;
    let game = FakeWorker::new("healthy");
    let deadline = Duration::from_millis(60);
    let hold = Duration::from_millis(250);
    let samples = 7;
    warm_play(&game.profile).await.unwrap();
    let mut completions = [0; 2];
    for (phase, blocked) in [false, true].into_iter().enumerate() {
        let mut elapsed = Vec::new();
        for _ in 0..samples {
            let benchmark = if blocked {
                let (entered, ready) = tokio::sync::oneshot::channel();
                let benchmark = tokio::spawn(crate::engine::benchmark_exclusive(async move {
                    entered.send(()).unwrap();
                    tokio::time::sleep(hold).await;
                }));
                ready.await.unwrap();
                Some(benchmark)
            } else {
                None
            };
            let start = std::time::Instant::now();
            let result =
                super::request(&game.profile, Request::Identity, deadline, Slot::Play).await;
            elapsed.push(start.elapsed().as_secs_f64() * 1000.0);
            match result {
                Ok(_) => completions[phase] += 1,
                Err(error) => assert!(error.to_string().contains("timed out"), "{error:#}"),
            }
            if let Some(benchmark) = benchmark {
                benchmark.await.unwrap();
            }
        }
        elapsed.sort_by(f64::total_cmp);
        eprintln!(
            "benchmark gate held: {blocked}, completed: {}/{samples}, median: {:.2} ms, range: {:.2}–{:.2} ms",
            completions[phase],
            elapsed[samples / 2],
            elapsed[0],
            elapsed[samples - 1],
        );
    }
    let pid = game.pid();
    drop(PLAY.lock().await.take());
    assert_reaped(&pid).await;
    assert_eq!(completions, [samples, 0]);
}

#[tokio::test]
async fn gnubg_calculation_leaves_foreground_reserve_for_neongammon_probe() {
    let _serial = serial().await;
    let work = tempfile::tempdir().unwrap();
    let binary = work.path().join("blocking-gnubg");
    let budget = HostCpuBudget::host().await;
    let capacity = budget.capacity();
    std::fs::write(&binary, format!(
        "#!/bin/sh\ntouch started\nwhile [ ! -f release ]; do sleep 0.01; done\necho '{capacity} calculation threads.'\n"
    )).unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    let gnubg = crate::engine::Engine::new(binary.to_string_lossy().into())
        .with_threads(Some(i32::try_from(capacity).unwrap()));
    let mut check = FakeWorker::new("healthy");
    check.profile.threads = capacity.max(4);
    crate::engine::with_shared_access(async {
        let observe = async {
            tokio::time::timeout(Duration::from_secs(5), async {
                while !work.path().join("started").exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            let probe_fut = probe(&check.profile);
            tokio::pin!(probe_fut);
            if capacity >= 2 {
                // Multi-core hosts reserve foreground seats so a capability probe
                // is never starved by a background GNUbg calculation.
                tokio::time::timeout(Duration::from_secs(3), &mut probe_fut)
                    .await
                    .expect("foreground probe should not block on background GNUbg")
                    .unwrap();
                std::fs::write(work.path().join("release"), "").unwrap();
            } else {
                assert!(
                    tokio::time::timeout(Duration::from_millis(100), &mut probe_fut)
                        .await
                        .is_err(),
                    "single-core host must serialize background GNUbg and foreground probe"
                );
                assert!(!check.directory.path().join("pid").exists());
                std::fs::write(work.path().join("release"), "").unwrap();
                probe_fut.await.unwrap();
            }
        };
        let (result, ()) = tokio::join!(
            gnubg.run_with_timeout(work.path(), "", Duration::from_secs(6)),
            observe
        );
        result.unwrap();
    })
    .await;
}

#[tokio::test]
async fn waiting_requests_share_budget_between_verified_evaluations() {
    let _serial = serial().await;
    let capacity = HostCpuBudget::host().await.capacity();
    let waits = capacity < 2;
    crate::engine::with_shared_access(async {
        for (slot, threads) in [Slot::Play, Slot::Interactive]
            .into_iter()
            .flat_map(|slot| {
                [
                    (slot, 2),
                    (slot, capacity.max(2)),
                    (slot, capacity.saturating_add(1).max(2)),
                ]
            })
        {
            let mut analysis = FakeWorker::new("batch_gated");
            analysis.profile.threads = threads;
            let play = FakeWorker::new("healthy");
            *slot.worker().lock().await = Some(Worker::initialize(&play.profile).await.unwrap());
            let pid = play.pid();
            let mut batch = VerifiedBatch::begin(&analysis.profile).await.unwrap();
            let checker = sample_checker_request();
            let first_checker = checker.clone();
            let evaluation = tokio::spawn(async move {
                batch
                    .request_costed(first_checker, Duration::from_secs(5))
                    .await
                    .unwrap();
                batch
            });
            tokio::time::timeout(Duration::from_secs(3), async {
                while !analysis.directory.path().join("checker_started").exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            let timeout = if waits {
                Duration::from_millis(200)
            } else {
                Duration::from_secs(3)
            };
            let play_result = super::request(&play.profile, Request::Identity, timeout, slot).await;
            let started = play.directory.path().join("started").exists();
            let queued = super::request(
                &play.profile,
                Request::Identity,
                Duration::from_secs(3),
                slot,
            );
            tokio::pin!(queued);
            if waits {
                std::future::poll_fn(|cx| {
                    assert!(queued.as_mut().poll(cx).is_pending());
                    std::task::Poll::Ready(())
                })
                .await;
            }
            std::fs::write(analysis.directory.path().join("checker_release"), "").unwrap();
            let mut batch = evaluation.await.unwrap();
            let play_finished = std::cell::Cell::new(false);
            // Poll the next analysis exchange first. It must respect the
            // play request already queued behind the previous exchange.
            tokio::join!(
                biased;
                async {
                    batch.request_costed(checker, Duration::from_secs(5)).await.unwrap();
                    if waits {
                        assert!(play_finished.get(), "A new analysis bypassed the waiting request");
                    }
                },
                async {
                    queued.await.unwrap();
                    play_finished.set(true);
                },
            );
            batch.finish().await.unwrap();
            assert_eq!(play.pid(), pid, "Waiting displaced the warm worker");
            drop(slot.worker().lock().await.take());
            drop(GENERAL.lock().await.take());
            assert_reaped(&pid).await;
            assert_reaped(&analysis.pid()).await;
            assert_eq!(
                started, !waits,
                "{threads} analysis threads, capacity {capacity}"
            );
            if waits {
                assert!(play_result.unwrap_err().to_string().contains("timed out"));
            } else {
                play_result.unwrap();
            }
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "requires the NeonGammon assets and an isolated CPU benchmark"]
async fn benchmark_play_with_analysis_thread_budget() {
    use super::super::NeonGammonEngine;
    use sha2::{Digest, Sha256};

    let _serial = serial().await;
    let capacity = HostCpuBudget::host().await.capacity();
    assert!(capacity >= 6, "Benchmark needs at least six logical CPUs");
    let profile = NeonGammonEngine::probe(3, 2).await.unwrap();
    let play = NeonGammonEngine::for_play(profile.clone()).unwrap();
    let sgf = include_str!("../../tests/fixtures/WC2014.gnubg.sgf");
    let imported = crate::import::sgf::parse_sgf(sgf).unwrap();
    let game = 3;
    let positions: Vec<_> = imported
        .positions
        .iter()
        .filter(|position| position.game_no == game)
        .take(20)
        .collect();
    assert_eq!(positions.len(), 20);
    play.warm_play().await.unwrap();
    for threads in [4, capacity] {
        let mut analysis_profile = profile.clone();
        analysis_profile.threads = threads;
        let analysis = NeonGammonEngine::new(analysis_profile).unwrap();
        analysis.version().await.unwrap();
        let (background, (mut wall, mut engine_wall, signature)) = tokio::join!(
            async {
                let start = std::time::Instant::now();
                let mut signature = Sha256::new();
                for _ in 0..2 {
                    let result = analysis.analyze_game(sgf, game, 3).await.unwrap();
                    signature.update(serde_json::to_vec(&result.decisions).unwrap());
                }
                (
                    start.elapsed().as_secs_f64(),
                    format!("{:x}", signature.finalize()),
                )
            },
            async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let mut wall = Vec::new();
                let mut engine_wall = Vec::new();
                let mut signature = Sha256::new();
                for position in &positions {
                    let start = std::time::Instant::now();
                    let (candidates, cost) = play
                        .checker_boards_costed(
                            &position.position_id,
                            &position.match_id,
                            None,
                            None,
                        )
                        .await
                        .unwrap();
                    wall.push(start.elapsed().as_secs_f64() * 1000.);
                    engine_wall.push(cost.unwrap().wall_us as f64 / 1000.);
                    signature.update(serde_json::to_vec(&candidates).unwrap());
                }
                (wall, engine_wall, format!("{:x}", signature.finalize()))
            }
        );
        wall.sort_by(f64::total_cmp);
        engine_wall.sort_by(f64::total_cmp);
        let median = (wall[9] + wall[10]) / 2.;
        let engine_median = (engine_wall[9] + engine_wall[10]) / 2.;
        eprintln!(
            "{threads}+2 configured threads, capacity {capacity}: play median {median:.2} ms, p95 {:.2} ms, engine median {engine_median:.2} ms, p95 {:.2} ms, analyses {:.2} s; play {signature}; analysis {}",
            wall[18], engine_wall[18], background.0, background.1
        );
    }
    shutdown_workers().await;
}

#[tokio::test]
async fn rollout_rejects_malformed_progress_and_missing_final_result() {
    let _serial = serial().await;
    for mode in [
        "rollout_duplicate",
        "rollout_bad_total",
        "rollout_missing_final",
    ] {
        let fake = FakeWorker::new(mode);
        assert!(
            rollout(
                &fake.profile,
                sample_rollout_request(true, false),
                |_| async { Ok(()) }
            )
            .await
            .is_err()
        );
        assert_reaped(&fake.pid()).await;
    }
}

#[tokio::test]
async fn rollout_accepts_dropped_beaver_with_unbeavered_se_and_rejects_unrequested_beaver() {
    let _serial = serial().await;
    let fake = FakeWorker::new("rollout_dropped_beaver");
    let result = rollout(
        &fake.profile,
        sample_rollout_request(false, true),
        |_| async { Ok(()) },
    )
    .await
    .unwrap();
    assert_eq!(result.equities, [-0.5, -1.35, 1.0, -2.0]);
    assert_eq!(result.errors, [Some(0.015), Some(0.032), None, Some(0.0)]);
    // The same 4-equity beaver payload is rejected when beaver is disabled.
    assert!(
        rollout(
            &fake.profile,
            sample_rollout_request(false, false),
            |_| async { Ok(()) }
        )
        .await
        .is_err()
    );
    drop(GENERAL.lock().await.take());
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
async fn cancelled_rollout_discards_its_worker_and_play_can_continue() {
    let _serial = serial().await;
    let fake = FakeWorker::new("rollout_block");
    let profile = fake.profile.clone();
    let work = tokio::spawn(async move {
        rollout(&profile, sample_rollout_request(true, false), |_| async {
            Ok(())
        })
        .await
    });
    fake.wait_started().await;
    work.abort();
    let _ = work.await;
    assert_reaped(&fake.pid()).await;
    let healthy = FakeWorker::new("healthy");
    super::request(
        &healthy.profile,
        Request::Identity,
        Duration::from_secs(5),
        Slot::Play,
    )
    .await
    .unwrap();
    drop(PLAY.lock().await.take());
    assert_reaped(&healthy.pid()).await;
}

#[tokio::test]
async fn foreground_play_and_interactive_admitted_during_wide_rollout() {
    let _serial = serial().await;
    let budget = HostCpuBudget::host().await;
    let fake = FakeWorker::new("rollout_block");
    let mut wide_profile = fake.profile.clone();
    wide_profile.threads = budget.capacity().saturating_add(2).max(4);
    let expected_threads = budget.clamp_background_threads(wide_profile.threads, 2);

    let work = tokio::spawn(async move {
        rollout(
            &wide_profile,
            sample_rollout_request(true, false),
            |_| async { Ok(()) },
        )
        .await
    });
    fake.wait_started().await;

    let observed_threads: u32 =
        std::fs::read_to_string(fake.directory.path().join("profile_threads"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
    assert_eq!(observed_threads, expected_threads);

    // On hosts with >= 4 cores (background_capacity leaves >= 2 foreground seats),
    // foreground Play and Interactive requests must succeed immediately while the
    // rollout holds GENERAL and its clamped background CPU permit.
    if budget.capacity() >= 4 {
        let healthy = FakeWorker::new("healthy");
        for slot in [Slot::Play, Slot::Interactive] {
            let started = std::time::Instant::now();
            super::request(
                &healthy.profile,
                Request::Identity,
                Duration::from_secs(2),
                slot,
            )
            .await
            .unwrap();
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "foreground request starved behind active rollout"
            );
            // Each slot starts its own worker; the fake records the latest.
            let pid = healthy.pid();
            drop(slot.worker().lock().await.take());
            assert_reaped(&pid).await;
        }
    }

    work.abort();
    let _ = work.await;
    assert_reaped(&fake.pid()).await;
}

#[tokio::test]
#[ignore = "requires the NeonGammon assets"]
async fn rollout_verified_money_beaver_cap_and_exact_bearoff() {
    let _serial = serial().await;
    let snapshot = NeonGammonEngine::probe(1, 2).await.unwrap();
    let engine = NeonGammonEngine::new(snapshot).unwrap();
    let board = super::super::context::to_neongammon(&crate::backgammon::initial_board(), 0);
    // Live beaver at cube=2 -> 4 -> 8 (max_cube_value=16 keeps the 8-cube live).
    let mut req = NeonGammonRolloutRequest {
        checker: false,
        board,
        context: context::Context {
            away1: 0,
            away2: 0,
            is_crawford: false,
            jacoby: true,
            cube_value: 2,
            cube_owner: CubeOwner::Player,
            player: 0,
            dice: [0, 0],
            pending_double: false,
            beaver: false,
            max_cube_value: 0,
        },
        cube_enabled: true,
        beaver: true,
        max_cube_value: 16,
        decision_plies: 1,
        bearoff_db: false,
        trials: 36,
        truncation_plies: 2,
        seed: 47,
    };
    let result = engine
        .rollout(req.clone(), |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(result.equities.len(), 4);
    assert!(result.equities[1] < 0. && result.errors[1].unwrap() > 0.);
    assert_eq!(result.equities[3], 2. * result.equities[1]);
    assert_eq!(result.errors[3], Some(2. * result.errors[1].unwrap()));
    // The starting board is symmetric. As a post-move board with opposite
    // ownership it leads to the same opponent pre-roll decision and dice.
    let mut checker = req.clone();
    checker.checker = true;
    checker.context.cube_owner = CubeOwner::Opponent;
    let post = engine.rollout(checker, |_| async { Ok(()) }).await.unwrap();
    let optimal = if result.equities[0] >= result.equities[3] {
        0
    } else {
        3
    };
    assert_eq!(post.equities, [-result.equities[optimal]]);
    assert_eq!(post.errors, [result.errors[optimal]]);
    let mut probabilities = result.probabilities;
    probabilities.rotate_left(3);
    assert_eq!(post.probabilities, probabilities);
    // At max_cube_value=8, a beavered 8-cube is dead; taking the live 4-cube is better (#171).
    req.max_cube_value = 8;
    let dead_cap = engine
        .rollout(req.clone(), |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(dead_cap.equities.len(), 3);
    // At max_cube_value=4, beavering to 8 is disallowed.
    req.max_cube_value = 4;
    let result = engine
        .rollout(req.clone(), |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(result.equities.len(), 3);
    // Dropped beaver (-2.0 < actual_dt < -1.0) reports 0.0 SE on the dropped beaver
    // while preserving the positive unbeavered Double/Take SE (#172).
    let mut dropped = [0; 26];
    dropped[4] = 1;
    dropped[5] = 2;
    dropped[6] = 2;
    dropped[23] = -2;
    dropped[24] = -3;
    let dropped_req = NeonGammonRolloutRequest {
        checker: false,
        board: dropped,
        context: context::Context {
            away1: 0,
            away2: 0,
            is_crawford: false,
            jacoby: false,
            cube_value: 1,
            cube_owner: CubeOwner::Centered,
            player: 0,
            dice: [0, 0],
            pending_double: false,
            beaver: false,
            max_cube_value: 0,
        },
        cube_enabled: true,
        beaver: true,
        max_cube_value: 0,
        decision_plies: 1,
        bearoff_db: true,
        trials: 36,
        truncation_plies: 2,
        seed: 42,
    };
    let dropped_res = engine
        .rollout(dropped_req, |_| async { Ok(()) })
        .await
        .unwrap();
    assert_eq!(dropped_res.equities.len(), 4);
    assert!((dropped_res.equities[3] - (-2.0)).abs() < 1e-5);
    assert_eq!(dropped_res.errors[3], Some(0.0));
    assert!(dropped_res.errors[1].unwrap() > 0.0);
    let mut terminal = [0; 26];
    terminal[24] = -2;
    req.checker = true;
    req.board = terminal;
    req.context.cube_value = 1;
    req.context.cube_owner = CubeOwner::Centered;
    let result = engine.rollout(req, |_| async { Ok(()) }).await.unwrap();
    assert_eq!(result.trials, 0);
    assert_eq!(result.equities, [1.]);
    assert_eq!(result.errors, [Some(0.)]);
    shutdown_workers().await;
}

/// Runs `work` while running analyses hold every background CPU seat for an
/// hour, then frees the seats. A time limit that counts this wait expires
/// first. The paused clock skips the hour; it resumes before the seats are
/// freed so that the work itself runs in real time.
async fn after_an_hour_without_background_cpu<T>(work: impl std::future::Future<Output = T>) -> T {
    let budget = HostCpuBudget::host().await;
    let seats = budget
        .acquire(budget.background_capacity(), Workload::Background)
        .await
        .unwrap();
    tokio::time::pause();
    let (result, ()) = tokio::join!(work, async move {
        tokio::time::sleep(Duration::from_secs(3600)).await;
        tokio::time::resume();
        drop(seats);
    });
    result
}

#[tokio::test]
async fn background_time_limits_start_after_the_cpu_wait() {
    let _serial = serial().await;
    let single = FakeWorker::new("healthy");
    after_an_hour_without_background_cpu(request(
        &single.profile,
        Request::Identity,
        Duration::from_secs(5),
    ))
    .await
    .expect("A background request counted the wait for CPU");
    after_an_hour_without_background_cpu(restart(&single.profile))
        .await
        .expect("A restart counted the wait for CPU");
    drop(GENERAL.lock().await.take());
    assert_reaped(&single.pid()).await;

    let analysis = FakeWorker::new("batch_healthy");
    let mut batch = after_an_hour_without_background_cpu(VerifiedBatch::begin(&analysis.profile))
        .await
        .expect("A game analysis counted the wait for CPU before its first request");
    after_an_hour_without_background_cpu(
        batch.request_costed(sample_checker_request(), Duration::from_secs(5)),
    )
    .await
    .expect("A game analysis request counted the wait for CPU");
    after_an_hour_without_background_cpu(batch.finish())
        .await
        .expect("A game analysis counted the wait for CPU before its integrity check");
    drop(GENERAL.lock().await.take());
    assert_reaped(&analysis.pid()).await;

    let rollouts = FakeWorker::new("rollout_healthy");
    after_an_hour_without_background_cpu(rollout(
        &rollouts.profile,
        sample_rollout_request(true, false),
        |_| async { Ok(()) },
    ))
    .await
    .expect("A rollout counted the wait for CPU");
    drop(GENERAL.lock().await.take());
    assert_reaped(&rollouts.pid()).await;
}

/// Settings, the engine list, profile validation and duel creation wait for
/// this check, so busy analysis jobs must not make GNUbg look unavailable.
#[tokio::test]
async fn gnubg_installation_check_runs_while_analyses_hold_every_background_seat() {
    let _serial = serial().await;
    let directory = tempfile::tempdir().unwrap();
    let binary = directory.path().join("gnubg");
    let started = directory.path().join("evaluating");
    std::fs::write(
        &binary,
        format!(
            "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'GNU Backgammon fixture'; exit 0; fi\ntouch '{}'\nexec sleep 60\n",
            started.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
    let engine = crate::engine::Engine::new(binary.to_str().unwrap().to_owned())
        .with_installation_timeout(Duration::from_secs(2));
    let budget = HostCpuBudget::host().await;
    let seats = budget
        .acquire(budget.background_capacity(), Workload::Background)
        .await
        .unwrap();
    // The fixture never answers the evaluation, so the check still times out;
    // it must have reached the evaluation within its limit.
    assert!(engine.check_installation().await.is_err());
    drop(seats);
    assert!(
        started.is_file(),
        "The installation check waited for a background CPU seat"
    );
}
