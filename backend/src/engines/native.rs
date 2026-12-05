//! NeonGammon in process: the Rust port of release 4.1.1
//! (`neongammon-engine`) answering the worker requests of `process.rs` for
//! the engine `neongammon`.
//!
//! The requests, results and errors are those of the retired Python worker,
//! so the worker slots, verified batches, duels, timeouts and result checks
//! in `process.rs` are unchanged. The networks and the bearoff database are
//! loaded once from the bundled assets and verified against the pinned
//! digests; they stay in memory, so there are no installation files to watch
//! between requests.

use super::{EngineCost, SageSnapshot};
use anyhow::{Context as _, Result, bail, ensure};
use neongammon_engine::board::{Board, STARTING_BOARD, is_race};
use neongammon_engine::cube::CubeOwner;
use neongammon_engine::moves::possible_boards;
use neongammon_engine::nn::nested_probs;
use neongammon_engine::{
    Assets, CubeContext, Difficulty, DifficultyPolicy, Engine, MatchInfo, RolloutConfig,
    RolloutControl, ScoredMove, move_notation,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The NeonGammon release the port reproduces.
pub(crate) const PACKAGE_VERSION: &str = "4.1.1";
/// Overrides where the assets are found.
pub(crate) const ASSETS_ENV: &str = "NEONDOJO_NEONGAMMON_ASSETS";
/// The assets inside `NeonDojo.app/Contents/Resources`.
const BUNDLED_ASSETS: &str = "neongammon";
/// The wheel's assets in a checkout's locked environment, for development
/// builds (4.1.1 and 4.1.0 ship identical SHA-256-verified networks and
/// bearoff DB).
const CHECKOUT_ASSETS: &[&str] = &[
    "local-data/neongammon-4.1.1/venv/lib/python3.12/site-packages/neongammon/_assets",
    "local-data/neongammon-4.1.0/venv/lib/python3.12/site-packages/neongammon/_assets",
];
const TOP_TWO_GAP: f64 = 0.010;
const PROBABILITY_EPSILON: f64 = 1e-7;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);
const MAX_BATCH_ROWS: usize = 64;

/// Where the assets are: the override, the app bundle, then a checkout's
/// locked NeonGammon environment above the source tree.
pub(crate) fn assets_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(ASSETS_ENV) {
        return Some(PathBuf::from(dir));
    }
    let bundled = std::env::current_exe().ok().and_then(|exe| {
        let resources = exe
            .parent()?
            .parent()?
            .join("Resources")
            .join(BUNDLED_ASSETS);
        resources.is_dir().then_some(resources)
    });
    bundled.or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .flat_map(|dir| CHECKOUT_ASSETS.iter().map(move |rel| dir.join(rel)))
            .find(|dir| dir.is_dir())
    })
}

static ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);

/// The verified assets, loaded on first use. A failed load is not kept, so
/// installing the assets later needs no restart.
pub(crate) fn assets() -> Result<Arc<Assets>> {
    let mut cached = ASSETS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(assets) = cached.as_ref() {
        return Ok(assets.clone());
    }
    let dir = assets_dir().context(
        "NeonGammon (native) assets are missing; rebuild the app or set NEONDOJO_NEONGAMMON_ASSETS",
    )?;
    let assets = Arc::new(
        Assets::load(&dir)
            .with_context(|| format!("Cannot load NeonGammon assets from {}", dir.display()))?,
    );
    *cached = Some(assets.clone());
    Ok(assets)
}

/// The fingerprint every verified asset set has.
pub(crate) fn pinned_fingerprint() -> &'static str {
    static PINNED: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(Assets::pinned_fingerprint);
    &PINNED
}

fn process_cpu_us() -> u64 {
    // SAFETY: getrusage writes only into the zeroed struct it is given.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let us = |t: libc::timeval| t.tv_sec as u64 * 1_000_000 + t.tv_usec as u64;
    us(usage.ru_utime) + us(usage.ru_stime)
}

/// The retired worker's `probabilities` of an analyzer result: five values within
/// float32 rounding of `[0, 1]`, clamped, nested and widened to six. The
/// engine reports raw network values; the wheel's analyzer first caps
/// gammons by wins and backgammons by gammons (`Probabilities.clamp_list`),
/// which a bearing-off position with a tiny loss chance needs.
fn probabilities(values: [f64; 5]) -> Result<Vec<f64>> {
    let values = nested_probs(values);
    ensure!(
        values.iter().all(
            |x| x.is_finite() && (-PROBABILITY_EPSILON..=1.0 + PROBABILITY_EPSILON).contains(x)
        ),
        "Invalid NeonGammon probabilities"
    );
    let [w, wg, wb, lg, lb] = values.map(|x| x.clamp(0.0, 1.0));
    ensure!(
        wb <= wg && wg <= w && lb <= lg && lg <= 1.0 - w + 1e-12,
        "Inconsistent NeonGammon probabilities"
    );
    Ok(vec![w, wg, wb, 1.0 - w, lg, lb])
}

fn widen(probs: [f32; 5]) -> [f64; 5] {
    probs.map(f64::from)
}

fn board(value: &Value) -> Result<Board> {
    let board: Board = serde_json::from_value(value.clone()).context("Invalid Sage board")?;
    ensure!(board.iter().all(|x| x.abs() <= 15), "Invalid Sage board");
    ensure!(
        board[0] >= 0 && board[25] >= 0,
        "Sage bars must be nonnegative"
    );
    let mover = board[25] + board[1..25].iter().map(|&x| x.max(0)).sum::<i32>();
    let opponent = board[0] + board[1..25].iter().map(|&x| (-x).max(0)).sum::<i32>();
    ensure!(mover <= 15 && opponent <= 15, "Too many checkers");
    Ok(board)
}

fn dice(request: &Value) -> Result<[i32; 2]> {
    let dice: [i32; 2] = serde_json::from_value(request["dice"].clone()).context("Invalid dice")?;
    ensure!(dice.iter().all(|d| (1..=6).contains(d)), "Invalid dice");
    Ok(dice)
}

fn flag(request: &Value, key: &str, error: &str) -> Result<bool> {
    match request.get(key) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => bail!("{error}"),
    }
}

/// The retired worker's `cube_context`: the request's cube and score, no beaver and
/// no cube cap.
fn cube_context(request: &Value) -> Result<CubeContext> {
    let context = &request["context"];
    let int = |key: &str| -> Result<i32> {
        context[key]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .with_context(|| format!("Invalid NeonGammon context {key}"))
    };
    let boolean = |key: &str| -> Result<bool> {
        context[key]
            .as_bool()
            .with_context(|| format!("Invalid NeonGammon context {key}"))
    };
    let (away1, away2) = (int("away1")?, int("away2")?);
    super::context::ensure_supported_away(away1, away2)?;
    let owner = match context["cube_owner"].as_str() {
        Some("centered") => CubeOwner::Centered,
        Some("player") => CubeOwner::Player,
        Some("opponent") => CubeOwner::Opponent,
        _ => bail!("Invalid NeonGammon cube owner"),
    };
    Ok(CubeContext {
        cube_value: int("cube_value")?,
        owner,
        match_info: MatchInfo::new(away1, away2, boolean("is_crawford")?)?,
        jacoby: boolean("jacoby")?,
        beaver: false,
        max_cube_value: 0,
    })
}

struct CheckerInput {
    board: Board,
    dice: [i32; 2],
    cube: CubeContext,
    forced: Option<Board>,
    all_legal: bool,
    top_two: bool,
}

/// One runtime per worker slot.
pub(super) struct Runtime {
    profile: SageSnapshot,
    fingerprint: String,
    /// The analyzer's networks with the bearoff database, searching on the
    /// profile's threads (the CPU seats each exchange reserves).
    engine: Engine,
    /// The networks alone, for rollouts without the database.
    plain: Engine,
    batch_active: bool,
}

impl Runtime {
    /// The worker handshake: check the profile and the assets, then play
    /// the opening 31 at the profile's depth.
    pub(super) fn initialize(profile: &SageSnapshot) -> Result<(Self, Value)> {
        ensure!(
            (1..=4).contains(&profile.plies) && profile.threads >= 2,
            "Unsupported NeonGammon depth or thread count"
        );
        ensure!(
            profile.package_version == PACKAGE_VERSION,
            "Unsupported NeonGammon version; NeonDojo runs NeonGammon {PACKAGE_VERSION}"
        );
        let assets = assets()?;
        let fingerprint = assets.fingerprint().to_owned();
        ensure!(
            profile.artifact_fingerprint.is_empty() || profile.artifact_fingerprint == fingerprint,
            "NeonGammon assets changed since submission; reinstall NeonDojo"
        );
        let runtime = Self {
            profile: profile.clone(),
            fingerprint,
            engine: assets
                .engine(true)
                .with_search_threads(profile.threads as usize)?,
            plain: assets.engine(false),
            batch_active: false,
        };
        let opening = CheckerInput {
            board: STARTING_BOARD,
            dice: [3, 1],
            cube: CubeContext {
                beaver: false,
                ..CubeContext::default()
            },
            forced: None,
            all_legal: false,
            top_two: false,
        };
        let moves = runtime.checker_moves(&opening)?;
        ensure!(
            !moves.is_empty(),
            "NeonGammon capability check returned no candidates"
        );
        for m in &moves {
            validate_move(m)?;
        }
        let identity = runtime.identity();
        Ok((runtime, identity))
    }

    fn identity(&self) -> Value {
        json!({"package_version": PACKAGE_VERSION, "artifact_fingerprint": self.fingerprint})
    }

    fn plies(&self) -> u8 {
        self.profile.plies as u8
    }

    /// One request after the handshake, with the engine cost of the work.
    pub(super) fn dispatch(
        &mut self,
        request: &Value,
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<(Value, Option<EngineCost>)> {
        let operation = request["operation"].as_str().unwrap_or_default();
        if matches!(operation, "begin_batch" | "end_batch") {
            ensure!(
                (operation == "begin_batch") != self.batch_active,
                if self.batch_active {
                    "Integrity batch already active"
                } else {
                    "No active integrity batch"
                }
            );
            self.batch_active = operation == "begin_batch";
            return Ok((self.identity(), None));
        }
        if self.batch_active {
            ensure!(
                matches!(
                    operation,
                    "checker" | "cube" | "checker_batch" | "cube_batch_nply"
                ),
                "Unsupported integrity batch operation"
            );
        }
        let (cpu, wall) = (process_cpu_us(), Instant::now());
        let result = match operation {
            "checker_batch" | "cube_batch_nply" => self.evaluate_batch(request)?,
            "identity" => self.identity(),
            "probe_rollouts" => self.probe_rollouts(),
            "rollout_checker" | "rollout_cube" => self.rollout(request, progress, cancel)?,
            "opponent_checker" | "opponent_cube" => self.opponent(request)?,
            "checker" => self.checker(request)?,
            "resignation" => self.resignation(request)?,
            "cube" => self.cube(request)?,
            _ => bail!("Unsupported NeonGammon operation"),
        };
        let cost = EngineCost {
            cpu_us: process_cpu_us().saturating_sub(cpu),
            wall_us: u64::try_from(wall.elapsed().as_micros()).unwrap_or(u64::MAX),
        };
        Ok((result, Some(cost)))
    }

    fn checker_input(&self, request: &Value) -> Result<CheckerInput> {
        let before = board(&request["board"])?;
        let dice = dice(request)?;
        let cube = cube_context(request)?;
        let all_legal = flag(request, "all_legal", "Invalid checker candidate scope")?;
        let top_two = flag(request, "top_two", "Invalid checker candidate scope")?;
        let forced = match request.get("force_board") {
            None | Some(Value::Null) => None,
            Some(value) => Some(board(value)?),
        };
        ensure!(
            usize::from(all_legal) + usize::from(top_two) + usize::from(forced.is_some()) <= 1
                && !(top_two && (self.profile.cubeless || self.profile.plies != 2)),
            "Invalid checker candidate scope"
        );
        if let Some(forced) = forced {
            ensure!(
                possible_boards(&before, dice[0], dice[1])?.contains(&forced),
                "Forced played board is not legal"
            );
        }
        Ok(CheckerInput {
            board: before,
            dice,
            cube,
            forced,
            all_legal,
            top_two,
        })
    }

    /// The analyzer's `checker_play` with the scope's forced boards.
    fn checker_moves(&self, input: &CheckerInput) -> Result<Vec<ScoredMove>> {
        let [d1, d2] = input.dice;
        let force: Vec<Board> = if input.all_legal {
            possible_boards(&input.board, d1, d2)?
        } else {
            input.forced.into_iter().collect()
        };
        Ok(if self.profile.cubeless {
            self.engine
                .checker_play_cubeless(&input.board, d1, d2, self.plies(), &force)?
        } else {
            self.engine
                .checker_play(&input.board, d1, d2, &input.cube, self.plies(), &force)?
        })
    }

    /// `top_two_promote`: rescore two close leading contact plays at 3-ply.
    fn top_two(
        &self,
        input: &CheckerInput,
        moves: Vec<ScoredMove>,
    ) -> Result<(Vec<ScoredMove>, u8)> {
        if moves.len() < 2 || is_race(&input.board) {
            return Ok((moves, 2));
        }
        ensure!(
            moves[..2].iter().all(|m| m.plies == 2),
            "both leading moves must have 2-ply evaluations"
        );
        if moves[0].cubeful_equity - moves[1].cubeful_equity > TOP_TWO_GAP {
            return Ok((moves, 2));
        }
        let pair = [moves[0].board, moves[1].board];
        Ok((
            self.engine
                .score_endpoints(&input.board, &pair, &input.cube, 3)?,
            3,
        ))
    }

    fn checker_output(&self, input: &CheckerInput, moves: Vec<ScoredMove>) -> Result<Value> {
        let (candidates, depth) = if input.top_two {
            self.top_two(input, moves)?
        } else {
            (moves, self.plies())
        };
        let [d1, d2] = input.dice;
        let mut out = Vec::with_capacity(candidates.len());
        for m in &candidates {
            let probabilities = validate_move(m).with_context(|| {
                format!(
                    "Invalid checker evaluation: board={:?}, dice={:?}",
                    input.board, input.dice
                )
            })?;
            if m.plies != depth {
                if !input.all_legal && Some(m.board) != input.forced {
                    continue;
                }
                bail!("NeonGammon returned a forced candidate below the requested depth");
            }
            out.push(json!({
                "board": board(&json!(m.board))?,
                "notation": move_notation(&input.board, &m.board, d1, d2)?,
                "equity": m.cubeful_equity,
                "probabilities": probabilities,
            }));
        }
        ensure!(
            !out.is_empty()
                && input.forced.is_none_or(|forced| candidates
                    .iter()
                    .any(|m| m.board == forced && m.plies == depth)),
            "NeonGammon omitted the played candidate"
        );
        Ok(Value::Array(out))
    }

    fn checker(&self, request: &Value) -> Result<Value> {
        let input = self.checker_input(request)?;
        let moves = self.checker_moves(&input)?;
        self.checker_output(&input, moves)
    }

    fn cube(&self, request: &Value) -> Result<Value> {
        let before = board(&request["board"])?;
        let cube = cube_context(request)?;
        ensure!(
            !self.profile.cubeless,
            "A cubeless NeonGammon profile makes no cube decisions"
        );
        let decision_only = flag(request, "decision_only", "Invalid cube decision scope")?;
        let action = self.engine.cube_action(&before, &cube, self.plies())?;
        let d = action.decision;
        let equities = [d.equity_nd, d.equity_dt, d.equity_dp].map(f64::from);
        if decision_only {
            ensure!(
                equities
                    .iter()
                    .chain(&[f64::from(d.optimal_equity)])
                    .all(|v| v.is_finite()),
                "Invalid cube decision: board={before:?}"
            );
            return Ok(json!({"no_double": equities[0], "take": equities[1], "pass": equities[2]}));
        }
        let probabilities = probabilities(widen(action.probs))?;
        ensure!(
            equities
                .iter()
                .chain(&[f64::from(d.optimal_equity)])
                .all(|v| v.is_finite()),
            "Non-finite cube equity"
        );
        Ok(json!({
            "no_double": equities[0],
            "take": equities[1],
            "pass": equities[2],
            "probabilities": probabilities,
        }))
    }

    fn evaluate_batch(&self, request: &Value) -> Result<Value> {
        let checker = request["operation"] == "checker_batch";
        let action = if checker { "checker" } else { "cube" };
        let rows = request["rows"].as_array();
        ensure!(
            self.batch_active
                && rows.is_some_and(|rows| {
                    (1..=MAX_BATCH_ROWS).contains(&rows.len())
                        && rows.iter().all(|row| row["operation"] == action)
                }),
            "Invalid verified batch rows"
        );
        let rows = rows.expect("checked above");
        if !checker {
            ensure!(
                !self.profile.cubeless && !rows.iter().any(|row| row["decision_only"] == true),
                "Invalid cube evaluation batch"
            );
        }
        // Rows run on the search threads, as the wheel's batched paths
        // thread theirs; each row's values do not depend on it.
        let inputs = rows
            .iter()
            .map(|row| {
                if checker {
                    self.checker_input(row).map(Some)
                } else {
                    board(&row["board"]).and(cube_context(row)).map(|_| None)
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let rows: Vec<(&Value, Option<CheckerInput>)> = rows.iter().zip(inputs).collect();
        self.engine
            .map_on_search_threads(&rows, |(row, input)| match input {
                Some(input) => {
                    let moves = self.checker_moves(input)?;
                    self.checker_output(input, moves)
                }
                None => self.cube(row),
            })
            .into_iter()
            .collect::<Result<Vec<_>>>()
            .map(Value::Array)
    }

    fn opponent(&self, request: &Value) -> Result<Value> {
        let before = board(&request["board"])?;
        let cube = cube_context(request)?;
        let difficulty: Difficulty = request["difficulty"]
            .as_str()
            .context("Invalid opponent policy request")?
            .parse()?;
        let seed = request["seed"].as_u64();
        let full = difficulty == Difficulty::FullStrength;
        let allowed: &[i32] = if full { &[2, 3] } else { &[1] };
        ensure!(
            !self.profile.cubeless && allowed.contains(&self.profile.plies) && seed.is_some(),
            "Invalid opponent policy request"
        );
        let (checker_plies, cube_plies) = if full { (self.plies(), 2) } else { (1, 1) };
        let mut policy = DifficultyPolicy::with_plies(
            difficulty,
            seed.expect("checked above"),
            checker_plies,
            cube_plies,
        )?;
        if request["operation"] == "opponent_checker" {
            let [d1, d2] = dice(request)?;
            let selected = policy.select_checker_move(&self.engine, &before, d1, d2, &cube)?;
            return Ok(json!(board(&json!(selected))?));
        }
        let decision = policy.cube_decision(&self.engine, &before, &cube)?;
        Ok(json!({"should_double": decision.should_double, "should_take": decision.should_take}))
    }

    fn resignation(&self, request: &Value) -> Result<Value> {
        let before = board(&request["board"])?;
        let cube = cube_context(request)?;
        let level = request["level"]
            .as_i64()
            .filter(|level| (1..=3).contains(level))
            .context("Invalid resignation level")?;
        let dice: [i32; 2] =
            serde_json::from_value(request["dice"].clone()).context("Invalid dice")?;
        let continuation = if dice[0] != 0 && dice[1] != 0 {
            let input = CheckerInput {
                board: before,
                dice,
                cube,
                forced: None,
                all_legal: false,
                top_two: false,
            };
            self.checker_moves(&input)?
                .first()
                .context("NeonGammon returned no checker candidates")?
                .cubeful_equity
        } else {
            // Only the no-double equity matters.
            f64::from(
                self.engine
                    .cube_action(&before, &cube, self.plies())?
                    .decision
                    .equity_nd,
            )
        };
        // The offered single, gammon or backgammon as a finished game; gammon
        // checkers stand on point 7, outside the bearoff database.
        let mut terminal: Board = [0; 26];
        terminal[match level {
            3 => 25,
            2 => 7,
            _ => 6,
        }] = if level == 1 { 1 } else { 15 };
        // `post_move_analytics` keeps its default beaver flag.
        let offered = self.engine.post_move(
            &terminal,
            &CubeContext {
                beaver: true,
                ..cube
            },
            self.plies(),
        )?;
        probabilities(widen(offered.probs))?;
        ensure!(
            offered.cubeful_equity.is_finite() && offered.cubeless_equity.is_finite(),
            "Non-finite cubeful_equity"
        );
        ensure!(
            continuation.is_finite(),
            "Invalid resignation continuation equity"
        );
        Ok(json!({
            "accept": offered.cubeful_equity <= continuation + 1e-9,
            "continuation": continuation,
            "offered": offered.cubeful_equity,
        }))
    }

    fn rollout(
        &self,
        request: &Value,
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<Value> {
        let checker = request["operation"] == "rollout_checker";
        let settings = &crate::configuration::OPTIONS["position_rollouts"]
            [if checker { "checker" } else { "cube" }];
        let int = |key: &str| request[key].as_i64();
        let trials = int("trials");
        let depth = int("truncation_plies");
        let seed = int("seed");
        let plies = int("decision_plies");
        let bearoff = request["bearoff_db"].as_bool();
        let (Some(trials), Some(depth), Some(seed), Some(plies), Some(bearoff)) =
            (trials, depth, seed, plies, bearoff)
        else {
            bail!("Invalid fixed rollout settings");
        };
        ensure!(
            settings["decision_plies"]
                .as_i64()
                .is_some_and(|max| (1..=max).contains(&plies))
                && settings["max_trials"]
                    .as_i64()
                    .is_some_and(|max| (36..=max).contains(&trials))
                && (0..=24).contains(&depth)
                && (0..=2_147_483_647).contains(&seed),
            "Invalid fixed rollout settings"
        );
        let cubeful = request
            .get("cube_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let engine = if bearoff { &self.engine } else { &self.plain };
        let config = RolloutConfig {
            trials: trials as usize,
            truncation_depth: depth as usize,
            decision_ply: plies as u8,
            truncation_ply: plies as u8,
            late_ply: plies as u8,
            cubeful_trial_moves: cubeful,
            seed: seed as u32,
            threads: self.profile.threads as usize,
            ..RolloutConfig::default()
        };
        let mut cube = cube_context(request)?;
        // With doubling disabled the cap is inert.
        cube.beaver = request
            .get("beaver")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        cube.max_cube_value = if cubeful {
            request["max_cube_value"]
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .context("Invalid rollout cube cap")?
        } else {
            0
        };
        let may_beaver = cubeful
            && cube.beaver
            && cube.match_info.away1 == 0
            && (cube.max_cube_value == 0 || 4 * cube.cube_value <= cube.max_cube_value);
        let before = board(&request["board"])?;
        let terminal = checker && !before[1..].iter().any(|&x| x > 0);

        // Progress at most every 0.4 s, and always on completion.
        let last = AtomicUsize::new(0);
        let emitted = Mutex::new(None::<Instant>);
        let unexpected = AtomicBool::new(false);
        let total = trials as usize;
        let callback = |done: usize, reported: usize| {
            if reported != total || done > reported {
                unexpected.store(true, Ordering::Relaxed);
                return;
            }
            let previous = last.fetch_max(done, Ordering::Relaxed);
            let mut emitted = emitted.lock().unwrap_or_else(|e| e.into_inner());
            let due = emitted.is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL);
            if done > previous && (due || done == total) {
                progress(done as u64, total as u64);
                *emitted = Some(Instant::now());
            }
        };
        let control = RolloutControl {
            progress: Some(&callback),
            cancel: Some(cancel),
        };
        let (equities, errors, probs) = if checker {
            let r =
                engine.rollout_post_move(&before, cubeful.then_some(&cube), &config, &control)?;
            if cubeful {
                (vec![r.cubeful_equity], vec![r.cubeful_se], r.probs)
            } else {
                (vec![r.cubeless_equity], vec![Some(r.cubeless_se)], r.probs)
            }
        } else {
            let r = engine.rollout_cube_action(&before, &cube, &config, &control)?;
            let d = r.decision;
            let mut equities = vec![
                f64::from(d.equity_nd),
                f64::from(d.equity_dt),
                f64::from(d.equity_dp),
            ];
            let mut errors = vec![Some(r.nd_se), Some(r.dt_se), None];
            if d.is_beaver {
                ensure!(
                    may_beaver
                        && cube.owner != CubeOwner::Opponent
                        && d.equity_dt < d.equity_dt_unbeavered,
                    "Unexpected NeonGammon beaver context"
                );
                equities[1] = f64::from(d.equity_dt_unbeavered);
                equities.push(f64::from(d.equity_dt));
                errors[1] = Some(r.dt_unbeavered_se);
                errors.push(Some(r.dt_se));
            }
            (equities, errors, r.probs)
        };
        ensure!(
            !unexpected.load(Ordering::Relaxed),
            "Unexpected NeonGammon rollout trial count"
        );
        let last = last.into_inner();
        ensure!(
            last == total || (terminal && last == 0),
            "NeonGammon did not complete the requested rollout"
        );
        ensure!(
            equities.iter().all(|x| x.is_finite())
                && errors.iter().flatten().all(|x| x.is_finite() && *x >= 0.0),
            "Invalid rollout equity or standard error"
        );
        Ok(json!({
            "equities": equities,
            "errors": errors,
            "trials": last,
            "probabilities": probabilities(widen(probs))?,
        }))
    }

    /// Which rollouts report a standard error, from short real rollouts.
    fn probe_rollouts(&self) -> Value {
        let never = AtomicBool::new(false);
        let mut capabilities = serde_json::Map::new();
        for subject in ["checker", "cube"] {
            let settings = &crate::configuration::OPTIONS["position_rollouts"][subject];
            let board = if subject == "checker" {
                possible_boards(&STARTING_BOARD, 3, 1)
                    .ok()
                    .map(|moves| moves[0])
            } else {
                Some(STARTING_BOARD)
            };
            let request = json!({
                "operation": format!("rollout_{subject}"),
                "board": board,
                "trials": 36, "truncation_plies": 2, "seed": 17, "max_cube_value": 1024,
                "decision_plies": settings["decision_plies"],
                "bearoff_db": settings["bearoff_db"],
                "context": {"away1": 5, "away2": 3, "is_crawford": false, "jacoby": false,
                            "cube_value": 1, "cube_owner": "centered"},
            });
            let supported = self
                .rollout(&request, &|_, _| {}, &never)
                .is_ok_and(|output| !output["errors"][0].is_null());
            capabilities.insert(subject.into(), json!(supported));
        }
        Value::Object(capabilities)
    }
}

/// The retired worker's `validate_result` for a checker candidate.
fn validate_move(m: &ScoredMove) -> Result<Vec<f64>> {
    let probabilities = probabilities(m.probs)?;
    for (name, value) in [
        ("equity", m.cubeful_equity),
        ("cubeless_equity", m.cubeless_equity),
        ("equity_diff", m.equity_diff),
    ] {
        ensure!(value.is_finite(), "Non-finite {name}");
    }
    Ok(probabilities)
}
