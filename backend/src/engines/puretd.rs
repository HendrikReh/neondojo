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

use super::replay::{PreparedGame, PreparedMatch};
use super::{PairedRolloutLine, PairedRolloutLines};
use crate::backgammon::ids::{Field, MatchId};
use crate::engine::{Analysis, Candidate, CubeEquities};
use crate::match_analysis::{
    AnalyzedGame, decision, evaluated_cube_decision, requires_cube_analysis, unavailable_decision,
};
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use puretd_search::{
    AnalysisPreset, BearoffLookup, BearoffStore, CancelToken, CandidateRolloutStats, CubeLevels,
    CubeOwner, CubeState, Engine, EngineMode, MatchContext, MatchCubeOwner, MatchEquityTable,
    RolloutConfig, SearchConfig, SearchError, default_all_core_threads,
};
use puretd_sys::{BAR_SENTINEL, BoardState, MAX_PLAYS, OFF_SENTINEL, Play, get_legal_plays};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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
pub(crate) const ENGINE_VERSION: &str = "0.1.6";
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
            let loaded = load(&snapshot)?;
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
    let mut hash = Sha256::new();
    for path in data_files(home) {
        let bytes = std::fs::read(&path)
            .with_context(|| format!("PureTD cannot read {}", path.display()))?;
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    Ok(format!("{:x}", hash.finalize()))
}

struct LoadedPureTd {
    /// Cubeful money engine (`cubeful_money_768_768_512_256_256.bin` + bearoff).
    cubeful_money: Engine,
    /// Match-play engine (`cubeless_prob5_768_768_512_256_256.bin` + Kazaross-XG2 MET + bearoff).
    prob5_match: Engine,
    /// Cubeless engine sharing `prob5_match`'s weights + bearoff with cube folding disabled.
    prob5_cubeless: Engine,
}

type CacheKey = (String, String, u32);

fn cache() -> &'static Mutex<HashMap<CacheKey, Arc<LoadedPureTd>>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, Arc<LoadedPureTd>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn search_err(err: SearchError) -> anyhow::Error {
    anyhow!("PureTD evaluation failed: {err}")
}

fn load(snapshot: &PureTdSnapshot) -> Result<Arc<LoadedPureTd>> {
    // 0.1.6 batches match evaluations with the same weights. Older profiles
    // still require the same network and bearoff fingerprint below.
    ensure!(
        matches!(
            snapshot.engine_version.as_str(),
            ENGINE_VERSION | "0.1.5" | "0.1.4" | "0.1.2" | "0.1.0"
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
    let mut guard = cache()
        .lock()
        .map_err(|_| anyhow!("PureTD engine cache poisoned"))?;
    if let Some(loaded) = guard.get(&key) {
        return Ok(Arc::clone(loaded));
    }
    ensure!(
        fingerprint(&home)? == snapshot.weights_fingerprint,
        "The PureTD weights in {} changed since this profile was saved",
        home.display()
    );

    let [cf_path, p5_path, bo_path] = data_files(&home);
    let bearoff: Arc<dyn BearoffLookup> = Arc::new(
        BearoffStore::open(&bo_path)
            .map_err(|e| anyhow!("PureTD cannot open bearoff {}: {e}", bo_path.display()))?,
    );
    let met = Arc::new(MatchEquityTable::kazaross_xg2());
    let threads = (snapshot.threads as usize).max(1);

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

    let loaded = Arc::new(LoadedPureTd {
        cubeful_money,
        prob5_match,
        prob5_cubeless,
    });
    guard.insert(key, Arc::clone(&loaded));
    Ok(loaded)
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

/// Format PureTD `Play` steps into NeonDojo checker notation (marking hits).
fn play_notation(absolute: &[i32; 26], player: i32, play: &Play) -> String {
    let n = (play.num_moves.max(0) as usize).min(play.moves.len());
    if n == 0 {
        return "Cannot move".into();
    }
    let mut local = crate::backgammon::local_board(absolute, player);
    let mut parts = Vec::with_capacity(n);
    for step in &play.moves[..n] {
        let from: usize = if step.src == BAR_SENTINEL {
            25
        } else if player == 0 {
            (step.src + 1) as usize
        } else {
            (24 - step.src) as usize
        };
        let to: usize = if step.dst == OFF_SENTINEL {
            0
        } else if player == 0 {
            (step.dst + 1) as usize
        } else {
            (24 - step.dst) as usize
        };
        let hit = (1..25).contains(&to) && local[to] == -1;
        local[from] -= 1;
        if to > 0 {
            if hit {
                local[to] = 0;
            }
            local[to] += 1;
        }
        parts.push(crate::backgammon::notation::format_step(from, to, hit));
    }
    parts.join(" ")
}

#[derive(Clone, Copy, Debug)]
enum Scoring {
    Money { cube: CubeState },
    Match { ctx: MatchContext },
}

#[derive(Clone)]
struct Turn {
    absolute: [i32; 26],
    board: BoardState,
    player: i32,
    dice: Option<(i32, i32)>,
    scoring: Scoring,
    can_double: bool,
}

impl Turn {
    fn decode(position_id: &str, match_id: &str) -> Result<Self> {
        let absolute: [i32; 26] = crate::backgammon::ids::decode_board(position_id, match_id)?
            .try_into()
            .ok()
            .context("Invalid board length")?;
        Self::at(absolute, match_id)
    }

    fn at(absolute: [i32; 26], match_id: &str) -> Result<Self> {
        let id = MatchId::decode(match_id).context("Invalid GNUbg Match ID")?;
        ensure!(
            id.get(Field::GAME_STATE) == 1,
            "PureTD requires an active game"
        );
        ensure!(
            id.get(Field::RESIGNED) == 0,
            "PureTD cannot evaluate a resignation"
        );
        let player = id.get(Field::ON_ROLL);
        let board = board_from_absolute(&absolute, player)?;
        let cube_val = 1u32 << id.get(Field::CUBE_LOG2);
        let owner_raw = id.get(Field::CUBE_OWNER);
        let length = id.get(Field::LENGTH);

        let scoring = if length == 0 {
            let owner = match owner_raw {
                3 => CubeOwner::Centered,
                0 => CubeOwner::White,
                1 => CubeOwner::Black,
                _ => bail!("Invalid cube owner"),
            };
            Scoring::Money {
                cube: CubeState::new(owner, cube_val, id.get(Field::NO_JACOBY) == 0),
            }
        } else {
            let scores = [id.get(Field::SCORE_0), id.get(Field::SCORE_1)];
            ensure!(
                scores.iter().all(|&score| score < length),
                "Match has already ended"
            );
            let my_away = length - scores[player as usize];
            let opp_away = length - scores[(1 - player) as usize];
            ensure!(
                my_away.max(opp_away) <= MAX_AWAY,
                "PureTD cannot evaluate {my_away}-away vs {opp_away}-away (supported up to {MAX_AWAY}-away per player)"
            );
            let cube_owner = match owner_raw {
                3 => MatchCubeOwner::Centered,
                o if o == player => MatchCubeOwner::Mine,
                o if o == 1 - player => MatchCubeOwner::Theirs,
                _ => bail!("Invalid cube owner"),
            };
            let cube_u8 = u8::try_from(cube_val.min(64)).unwrap_or(64);
            let crawford = id.get(Field::CRAWFORD) == 1
                && (my_away == 1 || opp_away == 1)
                && cube_val == 1
                && cube_owner == MatchCubeOwner::Centered;
            Scoring::Match {
                ctx: MatchContext {
                    my_away: my_away as u8,
                    opp_away: opp_away as u8,
                    cube_value: cube_u8,
                    cube_owner,
                    crawford,
                },
            }
        };

        let dice = match (id.get(Field::DIE_0), id.get(Field::DIE_1)) {
            (0, 0) => None,
            (d1 @ 1..=6, d2 @ 1..=6) => Some((d1, d2)),
            _ => bail!("Invalid Match ID dice"),
        };

        Ok(Self {
            absolute,
            board,
            player,
            dice,
            scoring,
            can_double: id.can_double(player),
        })
    }
}

struct Scored {
    candidate: Candidate,
    after: [i32; 26],
}

fn ranked(mut scored: Vec<Scored>) -> Vec<Candidate> {
    scored
        .iter_mut()
        .enumerate()
        .for_each(|(i, s)| s.candidate.rank = i as i32 + 1);
    scored.into_iter().map(|s| s.candidate).collect()
}

/// Evaluate a single successor board `after` (opponent's turn) from the mover's
/// view at `puretd_depth` (`0..=2`), in NeonDojo's equity units.
fn evaluate_successor(
    loaded: &LoadedPureTd,
    turn: &Turn,
    after: &BoardState,
    puretd_depth: u8,
    cubeful: bool,
) -> Result<(f64, [f64; 6])> {
    let mut sc_p5 = loaded.prob5_match.new_scratch();
    let probs = successor_probabilities(&loaded.prob5_match, after, &mut sc_p5)?;

    let equity = match turn.scoring {
        Scoring::Money { cube } => {
            if after.is_game_over() {
                let gr = after.game_result();
                if !cubeful || cube.gammons_count() {
                    f64::from(gr)
                } else {
                    1.0
                }
            } else if cubeful {
                let mut sc_cf = loaded.cubeful_money.new_scratch();
                let opp_v = loaded
                    .cubeful_money
                    .eval_pre_cube(after, Some(cube), puretd_depth, &mut sc_cf)
                    .map_err(search_err)?;
                -opp_v
            } else {
                let mut sc_cl = loaded.prob5_cubeless.new_scratch();
                let opp_v = loaded
                    .prob5_cubeless
                    .eval_pre_cube(after, None, puretd_depth, &mut sc_cl)
                    .map_err(search_err)?;
                -opp_v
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
                // Match the streaming search's reply filter on a shared handle.
                // The single-board API reads its filter from the engine config.
                let mut config = *eng.config();
                if puretd_depth == 2 {
                    config.level1_filter = AnalysisPreset::Analysis2Ply.level1_filter();
                }
                let opp_mwc = eng
                    .with_met(Arc::clone(met))
                    .with_config(config)
                    .map_err(search_err)?
                    .eval_match_pre_cube(after, ctx.flipped(), puretd_depth)
                    .map_err(search_err)?;
                1.0 - opp_mwc
            };
            match_mwc_to_emg(mover_mwc, &ctx, met)
        }
    };
    super::validate_evaluation(equity, &probs).context("Invalid PureTD evaluation")?;
    Ok((equity, probs))
}

/// The bot's cube actions in a position: whether the player on roll doubles
/// (not "too good") and whether the opponent takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PureTdCubeChoice {
    pub double: bool,
    pub take: bool,
}

/// PureTD ranks match plays by depth first, then equity. A screened move
/// retains its earlier score. Even at 4-ply, checker search caps at 3-ply.
fn checker_plays(
    loaded: &LoadedPureTd,
    turn: &Turn,
    dice: (i32, i32),
    neondojo_plies: i32,
    cubeful: bool,
    preset_2ply: AnalysisPreset,
) -> Result<Vec<Scored>> {
    let depth = puretd_plies(neondojo_plies)?;
    let checker_depth = depth.min(AnalysisPreset::Analysis3PlyCube.checker_max_depth());
    let checker_neondojo_plies = neondojo_plies.min(3);
    let mut sc_p5 = loaded.prob5_match.new_scratch();
    let cancel = puretd_search::CancelToken::new();

    let mut out = Vec::new();
    match turn.scoring {
        Scoring::Money { cube } => {
            let (eng, cube_arg) = if cubeful {
                (&loaded.cubeful_money, Some(cube))
            } else {
                (&loaded.prob5_cubeless, None)
            };
            let moves = if checker_depth == 2 {
                eng.analyze_moves_streaming(
                    &turn.board,
                    dice,
                    cube_arg,
                    preset_2ply,
                    &cancel,
                    |_| {},
                )
                .map_err(search_err)?
            } else {
                let mut sc = eng.new_scratch();
                eng.analyze_moves(&turn.board, dice, cube_arg, checker_depth, &mut sc)
                    .map_err(search_err)?
            };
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
            let moves = if checker_depth == 2 {
                eng.analyze_match_moves_streaming(
                    &turn.board,
                    dice,
                    ctx,
                    preset_2ply,
                    &cancel,
                    |_| {},
                )
                .map_err(search_err)?
            } else {
                eng.analyze_match_moves_at_depth(&turn.board, dice, ctx, checker_depth)
                    .map_err(search_err)?
            };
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
        let passed = turn.board.switched_turn();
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
    ensure!(turn.can_double, "The player on roll cannot double");
    let depth = puretd_plies(neondojo_plies)?;
    let cancel = puretd_search::CancelToken::new();
    let mut sc_p5 = loaded.prob5_match.new_scratch();
    let probs = board_probabilities(&loaded.prob5_match, &turn.board, &mut sc_p5)?;

    let (no_double, take, pass) = match turn.scoring {
        Scoring::Money { cube } => {
            let ev = if depth == 3 {
                let mut sc = loaded.cubeful_money.new_scratch();
                loaded
                    .cubeful_money
                    .analyze_cube_preset(
                        &turn.board,
                        cube,
                        AnalysisPreset::Analysis3PlyCube,
                        &mut sc,
                    )
                    .map_err(search_err)?
            } else if depth == 2 {
                loaded
                    .cubeful_money
                    .analyze_cube_streaming(
                        &turn.board,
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
                    .analyze_cube(&turn.board, cube, depth, &mut sc)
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
                    .analyze_match_cube(&turn.board, ctx, AnalysisPreset::Analysis3PlyCube)
                    .map_err(search_err)?
            } else if depth == 2 {
                loaded
                    .prob5_match
                    .analyze_match_cube_streaming(
                        &turn.board,
                        ctx,
                        AnalysisPreset::Analysis2Ply,
                        &cancel,
                        |_| {},
                    )
                    .map_err(search_err)?
            } else {
                loaded
                    .prob5_match
                    .analyze_match_cube_at_depth(&turn.board, ctx, depth)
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
fn cube_choice(
    loaded: &LoadedPureTd,
    turn: &Turn,
    neondojo_plies: i32,
) -> Result<PureTdCubeChoice> {
    ensure!(turn.can_double, "The player on roll cannot double");
    let depth = puretd_plies(neondojo_plies)?;
    ensure!(depth <= 2, "PureTD bot cube play supports 1..=3 ply");
    let cancel = puretd_search::CancelToken::new();
    match turn.scoring {
        Scoring::Money { cube } => {
            let ev = if depth == 2 {
                loaded
                    .cubeful_money
                    .analyze_cube_streaming(
                        &turn.board,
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
                    .analyze_cube(&turn.board, cube, depth, &mut sc)
                    .map_err(search_err)?
            };
            Ok(PureTdCubeChoice {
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
                        &turn.board,
                        ctx,
                        AnalysisPreset::Play2Ply,
                        &cancel,
                        |_| {},
                    )
                    .map_err(search_err)?
            } else {
                loaded
                    .prob5_match
                    .analyze_match_cube_at_depth(&turn.board, ctx, depth)
                    .map_err(search_err)?
            };
            Ok(PureTdCubeChoice {
                double: dec.offer_double,
                take: dec.take,
            })
        }
    }
}

/// Resignation value of `level` (1 single, 2 gammon, 3 backgammon) from
/// `turn.player`'s perspective in NeonDojo's equity units (per cube value in
/// money play, EMG at the current cube in match play).
fn resignation_value(turn: &Turn, resigner: i32, level: i32, met: &MatchEquityTable) -> f64 {
    match turn.scoring {
        Scoring::Money { cube } => {
            let sign = if turn.player == resigner { -1.0 } else { 1.0 };
            let points = if cube.jacoby && cube.owner == CubeOwner::Centered {
                1
            } else {
                level
            };
            sign * f64::from(points)
        }
        Scoring::Match { ctx } => {
            let mwc = if turn.player == resigner {
                ctx.terminal_loss_mwc(level, met)
            } else {
                ctx.terminal_win_mwc(level, met)
            };
            match_mwc_to_emg(mwc, &ctx, met)
        }
    }
}

fn path_notation(turn: &Turn, after: [i32; 26]) -> Option<String> {
    let (d1, d2) = turn.dice?;
    let path = crate::backgammon::checker_paths(&turn.absolute, turn.player, [d1, d2])
        .ok()?
        .into_iter()
        .find(|path| path.board == after)?;
    let mut local = crate::backgammon::local_board(&turn.absolute, turn.player);
    let parts: Vec<String> = path
        .steps
        .iter()
        .map(|&(from, to, _)| {
            let hit = (1..25).contains(&to) && local[to] == -1;
            local[from] -= 1;
            if to > 0 {
                if hit {
                    local[to] = 0;
                }
                local[to] += 1;
            }
            crate::backgammon::notation::format_step(from, to, hit)
        })
        .collect();
    Some(if parts.is_empty() {
        "Cannot move".into()
    } else {
        parts.join(" ")
    })
}

/// Match review and practice grade one board. Live feedback compares every
/// legal board, so it needs all of them at the requested checker depth.
fn graded_plays(
    loaded: &LoadedPureTd,
    turn: &Turn,
    neondojo_plies: i32,
    cubeful: bool,
    played: Option<[i32; 26]>,
) -> Result<Vec<Scored>> {
    let dice = turn.dice.context("Missing dice")?;
    let mut scored = checker_plays(
        loaded,
        turn,
        dice,
        neondojo_plies,
        cubeful,
        AnalysisPreset::Analysis2Ply,
    )?;
    let checker_neondojo_plies = neondojo_plies.min(3);
    let checker_depth = puretd_plies(checker_neondojo_plies)?;
    let evaluate = |after: &[i32; 26]| {
        let board = board_from_absolute(after, 1 - turn.player)?;
        evaluate_successor(loaded, turn, &board, checker_depth, cubeful)
    };
    let mut rerank = false;
    for play in &mut scored {
        if played.is_some_and(|after| play.after != after)
            || play.candidate.plies == Some(checker_neondojo_plies)
        {
            continue;
        }
        let (equity, probs) = evaluate(&play.after)?;
        play.candidate.equity = equity;
        play.candidate.probabilities = probs.to_vec();
        play.candidate.plies = Some(checker_neondojo_plies);
        rerank = true;
    }
    if let Some(after) = played
        && !scored.iter().any(|s| s.after == after)
    {
        let notation = if after == turn.absolute {
            "Cannot move".into()
        } else {
            path_notation(turn, after).context("The played board is not a legal play")?
        };
        let (equity, probs) = evaluate(&after)?;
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
        rerank = true;
    }
    if rerank {
        scored.sort_by(|a, b| {
            b.candidate
                .plies
                .cmp(&a.candidate.plies)
                .then_with(|| b.candidate.equity.total_cmp(&a.candidate.equity))
        });
    }
    Ok(scored)
}

/// Break exact equity ties in favor of the played move.
fn with_played(
    loaded: &LoadedPureTd,
    turn: &Turn,
    neondojo_plies: i32,
    cubeful: bool,
    after: [i32; 26],
) -> Result<(Vec<Candidate>, usize)> {
    let mut scored = graded_plays(loaded, turn, neondojo_plies, cubeful, Some(after))?;
    let mut played = scored
        .iter()
        .position(|s| s.after == after)
        .context("PureTD omitted the played checker move")?;
    if played > 0 && scored[played].candidate.equity == scored[0].candidate.equity {
        scored[..=played].rotate_right(1);
        played = 0;
    }
    Ok((ranked(scored), played))
}

pub(crate) struct PureTdLegalPlay {
    pub after: [i32; 26],
    pub equity: f64,
    pub probabilities: Vec<f64>,
}

/// PureTD engine bound to an immutable [`PureTdSnapshot`].
#[derive(Clone, Debug)]
pub struct PureTdEngine {
    snapshot: PureTdSnapshot,
}

impl PureTdEngine {
    pub fn new(snapshot: PureTdSnapshot) -> Self {
        Self { snapshot }
    }

    pub fn snapshot(&self) -> &PureTdSnapshot {
        &self.snapshot
    }

    pub fn version(&self) -> String {
        self.snapshot.name()
    }

    pub fn home(&self) -> &str {
        &self.snapshot.puretd_home
    }

    /// Same installation valuing checker plays without the doubling cube.
    pub(crate) fn for_cubeless_checker(mut self) -> Self {
        self.snapshot.cubeless = true;
        self
    }

    pub(crate) fn check_depth(plies: i32) -> Result<i32> {
        ensure!(
            super::EngineId::PureTd.depths("analysis").contains(&plies),
            "PureTD does not analyse at {plies}-ply"
        );
        let _ = puretd_plies(plies)?;
        Ok(plies)
    }

    pub(crate) fn check_play_depth(plies: i32) -> Result<i32> {
        ensure!(
            super::EngineId::PureTd.depths("play").contains(&plies),
            "PureTD does not play at {plies}-ply"
        );
        let _ = puretd_plies(plies)?;
        Ok(plies)
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&LoadedPureTd) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let snapshot = self.snapshot.clone();
        tokio::task::spawn_blocking(move || {
            let loaded = load(&snapshot)?;
            work(&loaded)
        })
        .await
        .context("PureTD evaluation stopped")?
    }

    /// Installation check: saved files load with matching fingerprint and pass
    /// a real opening-position evaluation.
    pub async fn verify(&self) -> Result<String> {
        self.run(check_evaluation).await?;
        Ok(self.version())
    }

    pub async fn analyze(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        dice: Option<[i32; 2]>,
    ) -> Result<Analysis> {
        Self::check_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        let dice = dice
            .map(|[d1, d2]| (d1, d2))
            .or(turn.dice)
            .context("PureTD needs the dice to analyse checker plays")?;
        ensure!(
            (1..=6).contains(&dice.0) && (1..=6).contains(&dice.1),
            "Invalid dice"
        );
        let cubeful = !self.snapshot.cubeless;
        let scored = self
            .run(move |loaded| {
                checker_plays(
                    loaded,
                    &turn,
                    dice,
                    plies,
                    cubeful,
                    AnalysisPreset::Analysis2Ply,
                )
            })
            .await?;
        Ok(Analysis {
            engine: self.version(),
            plies,
            cube_enabled: Some(cubeful),
            candidates: ranked(scored),
        })
    }

    pub async fn analyze_rolls<F>(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        rolls: &[[i32; 2]],
        mut evaluated: impl FnMut(usize) -> F,
    ) -> Result<Vec<Analysis>>
    where
        F: std::future::Future<Output = Result<()>>,
    {
        Self::check_depth(plies)?;
        let mut analyses = Vec::with_capacity(rolls.len());
        for &dice in rolls {
            analyses.push(
                self.analyze(position_id, match_id, plies, Some(dice))
                    .await?,
            );
            evaluated(analyses.len()).await?;
        }
        Ok(analyses)
    }

    pub async fn analyze_checker_choices(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        forced_pass: bool,
    ) -> Result<Analysis> {
        let result = self.analyze(position_id, match_id, plies, None).await?;
        ensure!(
            !forced_pass
                || result.candidates.len() == 1 && result.candidates[0].notation == "Cannot move",
            "Expected a forced pass but PureTD returned playable moves"
        );
        Ok(result)
    }

    pub(crate) async fn legal_plays(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<Vec<PureTdLegalPlay>> {
        Self::check_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        let dice = turn
            .dice
            .context("PureTD needs the dice to analyse checker plays")?;
        ensure!(
            (1..=6).contains(&dice.0) && (1..=6).contains(&dice.1),
            "Invalid dice"
        );
        let cubeful = !self.snapshot.cubeless;
        let scored = self
            .run(move |loaded| graded_plays(loaded, &turn, plies, cubeful, None))
            .await?;
        Ok(scored
            .into_iter()
            .map(|s| PureTdLegalPlay {
                after: s.after,
                equity: s.candidate.equity,
                probabilities: s.candidate.probabilities,
            })
            .collect())
    }

    /// Best legal checker play for bot play, returning its resulting absolute
    /// board (or `None` on a forced pass).
    pub(crate) async fn choose_checker(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<Option<[i32; 26]>> {
        Self::check_play_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        let dice = turn.dice.context("PureTD needs the dice to play")?;
        ensure!(
            (1..=6).contains(&dice.0) && (1..=6).contains(&dice.1),
            "Invalid dice"
        );
        let cubeful = !self.snapshot.cubeless;
        self.run(move |loaded| {
            let scored = checker_plays(
                loaded,
                &turn,
                dice,
                plies,
                cubeful,
                AnalysisPreset::Play2Ply,
            )?;
            Ok(scored
                .first()
                .filter(|best| best.candidate.path.is_some())
                .map(|best| best.after))
        })
        .await
    }

    /// Bot cube decision before the roll (and while a double awaits response).
    pub(crate) async fn choose_cube(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<PureTdCubeChoice> {
        Self::check_play_depth(plies)?;
        ensure!(
            !self.snapshot.cubeless,
            "A cubeless PureTD profile has no cube decisions"
        );
        let turn = Turn::decode(position_id, match_id)?;
        ensure!(turn.can_double, "The player on roll cannot double");
        self.run(move |loaded| cube_choice(loaded, &turn, plies))
            .await
    }

    /// Whether the bot (`resigner`'s opponent) accepts a resignation of `level`
    /// (1 single, 2 gammon, 3 backgammon) at `plies`.
    pub(crate) async fn accepts_resignation(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        resigner: i32,
        level: i32,
    ) -> Result<bool> {
        Self::check_play_depth(plies)?;
        ensure!((1..=3).contains(&level), "Invalid resignation level");
        ensure!(matches!(resigner, 0 | 1), "Invalid resigning player");
        let id = MatchId::decode(match_id).context("Invalid GNUbg Match ID")?;
        ensure!(
            id.get(Field::DOUBLED) == 0,
            "Cannot resign with cube response pending"
        );
        let turn = Turn::decode(position_id, match_id)?;
        let depth = puretd_plies(plies)?;
        let cubeful = !self.snapshot.cubeless;
        self.run(move |loaded| {
            let playing_on = match turn.dice {
                Some(dice) => {
                    checker_plays(
                        loaded,
                        &turn,
                        dice,
                        plies,
                        cubeful,
                        AnalysisPreset::Play2Ply,
                    )?[0]
                        .candidate
                        .equity
                }
                None => match turn.scoring {
                    Scoring::Money { cube } => {
                        if cubeful {
                            let mut sc = loaded.cubeful_money.new_scratch();
                            loaded
                                .cubeful_money
                                .eval_pre_cube(&turn.board, Some(cube), depth, &mut sc)
                                .map_err(search_err)?
                        } else {
                            let mut sc = loaded.prob5_cubeless.new_scratch();
                            loaded
                                .prob5_cubeless
                                .eval_pre_cube(&turn.board, None, depth, &mut sc)
                                .map_err(search_err)?
                        }
                    }
                    Scoring::Match { ctx } => {
                        let eng = if cubeful {
                            &loaded.prob5_match
                        } else {
                            &loaded.prob5_cubeless
                        };
                        let mwc = eng
                            .eval_match_pre_cube(&turn.board, ctx, depth)
                            .map_err(search_err)?;
                        match_mwc_to_emg(mwc, &ctx, eng.met())
                    }
                },
            };
            let resigned = resignation_value(&turn, resigner, level, loaded.prob5_match.met());
            Ok(if turn.player == resigner {
                resigned <= playing_on
            } else {
                resigned >= playing_on
            })
        })
        .await
    }

    pub(crate) async fn cube_equities(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
    ) -> Result<(String, i32, CubeEquities)> {
        Self::check_depth(plies)?;
        ensure!(
            !self.snapshot.cubeless,
            "A cubeless PureTD profile has no cube decisions"
        );
        let turn = Turn::decode(position_id, match_id)?;
        let equities = self
            .run(move |loaded| cube_equities(loaded, &turn, plies))
            .await?;
        Ok((self.version(), plies, equities))
    }

    pub async fn analyze_game(&self, sgf: &str, game_no: i32, plies: i32) -> Result<AnalyzedGame> {
        self.analyze_game_with_limit(sgf, game_no, plies, Some(super::GAME_TIMEOUT))
            .await
    }

    pub async fn analyze_game_with_limit(
        &self,
        sgf: &str,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        let source = sgf.to_owned();
        let replay = tokio::task::spawn_blocking(move || PreparedMatch::parse(&source)).await??;
        self.analyze_prepared_game(&replay, game_no, plies, limit)
            .await
    }

    pub(crate) async fn analyze_prepared_game(
        &self,
        replay: &PreparedMatch,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        Self::check_depth(plies)?;
        let game = replay.game(game_no)?;
        let cube_enabled = game.cube_rule.native_cube_enabled()?;
        ensure!(
            !(cube_enabled && self.snapshot.cubeless),
            "Cubeless profile cannot analyze a cube-enabled game"
        );
        let work = self.game(game, plies, cube_enabled);
        match limit {
            Some(limit) => tokio::time::timeout(limit, work)
                .await
                .context("PureTD game analysis timed out")?,
            None => work.await,
        }
    }

    async fn game(
        &self,
        game: &PreparedGame,
        plies: i32,
        cube_enabled: bool,
    ) -> Result<AnalyzedGame> {
        let mut decisions = Vec::new();
        let mut checkers = 0;
        for event in &game.events {
            if event.kind == "resign" {
                continue;
            }
            let checker = event.kind == "checker";
            let needs_cube = if checker {
                requires_cube_analysis(game.position(event)?)?
            } else {
                ensure!(cube_enabled, "Unexpected cube action in cubeless game");
                true
            };
            if needs_cube {
                let turn = Turn::decode(&event.position_id, &event.match_id)?;
                let played = if checker {
                    "no double".into()
                } else {
                    event.notation.to_ascii_lowercase()
                };
                if !checker && !turn.can_double {
                    // A recorded double with a dead cube: importers keep it,
                    // and PureTD's match cube model offers no double there.
                    // The double and its answer stay unevaluated and the game
                    // partial. Importers reject every other double
                    // `can_double` refuses (the Crawford game, the opponent's
                    // cube).
                    decisions.push(unavailable_decision(event.player, "cube", &played));
                    continue;
                }
                let cube = self
                    .run(move |loaded| cube_equities(loaded, &turn, plies))
                    .await?;
                let response = matches!(played.as_str(), "take" | "drop");
                let sign = if response { -1.0 } else { 1.0 };
                let mut result = evaluated_cube_decision(
                    event.player,
                    &played,
                    sign * cube.no_double,
                    sign * cube.take,
                    sign * cube.pass,
                )?;
                if let Some(evaluation) = &mut result.cube_evaluation {
                    evaluation.probabilities = if response {
                        cube.probabilities.map(crate::engine::flip_probabilities)
                    } else {
                        cube.probabilities
                    };
                }
                if checker {
                    result.checker_no = event.checker_ply;
                }
                decisions.push(result);
            }
            if checker {
                checkers += 1;
                decisions.push(self.checker_decision(event, plies, cube_enabled).await?);
            }
        }
        ensure!(
            checkers == game.positions.len(),
            "Incomplete PureTD game coverage"
        );
        game.analyzed(self.version(), decisions)
    }

    async fn checker_decision(
        &self,
        event: &crate::import::sgf::SourceMove,
        plies: i32,
        cubeful: bool,
    ) -> Result<crate::match_analysis::Decision> {
        let after: [i32; 26] = event
            .after_board
            .as_slice()
            .try_into()
            .context("Invalid played board")?;
        let mut turn = Turn::decode(&event.position_id, &event.match_id)?;
        let [d1, d2] = event.dice;
        turn.dice = Some((d1, d2));
        let (candidates, played_index) = self
            .run(move |loaded| with_played(loaded, &turn, plies, cubeful, after))
            .await?;
        let forced = event.board == event.after_board;
        let best = &candidates[0];
        let played = &candidates[played_index];
        let mut result = decision(
            event.player,
            "checker",
            &event.notation,
            &best.notation,
            (!forced).then_some((played.equity, best.equity)),
        );
        result.checker_no = event.checker_ply;
        result.dice = Some(event.dice);
        if !forced {
            result.checker_candidates = candidates;
        }
        Ok(result)
    }

    /// Checker plays for the dice in the Match ID, best first, with the play
    /// leading to `after` included (for practice answer grading).
    pub(crate) async fn analyze_played(
        &self,
        position_id: &str,
        match_id: &str,
        plies: i32,
        after: [i32; 26],
    ) -> Result<(Analysis, usize)> {
        Self::check_depth(plies)?;
        let turn = Turn::decode(position_id, match_id)?;
        ensure!(
            turn.dice.is_some(),
            "PureTD needs the dice to analyse checker plays"
        );
        let cubeful = !self.snapshot.cubeless;
        let (candidates, played) = self
            .run(move |loaded| with_played(loaded, &turn, plies, cubeful, after))
            .await?;
        Ok((
            Analysis {
                engine: self.version(),
                plies,
                cube_enabled: Some(cubeful),
                candidates,
            },
            played,
        ))
    }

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
            let n = get_legal_plays(&turn.board, d1, d2, &mut legal);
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
            threads: (self.snapshot.threads as usize).max(1),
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
            move |loaded| {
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
        match turn.scoring {
            Scoring::Money { cube } => {
                let res = loaded
                    .cubeful_money
                    .rollout_cube(&turn.board, cube, config, cancel, |prog| {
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
                    .rollout_match_cube(&turn.board, ctx, config, cancel, |prog| {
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
        match turn.scoring {
            Scoring::Money { cube } => {
                let (eng, cube_arg) = if cubeful {
                    (&loaded.cubeful_money, Some(cube))
                } else {
                    (&loaded.prob5_cubeless, None)
                };
                let res = eng
                    .rollout_moves(&turn.board, cube_arg, candidates, config, cancel, |prog| {
                        completed.store(prog.completed_trials, Ordering::Relaxed);
                    })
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
                    .rollout_match_moves(&turn.board, ctx, candidates, config, cancel, |prog| {
                        completed.store(prog.completed_trials, Ordering::Relaxed);
                    })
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
            money.scoring,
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
        match m.scoring {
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
        let raw = checker_plays(&loaded, &turn, (3, 1), 3, true, preset).unwrap();
        let screened = raw
            .iter()
            .find(|s| s.candidate.plies < Some(3))
            .expect("the opening has more legal plays than the root filter keeps");
        let after = screened.after;
        // Independent reference: search every root move, keeping the same
        // reply filter as the streaming search.
        let Scoring::Match { ctx } = turn.scoring else {
            panic!("expected match play");
        };
        let eng = &loaded.prob5_match;
        let mut config = *eng.config();
        config.level1_filter = preset.level1_filter();
        let reference = eng
            .with_met(Arc::clone(eng.met()))
            .with_config(config)
            .unwrap()
            .analyze_match_moves_at_depth(&turn.board, (3, 1), ctx, 2)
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
    }

    #[tokio::test]
    async fn real_puretd_evaluates_money_match_cube_and_forced_pass() {
        let Some(_) = puretd_home() else {
            return;
        };
        let snapshot = PureTdSnapshot::probe(2).await.unwrap();
        assert_eq!(snapshot.name(), "PureTD (0.1.6)");
        assert_eq!(
            PureTdSnapshot::installed().await.unwrap().1,
            snapshot.name()
        );

        for version in ["0.1.0", "0.1.2", "0.1.4", "0.1.5"] {
            let mut legacy = snapshot.clone();
            legacy.engine_version = version.into();
            assert!(Arc::ptr_eq(
                &load(&snapshot).unwrap(),
                &load(&legacy).unwrap()
            ));
        }
        let mut stale = snapshot.clone();
        stale.engine_version = "0.1.5".into();
        stale.weights_fingerprint = "0".repeat(64);
        assert!(load(&stale).err().unwrap().to_string().contains("changed"));

        let mut unknown = snapshot.clone();
        unknown.engine_version = "0.0.9".into();
        assert!(load(&unknown).is_err());

        let engine = PureTdEngine::new(snapshot);
        assert_eq!(engine.verify().await.unwrap(), "PureTD (0.1.6)");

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
