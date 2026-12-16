//! NeonGammon in process: the Rust port of release 5.0.0
//! (`neongammon-engine`) answering typed worker requests from `process.rs` for
//! the engine `neongammon`.
//!
//! The networks and the bearoff database are loaded once from the bundled
//! assets and verified against the pinned digests; they stay in memory, so
//! there are no installation files to watch between requests.

use super::neongammon::{
    CheckerScope, CubeScope, NeonGammonCheckerCandidate, NeonGammonCubeDecision,
    NeonGammonCubeEvaluation, NeonGammonDifficulty, NeonGammonOpponentCube,
    NeonGammonRolloutRequest, NeonGammonSnapshot, RolloutEvaluation,
};
use super::process::{
    CheckerRequest, CubeRequest, Identity, OpponentCheckerRequest, OpponentCubeRequest, Request,
    ResignationRequest, ResignationResponse, Response,
};
use super::{EngineCost, context};
use anyhow::{Context as _, Result, bail, ensure};
use neongammon_engine::board::{Board, STARTING_BOARD, is_race};
use neongammon_engine::cube::CubeOwner;
use neongammon_engine::moves::possible_boards;
use neongammon_engine::nn::nested_probs;
use neongammon_engine::{
    Assets, CubeContext, Difficulty, DifficultyPolicy, Engine, MatchInfo, RolloutConfig,
    RolloutControl, ScoredMove, SnakeCheckpoint, move_notation,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The NeonGammon release the port reproduces.
pub(crate) const PACKAGE_VERSION: &str = "5.0.0";

/// The version identifies the playing policy. Variants with identical weights
/// share the asset cache and fingerprint.
pub(super) struct Stage12 {
    pub name: &'static str,
    pub version: &'static str,
    checkpoint: Option<SnakeCheckpoint>,
    review: bool,
}

const CASH_VERSION: &str = "5.0.0+stage12.6.cash";

pub(super) const STAGE12_MODELS: [Stage12; 11] = [
    Stage12 {
        name: "stage12-cash",
        version: CASH_VERSION,
        checkpoint: None,
        review: false,
    },
    Stage12 {
        name: "stage12",
        version: "5.0.0+stage12.1",
        checkpoint: None,
        review: false,
    },
    Stage12 {
        name: "stage12-check",
        version: "5.0.0+stage12.1.check",
        checkpoint: None,
        review: true,
    },
    Stage12 {
        name: "stage12-snake-v2",
        version: "5.0.0+stage12.2",
        checkpoint: Some(SnakeCheckpoint::V2),
        review: false,
    },
    Stage12 {
        name: "stage12-snake-v2-check",
        version: "5.0.0+stage12.2.check",
        checkpoint: Some(SnakeCheckpoint::V2),
        review: true,
    },
    Stage12 {
        name: "stage12-snake-v3",
        version: "5.0.0+stage12.3",
        checkpoint: Some(SnakeCheckpoint::V3),
        review: false,
    },
    Stage12 {
        name: "stage12-snake-v3-check",
        version: "5.0.0+stage12.3.check",
        checkpoint: Some(SnakeCheckpoint::V3),
        review: true,
    },
    Stage12 {
        name: "stage12-snake-v4",
        version: "5.0.0+stage12.4",
        checkpoint: Some(SnakeCheckpoint::V4),
        review: false,
    },
    Stage12 {
        name: "stage12-snake-v4-check",
        version: "5.0.0+stage12.4.check",
        checkpoint: Some(SnakeCheckpoint::V4),
        review: true,
    },
    Stage12 {
        name: "stage12-snake-v5",
        version: "5.0.0+stage12.5",
        checkpoint: Some(SnakeCheckpoint::V5),
        review: false,
    },
    Stage12 {
        name: "stage12-snake-v5-check",
        version: "5.0.0+stage12.5.check",
        checkpoint: Some(SnakeCheckpoint::V5),
        review: true,
    },
];

impl Stage12 {
    pub(super) fn by_version(version: &str) -> Option<&'static Self> {
        STAGE12_MODELS.iter().find(|m| m.version == version)
    }

    pub(super) fn fingerprint(&self) -> &'static str {
        static BASE: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(Assets::stage12_fingerprint);
        static V2: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| Assets::stage12_snake_fingerprint(SnakeCheckpoint::V2));
        static V3: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| Assets::stage12_snake_fingerprint(SnakeCheckpoint::V3));
        static V4: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| Assets::stage12_snake_fingerprint(SnakeCheckpoint::V4));
        static V5: std::sync::LazyLock<String> =
            std::sync::LazyLock::new(|| Assets::stage12_snake_fingerprint(SnakeCheckpoint::V5));
        match self.checkpoint {
            None => &BASE,
            Some(SnakeCheckpoint::V2) => &V2,
            Some(SnakeCheckpoint::V3) => &V3,
            Some(SnakeCheckpoint::V4) => &V4,
            Some(SnakeCheckpoint::V5) => &V5,
        }
    }
}

/// Overrides where the assets are found.
pub(crate) const ASSETS_ENV: &str = "NEONDOJO_NEONGAMMON_ASSETS";
/// The assets inside `NeonDojo.app/Contents/Resources`.
const BUNDLED_ASSETS: &str = "neongammon";
/// The extracted 5.0.0 assets in a development checkout.
const CHECKOUT_ASSETS: &[&str] = &["local-data/neongammon-5.0.0/assets"];
const TOP_TWO_GAP: f64 = 0.010;
const PROBABILITY_EPSILON: f64 = 1e-7;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(400);
const MAX_BATCH_ROWS: usize = 64;

/// Where the assets are: the override, the app bundle, then a checkout's
/// extracted NeonGammon assets in debug builds and unit tests only.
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
    // A missing bundle must also fail on the Mac that built it.
    if !cfg!(any(debug_assertions, test)) {
        return bundled;
    }
    bundled.or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .flat_map(|dir| CHECKOUT_ASSETS.iter().map(move |rel| dir.join(rel)))
            .find(|dir| dir.is_dir())
    })
}

static ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);
static STAGE12_ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);
static SNAKE_V2_ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);
static SNAKE_V3_ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);
static SNAKE_V4_ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);
static SNAKE_V5_ASSETS: Mutex<Option<Arc<Assets>>> = Mutex::new(None);

/// The verified assets, loaded on first use. A failed load is not kept, so
/// installing the assets later needs no restart.
pub(crate) fn assets() -> Result<Arc<Assets>> {
    assets_for(PACKAGE_VERSION)
}

fn assets_for(version: &str) -> Result<Arc<Assets>> {
    let model = Stage12::by_version(version);
    let cache = match model {
        Some(m) => match m.checkpoint {
            None => &STAGE12_ASSETS,
            Some(SnakeCheckpoint::V2) => &SNAKE_V2_ASSETS,
            Some(SnakeCheckpoint::V3) => &SNAKE_V3_ASSETS,
            Some(SnakeCheckpoint::V4) => &SNAKE_V4_ASSETS,
            Some(SnakeCheckpoint::V5) => &SNAKE_V5_ASSETS,
        },
        None if version == PACKAGE_VERSION => &ASSETS,
        None => bail!("Unsupported NeonGammon version {version}"),
    };
    let mut cached = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(assets) = cached.as_ref() {
        return Ok(assets.clone());
    }
    let dir = assets_dir().context(
        "NeonGammon assets are missing; rebuild the app or set NEONDOJO_NEONGAMMON_ASSETS",
    )?;
    let loaded = if let Some(model) = model {
        let home = super::puretd_home().context("Stage 12 requires the bundled PureTD assets")?;
        if let Some(checkpoint) = model.checkpoint {
            let variable = match checkpoint {
                SnakeCheckpoint::V2 => "NEONDOJO_SNAKE_V2_WEIGHTS",
                SnakeCheckpoint::V3 => "NEONDOJO_SNAKE_V3_WEIGHTS",
                SnakeCheckpoint::V4 => "NEONDOJO_SNAKE_V4_WEIGHTS",
                SnakeCheckpoint::V5 => "NEONDOJO_SNAKE_V5_WEIGHTS",
            };
            let weights = std::env::var_os(variable)
                .with_context(|| format!("Set {variable} to the pinned Snake checkpoint"))?;
            Assets::load_stage12_snake(&dir, &home, checkpoint, Path::new(&weights))
        } else {
            Assets::load_stage12(&dir, &home)
        }
    } else {
        Assets::load(&dir)
    };
    let assets = Arc::new(loaded.with_context(|| {
        format!(
            "Cannot load NeonGammon {version} assets from {}",
            dir.display()
        )
    })?);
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

/// Five values within float32 rounding of `[0, 1]`, clamped, nested and widened
/// to six. The engine reports raw network values; NeonGammon caps gammons by
/// wins and backgammons by gammons, which a bearing-off position with a tiny
/// loss chance needs.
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

fn validate_board(board: &Board) -> Result<()> {
    ensure!(
        board.iter().all(|x| x.abs() <= 15),
        "Invalid NeonGammon board"
    );
    ensure!(
        board[0] >= 0 && board[25] >= 0,
        "NeonGammon bars must be nonnegative"
    );
    let mover = board[25] + board[1..25].iter().map(|&x| x.max(0)).sum::<i32>();
    let opponent = board[0] + board[1..25].iter().map(|&x| (-x).max(0)).sum::<i32>();
    ensure!(mover <= 15 && opponent <= 15, "Too many checkers");
    Ok(())
}

fn validate_dice(dice: [i32; 2]) -> Result<[i32; 2]> {
    ensure!(dice.iter().all(|d| (1..=6).contains(d)), "Invalid dice");
    Ok(dice)
}

fn cube_context(ctx: &context::Context) -> Result<CubeContext> {
    context::ensure_supported_away(ctx.away1, ctx.away2)?;
    Ok(CubeContext {
        cube_value: ctx.cube_value,
        owner: ctx.cube_owner,
        match_info: MatchInfo::new(ctx.away1, ctx.away2, ctx.is_crawford)?,
        jacoby: ctx.jacoby,
        beaver: ctx.beaver,
        max_cube_value: ctx.max_cube_value,
    })
}

// This is an offer policy at the root, never a change to a search leaf or a response.
// Only the unturned, direct Jacoby leaf has the +1 bound used by the frozen study.
fn centered_cash(
    profile: &NeonGammonSnapshot,
    request: &CubeRequest,
    cube: &CubeContext,
    d: &neongammon_engine::CubeDecision,
) -> Option<crate::match_analysis::JacobyCash> {
    let centered = CubeContext {
        beaver: false,
        ..Default::default()
    };
    if profile.package_version != CASH_VERSION
        || profile.plies != 1
        || request.context.pending_double
        || *cube != centered
        || d.should_double
        || d.should_take
        || d.equity_dt <= d.equity_dp
        || d.equity_nd < d.equity_dp
        || !d.equity_nd.is_finite()
        || request.board == STARTING_BOARD
        || neongammon_engine::board::check_game_over(&request.board)
            != neongammon_engine::GameResult::NotOver
        || !(1..=16).contains(
            &neongammon_engine::routing::RoutingManifest::stage11_phased().select(&request.board),
        )
    {
        return None;
    }
    Some(crate::match_analysis::JacobyCash {
        raw_no_double: f64::from(d.equity_nd),
        double_take: f64::from(d.equity_dt),
    })
}

#[cfg(test)]
mod cash_strength;
#[cfg(test)]
mod cash_tests;

fn engine_difficulty(difficulty: NeonGammonDifficulty) -> Difficulty {
    match difficulty {
        NeonGammonDifficulty::Beginner => Difficulty::Beginner,
        NeonGammonDifficulty::Casual => Difficulty::Casual,
        NeonGammonDifficulty::Intermediate => Difficulty::Intermediate,
        NeonGammonDifficulty::FullStrength => Difficulty::FullStrength,
    }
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
    profile: NeonGammonSnapshot,
    fingerprint: String,
    /// The analyzer's networks with the bearoff database, searching on the
    /// profile's threads (the CPU seats each exchange reserves).
    engine: Engine,
    /// The networks alone, for rollouts without the database.
    plain: Engine,
    batch_active: bool,
}

impl Runtime {
    /// Verify the profile and assets, then evaluate the opening 31 at the
    /// profile's depth.
    pub(super) fn initialize(profile: &NeonGammonSnapshot) -> Result<(Self, Identity)> {
        ensure!(
            (1..=4).contains(&profile.plies) && profile.threads >= 2,
            "Unsupported NeonGammon depth or thread count"
        );
        let assets = assets_for(&profile.package_version)?;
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

    fn identity(&self) -> Identity {
        Identity {
            package_version: self.profile.package_version.clone(),
            artifact_fingerprint: self.fingerprint.clone(),
        }
    }

    fn plies(&self) -> u8 {
        self.profile.plies as u8
    }

    /// Execute one typed request, returning the response and measured CPU/wall cost.
    pub(super) fn dispatch(
        &mut self,
        request: &Request,
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<(Response, Option<EngineCost>)> {
        match request {
            Request::BeginBatch | Request::EndBatch => {
                let begin = matches!(request, Request::BeginBatch);
                ensure!(
                    begin != self.batch_active,
                    if self.batch_active {
                        "Integrity batch already active"
                    } else {
                        "No active integrity batch"
                    }
                );
                self.batch_active = begin;
                return Ok((Response::Identity(self.identity()), None));
            }
            _ if self.batch_active => {
                ensure!(
                    matches!(
                        request,
                        Request::Checker(_)
                            | Request::Cube(_)
                            | Request::CheckerBatch(_)
                            | Request::CubeBatch(_)
                    ),
                    "Unsupported integrity batch operation"
                );
            }
            _ => {}
        }
        let (cpu, wall) = (process_cpu_us(), Instant::now());
        let response = match request {
            Request::Identity => Response::Identity(self.identity()),
            Request::Checker(req) => Response::Checker(self.checker(req)?),
            Request::CheckerBatch(rows) => Response::CheckerBatch(self.checker_batch(rows)?),
            Request::Cube(req) => self.cube(req)?,
            Request::CubeBatch(rows) => Response::CubeBatch(self.cube_batch(rows)?),
            Request::OpponentChecker(req) => Response::OpponentChecker(self.opponent_checker(req)?),
            Request::OpponentCube(req) => Response::OpponentCube(self.opponent_cube(req)?),
            Request::Resignation(req) => Response::Resignation(self.resignation(req)?),
            Request::Rollout(req) => Response::Rollout(self.rollout(req, progress, cancel)?),
            Request::BeginBatch | Request::EndBatch => unreachable!("handled above"),
        };
        let cost = EngineCost {
            cpu_us: process_cpu_us().saturating_sub(cpu),
            wall_us: u64::try_from(wall.elapsed().as_micros()).unwrap_or(u64::MAX),
        };
        Ok((response, Some(cost)))
    }

    fn checker_input(&self, request: &CheckerRequest) -> Result<CheckerInput> {
        validate_board(&request.board)?;
        let dice = validate_dice(request.dice)?;
        let cube = cube_context(&request.context)?;
        let (forced, all_legal, top_two) = match request.scope {
            CheckerScope::Searched => (None, false, false),
            CheckerScope::Played(board) => {
                validate_board(&board)?;
                (Some(board), false, false)
            }
            CheckerScope::AllLegal => (None, true, false),
            CheckerScope::BotTopTwo => (None, false, true),
        };
        ensure!(
            !(top_two && (self.profile.cubeless || self.profile.plies != 2)),
            "Invalid checker candidate scope"
        );
        if let Some(forced) = forced {
            ensure!(
                possible_boards(&request.board, dice[0], dice[1])?.contains(&forced),
                "Forced played board is not legal"
            );
        }
        Ok(CheckerInput {
            board: request.board,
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

    fn checker_output(
        &self,
        input: &CheckerInput,
        moves: Vec<ScoredMove>,
    ) -> Result<Vec<NeonGammonCheckerCandidate>> {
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
            validate_board(&m.board)?;
            out.push(NeonGammonCheckerCandidate {
                board: m.board,
                notation: move_notation(&input.board, &m.board, d1, d2)?,
                equity: m.cubeful_equity,
                probabilities,
            });
        }
        ensure!(
            !out.is_empty()
                && input.forced.is_none_or(|forced| candidates
                    .iter()
                    .any(|m| m.board == forced && m.plies == depth)),
            "NeonGammon omitted the played candidate"
        );
        Ok(out)
    }

    fn checker(&self, request: &CheckerRequest) -> Result<Vec<NeonGammonCheckerCandidate>> {
        let input = self.checker_input(request)?;
        let moves = self.checker_moves(&input)?;
        self.checker_output(&input, moves)
    }

    // Only the offer in actual play can be vetoed. Fixed-depth analysis,
    // take/drop and resignation valuations keep their requested search.
    fn reviewed_offer(
        &self,
        board: &Board,
        ctx: &context::Context,
        cube: &CubeContext,
        decision: neongammon_engine::CubeDecision,
    ) -> Result<neongammon_engine::CubeDecision> {
        if !ctx.pending_double
            && Stage12::by_version(&self.profile.package_version).is_some_and(|m| m.review)
            && let Some(check) =
                self.engine
                    .review_snake_double(board, cube, decision.should_double)?
        {
            return Ok(check.decision);
        }
        Ok(decision)
    }

    fn cube(&self, request: &CubeRequest) -> Result<Response> {
        validate_board(&request.board)?;
        let cube = cube_context(&request.context)?;
        ensure!(
            !self.profile.cubeless,
            "A cubeless NeonGammon profile makes no cube decisions"
        );
        let action = self
            .engine
            .cube_action(&request.board, &cube, self.plies())?;
        let d = if matches!(request.scope, CubeScope::Decision) && self.plies() == 2 {
            self.reviewed_offer(&request.board, &request.context, &cube, action.decision)?
        } else {
            action.decision
        };
        let jacoby_cash = centered_cash(&self.profile, request, &cube, &d);
        let nd = if jacoby_cash.is_some() {
            d.equity_dp
        } else {
            d.equity_nd
        };
        let equities = [nd, d.equity_dt, d.equity_dp].map(f64::from);
        if matches!(request.scope, CubeScope::Decision) {
            ensure!(
                equities
                    .iter()
                    .chain(&[f64::from(d.optimal_equity)])
                    .all(|v| v.is_finite()),
                "Invalid cube decision: board={:?}",
                request.board
            );
            return Ok(Response::CubeDecision(NeonGammonCubeDecision {
                jacoby_cash,
                no_double: equities[0],
                take: equities[1],
                pass: equities[2],
            }));
        }
        let probabilities = probabilities(widen(action.probs))?;
        ensure!(
            equities
                .iter()
                .chain(&[f64::from(d.optimal_equity)])
                .all(|v| v.is_finite()),
            "Non-finite cube equity"
        );
        Ok(Response::CubeEvaluation(NeonGammonCubeEvaluation {
            jacoby_cash,
            no_double: equities[0],
            take: equities[1],
            pass: equities[2],
            probabilities,
        }))
    }

    fn checker_batch(
        &self,
        rows: &[CheckerRequest],
    ) -> Result<Vec<Vec<NeonGammonCheckerCandidate>>> {
        ensure!(
            self.batch_active && (1..=MAX_BATCH_ROWS).contains(&rows.len()),
            "Invalid verified batch rows"
        );
        let inputs = rows
            .iter()
            .map(|row| self.checker_input(row))
            .collect::<Result<Vec<_>>>()?;
        self.engine
            .map_on_search_threads(&inputs, |input| {
                let moves = self.checker_moves(input)?;
                self.checker_output(input, moves)
            })
            .into_iter()
            .collect()
    }

    fn cube_batch(&self, rows: &[CubeRequest]) -> Result<Vec<NeonGammonCubeEvaluation>> {
        ensure!(
            self.batch_active && (1..=MAX_BATCH_ROWS).contains(&rows.len()),
            "Invalid verified batch rows"
        );
        ensure!(
            !self.profile.cubeless
                && rows
                    .iter()
                    .all(|row| matches!(row.scope, CubeScope::Evaluation)),
            "Invalid cube evaluation batch"
        );
        for row in rows {
            validate_board(&row.board)?;
            cube_context(&row.context)?;
        }
        self.engine
            .map_on_search_threads(rows, |row| match self.cube(row)? {
                Response::CubeEvaluation(eval) => Ok(eval),
                _ => bail!("Invalid cube evaluation batch"),
            })
            .into_iter()
            .collect()
    }

    fn opponent_policy(
        &self,
        difficulty: NeonGammonDifficulty,
        seed: u64,
    ) -> Result<DifficultyPolicy> {
        let difficulty = engine_difficulty(difficulty);
        let full = difficulty == Difficulty::FullStrength;
        let allowed: &[i32] = if full { &[2, 3] } else { &[1] };
        ensure!(
            !self.profile.cubeless && allowed.contains(&self.profile.plies),
            "Invalid opponent policy request"
        );
        let (checker_plies, cube_plies) = if full { (self.plies(), 2) } else { (1, 1) };
        DifficultyPolicy::with_plies(difficulty, seed, checker_plies, cube_plies)
            .map_err(Into::into)
    }

    fn opponent_checker(&self, request: &OpponentCheckerRequest) -> Result<Board> {
        validate_board(&request.board)?;
        let [d1, d2] = validate_dice(request.dice)?;
        let cube = cube_context(&request.context)?;
        let mut policy = self.opponent_policy(request.difficulty, request.seed)?;
        let selected = policy.select_checker_move(&self.engine, &request.board, d1, d2, &cube)?;
        validate_board(&selected)?;
        Ok(selected)
    }

    fn opponent_cube(&self, request: &OpponentCubeRequest) -> Result<NeonGammonOpponentCube> {
        validate_board(&request.board)?;
        let cube = cube_context(&request.context)?;
        let mut policy = self.opponent_policy(request.difficulty, request.seed)?;
        let decision = policy.cube_decision(&self.engine, &request.board, &cube)?;
        let offer = if request.difficulty == NeonGammonDifficulty::FullStrength {
            self.reviewed_offer(&request.board, &request.context, &cube, decision)?
        } else {
            decision
        };
        Ok(NeonGammonOpponentCube {
            should_double: offer.should_double,
            should_take: decision.should_take,
        })
    }

    fn resignation(&self, request: &ResignationRequest) -> Result<ResignationResponse> {
        validate_board(&request.board)?;
        let cube = cube_context(&request.context)?;
        ensure!(
            (1..=3).contains(&request.level),
            "Invalid resignation level"
        );
        let continuation = if request.dice[0] != 0 && request.dice[1] != 0 {
            let input = CheckerInput {
                board: request.board,
                dice: validate_dice(request.dice)?,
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
                    .cube_action(&request.board, &cube, self.plies())?
                    .decision
                    .equity_nd,
            )
        };
        // The offered single, gammon or backgammon as a finished game; gammon
        // checkers stand on point 7, outside the bearoff database.
        let mut terminal: Board = [0; 26];
        terminal[match request.level {
            3 => 25,
            2 => 7,
            _ => 6,
        }] = if request.level == 1 { 1 } else { 15 };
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
        Ok(ResignationResponse {
            accept: offered.cubeful_equity <= continuation + 1e-9,
            continuation,
            offered: offered.cubeful_equity,
        })
    }

    fn rollout(
        &self,
        request: &NeonGammonRolloutRequest,
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &AtomicBool,
    ) -> Result<RolloutEvaluation> {
        let settings = &crate::configuration::OPTIONS["position_rollouts"]
            [if request.checker { "checker" } else { "cube" }];
        let trials = i64::from(request.trials);
        let depth = i64::from(request.truncation_plies);
        let seed = i64::from(request.seed);
        let plies = i64::from(request.decision_plies);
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
        let cubeful = request.cube_enabled;
        let engine = if request.bearoff_db {
            &self.engine
        } else {
            &self.plain
        };
        let config = RolloutConfig {
            trials: request.trials as usize,
            truncation_depth: request.truncation_plies as usize,
            decision_ply: request.decision_plies as u8,
            truncation_ply: request.decision_plies as u8,
            late_ply: request.decision_plies as u8,
            cubeful_trial_moves: cubeful,
            seed: request.seed,
            threads: self.profile.threads as usize,
            ..RolloutConfig::default()
        };
        let mut cube = cube_context(&request.context)?;
        // With doubling disabled the cap is inert.
        cube.beaver = request.beaver;
        cube.max_cube_value = if cubeful { request.max_cube_value } else { 0 };
        let may_beaver = cubeful
            && cube.beaver
            && cube.match_info.away1 == 0
            && (cube.max_cube_value == 0 || 4 * cube.cube_value <= cube.max_cube_value);
        validate_board(&request.board)?;
        let terminal = request.checker && !request.board[1..].iter().any(|&x| x > 0);

        // Progress at most every 0.4 s, and always on completion.
        let last = AtomicUsize::new(0);
        let emitted = Mutex::new(None::<Instant>);
        let unexpected = AtomicBool::new(false);
        let total = request.trials as usize;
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
        let (equities, errors, probs) = if request.checker {
            let r = engine.rollout_post_move(
                &request.board,
                cubeful.then_some(&cube),
                &config,
                &control,
            )?;
            if cubeful {
                (vec![r.cubeful_equity], vec![r.cubeful_se], r.probs)
            } else {
                (vec![r.cubeless_equity], vec![Some(r.cubeless_se)], r.probs)
            }
        } else {
            let r = engine.rollout_cube_action(&request.board, &cube, &config, &control)?;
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
        Ok(RolloutEvaluation {
            trials: u32::try_from(last)?,
            equities,
            errors,
            probabilities: probabilities(widen(probs))?,
        })
    }
}

/// Validate a scored checker candidate from the engine.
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
