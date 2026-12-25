//! PureTD: Apple Silicon native Rust analysis engine (`puretd-search` +
//! `puretd-nn`), run in process on format-2 BGNV weight exports and BGBO
//! bearoff tables.
//!
//! Ply numbering is converted only at the `puretd-search` boundary:
//! NeonDojo `1-ply` = PureTD `0-ply` (static net), `2-ply` = PureTD `1-ply`,
//! `3-ply` = PureTD `2-ply`, and `4-ply` = PureTD `3-ply` cube analysis
//! (`AnalysisPreset::Analysis3PlyCube`) with checker plays capped at `3-ply`
//! (PureTD `2-ply`, `AnalysisPreset::Analysis2Ply`).
//!
//! Money games with the cube use PureTD's cubeful money network
//! (`cubeful_money_768_768_512_256_256.bin`) for equity and `cubeless_prob5` for
//! the 6-element outcome probabilities. Match play and cubeless games use
//! `cubeless_prob5_768_768_512_256_256.bin` with Kazaross-XG2 MET + Janowski.
//! Both share one read-only `mmap` of `bg_bearoff_c.bin`.
//!
//! A saved [`PureTdSnapshot`] pins the asset directory and a SHA-256 over the
//! weight and bearoff files; a job whose files changed fails instead of
//! silently evaluating with different weights.

use super::asset_cache::LoadCache;
use super::in_process::{Backend, Cube, CubeChoice, InProcessEngine, LegalPlay, Scored, Stake};
use super::{PairedRolloutLine, PairedRolloutLines};
use crate::engine::{Candidate, CubeEquities};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use puretd_search::{
    AnalysisPreset, BearoffLookup, BearoffStore, CancelToken, CandidateRolloutStats, CubeLevels,
    CubeOwner, CubeState, Engine, EngineMode, MatchContext, MatchCubeOwner, MatchEquityTable,
    RolloutConfig, SearchConfig, SearchError, default_all_core_threads,
};
use puretd_sys::{BAR_SENTINEL, BoardState, MAX_PLAYS, OFF_SENTINEL, Play, get_legal_plays};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// Overrides where PureTD's BGNV weights and bearoff tables are found.
pub(crate) const HOME_ENV: &str = "NEONDOJO_PURETD_HOME";
/// Bundled directory name under `NeonDojo.app/Contents/Resources`.
const BUNDLED_ASSETS: &str = "puretd";
/// Checkout-local asset directory inside the NeonDojo repo.
#[cfg(any(debug_assertions, test))]
const CHECKOUT_ASSETS: &str = "local-data/puretd";
/// Sibling PureTD repository export directory (for local development).
#[cfg(any(debug_assertions, test))]
const SIBLING_EXPORTS: &str = "puretd/local-exports";

const CUBEFUL_MODEL_FILE: &str = "cubeful_money_768_768_512_256_256.bin";
const PROB5_MODEL_FILE: &str = "cubeless_prob5_768_768_512_256_256.bin";
const BEAROFF_FILE: &str = "bg_bearoff_c.bin";

/// PureTD package version pinned in the workspace lockfile and recorded in new snapshots.
pub(crate) const ENGINE_VERSION: &str = "0.1.8";
const DEFAULT_CACHE_MB: usize = 32;
const MAX_AWAY: i32 = 25;

/// Ordered list of files PureTD reads from its home directory.
fn data_files(home: &Path) -> [PathBuf; 3] {
    [
        home.join(CUBEFUL_MODEL_FILE),
        home.join(PROB5_MODEL_FILE),
        home.join(BEAROFF_FILE),
    ]
}

fn has_all_files(dir: &Path) -> bool {
    data_files(dir).iter().all(|path| path.is_file())
}

/// Locate the PureTD weights and bearoff directory:
/// 1. `NEONDOJO_PURETD_HOME` env override,
/// 2. `NeonDojo.app/Contents/Resources/puretd`,
/// 3. in debug builds and tests only, the checkout's own assets.
///
/// `tools/package_macos_app.sh` copies the files into the bundle, and
/// `tools/check_release_bundle.sh` refuses a release without them.
pub(crate) fn puretd_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(HOME_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let bundled = std::env::current_exe().ok().and_then(|exe| {
        let resources = exe
            .parent()?
            .parent()?
            .join("Resources")
            .join(BUNDLED_ASSETS);
        has_all_files(&resources).then_some(resources)
    });
    bundled.or_else(checkout_home)
}

/// A release build looks no further than its bundle. The checkout paths are
/// those of the Mac that compiled it, and PureTD's training rewrites the
/// export directory, so an installed app would change its answers with it.
#[cfg(not(any(debug_assertions, test)))]
fn checkout_home() -> Option<PathBuf> {
    None
}

/// The assets of the checkout this build was compiled in:
/// `<repo>/local-data/puretd`, then a sibling `../puretd/local-exports`.
#[cfg(any(debug_assertions, test))]
fn checkout_home() -> Option<PathBuf> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Some(local) = manifest_dir
        .ancestors()
        .map(|dir| dir.join(CHECKOUT_ASSETS))
        .find(|dir| has_all_files(dir))
    {
        return Some(local);
    }
    manifest_dir
        .ancestors()
        .map(|dir| dir.join(SIBLING_EXPORTS))
        .find(|dir| has_all_files(dir))
}

/// Convert NeonDojo's unified ply numbering (`1` = static net, `2` = 1-roll,
/// `3` = 2-roll, `4` = 3-roll cube) to PureTD's internal gnubg numbering
/// (`0`, `1`, `2`, `3`).
pub(crate) fn puretd_plies(neondojo_plies: i32) -> Result<u8> {
    match neondojo_plies {
        1 => Ok(0),
        2 => Ok(1),
        3 => Ok(2),
        4 => Ok(3),
        other => bail!("PureTD does not support {other}-ply (supported: 1..=4)"),
    }
}

/// A verified PureTD installation, saved immutably with every job that uses it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PureTdSnapshot {
    /// Directory holding the BGNV weight files and `bg_bearoff_c.bin`.
    pub puretd_home: String,
    /// SHA-256 over the weight and bearoff files in [`data_files`] order.
    pub weights_fingerprint: String,
    /// Version of NeonDojo's PureTD integration.
    pub engine_version: String,
    pub threads: u32,
    /// Checker plays valued without the doubling cube (games without a cube).
    #[serde(default)]
    pub cubeless: bool,
}

impl PureTdSnapshot {
    /// Probes the PureTD assets at [`puretd_home`], hashes them, loads the
    /// engines, and runs a real opening-position evaluation check.
    pub(crate) async fn probe(threads: u32) -> Result<Self> {
        let home = puretd_home().context(
            "PureTD weights are missing; rebuild the app with them or set NEONDOJO_PURETD_HOME",
        )?;
        tokio::task::spawn_blocking(move || {
            let snapshot = Self {
                weights_fingerprint: fingerprint(&home)?,
                puretd_home: home.to_string_lossy().into_owned(),
                engine_version: ENGINE_VERSION.into(),
                threads: threads.max(1),
                cubeless: false,
            };
            // The fingerprint was just computed from these files.
            let loaded = load_with(&snapshot, true)?;
            check_evaluation(&loaded)?;
            Ok(snapshot)
        })
        .await?
    }

    /// Fast presence check (file existence only, no hashing or weight load).
    pub(crate) async fn installed() -> Option<(String, String)> {
        tokio::task::spawn_blocking(|| {
            let home = puretd_home()?;
            has_all_files(&home).then(|| {
                let snapshot = Self {
                    puretd_home: home.to_string_lossy().into_owned(),
                    weights_fingerprint: String::new(),
                    engine_version: ENGINE_VERSION.into(),
                    threads: 1,
                    cubeless: false,
                };
                (snapshot.puretd_home.clone(), snapshot.name())
            })
        })
        .await
        .ok()
        .flatten()
    }

    /// Display name recorded in analysis results and provenance.
    pub fn name(&self) -> String {
        format!("PureTD ({})", self.engine_version)
    }
}

fn fingerprint(home: &Path) -> Result<String> {
    super::asset_cache::fingerprint("PureTD", data_files(home))
}

pub(crate) struct LoadedPureTd {
    /// Cubeful money engine (`cubeful_money_768_768_512_256_256.bin` + bearoff).
    cubeful_money: Engine,
    /// Match-play engine (`cubeless_prob5_768_768_512_256_256.bin` + Kazaross-XG2 MET + bearoff).
    prob5_match: Engine,
    /// Cubeless engine sharing `prob5_match`'s weights + bearoff with cube folding disabled.
    prob5_cubeless: Engine,
}

type CacheKey = (String, String, u32);

static CACHE: LoadCache<CacheKey, LoadedPureTd> = LoadCache::new("PureTD");

fn search_err(err: SearchError) -> anyhow::Error {
    anyhow!("PureTD evaluation failed: {err}")
}

fn load(snapshot: &PureTdSnapshot) -> Result<Arc<LoadedPureTd>> {
    load_with(snapshot, false)
}

/// `fingerprint_verified`: the caller computed `snapshot.weights_fingerprint`
/// from these files itself, so a cache miss need not hash them again.
fn load_with(snapshot: &PureTdSnapshot, fingerprint_verified: bool) -> Result<Arc<LoadedPureTd>> {
    // 0.1.8 keeps the weights and scores of 0.1.6 and 0.1.7. Older profiles still
    // require the same network and bearoff fingerprint below.
    ensure!(
        matches!(
            snapshot.engine_version.as_str(),
            ENGINE_VERSION | "0.1.7" | "0.1.6" | "0.1.5" | "0.1.4" | "0.1.2" | "0.1.0"
        ),
        "This PureTD profile was saved by engine version {}, not {}",
        snapshot.engine_version,
        ENGINE_VERSION
    );
    // A restore performed before PureTD is installed leaves this path empty.
    // Resolve the local install at use time, retaining the pinned fingerprint.
    let home = if snapshot.puretd_home.is_empty() {
        puretd_home().context("PureTD weights are missing; set NEONDOJO_PURETD_HOME")?
    } else {
        PathBuf::from(&snapshot.puretd_home)
    };
    let key = (
        home.to_string_lossy().into_owned(),
        snapshot.weights_fingerprint.clone(),
        snapshot.threads,
    );
    CACHE.get_or_load(key, || {
        ensure!(
            fingerprint_verified || fingerprint(&home)? == snapshot.weights_fingerprint,
            "The PureTD weights in {} changed since this profile was saved",
            home.display()
        );
        open(&home, snapshot.threads)
    })
}

/// Opens the three PureTD engines on the weight and bearoff files in `home`.
fn open(home: &Path, threads: u32) -> Result<LoadedPureTd> {
    let [cf_path, p5_path, bo_path] = data_files(home);
    let bearoff: Arc<dyn BearoffLookup> = Arc::new(
        BearoffStore::open(&bo_path)
            .map_err(|e| anyhow!("PureTD cannot open bearoff {}: {e}", bo_path.display()))?,
    );
    let met = Arc::new(MatchEquityTable::kazaross_xg2());
    let threads = (threads as usize).max(1);

    let mut cubeful_money = Engine::open(&cf_path)
        .map_err(search_err)?
        .with_bearoff(Arc::clone(&bearoff))
        .with_threads(threads)
        .with_cache_mb(DEFAULT_CACHE_MB);
    let mut cf_cfg = SearchConfig::default_for_mode(EngineMode::Cubeful);
    cf_cfg.clamp_cubeful_leaves = true;
    cf_cfg.threads = threads;
    cf_cfg.cache_mb = DEFAULT_CACHE_MB;
    cubeful_money.set_config(cf_cfg).map_err(search_err)?;

    let mut prob5_match = Engine::open(&p5_path)
        .map_err(search_err)?
        .with_bearoff(Arc::clone(&bearoff))
        .with_met(Arc::clone(&met))
        .with_threads(threads)
        .with_cache_mb(DEFAULT_CACHE_MB);
    let mut p5_cfg = SearchConfig::default_for_mode(EngineMode::Prob5);
    p5_cfg.board_sanity = true;
    p5_cfg.prob5_bearoff = true;
    p5_cfg.threads = threads;
    p5_cfg.cache_mb = DEFAULT_CACHE_MB;
    prob5_match.set_config(p5_cfg).map_err(search_err)?;

    let mut prob5_cubeless = Engine::from_model(Arc::clone(prob5_match.model()), EngineMode::Prob5)
        .map_err(search_err)?
        .with_bearoff(bearoff)
        .with_met(met)
        .with_threads(threads)
        .with_cache_mb(DEFAULT_CACHE_MB);
    let mut p5_cl_cfg = p5_cfg;
    p5_cl_cfg.cube_levels = CubeLevels::None;
    p5_cl_cfg.cube_fold = false;
    p5_cl_cfg.fold_0ply = false;
    p5_cl_cfg.janowski_x = 0.0;
    prob5_cubeless.set_config(p5_cl_cfg).map_err(search_err)?;

    Ok(LoadedPureTd {
        cubeful_money,
        prob5_match,
        prob5_cubeless,
    })
}

/// Real opening-position sanity check: symmetric White == Black, plausible
/// equity, and valid 6-element outcome probabilities.
fn check_evaluation(loaded: &LoadedPureTd) -> Result<()> {
    let init = crate::backgammon::initial_board();
    let white = board_from_absolute(&init, 0)?;
    let black = board_from_absolute(&init, 1)?;
    let mut sc_cf = loaded.cubeful_money.new_scratch();
    let mut sc_p5 = loaded.prob5_match.new_scratch();

    let v_w = loaded
        .cubeful_money
        .value(&white, Some(CubeState::centered(true)), false, &mut sc_cf)
        .map_err(search_err)?;
    let v_b = loaded
        .cubeful_money
        .value(&black, Some(CubeState::centered(true)), false, &mut sc_cf)
        .map_err(search_err)?;
    let probs = board_probabilities(&loaded.prob5_match, &white, &mut sc_p5)?;
    super::validate_evaluation(v_w, &probs)?;
    ensure!(
        v_w.abs() < 0.5 && (v_w - v_b).abs() < 1e-6,
        "PureTD's opening evaluation is implausible (white={v_w}, black={v_b})"
    );
    Ok(())
}

// ── Board, context, probability, and EMG conversions ────────────────────────

/// Convert NeonDojo's absolute `[i32; 26]` board to PureTD's `BoardState`.
///
/// Both use positive counts for White (player 0, moving 24 -> 1) and negative
/// counts for Black (player 1, moving 1 -> 24):
/// - `absolute[1..=24]` -> `points[0..24]`
/// - `absolute[25] >= 0` -> `bar[0]` (White bar)
/// - `absolute[0] <= 0` -> `bar[1] = -absolute[0]` (Black bar)
/// - `off` = `15 - on_board_and_bar` per side.
pub(crate) fn board_from_absolute(absolute: &[i32; 26], player: i32) -> Result<BoardState> {
    crate::backgammon::board::validate(absolute)?;
    ensure!(matches!(player, 0 | 1), "Invalid player {player}");
    let mut points = [0i32; 24];
    let mut white_total = absolute[25];
    let mut black_total = -absolute[0];
    for i in 0..24 {
        let count = absolute[i + 1];
        points[i] = count;
        if count > 0 {
            white_total += count;
        } else {
            black_total += -count;
        }
    }
    ensure!(
        white_total <= 15 && black_total <= 15,
        "Invalid checker count in board"
    );
    Ok(BoardState {
        points,
        bar: [absolute[25], -absolute[0]],
        off: [15 - white_total, 15 - black_total],
        turn: player,
    })
}

/// Convert PureTD's `BoardState` back to NeonDojo's absolute `[i32; 26]` board.
pub(crate) fn board_to_absolute(board: &BoardState) -> [i32; 26] {
    let mut absolute = [0i32; 26];
    absolute[0] = -board.bar[1];
    absolute[25] = board.bar[0];
    absolute[1..=24].copy_from_slice(&board.points);
    absolute
}

/// Clamp and widen 5-vector `[p_w, p_wg, p_wbg, p_lg, p_lbg]` (mover's view)
/// into NeonDojo's 6-vector `[w, wg, wb, l, lg, lb]`.
fn widen_and_clamp_prob5(p: [f64; 5]) -> [f64; 6] {
    let w = p[0].clamp(0.0, 1.0);
    let l = (1.0 - w).clamp(0.0, 1.0);
    let wg = p[1].clamp(0.0, w);
    let wb = p[2].clamp(0.0, wg);
    let lg = p[3].clamp(0.0, l);
    let lb = p[4].clamp(0.0, lg);
    [w, wg, wb, l, lg, lb]
}

/// Convert 5-vector from opponent's view to mover's 6-vector `[w, wg, wb, l, lg, lb]`.
fn flip_prob5_to_six(opp: [f64; 5]) -> [f64; 6] {
    widen_and_clamp_prob5([1.0 - opp[0], opp[3], opp[4], opp[1], opp[2]])
}

/// 6-element probabilities for `board` from `board.turn`'s perspective.
fn board_probabilities(
    prob5: &Engine,
    board: &BoardState,
    scratch: &mut puretd_search::SearchScratch,
) -> Result<[f64; 6]> {
    if board.is_game_over() {
        let gr = board.game_result();
        // `board.turn` is the loser at a terminal position (`get_legal_plays` flips turn).
        return Ok([
            0.0,
            0.0,
            0.0,
            1.0,
            if gr >= 2 { 1.0 } else { 0.0 },
            if gr >= 3 { 1.0 } else { 0.0 },
        ]);
    }
    if let Some(bo) = prob5.bearoff() {
        if let Some(p_ts) = bo.ts_win_prob(board) {
            return Ok(widen_and_clamp_prob5([p_ts, 0.0, 0.0, 0.0, 0.0]));
        }
        if let Some(p5) = bo.exact_probs5(board) {
            return Ok(widen_and_clamp_prob5(p5));
        }
    }
    let (p5, _) = prob5.value_prob5(board, scratch).map_err(search_err)?;
    Ok(widen_and_clamp_prob5(p5.map(f64::from)))
}

/// 6-element probabilities of a successor `after` (whose `.turn` is the opponent)
/// from the **mover's** perspective.
fn successor_probabilities(
    prob5: &Engine,
    after: &BoardState,
    scratch: &mut puretd_search::SearchScratch,
) -> Result<[f64; 6]> {
    if after.is_game_over() {
        let gr = after.game_result();
        return Ok([
            1.0,
            if gr >= 2 { 1.0 } else { 0.0 },
            if gr >= 3 { 1.0 } else { 0.0 },
            0.0,
            0.0,
            0.0,
        ]);
    }
    if let Some(bo) = prob5.bearoff() {
        if let Some(p_ts) = bo.ts_win_prob(after) {
            return Ok(flip_prob5_to_six([p_ts, 0.0, 0.0, 0.0, 0.0]));
        }
        if let Some(p5) = bo.exact_probs5(after) {
            return Ok(flip_prob5_to_six(p5));
        }
    }
    let (opp, _) = prob5.value_prob5(after, scratch).map_err(search_err)?;
    Ok(flip_prob5_to_six(opp.map(f64::from)))
}

/// Linear scale factor converting a match winning chance delta/standard error
/// to Equivalent Money Game (EMG) units at `ctx.cube_value`.
pub(crate) fn match_mwc_emg_scale(ctx: &MatchContext, met: &MatchEquityTable) -> f64 {
    let span = (ctx.terminal_win_mwc(1, met) - ctx.terminal_loss_mwc(1, met)).abs();
    if span <= f64::EPSILON {
        2.0
    } else {
        2.0 / span
    }
}

/// Convert match winning chance `mwc ∈ [0, 1]` to Equivalent Money Game (EMG)
/// equity at the current cube (`+1.0` = winning a single game at `ctx.cube_value`,
/// `-1.0` = losing a single game at `ctx.cube_value`).
pub(crate) fn match_mwc_to_emg(mwc: f64, ctx: &MatchContext, met: &MatchEquityTable) -> f64 {
    let win_mwc = ctx.terminal_win_mwc(1, met);
    let loss_mwc = ctx.terminal_loss_mwc(1, met);
    let span = win_mwc - loss_mwc;
    if span.abs() <= f64::EPSILON {
        2.0 * mwc - 1.0
    } else {
        (2.0 * mwc - win_mwc - loss_mwc) / span
    }
}

/// PureTD's `Play` as NeonDojo checker notation.
fn play_notation(absolute: &[i32; 26], player: i32, play: &Play) -> String {
    let n = (play.num_moves.max(0) as usize).min(play.moves.len());
    // PureTD counts its points from White's ace point.
    let point = |at: i32| {
        if player == 0 {
            (at + 1) as usize
        } else {
            (24 - at) as usize
        }
    };
    let steps = play.moves[..n].iter().map(|step| {
        let from = if step.src == BAR_SENTINEL {
            25
        } else {
            point(step.src)
        };
        let to = if step.dst == OFF_SENTINEL {
            0
        } else {
            point(step.dst)
        };
        (from, to)
    });
    crate::backgammon::notation::format_play(absolute, player, steps)
}

#[derive(Clone, Copy, Debug)]
enum Scoring {
    Money { cube: CubeState },
    Match { ctx: MatchContext },
}

/// A decision as PureTD sees it.
pub(crate) struct Position {
    board: BoardState,
    scoring: Scoring,
}

type Turn = super::in_process::Turn<PureTdSnapshot>;

fn scoring(player: i32, cube: Cube, stake: Stake) -> Result<Scoring> {
    match stake {
        Stake::Money { jacoby } => {
            let owner = match cube.owner {
                None => CubeOwner::Centered,
                Some(0) => CubeOwner::White,
                Some(_) => CubeOwner::Black,
            };
            Ok(Scoring::Money {
                cube: CubeState::new(owner, cube.value as u32, jacoby),
            })
        }
        Stake::Match { away, crawford } => {
            let my_away = away[player as usize];
            let opp_away = away[(1 - player) as usize];
            ensure!(
                my_away.max(opp_away) <= MAX_AWAY,
                "PureTD cannot evaluate {my_away}-away vs {opp_away}-away (supported up to {MAX_AWAY}-away per player)"
            );
            Ok(Scoring::Match {
                ctx: MatchContext {
                    my_away: my_away as u8,
                    opp_away: opp_away as u8,
                    cube_value: cube.value.min(64) as u8,
                    cube_owner: match cube.owner {
                        None => MatchCubeOwner::Centered,
                        Some(owner) if owner == player => MatchCubeOwner::Mine,
                        Some(_) => MatchCubeOwner::Theirs,
                    },
                    crawford,
                },
            })
        }
    }
}

/// A handle on `engine` with the reply filter of PureTD's 3-ply analysis. The
/// calls that take a depth instead of a preset read the filter from the config.
fn with_analysis_replies(engine: &Engine) -> Result<Engine> {
    let mut config = *engine.config();
    config.level1_filter = AnalysisPreset::Analysis2Ply.level1_filter();
    engine
        .with_met(Arc::clone(engine.met()))
        .with_config(config)
        .map_err(search_err)
}

/// Evaluate a single successor board `after` (opponent's turn) from the mover's
/// view at `puretd_depth` (`0..=2`), in NeonDojo's equity units. A 3-ply value
/// uses the reply filter of the analysis search, so the two compare.
fn evaluate_successor(
    loaded: &LoadedPureTd,
    turn: &Turn,
    after: &BoardState,
    puretd_depth: u8,
    cubeful: bool,
) -> Result<(f64, [f64; 6])> {
    let mut sc_p5 = loaded.prob5_match.new_scratch();
    let probs = successor_probabilities(&loaded.prob5_match, after, &mut sc_p5)?;
    let before_reply = |engine: &Engine, cube: Option<CubeState>| -> Result<f64> {
        let engine = with_analysis_replies(engine)?;
        let mut scratch = engine.new_scratch();
        let opponent = engine
            .eval_pre_cube(after, cube, puretd_depth, &mut scratch)
            .map_err(search_err)?;
        Ok(-opponent)
    };

    let equity = match turn.position.scoring {
        Scoring::Money { cube } => {
            if after.is_game_over() {
                let gr = after.game_result();
                if !cubeful || cube.gammons_count() {
                    f64::from(gr)
                } else {
                    1.0
                }
            } else if cubeful {
                before_reply(&loaded.cubeful_money, Some(cube))?
            } else {
                before_reply(&loaded.prob5_cubeless, None)?
            }
        }
        Scoring::Match { ctx } => {
            let eng = if cubeful {
                &loaded.prob5_match
            } else {
                &loaded.prob5_cubeless
            };
            let met = eng.met();
            let mover_mwc = if after.is_game_over() {
                ctx.terminal_win_mwc(after.game_result(), met)
            } else {
                let opp = ctx.flipped();
                let opp_mwc = with_analysis_replies(eng)?
                    .eval_match_pre_cube(after, opp, puretd_depth)
                    .map_err(search_err)?;
                1.0 - opp_mwc
            };
            match_mwc_to_emg(mover_mwc, &ctx, met)
        }
    };
    super::validate_evaluation(equity, &probs).context("Invalid PureTD evaluation")?;
    Ok((equity, probs))
}

/// The legal plays a 3-ply search values at 3-ply. Shallower searches always
/// value all of them at the requested depth.
#[derive(Clone, Copy)]
enum FullDepth {
    /// The best plays of a shallower search. Match play returns the others
    /// with their earlier score, money play leaves them out.
    Screened(AnalysisPreset),
    /// Every legal play, searched together, with the replies of
    /// [`AnalysisPreset::Analysis2Ply`].
    EveryPlay,
}

/// PureTD ranks match plays by depth first, then equity. Even at 4-ply,
/// checker search caps at 3-ply.
fn checker_plays(
    loaded: &LoadedPureTd,
    turn: &Turn,
    dice: (i32, i32),
    neondojo_plies: i32,
    cubeful: bool,
    full_depth: FullDepth,
) -> Result<Vec<Scored>> {
    let depth = puretd_plies(neondojo_plies)?;
    let checker_depth = depth.min(AnalysisPreset::Analysis3PlyCube.checker_max_depth());
    let checker_neondojo_plies = neondojo_plies.min(3);
    let mut sc_p5 = loaded.prob5_match.new_scratch();
    let cancel = puretd_search::CancelToken::new();

    let mut out = Vec::new();
    match turn.position.scoring {
        Scoring::Money { cube } => {
            let (eng, cube_arg) = if cubeful {
                (&loaded.cubeful_money, Some(cube))
            } else {
                (&loaded.prob5_cubeless, None)
            };
            let board = &turn.position.board;
            let moves = match full_depth {
                FullDepth::Screened(preset) if checker_depth == 2 => {
                    eng.analyze_moves_streaming(board, dice, cube_arg, preset, &cancel, |_| {})
                }
                FullDepth::EveryPlay if checker_depth == 2 => {
                    let eng = with_analysis_replies(eng)?;
                    let mut sc = eng.new_scratch();
                    eng.analyze_moves(board, dice, cube_arg, checker_depth, &mut sc)
                }
                _ => {
                    let mut sc = eng.new_scratch();
                    eng.analyze_moves(board, dice, cube_arg, checker_depth, &mut sc)
                }
            }
            .map_err(search_err)?;
            for m in moves {
                if !m.evaluated || !m.score.is_finite() {
                    continue;
                }
                let text = play_notation(&turn.absolute, turn.player, &m.play);
                let probs = successor_probabilities(
                    &loaded.prob5_match,
                    &m.play.resulting_state,
                    &mut sc_p5,
                )?;
                super::validate_evaluation(m.score, &probs).context("Invalid PureTD evaluation")?;
                out.push(Scored {
                    candidate: Candidate {
                        rank: 0,
                        path: Some(text.clone()),
                        notation: text,
                        equity: m.score,
                        probabilities: probs.to_vec(),
                        plies: Some(checker_neondojo_plies),
                    },
                    after: board_to_absolute(&m.play.resulting_state),
                });
            }
        }
        Scoring::Match { ctx } => {
            let eng = if cubeful {
                &loaded.prob5_match
            } else {
                &loaded.prob5_cubeless
            };
            let met = eng.met();
            let board = &turn.position.board;
            let moves = match full_depth {
                FullDepth::Screened(preset) if checker_depth == 2 => {
                    eng.analyze_match_moves_streaming(board, dice, ctx, preset, &cancel, |_| {})
                }
                FullDepth::EveryPlay if checker_depth == 2 => with_analysis_replies(eng)?
                    .analyze_match_moves_at_depth(board, dice, ctx, checker_depth),
                _ => eng.analyze_match_moves_at_depth(board, dice, ctx, checker_depth),
            }
            .map_err(search_err)?;
            for m in moves {
                let text = play_notation(&turn.absolute, turn.player, &m.play);
                let probs = match m.probs5 {
                    Some(p5) => widen_and_clamp_prob5(p5),
                    None => successor_probabilities(&loaded.prob5_match, &m.state, &mut sc_p5)?,
                };
                let eq = match_mwc_to_emg(m.mwc, &ctx, met);
                super::validate_evaluation(eq, &probs).context("Invalid PureTD evaluation")?;
                out.push(Scored {
                    candidate: Candidate {
                        rank: 0,
                        path: Some(text.clone()),
                        notation: text,
                        equity: eq,
                        probabilities: probs.to_vec(),
                        plies: Some(i32::from(m.depth) + 1),
                    },
                    after: board_to_absolute(&m.state),
                });
            }
        }
    }

    if out.is_empty() {
        // Forced pass: turn switches to opponent with the board unchanged.
        let passed = turn.position.board.switched_turn();
        let (equity, probs) = evaluate_successor(loaded, turn, &passed, checker_depth, cubeful)?;
        out.push(Scored {
            candidate: Candidate {
                rank: 0,
                path: None,
                notation: "Cannot move".into(),
                equity,
                probabilities: probs.to_vec(),
                plies: Some(checker_neondojo_plies),
            },
            after: turn.absolute,
        });
    }

    Ok(out)
}

/// Cube equities from the doubler's view, normalized to the current cube (EMG in
/// match play, where Double/Pass = `+1.0`).
fn cube_equities(loaded: &LoadedPureTd, turn: &Turn, neondojo_plies: i32) -> Result<CubeEquities> {
    let depth = puretd_plies(neondojo_plies)?;
    let cancel = puretd_search::CancelToken::new();
    let mut sc_p5 = loaded.prob5_match.new_scratch();
    let probs = board_probabilities(&loaded.prob5_match, &turn.position.board, &mut sc_p5)?;

    let (no_double, take, pass) = match turn.position.scoring {
        Scoring::Money { cube } => {
            let ev = if depth == 3 {
                let mut sc = loaded.cubeful_money.new_scratch();
                loaded
                    .cubeful_money
                    .analyze_cube_preset(
                        &turn.position.board,
                        cube,
                        AnalysisPreset::Analysis3PlyCube,
                        &mut sc,
                    )
                    .map_err(search_err)?
            } else if depth == 2 {
                loaded
                    .cubeful_money
                    .analyze_cube_streaming(
                        &turn.position.board,
                        cube,
                        AnalysisPreset::Analysis2Ply,
                        &cancel,
                        |_| {},
                    )
                    .map_err(search_err)?
            } else {
                let mut sc = loaded.cubeful_money.new_scratch();
                loaded
                    .cubeful_money
                    .analyze_cube(&turn.position.board, cube, depth, &mut sc)
                    .map_err(search_err)?
            };
            (ev.v_no_double, ev.v_double_take, ev.v_double_pass)
        }
        Scoring::Match { ctx } => {
            ensure!(
                ctx.can_offer(),
                "The player on roll cannot double at this match score"
            );
            let dec = if depth == 3 {
                loaded
                    .prob5_match
                    .analyze_match_cube(&turn.position.board, ctx, AnalysisPreset::Analysis3PlyCube)
                    .map_err(search_err)?
            } else if depth == 2 {
                loaded
                    .prob5_match
                    .analyze_match_cube_streaming(
                        &turn.position.board,
                        ctx,
                        AnalysisPreset::Analysis2Ply,
                        &cancel,
                        |_| {},
                    )
                    .map_err(search_err)?
            } else {
                loaded
                    .prob5_match
                    .analyze_match_cube_at_depth(&turn.position.board, ctx, depth)
                    .map_err(search_err)?
            };
            let met = loaded.prob5_match.met();
            (
                match_mwc_to_emg(dec.v_nd_mwc, &ctx, met),
                match_mwc_to_emg(dec.v_dt_mwc, &ctx, met),
                match_mwc_to_emg(dec.v_dp_mwc, &ctx, met),
            )
        }
    };
    ensure!(
        [no_double, take, pass].iter().all(|v| v.is_finite()),
        "Invalid PureTD cube equities"
    );
    super::validate_evaluation(no_double, &probs).context("Invalid PureTD cube evaluation")?;
    Ok(CubeEquities {
        jacoby_cash: None,
        no_double,
        take,
        pass,
        probabilities: Some(probs),
    })
}

/// Cube decision for bot play (uses PureTD's exact money/match cube rules).
fn cube_choice(loaded: &LoadedPureTd, turn: &Turn, neondojo_plies: i32) -> Result<CubeChoice> {
    let depth = puretd_plies(neondojo_plies)?;
    ensure!(depth <= 2, "PureTD bot cube play supports 1..=3 ply");
    let cancel = puretd_search::CancelToken::new();
    match turn.position.scoring {
        Scoring::Money { cube } => {
            let ev = if depth == 2 {
                loaded
                    .cubeful_money
                    .analyze_cube_streaming(
                        &turn.position.board,
                        cube,
                        AnalysisPreset::Play2Ply,
                        &cancel,
                        |_| {},
                    )
                    .map_err(search_err)?
            } else {
                let mut sc = loaded.cubeful_money.new_scratch();
                loaded
                    .cubeful_money
                    .analyze_cube(&turn.position.board, cube, depth, &mut sc)
                    .map_err(search_err)?
            };
            Ok(CubeChoice {
                double: ev.should_double,
                take: ev.should_take,
            })
        }
        Scoring::Match { ctx } => {
            ensure!(
                ctx.can_offer(),
                "The player on roll cannot double at this match score"
            );
            let dec = if depth == 2 {
                loaded
                    .prob5_match
                    .analyze_match_cube_streaming(
                        &turn.position.board,
                        ctx,
                        AnalysisPreset::Play2Ply,
                        &cancel,
                        |_| {},
                    )
                    .map_err(search_err)?
            } else {
                loaded
                    .prob5_match
                    .analyze_match_cube_at_depth(&turn.position.board, ctx, depth)
                    .map_err(search_err)?
            };
            Ok(CubeChoice {
                double: dec.offer_double,
                take: dec.take,
            })
        }
    }
}

/// The best plays with the play that leads to `after` among them, valued at the
/// requested checker depth, for match review and practice.
fn graded_plays(
    loaded: &LoadedPureTd,
    turn: &Turn,
    neondojo_plies: i32,
    cubeful: bool,
    after: [i32; 26],
) -> Result<Vec<Scored>> {
    let dice = turn.dice.context("Missing dice")?;
    let mut scored = checker_plays(
        loaded,
        turn,
        dice,
        neondojo_plies,
        cubeful,
        FullDepth::Screened(AnalysisPreset::Analysis2Ply),
    )?;
    let checker_neondojo_plies = neondojo_plies.min(3);
    let checker_depth = puretd_plies(checker_neondojo_plies)?;
    let evaluate = || {
        let board = board_from_absolute(&after, 1 - turn.player)?;
        evaluate_successor(loaded, turn, &board, checker_depth, cubeful)
    };
    match scored.iter_mut().find(|s| s.after == after) {
        Some(played) if played.candidate.plies == Some(checker_neondojo_plies) => {
            return Ok(scored);
        }
        Some(played) => {
            let (equity, probs) = evaluate()?;
            played.candidate.equity = equity;
            played.candidate.probabilities = probs.to_vec();
            played.candidate.plies = Some(checker_neondojo_plies);
        }
        None => {
            let notation = turn.notation_to(after)?;
            let (equity, probs) = evaluate()?;
            scored.push(Scored {
                candidate: Candidate {
                    rank: 0,
                    path: (after != turn.absolute).then(|| notation.clone()),
                    notation,
                    equity,
                    probabilities: probs.to_vec(),
                    plies: Some(checker_neondojo_plies),
                },
                after,
            });
        }
    }
    scored.sort_by(|a, b| {
        b.candidate
            .plies
            .cmp(&a.candidate.plies)
            .then_with(|| b.candidate.equity.total_cmp(&a.candidate.equity))
    });
    Ok(scored)
}

/// The equity of playing on before the roll, with the cube when `cubeful`.
fn before_roll(
    loaded: &LoadedPureTd,
    turn: &Turn,
    neondojo_plies: i32,
    cubeful: bool,
) -> Result<f64> {
    let depth = puretd_plies(neondojo_plies)?;
    let board = &turn.position.board;
    match turn.position.scoring {
        Scoring::Money { cube } => {
            let (eng, cube) = if cubeful {
                (&loaded.cubeful_money, Some(cube))
            } else {
                (&loaded.prob5_cubeless, None)
            };
            let mut sc = eng.new_scratch();
            eng.eval_pre_cube(board, cube, depth, &mut sc)
                .map_err(search_err)
        }
        Scoring::Match { ctx } => {
            let eng = if cubeful {
                &loaded.prob5_match
            } else {
                &loaded.prob5_cubeless
            };
            let mwc = eng
                .eval_match_pre_cube(board, ctx, depth)
                .map_err(search_err)?;
            Ok(match_mwc_to_emg(mwc, &ctx, eng.met()))
        }
    }
}

impl Backend for PureTdSnapshot {
    const ENGINE: super::EngineId = super::EngineId::PureTd;
    type Position = Position;
    type Loaded = LoadedPureTd;

    fn version(&self) -> String {
        self.name()
    }

    fn home(&self) -> &str {
        &self.puretd_home
    }

    fn cubeless(&self) -> bool {
        self.cubeless
    }

    fn without_cube(self) -> Self {
        Self {
            cubeless: true,
            ..self
        }
    }

    fn load(&self) -> Result<Arc<LoadedPureTd>> {
        load(self)
    }

    fn check_evaluation(loaded: &LoadedPureTd) -> Result<()> {
        check_evaluation(loaded)
    }

    fn position(absolute: &[i32; 26], player: i32, cube: Cube, stake: Stake) -> Result<Position> {
        Ok(Position {
            board: board_from_absolute(absolute, player)?,
            scoring: scoring(player, cube, stake)?,
        })
    }

    fn checker_plays(
        &self,
        loaded: &LoadedPureTd,
        turn: &Turn,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Vec<Scored>> {
        let full_depth = FullDepth::Screened(AnalysisPreset::Analysis2Ply);
        checker_plays(loaded, turn, dice, plies, cubeful, full_depth)
    }

    fn plays_including(
        &self,
        loaded: &LoadedPureTd,
        turn: &Turn,
        plies: i32,
        cubeful: bool,
        after: [i32; 26],
    ) -> Result<Vec<Scored>> {
        graded_plays(loaded, turn, plies, cubeful, after)
    }

    fn legal_plays(
        &self,
        loaded: &LoadedPureTd,
        turn: &Turn,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Vec<LegalPlay>> {
        let plays = checker_plays(loaded, turn, dice, plies, cubeful, FullDepth::EveryPlay)?;
        Ok(plays.into_iter().map(LegalPlay::from).collect())
    }

    fn cube_equities(
        &self,
        loaded: &LoadedPureTd,
        turn: &Turn,
        plies: i32,
    ) -> Result<CubeEquities> {
        cube_equities(loaded, turn, plies)
    }

    fn choose_checker(
        &self,
        loaded: &LoadedPureTd,
        turn: &Turn,
        dice: (i32, i32),
        plies: i32,
        cubeful: bool,
    ) -> Result<Option<[i32; 26]>> {
        let full_depth = FullDepth::Screened(AnalysisPreset::Play2Ply);
        let plays = checker_plays(loaded, turn, dice, plies, cubeful, full_depth)?;
        Ok(plays
            .first()
            .filter(|best| best.candidate.path.is_some())
            .map(|best| best.after))
    }

    fn choose_cube(&self, loaded: &LoadedPureTd, turn: &Turn, plies: i32) -> Result<CubeChoice> {
        cube_choice(loaded, turn, plies)
    }

    fn playing_on(
        &self,
        loaded: &LoadedPureTd,
        turn: &Turn,
        plies: i32,
        cubeful: bool,
    ) -> Result<f64> {
        let Some(dice) = turn.dice else {
            return before_roll(loaded, turn, plies, cubeful);
        };
        let full_depth = FullDepth::Screened(AnalysisPreset::Play2Ply);
        let plays = checker_plays(loaded, turn, dice, plies, cubeful, full_depth)?;
        Ok(plays[0].candidate.equity)
    }

    fn match_resignation(
        loaded: &LoadedPureTd,
        turn: &Turn,
        resigner: i32,
        level: i32,
    ) -> Result<f64> {
        let Scoring::Match { ctx } = turn.position.scoring else {
            bail!("PureTD has no match equity in money play");
        };
        let met = loaded.prob5_match.met();
        let mwc = if turn.player == resigner {
            ctx.terminal_loss_mwc(level, met)
        } else {
            ctx.terminal_win_mwc(level, met)
        };
        Ok(match_mwc_to_emg(mwc, &ctx, met))
    }
}

/// PureTD bound to an immutable [`PureTdSnapshot`].
pub type PureTdEngine = InProcessEngine<PureTdSnapshot>;

impl PureTdEngine {
    /// Physical core count used by PureTD's all-core rollout worker pool
    /// (e.g. 14 on M4 Pro: 10P + 4E, 0-ULP bit-identical to 1 thread).
    pub(crate) fn rollout_threads() -> u32 {
        u32::try_from(default_all_core_threads())
            .unwrap_or(1)
            .max(1)
    }

    /// Runs a PureTD truncated/full-game stratified variance-reduced rollout
    /// over `request.after` (checker plays) or the pre-roll cube decision,
    /// reporting completed trials to `progress`; an error from `progress`
    /// cancels the rollout within milliseconds.
    pub(crate) async fn rollout<F, Fut>(
        &self,
        request: PureTdRollout,
        mut progress: F,
    ) -> Result<PairedRolloutLines>
    where
        F: FnMut(u32) -> Fut,
        Fut: std::future::Future<Output = Result<()>>,
    {
        let playout_plies = puretd_plies(request.plies)?;
        ensure!(
            playout_plies <= 1,
            "PureTD rollouts support 1-ply or 2-ply playouts, not {}-ply",
            request.plies
        );
        let turn = Turn::at(request.before, &request.match_id)?;
        ensure!(
            turn.dice.is_some() != request.after.is_empty(),
            "A PureTD rollout needs the dice for checker plays and none for a cube decision"
        );
        let candidates = if request.after.is_empty() {
            ensure!(
                request.cubeful,
                "A PureTD cube rollout requires the doubling cube"
            );
            ensure!(
                turn.can_double,
                "PureTD cannot roll out a cube decision when doubling is unavailable"
            );
            Vec::new()
        } else {
            let (d1, d2) = turn
                .dice
                .context("PureTD needs the dice to roll out checker plays")?;
            let targets: Vec<BoardState> = request
                .after
                .iter()
                .map(|board| board_from_absolute(board, 1 - turn.player))
                .collect::<Result<_>>()?;
            ensure!(
                targets
                    .iter()
                    .enumerate()
                    .all(|(i, board)| !targets[..i].contains(board)),
                "A PureTD rollout compares different plays"
            );
            let mut legal = vec![Play::default(); MAX_PLAYS];
            let n = get_legal_plays(&turn.position.board, d1, d2, &mut legal);
            legal.truncate(n);
            targets
                .iter()
                .map(|target| {
                    legal
                        .iter()
                        .copied()
                        .find(|play| play.resulting_state == *target)
                        .context("PureTD rollout play is not legal for the roll")
                })
                .collect::<Result<Vec<_>>>()?
        };

        let truncate_plies = request
            .truncation
            .map(u16::try_from)
            .transpose()
            .context("Invalid PureTD rollout truncation")?;
        let config = RolloutConfig {
            trials: request.trials,
            batch_size: 36,
            truncate_plies,
            vr_plies: rollout_vr_plies(request.variance_reduction, request.truncation),
            playout_plies,
            stratified: true,
            seed: u64::from(request.seed),
            threads: (self.snapshot().threads as usize).max(1),
            disable_playout_bearoff: false,
        };
        config.validate().map_err(search_err)?;

        let cancel = CancelToken::new();
        let _stop = StopPureTdRollout(cancel.clone());
        let completed = Arc::new(AtomicU32::new(0));
        let trials = request.trials;
        let cubeful = request.cubeful;

        let work = self.run({
            let cancel = cancel.clone();
            let completed = Arc::clone(&completed);
            move |_, loaded| {
                rolled_out(
                    loaded,
                    &turn,
                    &candidates,
                    &config,
                    cubeful,
                    &cancel,
                    &completed,
                )
            }
        });
        tokio::pin!(work);
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tokio::select! {
                lines = &mut work => return lines,
                _ = tick.tick() => {
                    let done = completed.load(Ordering::Relaxed).min(trials);
                    progress(done).await?;
                }
            }
        }
    }
}

/// A PureTD position rollout request (checker comparison or pre-roll cube).
#[derive(Debug, Clone)]
pub(crate) struct PureTdRollout {
    /// The Match ID of the decision. Its side on roll decides: the mover of
    /// checker plays, or the doubler (before the roll) of a cube decision.
    pub match_id: String,
    /// The absolute board before the decision.
    pub before: [i32; 26],
    /// Absolute boards after the checker plays to roll out on common dice;
    /// empty rolls out the pre-roll cube decision.
    pub after: Vec<[i32; 26]>,
    /// NeonDojo unified simulation depth (`1` = 0-ply static NN, `2` = 1-ply).
    pub plies: i32,
    pub trials: u32,
    /// Half-moves after which a trial is truncated (`None` = full game).
    pub truncation: Option<u32>,
    /// Deterministic rollout seed.
    pub seed: u32,
    /// Whether trials are played with the doubling cube.
    pub cubeful: bool,
    /// Whether exact 1-ply luck control variate variance reduction is enabled.
    pub variance_reduction: bool,
}

/// Cancels an active PureTD rollout when the awaiting task drops or errors.
struct StopPureTdRollout(CancelToken);

impl Drop for StopPureTdRollout {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Number of opening plies using exact 1-ply luck control variate VR:
/// matches PureTD's `Std` (full horizon up to 12 plies) and `Deep` (6 plies
/// for full-game rollouts) presets.
fn rollout_vr_plies(variance_reduction: bool, truncation: Option<u32>) -> u16 {
    if !variance_reduction {
        return 0;
    }
    match truncation {
        Some(plies) => u16::try_from(plies).unwrap_or(12).min(12),
        None => 6,
    }
}

fn rolled_out(
    loaded: &LoadedPureTd,
    turn: &Turn,
    candidates: &[Play],
    config: &RolloutConfig,
    cubeful: bool,
    cancel: &CancelToken,
    completed: &AtomicU32,
) -> Result<PairedRolloutLines> {
    let to_money_line = |stats: &CandidateRolloutStats| PairedRolloutLine {
        equity: stats.mean,
        standard_error: stats.std_err,
        probabilities: widen_and_clamp_prob5(stats.probs5_mean).to_vec(),
    };
    let to_match_line =
        |stats: &CandidateRolloutStats, ctx: &MatchContext, met: &MatchEquityTable| {
            let scale = match_mwc_emg_scale(ctx, met);
            PairedRolloutLine {
                equity: match_mwc_to_emg(stats.mean, ctx, met),
                standard_error: stats.std_err * scale,
                probabilities: widen_and_clamp_prob5(stats.probs5_mean).to_vec(),
            }
        };

    let (lines, gap_error) = if candidates.is_empty() {
        match turn.position.scoring {
            Scoring::Money { cube } => {
                let res = loaded
                    .cubeful_money
                    .rollout_cube(&turn.position.board, cube, config, cancel, |prog| {
                        completed.store(prog.completed_trials, Ordering::Relaxed);
                    })
                    .map_err(search_err)?;
                ensure!(
                    !res.cancelled && res.completed_trials == config.trials,
                    "The PureTD rollout was stopped"
                );
                (
                    vec![
                        to_money_line(&res.no_double),
                        to_money_line(&res.double_take),
                    ],
                    None,
                )
            }
            Scoring::Match { ctx } => {
                ensure!(
                    ctx.can_offer(),
                    "The player on roll cannot double at this match score"
                );
                let res = loaded
                    .prob5_match
                    .rollout_match_cube(&turn.position.board, ctx, config, cancel, |prog| {
                        completed.store(prog.completed_trials, Ordering::Relaxed);
                    })
                    .map_err(search_err)?;
                ensure!(
                    !res.cancelled && res.completed_trials == config.trials,
                    "The PureTD rollout was stopped"
                );
                let met = loaded.prob5_match.met();
                (
                    vec![
                        to_match_line(&res.no_double, &ctx, met),
                        to_match_line(&res.double_take, &ctx, met),
                    ],
                    None,
                )
            }
        }
    } else {
        match turn.position.scoring {
            Scoring::Money { cube } => {
                let (eng, cube_arg) = if cubeful {
                    (&loaded.cubeful_money, Some(cube))
                } else {
                    (&loaded.prob5_cubeless, None)
                };
                let res = eng
                    .rollout_moves(
                        &turn.position.board,
                        cube_arg,
                        candidates,
                        config,
                        cancel,
                        |prog| {
                            completed.store(prog.completed_trials, Ordering::Relaxed);
                        },
                    )
                    .map_err(search_err)?;
                ensure!(
                    !res.cancelled && res.completed_trials == config.trials,
                    "The PureTD rollout was stopped"
                );
                let ordered = order_candidate_stats(&res.candidates, candidates.len())?;
                let gap_error =
                    (res.candidates.len() >= 2).then(|| res.candidates[1].stats.diff_std_err);
                (ordered.iter().map(to_money_line).collect(), gap_error)
            }
            Scoring::Match { ctx } => {
                let eng = if cubeful {
                    &loaded.prob5_match
                } else {
                    &loaded.prob5_cubeless
                };
                let res = eng
                    .rollout_match_moves(
                        &turn.position.board,
                        ctx,
                        candidates,
                        config,
                        cancel,
                        |prog| {
                            completed.store(prog.completed_trials, Ordering::Relaxed);
                        },
                    )
                    .map_err(search_err)?;
                ensure!(
                    !res.cancelled && res.completed_trials == config.trials,
                    "The PureTD rollout was stopped"
                );
                let met = eng.met();
                let scale = match_mwc_emg_scale(&ctx, met);
                let ordered = order_candidate_stats(&res.candidates, candidates.len())?;
                let gap_error = (res.candidates.len() >= 2)
                    .then(|| res.candidates[1].stats.diff_std_err * scale);
                (
                    ordered
                        .iter()
                        .map(|stats| to_match_line(stats, &ctx, met))
                        .collect(),
                    gap_error,
                )
            }
        }
    };

    ensure!(
        lines.iter().all(|line| {
            line.equity.is_finite()
                && line.standard_error.is_finite()
                && line.standard_error >= 0.0
                && super::validate_evaluation(line.equity, &line.probabilities).is_ok()
        }) && gap_error.is_none_or(|se| se.is_finite() && se >= 0.0),
        "Invalid PureTD rollout result"
    );

    Ok(PairedRolloutLines {
        trials: config.trials,
        lines,
        gap_error,
    })
}

/// Restores sorted `RolloutCandidateResult` entries back into the caller's
/// original candidate order (`0..expected`).
fn order_candidate_stats(
    sorted: &[puretd_search::RolloutCandidateResult],
    expected: usize,
) -> Result<Vec<CandidateRolloutStats>> {
    ensure!(
        sorted.len() == expected,
        "PureTD returned {} rollout lines instead of {expected}",
        sorted.len()
    );
    (0..expected)
        .map(|index| {
            sorted
                .iter()
                .find(|cand| cand.index == index)
                .map(|cand| cand.stats)
                .context("PureTD omitted a rollout candidate")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::replay::PreparedMatch;
    use super::*;
    use crate::backgammon::ids;

    #[test]
    fn ply_conversion_follows_neondojo_convention() {
        assert_eq!(puretd_plies(1).unwrap(), 0);
        assert_eq!(puretd_plies(2).unwrap(), 1);
        assert_eq!(puretd_plies(3).unwrap(), 2);
        assert_eq!(puretd_plies(4).unwrap(), 3);
        assert!(puretd_plies(0).is_err());
        assert!(puretd_plies(5).is_err());
    }

    #[test]
    fn absolute_board_round_trips_with_bars_and_borne_off() {
        let mut abs = [0i32; 26];
        abs[25] = 2; // 2 White on bar
        abs[0] = -1; // 1 Black on bar
        abs[1] = 3;
        abs[6] = 5;
        abs[19] = -4;
        abs[24] = -6;
        // White: 2 + 3 + 5 = 10 on board -> 5 off. Black: 1 + 4 + 6 = 11 -> 4 off.
        let b = board_from_absolute(&abs, 1).unwrap();
        assert_eq!(b.bar, [2, 1]);
        assert_eq!(b.off, [5, 4]);
        assert_eq!(b.turn, 1);
        assert_eq!(b.points[0], 3);
        assert_eq!(b.points[5], 5);
        assert_eq!(b.points[18], -4);
        assert_eq!(b.points[23], -6);
        assert_eq!(board_to_absolute(&b), abs);
    }

    #[test]
    fn match_mwc_to_emg_anchors_single_win_loss_and_dmp() {
        let met = MatchEquityTable::kazaross_xg2();
        let ctx = MatchContext {
            my_away: 5,
            opp_away: 3,
            cube_value: 2,
            cube_owner: MatchCubeOwner::Centered,
            crawford: false,
        };
        let win1 = ctx.terminal_win_mwc(1, &met);
        let loss1 = ctx.terminal_loss_mwc(1, &met);
        assert!((match_mwc_to_emg(win1, &ctx, &met) - 1.0).abs() < 1e-12);
        assert!((match_mwc_to_emg(loss1, &ctx, &met) + 1.0).abs() < 1e-12);

        let dmp = MatchContext {
            my_away: 1,
            opp_away: 1,
            cube_value: 1,
            cube_owner: MatchCubeOwner::Centered,
            crawford: false,
        };
        assert!((match_mwc_to_emg(0.75, &dmp, &met) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn decodes_money_and_match_turns() {
        let init = crate::backgammon::initial_board();
        let pid = ids::position_id(&init, 0);
        let money_mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [3, 1]);
        let money = Turn::decode(&pid, &money_mid).unwrap();
        assert_eq!(money.dice, Some((3, 1)));
        assert!(matches!(
            money.position.scoring,
            Scoring::Money {
                cube: CubeState {
                    owner: CubeOwner::Centered,
                    value: 1,
                    jacoby: true,
                }
            }
        ));

        let match_mid = ids::match_id(7, [2, 4], 2, 1, false, false, 1, [6, 5]);
        let pid_b = ids::position_id(&init, 1);
        let m = Turn::decode(&pid_b, &match_mid).unwrap();
        assert_eq!(m.player, 1);
        assert_eq!(m.dice, Some((6, 5)));
        match m.position.scoring {
            Scoring::Match { ctx } => {
                assert_eq!(ctx.my_away, 3);
                assert_eq!(ctx.opp_away, 5);
                assert_eq!(ctx.cube_value, 2);
                assert_eq!(ctx.cube_owner, MatchCubeOwner::Mine);
                assert!(!ctx.crawford);
            }
            Scoring::Money { .. } => panic!("expected match scoring"),
        }
    }

    #[test]
    fn snapshot_version_matches_all_linked_puretd_crates() {
        let lock = include_str!("../../../Cargo.lock");
        for name in ["puretd-nn", "puretd-search", "puretd-sys"] {
            let entry = format!("name = \"{name}\"\nversion = \"{ENGINE_VERSION}\"");
            assert!(lock.contains(&entry), "{name} must match {ENGINE_VERSION}");
        }
    }

    /// The packager and the release check name the files on their own.
    #[test]
    fn packaging_scripts_bundle_and_require_every_data_file() {
        for (script, text) in [
            (
                "tools/package_macos_app.sh",
                include_str!("../../../tools/package_macos_app.sh"),
            ),
            (
                "tools/check_release_bundle.sh",
                include_str!("../../../tools/check_release_bundle.sh"),
            ),
        ] {
            for file in data_files(Path::new("")) {
                let name = file.to_str().unwrap();
                assert!(text.contains(name), "{script} does not name {name}");
            }
        }
    }

    #[tokio::test]
    async fn real_puretd_deepens_a_screened_play_before_grading() {
        if puretd_home().is_none() {
            return;
        }
        let snapshot = PureTdSnapshot::probe(2).await.unwrap();
        let loaded = load(&snapshot).unwrap();
        let pid = ids::position_id(&crate::backgammon::initial_board(), 0);
        let mid = ids::match_id(7, [2, 4], 1, 3, false, false, 0, [3, 1]);
        let turn = Turn::decode(&pid, &mid).unwrap();
        let preset = AnalysisPreset::Analysis2Ply;
        let screen = FullDepth::Screened(preset);
        let raw = checker_plays(&loaded, &turn, (3, 1), 3, true, screen).unwrap();
        let screened = raw
            .iter()
            .find(|s| s.candidate.plies < Some(3))
            .expect("the opening has more legal plays than the root filter keeps");
        let after = screened.after;
        // Independent reference: search every root move, keeping the same
        // reply filter as the streaming search.
        let Scoring::Match { ctx } = turn.position.scoring else {
            panic!("expected match play");
        };
        let eng = &loaded.prob5_match;
        let mut config = *eng.config();
        config.level1_filter = preset.level1_filter();
        let reference = eng
            .with_met(Arc::clone(eng.met()))
            .with_config(config)
            .unwrap()
            .analyze_match_moves_at_depth(&turn.position.board, (3, 1), ctx, 2)
            .unwrap();
        let expected = reference
            .iter()
            .find(|m| board_to_absolute(&m.state) == after)
            .unwrap();
        assert_eq!(expected.depth, 2);
        let full = match_mwc_to_emg(expected.mwc, &ctx, eng.met());
        assert_ne!(screened.candidate.equity, full);
        let engine = PureTdEngine::new(snapshot);
        for depth in [3, 4] {
            let (analysis, played) = engine
                .analyze_played(&pid, &mid, depth, after)
                .await
                .unwrap();
            let moves = &analysis.candidates;
            assert_eq!(moves.len(), raw.len());
            assert_eq!(moves[played].notation, screened.candidate.notation);
            assert_eq!(moves[played].plies, Some(3));
            assert!((moves[played].equity - full).abs() < 1e-10);
            assert!(moves[0].equity >= moves[played].equity);
            assert!(moves.iter().any(|m| matches!(m.plies, Some(1 | 2))));
            assert!(moves.windows(2).all(|pair| {
                pair[0].plies > pair[1].plies
                    || (pair[0].plies == pair[1].plies && pair[0].equity >= pair[1].equity)
            }));
        }
        let feedback = engine.legal_plays(&pid, &mid, 3).await.unwrap();
        assert_eq!(feedback.len(), reference.len());
        for choice in feedback {
            let m = reference
                .iter()
                .find(|m| board_to_absolute(&m.state) == choice.after)
                .unwrap();
            assert!((choice.equity - match_mwc_to_emg(m.mwc, &ctx, eng.met())).abs() < 1e-10);
        }

        // The money search leaves out the plays it screens. Feedback has them,
        // and values the others as the search does.
        let mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [3, 1]);
        let turn = Turn::decode(&pid, &mid).unwrap();
        let kept = checker_plays(&loaded, &turn, (3, 1), 3, true, screen).unwrap();
        let feedback = engine.legal_plays(&pid, &mid, 3).await.unwrap();
        assert!(kept.len() < feedback.len());
        assert_eq!(feedback.len(), reference.len());
        for play in kept {
            let choice = feedback.iter().find(|c| c.after == play.after).unwrap();
            assert!((choice.equity - play.candidate.equity).abs() < 1e-10);
        }
    }

    /// In both positions the reply filter changes the value of a play that the
    /// search drops.
    #[tokio::test]
    async fn real_puretd_grades_a_dropped_money_play_like_the_searched_ones() {
        if puretd_home().is_none() {
            return;
        }
        let loaded = load(&PureTdSnapshot::probe(2).await.unwrap()).unwrap();
        for (pid, mid, notation, cubeful) in [
            ("d6oCwAP3xhcAAA", "MAEFAAAAAAAA", "6/4 3/2", false),
            ("4HPwATDgc/ABMA", "MAEPAAAAAAAA", "8/2 8/5", true),
        ] {
            let turn = Turn::decode(pid, mid).unwrap();
            let dice = turn.dice.unwrap();
            let every = checker_plays(&loaded, &turn, dice, 3, cubeful, FullDepth::EveryPlay);
            let expected = every
                .unwrap()
                .into_iter()
                .find(|play| play.candidate.notation == notation)
                .unwrap();
            let screen = FullDepth::Screened(AnalysisPreset::Analysis2Ply);
            let kept = checker_plays(&loaded, &turn, dice, 3, cubeful, screen).unwrap();
            assert!(kept.iter().all(|play| play.after != expected.after));

            let graded = graded_plays(&loaded, &turn, 3, cubeful, expected.after).unwrap();
            let played = graded.iter().find(|p| p.after == expected.after).unwrap();
            assert_eq!(played.candidate.plies, Some(3));
            let difference = played.candidate.equity - expected.candidate.equity;
            assert!(
                difference.abs() < 1e-10,
                "{notation} is off by {difference}"
            );
        }
    }

    #[tokio::test]
    async fn real_puretd_evaluates_money_match_cube_and_forced_pass() {
        let Some(_) = puretd_home() else {
            return;
        };
        let snapshot = PureTdSnapshot::probe(2).await.unwrap();
        assert_eq!(snapshot.name(), "PureTD (0.1.8)");
        assert_eq!(
            PureTdSnapshot::installed().await.unwrap().1,
            snapshot.name()
        );

        for version in ["0.1.0", "0.1.2", "0.1.4", "0.1.5", "0.1.6", "0.1.7"] {
            let mut legacy = snapshot.clone();
            legacy.engine_version = version.into();
            assert!(Arc::ptr_eq(
                &load(&snapshot).unwrap(),
                &load(&legacy).unwrap()
            ));
        }
        let mut stale = snapshot.clone();
        stale.engine_version = "0.1.7".into();
        stale.weights_fingerprint = "0".repeat(64);
        assert!(load(&stale).err().unwrap().to_string().contains("changed"));

        let mut unknown = snapshot.clone();
        unknown.engine_version = "0.0.9".into();
        assert!(load(&unknown).is_err());

        let engine = PureTdEngine::new(snapshot);
        assert_eq!(engine.verify().await.unwrap(), "PureTD (0.1.8)");

        // Opening 3-1 in money play at 1..=4 ply: best move is 8/5 6/5.
        // At 4-ply (PureTD Analysis3PlyCube), checker plays cap at 3-ply (native 2-ply).
        let init = crate::backgammon::initial_board();
        let pid = ids::position_id(&init, 0);
        let money_mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [3, 1]);
        let mut eq_3ply = None;
        for plies in [1, 2, 3, 4] {
            let analysis = engine.analyze(&pid, &money_mid, plies, None).await.unwrap();
            assert_eq!(analysis.plies, plies);
            assert!(!analysis.candidates.is_empty());
            assert_eq!(analysis.candidates[0].notation, "8/5 6/5");
            assert_eq!(analysis.candidates[0].probabilities.len(), 6);
            assert_eq!(analysis.candidates[0].plies, Some(plies.min(3)));
            if plies == 3 {
                eq_3ply = Some(analysis.candidates[0].equity);
            } else if plies == 4 {
                assert_eq!(Some(analysis.candidates[0].equity), eq_3ply);
            }
        }

        // Cube decision at opening position (money and 5a-3a match) at 2-ply and 4-ply:
        // never a double, pass == +1.0.
        let cube_money_mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [0, 0]);
        for plies in [2, 4] {
            let (_, reported, cm) = engine
                .cube_equities(&pid, &cube_money_mid, plies)
                .await
                .unwrap();
            assert_eq!(reported, plies);
            assert!((cm.pass - 1.0).abs() < 1e-9);
            assert!(cm.no_double > cm.take);
        }

        let match_mid = ids::match_id(7, [2, 4], 1, 3, false, false, 0, [3, 1]);
        for plies in [2, 3, 4] {
            let match_a = engine.analyze(&pid, &match_mid, plies, None).await.unwrap();
            assert_eq!(match_a.candidates[0].notation, "8/5 6/5");
            assert_eq!(match_a.candidates[0].plies, Some(plies.min(3)));
        }
        let cube_match_mid = ids::match_id(7, [2, 4], 1, 3, false, false, 0, [0, 0]);
        for plies in [2, 4] {
            let (_, reported, cmat) = engine
                .cube_equities(&pid, &cube_match_mid, plies)
                .await
                .unwrap();
            assert_eq!(reported, plies);
            assert!((cmat.pass - 1.0).abs() < 1e-9);
            assert!(cmat.no_double > cmat.take);
        }

        // Forced pass (closed board with checker on bar, roll 6-6), including 4-ply cap.
        let pass_a = engine
            .analyze_checker_choices("Y54pATDg28EBYA", "cAlnAQAAAAAE", 1, true)
            .await
            .unwrap();
        assert_eq!(pass_a.candidates.len(), 1);
        assert_eq!(pass_a.candidates[0].notation, "Cannot move");
        assert!(pass_a.candidates[0].path.is_none());
        let pass_4 = engine
            .analyze_checker_choices("Y54pATDg28EBYA", "cAlnAQAAAAAE", 4, true)
            .await
            .unwrap();
        assert_eq!(pass_4.plies, 4);
        assert_eq!(pass_4.candidates[0].plies, Some(3));
        assert_eq!(pass_4.candidates[0].notation, "Cannot move");

        // Bot play remains capped at 1..=3 ply.
        assert!(engine.choose_checker(&pid, &money_mid, 4).await.is_err());
        assert!(engine.choose_cube(&pid, &cube_money_mid, 4).await.is_err());

        // Short SGF game analysis (both checker and cube decisions) + played-move lookup.
        let sgf = "(;GM[6]FF[4]MI[length:7][ws:0][bs:0];W[31hefe];B[42qusu])";
        let game = engine.analyze_game(sgf, 1, 2).await.unwrap();
        assert!(game.cube_enabled);
        assert_eq!(game.game_no, 1);
        assert!(game.engine.starts_with("PureTD"));
        let checker_decisions: Vec<_> = game
            .decisions
            .iter()
            .filter(|d| d.kind == "checker")
            .collect();
        assert_eq!(checker_decisions.len(), 2);
        assert_eq!(checker_decisions[0].best, "8/5 6/5");
        assert!(
            game.decisions
                .iter()
                .any(|d| d.kind == "cube" && d.cube_evaluation.is_some()),
            "expected at least one cube decision in a 7-point match game"
        );
        let game4 = engine.analyze_game(sgf, 1, 4).await.unwrap();
        assert!(
            game4
                .decisions
                .iter()
                .any(|d| d.kind == "cube" && d.cube_evaluation.is_some()),
            "expected 4-ply cube decision in a 7-point match game"
        );
        let checkers4: Vec<_> = game4
            .decisions
            .iter()
            .filter(|d| d.kind == "checker")
            .collect();
        assert_eq!(checkers4.len(), 2);
        assert!(checkers4.iter().all(|d| {
            d.checker_candidates[0].plies == Some(3)
                && d.checker_candidates
                    .iter()
                    .all(|c| matches!(c.plies, Some(1..=3)))
        }));

        // Legal plays (used by live play tutor feedback) and analyze_played (practice grading).
        let plays = engine.legal_plays(&pid, &money_mid, 1).await.unwrap();
        assert!(!plays.is_empty());
        let after = plays[0].after;
        let (played_a, played_idx) = engine
            .analyze_played(&pid, &money_mid, 1, after)
            .await
            .unwrap();
        assert_eq!(played_idx, 0);
        assert_eq!(played_a.candidates[0].notation, "8/5 6/5");

        // Bot play: choose_checker (money + forced pass), choose_cube, accepts_resignation.
        for plies in [1, 2, 3] {
            let chosen = engine
                .choose_checker(&pid, &money_mid, plies)
                .await
                .unwrap();
            assert_eq!(chosen, Some(after));
        }
        let pass_choice = engine
            .choose_checker("Y54pATDg28EBYA", "cAlnAQAAAAAE", 1)
            .await
            .unwrap();
        assert_eq!(pass_choice, None);

        let money_cube = engine.choose_cube(&pid, &cube_money_mid, 2).await.unwrap();
        assert!(!money_cube.double);
        assert!(money_cube.take);

        let match_cube = engine.choose_cube(&pid, &cube_match_mid, 2).await.unwrap();
        assert!(!match_cube.double);
        assert!(match_cube.take);

        // At the opening position (near-even equity), the bot accepts a single-game
        // resignation from player 0 (both pre-roll and post-roll, money and match).
        assert!(
            engine
                .accepts_resignation(&pid, &cube_money_mid, 1, 0, 1)
                .await
                .unwrap()
        );
        assert!(
            engine
                .accepts_resignation(&pid, &money_mid, 1, 0, 1)
                .await
                .unwrap()
        );
        assert!(
            engine
                .accepts_resignation(&pid, &cube_match_mid, 1, 0, 1)
                .await
                .unwrap()
        );
    }

    #[test]
    fn rollout_vr_plies_follows_truncation_policy() {
        assert_eq!(rollout_vr_plies(false, None), 0);
        assert_eq!(rollout_vr_plies(false, Some(5)), 0);
        assert_eq!(rollout_vr_plies(true, None), 6);
        assert_eq!(rollout_vr_plies(true, Some(5)), 5);
        assert_eq!(rollout_vr_plies(true, Some(12)), 12);
        assert_eq!(rollout_vr_plies(true, Some(24)), 12);
    }

    /// A recorded double with a dead cube (the doubler's score plus the cube
    /// reaches the match length) leaves that cube decision and its answer
    /// unevaluated; every other decision of the game is analysed, the live
    /// double as before. Both colours.
    #[tokio::test]
    async fn a_dead_cube_double_leaves_only_that_cube_action_unevaluated() {
        let Some(_) = puretd_home() else {
            return;
        };
        let engine = PureTdEngine::new(PureTdSnapshot::probe(2).await.unwrap());
        // 3-point match. The trailer doubles a live cube (0 + 1 < 3), the
        // leader takes and redoubles a dead cube (1 + 2 = 3).
        let games = [
            (
                0,
                "(;GM[6]MI[length:3][ws:1][bs:0];W[31hefe];B[double];W[take];B[42qusu]\
                 ;W[double];B[take];W[31mjfe];B[63agad])",
                [
                    (0, "checker", "evaluated"),
                    (1, "cube", "evaluated"),
                    (0, "cube", "evaluated"),
                    (1, "checker", "evaluated"),
                    (0, "cube", "unavailable"),
                    (1, "cube", "unavailable"),
                    (0, "checker", "evaluated"),
                    (1, "checker", "evaluated"),
                ]
                .as_slice(),
            ),
            (
                1,
                "(;GM[6]MI[length:3][ws:0][bs:1];B[31qtst];W[double];B[take];W[42hdfd]\
                 ;B[double];W[drop])",
                [
                    (1, "checker", "evaluated"),
                    (0, "cube", "evaluated"),
                    (1, "cube", "evaluated"),
                    (0, "checker", "evaluated"),
                    (1, "cube", "unavailable"),
                    (0, "cube", "unavailable"),
                ]
                .as_slice(),
            ),
        ];
        for (leader, sgf, expected) in games {
            let game = engine.analyze_game(sgf, 1, 1).await.unwrap();
            let shape: Vec<_> = game
                .decisions
                .iter()
                .map(|d| (d.player, d.kind.as_str(), d.evaluation_status.as_str()))
                .collect();
            assert_eq!(shape, expected, "leader {leader}");
            for (index, decision) in game.decisions.iter().enumerate() {
                assert_eq!(decision.decision_no, index as i32 + 1);
                if decision.evaluation_status == "unavailable" {
                    assert_eq!(decision.player == leader, decision.played == "double");
                    assert_eq!((decision.played_equity, decision.best_equity), (None, None));
                    assert_eq!(decision.equity_loss, 0.0);
                    assert_eq!(decision.severity, "none");
                    assert!(decision.cube_evaluation.is_none());
                    assert!(decision.best.is_empty());
                } else {
                    assert!(
                        crate::match_analysis::evaluated_equities(decision).is_some(),
                        "leader {leader}: {decision:?}"
                    );
                }
            }
            // The live double is valued exactly as a cube decision alone.
            let prepared = PreparedMatch::parse(sgf).unwrap();
            let offer = prepared
                .game(1)
                .unwrap()
                .events
                .iter()
                .find(|event| event.kind == "cube")
                .unwrap();
            let (_, _, cube) = engine
                .cube_equities(&offer.position_id, &offer.match_id, 1)
                .await
                .unwrap();
            let doubled = &game.decisions[1];
            assert_eq!(doubled.played, "double");
            let evaluation = doubled.cube_evaluation.as_ref().unwrap();
            assert_eq!(
                (
                    evaluation.no_double,
                    evaluation.double_take,
                    evaluation.double_pass
                ),
                (cube.no_double, cube.take, cube.pass),
                "leader {leader}"
            );
            let answer = game.decisions[2].cube_evaluation.as_ref().unwrap();
            assert_eq!(answer.double_take, -cube.take, "leader {leader}");
        }
    }

    #[tokio::test]
    async fn real_puretd_rolls_out_money_and_match_checker_and_cube() {
        let Some(_) = puretd_home() else {
            return;
        };
        let snapshot = PureTdSnapshot::probe(2).await.unwrap();
        let engine = PureTdEngine::new(snapshot);
        let init = crate::backgammon::initial_board();
        let money_mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [3, 1]);
        let match_mid = ids::match_id(7, [2, 4], 1, 3, false, false, 0, [3, 1]);
        let cube_money_mid = ids::match_id(0, [0, 0], 1, 3, false, true, 0, [0, 0]);
        let cube_match_mid = ids::match_id(7, [2, 4], 1, 3, false, false, 0, [0, 0]);

        // Two distinct legal plays for opening 3-1: 8/5 6/5 vs 24/21 24/23.
        let paths = crate::backgammon::checker_paths(&init, 0, [3, 1]).unwrap();
        let mut distinct = Vec::new();
        for path in paths {
            if !distinct.contains(&path.board) {
                distinct.push(path.board);
            }
            if distinct.len() == 2 {
                break;
            }
        }
        assert_eq!(distinct.len(), 2);

        // 1. Money cubeful checker rollout (with VR) is deterministic for same seed.
        let money_req = PureTdRollout {
            match_id: money_mid.clone(),
            before: init,
            after: distinct.clone(),
            plies: 1,
            trials: 36,
            truncation: Some(4),
            seed: 42,
            cubeful: true,
            variance_reduction: true,
        };
        let mut progress_seen = Vec::new();
        let first = engine
            .rollout(money_req.clone(), |done| {
                progress_seen.push(done);
                async { Ok(()) }
            })
            .await
            .unwrap();
        let repeat = engine
            .rollout(money_req, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(first, repeat);
        assert_eq!(first.trials, 36);
        assert_eq!(first.lines.len(), 2);
        assert!(first.gap_error.unwrap() > 0.0);
        for line in &first.lines {
            assert!(line.standard_error > 0.0);
            assert_eq!(line.probabilities.len(), 6);
        }

        // 2. Money cubeless checker rollout.
        let cubeless_req = PureTdRollout {
            match_id: ids::match_id(0, [0, 0], 1, 3, false, false, 0, [3, 1]),
            before: init,
            after: distinct.clone(),
            plies: 1,
            trials: 36,
            truncation: Some(4),
            seed: 42,
            cubeful: false,
            variance_reduction: true,
        };
        let cubeless = engine
            .rollout(cubeless_req, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(cubeless.lines.len(), 2);
        assert!(cubeless.gap_error.unwrap() > 0.0);

        // 3. Match cubeful checker rollout (EMG units, paired SE, 6 probabilities).
        let match_req = PureTdRollout {
            match_id: match_mid,
            before: init,
            after: distinct,
            plies: 1,
            trials: 36,
            truncation: Some(4),
            seed: 42,
            cubeful: true,
            variance_reduction: true,
        };
        let match_res = engine
            .rollout(match_req, |_| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(match_res.lines.len(), 2);
        assert!(match_res.gap_error.unwrap() > 0.0);
        for line in &match_res.lines {
            assert!(line.standard_error > 0.0);
            assert_eq!(line.probabilities.len(), 6);
        }

        // 4. Money & match cube rollouts (no_double > double_take at opening).
        for mid in [cube_money_mid, cube_match_mid] {
            let cube_req = PureTdRollout {
                match_id: mid,
                before: init,
                after: Vec::new(),
                plies: 1,
                trials: 36,
                truncation: Some(4),
                seed: 7,
                cubeful: true,
                variance_reduction: true,
            };
            let cube_res = engine
                .rollout(cube_req, |_| async { Ok(()) })
                .await
                .unwrap();
            assert_eq!(cube_res.lines.len(), 2);
            assert_eq!(cube_res.gap_error, None);
            assert!(cube_res.lines[0].equity > cube_res.lines[1].equity);
        }
    }
}
