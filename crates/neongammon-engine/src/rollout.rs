// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0's rollouts (`cpp/src/rollout_runner.cpp`,
// `rollout_trial.cpp`, `rollout_cache.cpp`, `include/bgbot/rollout_vr.h`,
// the `RolloutStatsAccumulator` of `rollout_internal.h` and the result
// conversions of `pybind/bindings_rollout.cpp`), as the arm64 wheel computes
// them, plus the analyzer's exact bearoff override for cube actions.
// Original work Copyright (C) 2026 Mark Higgins.

//! Monte Carlo rollouts with stratified dice and variance reduction.
//!
//! Every trial plays one game (or a truncated part of one) from the rolled
//! out position with the trial's dice, moving with the configured checker
//! strategy. Cube rollouts follow two branches per trial, No Double and
//! Double/Take, each owning its cube; cube decisions inside the trial come
//! from the 1-ply screen or the N-ply tree. Variance reduction subtracts each
//! roll's luck: the 1-ply value of the play for the roll the trial got minus
//! the mean over all 21 rolls.
//!
//! Results equal the wheel's bit for bit, threaded or not: each worker runs
//! whole trials, and the sums follow the wheel's reduction order. The wheel's
//! caches only memoise; this port recomputes where the wheel would hit them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::EngineError;
use crate::analysis::{CubeContext, Engine};
use crate::bearoff::BearoffDb;
use crate::board::{Board, GameResult, check_game_over, flip, is_race, pip_counts, validate_board};
use crate::cube::{
    CubeDecision, CubeInfo, CubeOwner, beaver_cube_is_dead, can_double, cl2cf, cl2cf_raw,
    cube_decision_1ply, cube_is_dead, cubeless_equity_raw, decision_from_raw_equities,
    resolve_cube_x,
};
use crate::dice::stratified_dice;
use crate::match_equity::{cubeless_mwc, dp_mwc, eq2mwc, mwc2eq};
use crate::model::terminal_probs;
use crate::moves::possible_boards_unsorted;
use crate::nn::{Probs, clamp_probs_to_board, compute_equity, invert_probs};
use crate::tree::{ROLLS, Tree, cube_decisions, cubeful_equities, pick_best_with_tiebreak};

/// `1/36` and `2/36` as the wheel folds the VR means.
const INV_36: f64 = f64::from_bits(0x3f9c_71c7_1c71_c71c);
const TWO_36: f64 = f64::from_bits(0x3fac_71c7_1c71_c71c);

/// Selection values within this of the best count as tied.
const MOVE_TIE_EPSILON: f32 = 1e-6;

/// Trials from which late odd moves of very long games skip variance
/// reduction (`kVrThinningMinTrials`).
const VR_THINNING_MIN_TRIALS: usize = 288;

/// The internal move filter of N-ply checker play inside trials.
const FILTER_MAX_MOVES: usize = 2;
const FILTER_THRESHOLD: f32 = 0.03;

/// The extra filter step from 4-ply on, at one ply less:
/// `max(2, max_moves * 2 / 5)` plays within `max(0.01, threshold / 4)`.
const STEP_MAX_MOVES: usize = 2;
const STEP_THRESHOLD: f32 = 0.01;

/// Rollout settings as NeonDojo's worker configures the analyzer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RolloutConfig {
    pub trials: usize,
    /// Half-moves per trial before the position is evaluated; 0 plays every
    /// game to the end.
    pub truncation_depth: usize,
    /// Depth (1–4) of checker play and cube decisions inside trials.
    pub decision_ply: u8,
    /// Depth of the truncation evaluation; 0 = `decision_ply`.
    pub truncation_ply: u8,
    /// Checker-play depth from `late_threshold` on; 0 = `decision_ply`.
    pub late_ply: u8,
    pub late_threshold: usize,
    /// Half-moves after which trials play 1-ply.
    pub ultra_late_threshold: usize,
    /// Cube rollouts choose plays by cubeful equity.
    pub cubeful_trial_moves: bool,
    /// Half-moves after which plays are chosen cubeless; 0 =
    /// `ultra_late_threshold`.
    pub cubeful_late_threshold: usize,
    pub variance_reduction: bool,
    pub seed: u32,
    /// Worker threads; results do not depend on it.
    pub threads: usize,
}

impl Default for RolloutConfig {
    fn default() -> Self {
        Self {
            trials: 1296,
            truncation_depth: 0,
            decision_ply: 1,
            truncation_ply: 0,
            late_ply: 0,
            late_threshold: 20,
            ultra_late_threshold: 9999,
            cubeful_trial_moves: true,
            cubeful_late_threshold: 0,
            variance_reduction: true,
            seed: 42,
            threads: 1,
        }
    }
}

/// Progress reports and cancellation of a running rollout.
#[derive(Clone, Copy, Default)]
pub struct RolloutControl<'a> {
    /// Called with completed and total trials, in increasing order.
    pub progress: Option<&'a (dyn Fn(usize, usize) + Sync)>,
    /// Checked before each trial (each chunk of trials when threaded).
    pub cancel: Option<&'a AtomicBool>,
}

/// A post-move rollout from the perspective of the player who moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostMoveRollout {
    /// Mean variance-reduced probabilities.
    pub probs: Probs,
    pub prob_std_errors: [f32; 5],
    pub cubeless_equity: f64,
    pub cubeless_se: f64,
    /// Equal to `cubeless_equity` for a cubeless rollout.
    pub cubeful_equity: f64,
    /// `None` for a cubeless rollout.
    pub cubeful_se: Option<f64>,
}

/// A cube-action rollout for the player on roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeActionRollout {
    /// Pre-roll probabilities: the trials' means, or exact from the bearoff
    /// database.
    pub probs: Probs,
    pub prob_std_errors: [f32; 5],
    pub cubeless_equity: f64,
    pub cubeless_se: f64,
    pub decision: CubeDecision,
    /// Standard errors of the No Double, Double/Take (or Double/Beaver) and
    /// plain unbeavered Double/Take equities.
    pub nd_se: f64,
    pub dt_se: f64,
    pub dt_unbeavered_se: f64,
}

/// A checker strategy inside trials.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Checker {
    /// 1-ply: the networks behind the bearoff database (`BearoffStrategy`).
    Base,
    /// N-ply search (`MultiPlyStrategy`).
    Ply(u8),
}

impl Checker {
    fn for_ply(ply: u8) -> Self {
        if ply <= 1 { Self::Base } else { Self::Ply(ply) }
    }
}

/// The resolved settings of one rollout.
struct Plan {
    trials: usize,
    depth: usize,
    /// Half-moves before truncation (9999 for a full rollout).
    truncation: usize,
    max_moves: usize,
    checker: Checker,
    late: Checker,
    late_threshold: usize,
    ultra_late_threshold: usize,
    cube_ply: u8,
    truncation_ply: u8,
    vr: bool,
    cubeful_trial_moves: bool,
    cubeful_late_threshold: usize,
    seed: u32,
    threads: usize,
}

impl Plan {
    fn new(config: &RolloutConfig) -> Result<Self, EngineError> {
        let check_ply = |ply: u8, zero_ok: bool| {
            if (zero_ok && ply == 0) || (1..=crate::nply::MAX_PLIES).contains(&ply) {
                Ok(())
            } else {
                Err(EngineError::InvalidDepth(ply))
            }
        };
        check_ply(config.decision_ply, false)?;
        check_ply(config.truncation_ply, true)?;
        check_ply(config.late_ply, true)?;
        if config.trials == 0 || config.trials > i32::MAX as usize {
            return Err(EngineError::InvalidRollout(format!(
                "trials must be between 1 and {}, got {}",
                i32::MAX,
                config.trials
            )));
        }
        let or_decision = |ply: u8| if ply >= 1 { ply } else { config.decision_ply };
        let depth = config.truncation_depth;
        Ok(Self {
            trials: config.trials,
            depth,
            truncation: if depth > 0 { depth } else { 9999 },
            max_moves: if depth > 0 { depth + 10 } else { 200 },
            checker: Checker::for_ply(config.decision_ply),
            late: Checker::for_ply(or_decision(config.late_ply)),
            late_threshold: config.late_threshold,
            ultra_late_threshold: config.ultra_late_threshold,
            cube_ply: config.decision_ply,
            truncation_ply: or_decision(config.truncation_ply),
            vr: config.variance_reduction,
            cubeful_trial_moves: config.cubeful_trial_moves,
            cubeful_late_threshold: if config.cubeful_late_threshold > 0 {
                config.cubeful_late_threshold
            } else {
                config.ultra_late_threshold
            },
            seed: config.seed,
            threads: config.threads.clamp(1, config.trials),
        })
    }

    /// Whether trials read the second half-move's cache.
    fn uses_move1_cache(&self) -> bool {
        self.depth == 0 || self.depth > 1
    }

    fn chunk_size(&self) -> usize {
        if self.depth == 0 || self.trials / self.threads < 32 {
            1
        } else {
            8
        }
    }

    fn report_interval(&self) -> usize {
        let minimum = if self.depth == 0 && self.threads > 1 {
            8
        } else {
            1
        };
        minimum.max(self.trials / 100)
    }
}

/// One cube branch of a trial (`CubefulBranch`).
#[derive(Clone, Copy, Debug)]
struct Branch {
    /// The cube from the perspective of the player on roll.
    cube: CubeInfo,
    basis: f64,
    /// Accumulated luck in basis-cube units, starting player's perspective.
    vr_luck: f64,
    finished: bool,
    final_equity: f64,
}

impl Branch {
    fn new(cube: CubeInfo, basis: i32) -> Self {
        Self {
            cube,
            basis: f64::from(basis),
            vr_luck: 0.0,
            finished: false,
            final_equity: 0.0,
        }
    }
}

/// The cubeless result of one trial, starting player's perspective.
#[derive(Clone, Copy, Debug, Default)]
struct TrialResult {
    probs: Probs,
    equity: f64,
}

/// One cube trial: ND, DT, optional dead-beaver 4*cv branch, and the cubeless result.
#[derive(Clone, Copy, Debug, Default)]
struct CubeTrial {
    nd: f64,
    dt: f64,
    beaver: f64,
    cubeless: TrialResult,
}

/// The 21-roll fan of the second half-move after each first roll
/// (`Move1Cache::Entry`).
#[derive(Clone, Debug)]
struct Move1Entry {
    race: bool,
    mover_probs: Probs,
    cube_x: f32,
    picks: [i32; 21],
    roll_probs: [Probs; 21],
    chosen: [Board; 21],
    cl_mean: [f64; 5],
    cl_mean_eq: f64,
}

/// The plays of the first half-move per roll and the second half-move's
/// fans, filled before the trials.
struct Caches {
    move0: Vec<Board>,
    move1: Option<Vec<Move1Entry>>,
}

/// The index in [`ROLLS`] of a roll in either order.
fn roll_index(d1: i32, d2: i32) -> usize {
    let (a, b) = if d1 > d2 { (d2, d1) } else { (d1, d2) };
    ROLLS
        .iter()
        .position(|&(r1, r2, _)| r1 == a && r2 == b)
        .unwrap_or(0)
}

/// A money cube with no value left (`dead_cube_info`).
fn dead_cube() -> CubeInfo {
    CubeInfo {
        max_cube_value: 1,
        ..CubeInfo::default()
    }
}

/// Probabilities widened to `f64`.
fn widen(p: &Probs) -> [f64; 5] {
    p.map(f64::from)
}

/// Weighted sum over the 21 rolls of output `k` in the order the wheel's
/// vectorised loop adds them.
fn roll_sum(probs: &[Probs; 21], k: usize) -> f64 {
    let r = |i: usize| f64::from(ROLLS[i].2 as f32 * probs[i][k]);
    let l0 = ((r(4) + r(12)) + (r(0) + r(8))) + ((r(6) + r(14)) + (r(2) + r(10)));
    let l1 = ((r(5) + r(13)) + (r(1) + r(9))) + ((r(7) + r(15)) + (r(3) + r(11)));
    let tail = (((r(16) + r(17)) + r(18)) + r(19)) + r(20);
    (l0 + l1) + tail
}

/// The VR means over all rolls and their equity, as the trial loop
/// (`populate = false`) or the second half-move's cache computes them.
fn cl_means(probs: &[Probs; 21], populate: bool) -> ([f64; 5], f64) {
    let sums: [f64; 5] = std::array::from_fn(|k| roll_sum(probs, k));
    let m = sums.map(|s| s * INV_36);
    let head = sums[0].mul_add(TWO_36, -1.0);
    let eq = if populate {
        (head + (m[1] + m[2])) - (m[3] + m[4])
    } else {
        ((head + m[1]) + m[2]) - (m[3] + m[4])
    };
    (m, eq)
}

/// Cubeless equity of a trial's final probabilities net of its luck.
fn final_equity(p: &[f64; 5], luck: f64) -> f64 {
    ((((p[0] + p[0]) + p[2]) + (-1.0 + p[1])) - (p[3] + p[4])) - luck
}

fn luck_adjusted(p: &[f64; 5], luck: &[f64; 5]) -> Probs {
    std::array::from_fn(|k| (p[k] - luck[k]) as f32)
}

/// Whether both sides are down to two checkers or fewer and one side is
/// within 24 pips (`is_endgame_cube_position`).
fn is_endgame_cube_position(board: &Board) -> bool {
    let mut mover = board[25];
    let mut opp = board[0];
    for i in 1..=24 {
        if board[i] > 0 {
            mover += board[i];
        } else if board[i] < 0 {
            opp -= board[i];
        }
        if mover > 2 || opp > 2 {
            return false;
        }
    }
    let (pp, op) = pip_counts(board);
    pp <= 24 || op <= 24
}

/// `apply_cube_decision`: the branch doubles, takes, beavers or passes.
fn apply_cube_decision(b: &mut Branch, cd: &CubeDecision, is_match: bool, is_sp: bool) {
    if !cd.should_double {
        return;
    }
    if cd.is_beaver {
        if cd.equity_dt <= -2.0 {
            let mut v = (-2.0 * f64::from(b.cube.cube_value)) / b.basis;
            if !is_sp {
                v = -v;
            }
            b.final_equity = v - b.vr_luck;
            b.finished = true;
        } else {
            b.cube.cube_value *= 4;
            b.cube.owner = CubeOwner::Opponent;
        }
    } else if cd.should_take {
        b.cube.cube_value *= 2;
        b.cube.owner = CubeOwner::Opponent;
    } else {
        let v = if is_match {
            let m = b.cube.match_info;
            let mwc = f64::from(dp_mwc(m.away1, m.away2, b.cube.cube_value, m.is_crawford));
            if is_sp { mwc } else { 1.0 - mwc }
        } else {
            let v = f64::from(b.cube.cube_value) / b.basis;
            if is_sp { v } else { -v }
        };
        b.final_equity = v - b.vr_luck;
        b.finished = true;
    }
}

/// Cubeless branch values when every cube is dead.
fn finish_dead_branches(branches: &mut [Branch], is_match: bool, vr_probs: &Probs, vr_sp: f64) {
    for b in branches.iter_mut().filter(|b| !b.finished) {
        b.final_equity = if is_match {
            let m = b.cube.match_info;
            f64::from(cubeless_mwc(
                vr_probs,
                m.away1,
                m.away2,
                b.cube.cube_value,
                m.is_crawford,
            ))
        } else {
            (vr_sp * f64::from(b.cube.cube_value)) / b.basis
        };
        b.finished = true;
    }
}

/// Order for the 1-ply filter: cubeful value descending, then cubeless
/// equity descending, generation order on exact ties.
fn by_value_then_cubeless(a: (f32, f32), b: (f32, f32)) -> std::cmp::Ordering {
    use std::cmp::Ordering::{Equal, Greater, Less};
    if a.0 != b.0 {
        return if a.0 > b.0 { Less } else { Greater };
    }
    if a.1 > b.1 {
        Less
    } else if a.1 < b.1 {
        Greater
    } else {
        Equal
    }
}

/// The survivors of the 1-ply cubeful filter per cube, in union order
/// (`filter_candidates_cubeful_1ply`).
fn filter_1ply(
    probs: &[Probs],
    cubes: &[CubeInfo],
    values_for: impl Fn(&CubeInfo) -> Vec<f32>,
    max_moves: usize,
    threshold: f32,
) -> Vec<usize> {
    let mut in_set = vec![false; probs.len()];
    let mut survivors = Vec::new();
    for cube in cubes {
        let values = values_for(cube);
        let mut ranked: Vec<(f32, f32, usize)> = probs
            .iter()
            .enumerate()
            .map(|(i, p)| (values[i], cubeless_equity_raw(p), i))
            .collect();
        ranked.sort_by(|a, b| by_value_then_cubeless((a.0, a.1), (b.0, b.1)));
        let best = ranked[0].0;
        for (keep, &(value, _, i)) in ranked.iter().enumerate() {
            if keep >= max_moves || best - value > threshold {
                break;
            }
            if !in_set[i] {
                in_set[i] = true;
                survivors.push(i);
            }
        }
    }
    survivors
}

/// One worker's evaluators: the engine (`BearoffStrategy` around the
/// networks) and an N-ply search tree with the rollout's deep pre-filter.
struct Runner<'a> {
    engine: &'a Engine,
    db: Option<&'a BearoffDb>,
    tree: Tree<'a>,
    plan: &'a Plan,
}

impl<'a> Runner<'a> {
    fn new(engine: &'a Engine, plan: &'a Plan) -> Self {
        let db = engine.bearoff.as_deref();
        Self {
            engine,
            db,
            tree: Tree::rollout(&engine.model, db),
            plan,
        }
    }

    fn bearoff(&self, board: &Board) -> Option<&'a BearoffDb> {
        self.db.filter(|db| db.is_bearoff(board))
    }

    /// Pre-roll probabilities of the player on roll at 1-ply: the database
    /// or the networks' view of the opponent.
    fn pre_roll_probs(&self, board: &Board) -> Probs {
        let mut probs = match self.bearoff(board) {
            Some(db) => db
                .lookup_probs(board, false)
                .expect("is_bearoff was checked"),
            None => {
                let opponent = flip(board);
                invert_probs(&self.engine.model.evaluate_probs(&opponent, &opponent))
            }
        };
        clamp_probs_to_board(&mut probs, board);
        probs
    }

    /// `BearoffStrategy::best_move_index`: the best cubeless equity, the
    /// first on ties.
    fn base_best_move(&self, candidates: &[Board], pre: &Board) -> usize {
        if candidates.len() <= 1 {
            return 0;
        }
        let mut best = 0;
        let mut best_eq = -1e30;
        for (i, p) in self
            .engine
            .candidate_probs(candidates, pre)
            .iter()
            .enumerate()
        {
            let eq = compute_equity(p);
            if eq > best_eq {
                best_eq = eq;
                best = i;
            }
        }
        best
    }

    /// Clamped batch probabilities of the candidates.
    fn clamped_candidate_probs(&self, candidates: &[Board], pre: &Board) -> Vec<Probs> {
        let mut probs = self.engine.candidate_probs(candidates, pre);
        for (p, c) in probs.iter_mut().zip(candidates) {
            clamp_probs_to_board(p, c);
        }
        probs
    }

    fn checker_values(
        &self,
        pre: &Board,
        moves: &[Board],
        probs: &[Probs],
        ci: &CubeInfo,
        x: f32,
    ) -> Vec<f32> {
        let direct = self.engine.model.money_scores(pre, moves, self.db, ci);
        probs
            .iter()
            .enumerate()
            .map(|(i, p)| direct.get(i).unwrap_or_else(|| cl2cf(p, ci, x)))
            .collect()
    }

    /// The play for the first cube (`best_move_index_cubeful_multi`).
    fn select_cubeful(
        &self,
        strategy: Checker,
        candidates: &[Board],
        pre: &Board,
        cubes: &[CubeInfo],
        cube_x: f32,
    ) -> usize {
        if candidates.len() == 1 {
            return 0;
        }
        match strategy {
            Checker::Base => {
                let probs = self.clamped_candidate_probs(candidates, pre);
                let values = self.checker_values(pre, candidates, &probs, &cubes[0], cube_x);
                pick_best_with_tiebreak(&values, &probs)
            }
            Checker::Ply(plies) => self.multiply_select(plies, candidates, pre, cubes, cube_x),
        }
    }

    /// The cubeless play (`rollout_cubeless_move`).
    fn select_cubeless(&self, strategy: Checker, candidates: &[Board], pre: &Board) -> usize {
        match strategy {
            Checker::Base => self.base_best_move(candidates, pre),
            Checker::Ply(plies) => {
                if candidates.len() == 1 {
                    return 0;
                }
                self.multiply_select(plies, candidates, pre, &[dead_cube()], 0.0)
            }
        }
    }

    /// Cubeful equities of each survivor for the opponent on roll after it.
    fn survivor_values(
        &self,
        candidates: &[Board],
        survivors: &[usize],
        opp_cubes: &[CubeInfo],
        pre: &Board,
        plies: u8,
    ) -> Vec<Vec<f32>> {
        survivors
            .iter()
            .map(|&i| {
                self.tree.enter(Some(pre), plies);
                cubeful_equities(&self.tree, &flip(&candidates[i]), opp_cubes, plies).0
            })
            .collect()
    }

    /// `MultiPlyStrategy::best_move_index_cubeful_multi` for the first cube:
    /// the 1-ply cubeful filter, a narrower step at `plies - 1` from 4-ply
    /// on, then the opponent's cubeful equity at `plies`, lowest first,
    /// with ties broken on the mover's 1-ply cubeless equity.
    fn multiply_select(
        &self,
        plies: u8,
        candidates: &[Board],
        pre: &Board,
        cubes: &[CubeInfo],
        cube_x: f32,
    ) -> usize {
        let probs = self.clamped_candidate_probs(candidates, pre);
        let mut survivors = filter_1ply(
            &probs,
            cubes,
            |ci| self.checker_values(pre, candidates, &probs, ci, cube_x),
            FILTER_MAX_MOVES,
            FILTER_THRESHOLD,
        );
        if survivors.len() == 1 {
            return survivors[0];
        }
        let opp_cubes: Vec<CubeInfo> = cubes.iter().map(CubeInfo::flip).collect();

        if plies >= 4 && survivors.len() > 1 {
            let step_ply = plies - 1;
            let step_cf = self.survivor_values(candidates, &survivors, &opp_cubes, pre, step_ply);
            let mut in_next = vec![false; survivors.len()];
            let mut next = Vec::new();
            for c in 0..cubes.len() {
                let mut ranked: Vec<(f32, usize)> =
                    step_cf.iter().enumerate().map(|(i, v)| (v[c], i)).collect();
                ranked.sort_by(|a, b| {
                    if a.0 != b.0 {
                        if a.0 < b.0 {
                            std::cmp::Ordering::Less
                        } else {
                            std::cmp::Ordering::Greater
                        }
                    } else {
                        a.1.cmp(&b.1)
                    }
                });
                let best = ranked[0].0;
                for (keep, &(value, i)) in ranked.iter().enumerate() {
                    if keep >= STEP_MAX_MOVES || value - best > STEP_THRESHOLD {
                        break;
                    }
                    if !in_next[i] {
                        in_next[i] = true;
                        next.push(survivors[i]);
                    }
                }
            }
            if next.is_empty() {
                next.push(survivors[0]);
            }
            survivors = next;
            if survivors.len() == 1 {
                return survivors[0];
            }
        }

        let values = self.survivor_values(candidates, &survivors, &opp_cubes, pre, plies);
        let mut best_cf = f32::INFINITY;
        let mut best = 0;
        for (i, v) in values.iter().enumerate() {
            if v[0] < best_cf {
                best_cf = v[0];
                best = i;
            }
        }
        let tied = values
            .iter()
            .filter(|v| v[0] <= best_cf + MOVE_TIE_EPSILON)
            .count();
        if tied > 1 {
            let mut best_cl = -1e30f32;
            for (i, v) in values.iter().enumerate() {
                if v[0] > best_cf + MOVE_TIE_EPSILON {
                    continue;
                }
                let cand = &candidates[survivors[i]];
                let mut p = match check_game_over(cand) {
                    GameResult::NotOver => self.engine.evaluate_probs(cand, pre),
                    result => terminal_probs(result),
                };
                clamp_probs_to_board(&mut p, cand);
                let cl = cubeless_equity_raw(&p);
                if cl > best_cl {
                    best_cl = cl;
                    best = i;
                }
            }
        }
        survivors[best]
    }

    /// The best play and its clamped probabilities for every roll
    /// (`evaluate_vr_rolls`); a pick of -1 is a roll with no play.
    fn vr_rolls(
        &self,
        board: &Board,
        candidates: &[Vec<Board>; 21],
        cubes: &[CubeInfo],
        cube_x: f32,
    ) -> ([i32; 21], [Probs; 21]) {
        if let Some(fan) = self.vr_fan(board, candidates, cubes, cube_x) {
            return fan;
        }
        let mut picks = [0i32; 21];
        let mut probs = [[0.0f32; 5]; 21];
        for roll in 0..21 {
            let (pick, p) = self.best_move_probs(board, &candidates[roll], cubes, cube_x);
            picks[roll] = pick;
            probs[roll] = p;
        }
        (picks, probs)
    }

    /// `try_rollout_vr_rolls` (Accelerate build): every distinct live play
    /// of the 21 rolls in one network group routed by the pre-roll board.
    fn vr_fan(
        &self,
        board: &Board,
        candidates: &[Vec<Board>; 21],
        cubes: &[CubeInfo],
        cube_x: f32,
    ) -> Option<([i32; 21], [Probs; 21])> {
        if check_game_over(board) != GameResult::NotOver {
            return None;
        }
        // Already home: the database settles some rolls, so the fan is left
        // to the strategy.
        if self.db.is_some() && board[0] == 0 && board[1..19].iter().all(|&n| n >= 0) {
            return None;
        }
        enum Ref {
            Terminal(GameResult),
            Unique(usize),
        }
        let mut unique: Vec<&Board> = vec![board];
        let mut index: std::collections::HashMap<Board, usize> = std::collections::HashMap::new();
        let refs: Vec<Vec<Ref>> = candidates
            .iter()
            .map(|moves| {
                moves
                    .iter()
                    .map(|m| match check_game_over(m) {
                        GameResult::NotOver => Ref::Unique(*index.entry(*m).or_insert_with(|| {
                            unique.push(m);
                            unique.len() - 1
                        })),
                        result => Ref::Terminal(result),
                    })
                    .collect()
            })
            .collect();
        let slot = self.engine.model.select(board);
        let mut out = vec![[0.0f32; 5]; unique.len()];
        self.engine.model.evaluate_group(slot, &unique, &mut out);
        let mut pass = out[0];
        clamp_probs_to_board(&mut pass, board);

        let mut picks = [0i32; 21];
        let mut probs = [[0.0f32; 5]; 21];
        for (roll, moves) in candidates.iter().enumerate() {
            if moves.is_empty() {
                picks[roll] = -1;
                probs[roll] = pass;
                continue;
            }
            let refs = &refs[roll];
            if let Some(cube) = cubes.first() {
                let outputs: Vec<Probs> = refs
                    .iter()
                    .zip(moves)
                    .map(|(r, m)| match *r {
                        Ref::Terminal(result) => terminal_probs(result),
                        Ref::Unique(u) => {
                            let mut p = out[u];
                            clamp_probs_to_board(&mut p, m);
                            p
                        }
                    })
                    .collect();
                let values = self.checker_values(board, moves, &outputs, cube, cube_x);
                let best = if moves.len() == 1 {
                    0
                } else {
                    pick_best_with_tiebreak(&values, &outputs)
                };
                picks[roll] = best as i32;
                probs[roll] = outputs[best];
            } else {
                let mut best = 0;
                let mut best_eq = -1e30;
                let mut best_p = [0.0f32; 5];
                for (i, r) in refs.iter().enumerate() {
                    let (p, eq) = match *r {
                        Ref::Terminal(result) => (terminal_probs(result), f64::from(result as i32)),
                        Ref::Unique(u) => (out[u], compute_equity(&out[u])),
                    };
                    if eq > best_eq {
                        best_eq = eq;
                        best = i;
                        best_p = p;
                    }
                }
                if matches!(refs[best], Ref::Unique(_)) {
                    clamp_probs_to_board(&mut best_p, &moves[best]);
                }
                picks[roll] = best as i32;
                probs[roll] = best_p;
            }
        }
        Some((picks, probs))
    }

    /// `best_move_probs_for_candidates` with the 1-ply strategy.
    fn best_move_probs(
        &self,
        board: &Board,
        candidates: &[Board],
        cubes: &[CubeInfo],
        cube_x: f32,
    ) -> (i32, Probs) {
        if !cubes.is_empty() && candidates.len() > 1 {
            let probs = self.clamped_candidate_probs(candidates, board);
            let values = self.checker_values(board, candidates, &probs, &cubes[0], cube_x);
            let best = pick_best_with_tiebreak(&values, &probs);
            return (best as i32, probs[best]);
        }
        if candidates.is_empty() {
            let mut p = self.engine.evaluate_probs(board, board);
            clamp_probs_to_board(&mut p, board);
            return (-1, p);
        }
        if candidates.len() == 1 {
            let c = &candidates[0];
            return match check_game_over(c) {
                GameResult::NotOver => {
                    let mut p = self.engine.evaluate_probs(c, board);
                    clamp_probs_to_board(&mut p, c);
                    (0, p)
                }
                result => (0, terminal_probs(result)),
            };
        }
        let model = &self.engine.model;
        if let Some(db) = self.db {
            let any = candidates.iter().any(|c| db.is_bearoff(c));
            if any {
                let all = candidates.iter().all(|c| db.is_bearoff(c));
                let nn_eq = if all {
                    Vec::new()
                } else {
                    model.score_candidates(candidates, board).equities
                };
                let lookup = |c: &Board| {
                    let mut p = db.lookup_probs(c, true).expect("is_bearoff was checked");
                    clamp_probs_to_board(&mut p, c);
                    p
                };
                let mut best = 0;
                let mut best_eq = -1e30;
                for (i, c) in candidates.iter().enumerate() {
                    let eq = match check_game_over(c) {
                        GameResult::NotOver if db.is_bearoff(c) => compute_equity(&lookup(c)),
                        GameResult::NotOver => nn_eq[i],
                        result => f64::from(result as i32),
                    };
                    if eq > best_eq {
                        best_eq = eq;
                        best = i;
                    }
                }
                let c = &candidates[best];
                let p = match check_game_over(c) {
                    GameResult::NotOver if db.is_bearoff(c) => lookup(c),
                    GameResult::NotOver => {
                        let mut p = model.evaluate_probs(c, board);
                        clamp_probs_to_board(&mut p, c);
                        p
                    }
                    result => terminal_probs(result),
                };
                return (best as i32, p);
            }
        }
        let scored = model.score_candidates(candidates, board);
        let mut p = scored.probs[scored.best];
        clamp_probs_to_board(&mut p, &candidates[scored.best]);
        (scored.best as i32, p)
    }

    /// The first half-move's play for a roll (`select_move0_for_roll`).
    fn select_move0(
        &self,
        start: &Board,
        roll: usize,
        select_cubes: &[CubeInfo],
        cube_x: f32,
    ) -> Board {
        let (d1, d2, _) = ROLLS[roll];
        let mut candidates = Vec::new();
        possible_boards_unsorted(start, d1, d2, &mut candidates).expect("valid dice");
        match candidates.len() {
            0 => *start,
            1 => candidates[0],
            _ if !select_cubes.is_empty() => {
                candidates[self.select_cubeful(
                    self.plan.checker,
                    &candidates,
                    start,
                    select_cubes,
                    cube_x,
                )]
            }
            _ if self.plan.checker == Checker::Base => {
                candidates[self.base_best_move(&candidates, start)]
            }
            _ => candidates[self.select_cubeless(self.plan.checker, &candidates, start)],
        }
    }

    /// The second half-move's fan after the first play
    /// (`populate_move1_cache_entry`).
    fn populate_move1(
        &self,
        move0: &Board,
        select_cubes: &[CubeInfo],
        x_cube: Option<&CubeInfo>,
    ) -> Move1Entry {
        let board = flip(move0);
        let race = is_race(&board);
        let cubes: Vec<CubeInfo> = select_cubes.iter().take(4).map(CubeInfo::flip).collect();
        let mut mover_probs = match self.bearoff(&board) {
            Some(db) => db
                .lookup_probs(&board, false)
                .expect("is_bearoff was checked"),
            None => invert_probs(&self.engine.evaluate_probs(move0, move0)),
        };
        clamp_probs_to_board(&mut mover_probs, &board);
        let reference = x_cube
            .copied()
            .or_else(|| cubes.first().copied())
            .unwrap_or_default();
        let (pp, op) = pip_counts(&board);
        let cube_x = resolve_cube_x(&reference, race, pp, op);

        let candidates: [Vec<Board>; 21] = std::array::from_fn(|i| {
            let mut out = Vec::new();
            possible_boards_unsorted(&board, ROLLS[i].0, ROLLS[i].1, &mut out).expect("valid dice");
            out
        });
        let (picks, roll_probs) = self.vr_rolls(&board, &candidates, &cubes, cube_x);
        let chosen = std::array::from_fn(|i| {
            if picks[i] < 0 {
                board
            } else {
                candidates[i][picks[i] as usize]
            }
        });
        let (cl_mean, cl_mean_eq) = cl_means(&roll_probs, true);
        Move1Entry {
            race,
            mover_probs,
            cube_x,
            picks,
            roll_probs,
            chosen,
            cl_mean,
            cl_mean_eq,
        }
    }

    /// Phase 1: the cube decisions of the player on roll in every live
    /// branch. True when every branch has finished.
    #[allow(clippy::too_many_arguments)]
    fn cube_check(
        &self,
        board: &Board,
        race: bool,
        is_match: bool,
        is_sp: bool,
        branches: &mut [Branch],
        entry: Option<&Move1Entry>,
        cube_x: &mut f32,
        cube_x_ready: &mut bool,
    ) -> bool {
        let reference = branches[0].cube;
        let mover_probs = || match entry {
            Some(e) => e.mover_probs,
            None => self.pre_roll_probs(board),
        };
        let resolved_x = || match entry {
            Some(e) => e.cube_x,
            None => {
                let (pp, op) = pip_counts(board);
                resolve_cube_x(&reference, race, pp, op)
            }
        };
        let plies = self.plan.cube_ply;
        if plies <= 1 {
            let probs = mover_probs();
            *cube_x = resolved_x();
            *cube_x_ready = true;
            for b in branches.iter_mut() {
                if b.finished || !can_double(&b.cube) {
                    continue;
                }
                let cd = self
                    .engine
                    .model
                    .money_decision(board, self.db, &b.cube)
                    .unwrap_or_else(|| cube_decision_1ply(&probs, &b.cube, *cube_x));
                apply_cube_decision(b, &cd, is_match, is_sp);
            }
        } else {
            if !*cube_x_ready {
                *cube_x = resolved_x();
                *cube_x_ready = true;
            }
            let mut screen: Option<Probs> = None;
            let mut endgame: Option<bool> = None;
            let mut indices = Vec::new();
            let mut cubes = Vec::new();
            for (i, b) in branches.iter().enumerate() {
                if b.finished || !can_double(&b.cube) {
                    continue;
                }
                let probs = *screen.get_or_insert_with(&mover_probs);
                if !self
                    .engine
                    .model
                    .money_decision(board, self.db, &b.cube)
                    .unwrap_or_else(|| cube_decision_1ply(&probs, &b.cube, *cube_x))
                    .should_double
                {
                    if !*endgame.get_or_insert_with(|| is_endgame_cube_position(board)) {
                        continue;
                    }
                    if !cube_decision_1ply(&probs, &b.cube, 0.0).should_double {
                        continue;
                    }
                }
                indices.push(i);
                cubes.push(b.cube);
            }
            if !indices.is_empty() {
                self.tree.enter(Some(board), plies);
                let decisions = cube_decisions(&self.tree, board, &cubes, plies);
                for (i, cd) in indices.into_iter().zip(&decisions) {
                    apply_cube_decision(&mut branches[i], cd, is_match, is_sp);
                }
            }
        }
        branches.iter().all(|b| b.finished)
    }

    /// Every branch has dropped or been dropped: the cubeless result from
    /// the position (`finalize_all_dp_early_exit`).
    fn early_exit(&self, board: &Board, is_sp: bool, luck: &[f64; 5], eq_luck: f64) -> TrialResult {
        let opponent = flip(board);
        let mut probs = invert_probs(&self.engine.evaluate_probs(&opponent, &opponent));
        clamp_probs_to_board(&mut probs, board);
        let sp = widen(&if is_sp { probs } else { invert_probs(&probs) });
        let equity = (((-1.0 - eq_luck) + sp[1]) + ((sp[0] + sp[0]) + sp[2])) - (sp[3] + sp[4]);
        TrialResult {
            probs: luck_adjusted(&sp, luck),
            equity,
        }
    }

    /// Phase 5: the game ended with the mover's play.
    #[allow(clippy::too_many_arguments)]
    fn terminal(
        &self,
        result: GameResult,
        cube_active: bool,
        is_match: bool,
        is_sp: bool,
        branches: &mut [Branch],
        luck: &[f64; 5],
        eq_luck: f64,
    ) -> TrialResult {
        let t = terminal_probs(result);
        let sp = widen(&if is_sp { t } else { invert_probs(&t) });
        let vr_probs = luck_adjusted(&sp, luck);
        let equity = final_equity(&sp, eq_luck);
        if cube_active {
            let full = compute_equity(&t);
            for b in branches.iter_mut().filter(|b| !b.finished) {
                b.final_equity = if is_match {
                    let m = b.cube.match_info;
                    let mwc = f64::from(cubeless_mwc(
                        &t,
                        m.away1,
                        m.away2,
                        b.cube.cube_value,
                        m.is_crawford,
                    ));
                    if is_sp {
                        mwc - b.vr_luck
                    } else {
                        1.0 - (b.vr_luck + mwc)
                    }
                } else {
                    let eq = if !cube_is_dead(&b.cube) && b.cube.jacoby_active() {
                        2.0 * f64::from(t[0]) - 1.0
                    } else {
                        full
                    };
                    let v = (eq * f64::from(b.cube.cube_value)) / b.basis;
                    (if is_sp { v } else { -v }) - b.vr_luck
                };
                b.finished = true;
            }
        } else {
            finish_dead_branches(branches, is_match, &vr_probs, equity);
        }
        TrialResult {
            probs: vr_probs,
            equity,
        }
    }

    /// The trial reached its truncation depth: evaluate the last play
    /// (`run_truncation_phase`).
    #[allow(clippy::too_many_arguments)]
    fn truncate(
        &self,
        board: &Board,
        sp_offset: usize,
        cube_active: bool,
        is_match: bool,
        branches: &mut [Branch],
        luck: &[f64; 5],
        eq_luck: f64,
    ) -> TrialResult {
        let plan = self.plan;
        let last = flip(board);
        let trunc_move = plan.truncation.min(plan.max_moves);
        let trunc_race = is_race(&last);
        let last_is_sp = (trunc_move - 1) % 2 == sp_offset;
        let plies = plan.truncation_ply;

        let mut cubeful_done = false;
        let mut last_probs = [0.0f32; 5];
        if cube_active && plies > 1 {
            let live: Vec<usize> = (0..branches.len())
                .filter(|&b| !branches[b].finished)
                .collect();
            if !live.is_empty() {
                let cubes: Vec<CubeInfo> = live.iter().map(|&b| branches[b].cube).collect();
                self.tree.enter(None, plies);
                let (cfs, tree_probs) = cubeful_equities(&self.tree, board, &cubes, plies);
                last_probs = invert_probs(&tree_probs);
                clamp_probs_to_board(&mut last_probs, &last);
                for (&bi, &cf) in live.iter().zip(&cfs) {
                    let b = &mut branches[bi];
                    let v = if is_match {
                        let m = b.cube.match_info;
                        let mwc = f64::from(eq2mwc(
                            cf,
                            m.away1,
                            m.away2,
                            b.cube.cube_value,
                            m.is_crawford,
                        ));
                        if last_is_sp { 1.0 - mwc } else { mwc }
                    } else {
                        let v = f64::from(cf * b.cube.cube_value as f32) / b.basis;
                        if last_is_sp { -v } else { v }
                    };
                    b.final_equity = v - b.vr_luck;
                    b.finished = true;
                }
                cubeful_done = true;
            }
        }
        if !cubeful_done {
            last_probs = if let Some(db) = self.bearoff(&last) {
                db.lookup_probs(&last, true)
                    .expect("is_bearoff was checked")
            } else if plies > 1 {
                self.tree.enter(None, plies);
                invert_probs(&cubeful_equities(&self.tree, board, &[dead_cube()], plies).1)
            } else {
                self.engine.evaluate_probs(&last, &last)
            };
            clamp_probs_to_board(&mut last_probs, &last);
        }

        let sp = widen(&if last_is_sp {
            last_probs
        } else {
            invert_probs(&last_probs)
        });
        let vr_probs = luck_adjusted(&sp, luck);
        let equity = final_equity(&sp, eq_luck);
        if !cubeful_done && cube_active {
            let reference = branches.first().map_or_else(CubeInfo::default, |b| b.cube);
            let (pp, op) = pip_counts(&last);
            let x = resolve_cube_x(&reference, trunc_race, pp, op);
            for b in branches.iter_mut().filter(|b| !b.finished) {
                let last_cube = b.cube.flip();
                let cf = self
                    .engine
                    .model
                    .money_scores(&last, std::slice::from_ref(&last), self.db, &last_cube)
                    .get(0)
                    .unwrap_or_else(|| cl2cf_raw(&last_probs, &last_cube, x));
                let v = if is_match {
                    let mwc = f64::from(cf);
                    if last_is_sp { mwc } else { 1.0 - mwc }
                } else {
                    let v = f64::from(cf * last_cube.cube_value as f32) / b.basis;
                    if last_is_sp { v } else { -v }
                };
                b.final_equity = v - b.vr_luck;
                b.finished = true;
            }
        } else if !cubeful_done {
            finish_dead_branches(branches, is_match, &vr_probs, equity);
        }
        TrialResult {
            probs: vr_probs,
            equity,
        }
    }

    /// One trial (`run_trial_unified`). `post_move` starts from a post-move
    /// board with the opponent on roll; `branches` is empty for a cubeless
    /// rollout.
    fn trial(
        &self,
        start: &Board,
        post_move: bool,
        branches: &mut [Branch],
        dice: &[(i32, i32)],
        caches: &Caches,
    ) -> TrialResult {
        let plan = self.plan;
        let cube_active = branches.iter().any(|b| !cube_is_dead(&b.cube));
        let is_match = branches.first().is_some_and(|b| !b.cube.is_money());
        let use_cubeful_select = plan.cubeful_trial_moves && cube_active;

        let (mut board, sp_offset) = if post_move {
            if cube_active {
                for b in branches.iter_mut() {
                    b.cube = b.cube.flip();
                }
            }
            (flip(start), 1)
        } else {
            (*start, 0)
        };

        let mut luck = [0.0f64; 5];
        let mut eq_luck = 0.0f64;
        let mut move0_roll = 0usize;
        let mut candidates: [Vec<Board>; 21] = Default::default();

        let mut move_num = 0;
        while move_num < plan.truncation && move_num < plan.max_moves {
            let mut entry = if move_num == 1 {
                caches.move1.as_ref().map(|entries| &entries[move0_roll])
            } else {
                None
            };
            let is_sp = move_num % 2 == sp_offset;
            let race = entry.map_or_else(|| is_race(&board), |e| e.race);
            let is_late = move_num >= plan.late_threshold;
            let mut cube_x = 0.0f32;
            let mut cube_x_ready = false;

            // Phase 1: cube decisions (not on the first half-move).
            if cube_active && move_num > 0 {
                let b0 = branches[0];
                if self.cube_check(
                    &board,
                    race,
                    is_match,
                    is_sp,
                    branches,
                    entry,
                    &mut cube_x,
                    &mut cube_x_ready,
                ) {
                    return self.early_exit(&board, is_sp, &luck, eq_luck);
                }
                let after = &branches[0];
                if entry.is_some()
                    && use_cubeful_select
                    && move_num < plan.cubeful_late_threshold
                    && (after.finished != b0.finished
                        || after.cube.cube_value != b0.cube.cube_value
                        || after.cube.owner != b0.cube.owner)
                {
                    entry = None;
                }
            }

            // Phase 2: the roll and the strategy.
            let (d1, d2) = dice[move_num];
            let actual = roll_index(d1, d2);
            let skip_vr = (move_num == 0 && plan.trials.is_multiple_of(36))
                || (move_num >= plan.ultra_late_threshold
                    && move_num % 2 == 1
                    && plan.trials >= VR_THINNING_MIN_TRIALS);
            let do_vr = plan.vr && !skip_vr;
            let cubeful_now = use_cubeful_select && move_num < plan.cubeful_late_threshold;
            let strategy = if move_num >= plan.ultra_late_threshold {
                Checker::Base
            } else if is_late {
                plan.late
            } else {
                plan.checker
            };
            let using_base = strategy == Checker::Base;

            if cube_active && !cube_x_ready {
                cube_x = match entry {
                    Some(e) => e.cube_x,
                    None => {
                        let (pp, op) = pip_counts(&board);
                        resolve_cube_x(&branches[0].cube, race, pp, op)
                    }
                };
            }

            // Phase 3: the plays of every roll and the VR means.
            let (rd1, rd2) = if do_vr {
                (ROLLS[actual].0, ROLLS[actual].1)
            } else {
                (d1, d2)
            };
            let generate = |out: &mut Vec<Board>, a: i32, b: i32| {
                possible_boards_unsorted(&board, a, b, out).expect("valid dice");
            };
            match entry {
                None if do_vr => {
                    for (i, out) in candidates.iter_mut().enumerate() {
                        generate(out, ROLLS[i].0, ROLLS[i].1);
                    }
                }
                Some(_) if using_base => {}
                _ => generate(&mut candidates[actual], rd1, rd2),
            }

            let mut roll_probs = [[0.0f32; 5]; 21];
            let mut picks = [0i32; 21];
            let mut cl_mean = [0.0f64; 5];
            let mut cl_mean_eq = 0.0f64;
            let mut mean_cf = [0.0f64; 4];
            if do_vr {
                if let Some(e) = entry {
                    roll_probs = e.roll_probs;
                    picks = e.picks;
                    cl_mean = e.cl_mean;
                    cl_mean_eq = e.cl_mean_eq;
                } else {
                    let select: Vec<CubeInfo> = if cubeful_now {
                        branches
                            .iter()
                            .filter(|b| !b.finished)
                            .take(4)
                            .map(|b| b.cube)
                            .collect()
                    } else {
                        Vec::new()
                    };
                    (picks, roll_probs) = self.vr_rolls(&board, &candidates, &select, cube_x);
                    (cl_mean, cl_mean_eq) = cl_means(&roll_probs, false);
                }
                if cube_active {
                    for (bi, b) in branches.iter().enumerate() {
                        if b.finished {
                            continue;
                        }
                        let cv = f64::from(b.cube.cube_value);
                        let value =
                            |i: usize| f64::from(cl2cf_raw(&roll_probs[i], &b.cube, cube_x));
                        let weight = |i: usize| f64::from(ROLLS[i].2);
                        let sum = if is_match {
                            let mut acc = weight(0) * value(0);
                            for i in 1..21 {
                                acc = weight(i).mul_add(value(i), acc);
                            }
                            acc
                        } else {
                            let mut acc = 0.0;
                            for i in 0..21 {
                                acc += ((cv * value(i)) * weight(i)) / b.basis;
                            }
                            acc
                        };
                        mean_cf[bi] = sum * INV_36;
                    }
                }
            }

            // Phase 4: the play for the actual roll.
            let moves = &candidates[actual];
            let valid_pick = |p: i32| p >= 0 && (p as usize) < moves.len();
            let live_cubes = || -> Vec<CubeInfo> {
                branches
                    .iter()
                    .filter(|b| !b.finished)
                    .map(|b| b.cube)
                    .collect()
            };
            let chosen = match entry {
                Some(e) if using_base => e.chosen[actual],
                _ if cubeful_now => {
                    if moves.is_empty() {
                        board
                    } else if moves.len() == 1 {
                        moves[0]
                    } else if do_vr && using_base && move_num != 0 && valid_pick(picks[actual]) {
                        moves[picks[actual] as usize]
                    } else if move_num == 0 {
                        caches.move0[actual]
                    } else {
                        let cubes = live_cubes();
                        if cubes.is_empty() {
                            moves[self.select_cubeless(strategy, moves, &board)]
                        } else {
                            moves[self.select_cubeful(strategy, moves, &board, &cubes, cube_x)]
                        }
                    }
                }
                _ if move_num == 0 && !using_base => caches.move0[actual],
                _ => {
                    if moves.is_empty() {
                        board
                    } else if moves.len() == 1 {
                        moves[0]
                    } else if using_base {
                        if do_vr && valid_pick(picks[actual]) {
                            moves[picks[actual] as usize]
                        } else {
                            moves[self.base_best_move(moves, &board)]
                        }
                    } else {
                        moves[self.select_cubeless(strategy, moves, &board)]
                    }
                }
            };
            if move_num == 0 {
                move0_roll = actual;
            }

            // Phase 4b: the luck of the roll.
            if do_vr {
                let a = &roll_probs[actual];
                if cube_active {
                    for (bi, b) in branches.iter_mut().enumerate() {
                        if b.finished {
                            continue;
                        }
                        let cf = f64::from(cl2cf_raw(a, &b.cube, cube_x));
                        let value = if is_match {
                            cf
                        } else {
                            (f64::from(b.cube.cube_value) * cf) / b.basis
                        };
                        if is_sp {
                            b.vr_luck += value - mean_cf[bi];
                        } else {
                            b.vr_luck += mean_cf[bi] - value;
                        }
                    }
                }
                let p = widen(a);
                let lm: [f64; 5] = std::array::from_fn(|k| p[k] - cl_mean[k]);
                let luck_eq =
                    ((((-1.0 - cl_mean_eq) + p[1]) + (p[0] + p[0])) + p[2]) - (p[3] + p[4]);
                if is_sp {
                    for k in 0..5 {
                        luck[k] += lm[k];
                    }
                    eq_luck += luck_eq;
                } else {
                    luck[0] -= lm[0];
                    luck[1] += lm[3];
                    luck[2] += lm[4];
                    luck[3] += lm[1];
                    luck[4] += lm[2];
                    eq_luck -= luck_eq;
                }
            }

            // Phase 5: the game is over.
            let result = check_game_over(&chosen);
            if result != GameResult::NotOver {
                return self.terminal(
                    result,
                    cube_active,
                    is_match,
                    is_sp,
                    branches,
                    &luck,
                    eq_luck,
                );
            }

            // Phase 6: the opponent's turn.
            board = flip(&chosen);
            if cube_active {
                for b in branches.iter_mut().filter(|b| !b.finished) {
                    b.cube = b.cube.flip();
                }
            }
            move_num += 1;
        }
        self.truncate(
            &board,
            sp_offset,
            cube_active,
            is_match,
            branches,
            &luck,
            eq_luck,
        )
    }
}

/// Serialised progress for threaded rollouts with strictly increasing
/// counts (`MonotonicProgressReporter`).
struct Reporter<'a> {
    progress: Option<&'a (dyn Fn(usize, usize) + Sync)>,
    total: usize,
    interval: usize,
    chunk: usize,
    state: Mutex<(usize, usize)>,
}

impl Reporter<'_> {
    fn report(&self, delta: usize) {
        let Some(progress) = self.progress else {
            return;
        };
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (completed, last) = &mut *state;
        *completed += delta;
        let clamped = (*completed).min(self.total);
        if (*completed % self.interval < self.chunk || *completed >= self.total) && clamped > *last
        {
            *last = clamped;
            progress(clamped, self.total);
        }
    }
}

fn is_cancelled(control: &RolloutControl<'_>) -> bool {
    control.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// Run `task` for every index on `workers` threads, `chunk` indices at a
/// time, each worker with its own [`Runner`]. Cancellation is checked
/// before each chunk; `reporter` hears of each finished chunk.
#[allow(clippy::too_many_arguments)]
fn run_parallel<T: Send>(
    engine: &Engine,
    plan: &Plan,
    workers: usize,
    count: usize,
    chunk: usize,
    control: &RolloutControl<'_>,
    reporter: Option<&Reporter<'_>>,
    task: &(dyn Fn(&Runner<'_>, usize) -> T + Sync),
) -> Result<Vec<T>, EngineError> {
    let next = AtomicUsize::new(0);
    let parts: Vec<Vec<(usize, T)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let runner = Runner::new(engine, plan);
                    let mut out = Vec::new();
                    loop {
                        let start = next.fetch_add(chunk, Ordering::Relaxed);
                        if start >= count || is_cancelled(control) {
                            break;
                        }
                        let end = (start + chunk).min(count);
                        for i in start..end {
                            out.push((i, task(&runner, i)));
                        }
                        if let Some(r) = reporter {
                            r.report(end - start);
                        }
                    }
                    out
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    if is_cancelled(control) {
        return Err(EngineError::Cancelled);
    }
    let mut slots: Vec<Option<T>> = (0..count).map(|_| None).collect();
    for (i, v) in parts.into_iter().flatten() {
        slots[i] = Some(v);
    }
    Ok(slots
        .into_iter()
        .map(|v| v.expect("every index ran"))
        .collect())
}

/// Run every trial, serially with the wheel's progress cadence or on the
/// plan's threads.
fn run_trials<T: Send>(
    engine: &Engine,
    plan: &Plan,
    control: &RolloutControl<'_>,
    task: &(dyn Fn(&Runner<'_>, usize) -> T + Sync),
) -> Result<Vec<T>, EngineError> {
    let interval = plan.report_interval();
    if plan.threads == 1 {
        let runner = Runner::new(engine, plan);
        let mut out = Vec::with_capacity(plan.trials);
        for t in 0..plan.trials {
            if is_cancelled(control) {
                return Err(EngineError::Cancelled);
            }
            out.push(task(&runner, t));
            if let Some(progress) = control.progress
                && ((t + 1) % interval == 0 || t + 1 == plan.trials)
            {
                progress(t + 1, plan.trials);
            }
        }
        return Ok(out);
    }
    let chunk = plan.chunk_size();
    let reporter = Reporter {
        progress: control.progress,
        total: plan.trials,
        interval,
        chunk,
        state: Mutex::new((0, 0)),
    };
    run_parallel(
        engine,
        plan,
        plan.threads,
        plan.trials,
        chunk,
        control,
        Some(&reporter),
        task,
    )
}

/// The first half-move's plays for all 21 rolls and, when trials reach
/// it, the second half-move's fans.
fn prefill(
    engine: &Engine,
    plan: &Plan,
    control: &RolloutControl<'_>,
    start: &Board,
    select_cubes: &[CubeInfo],
    x_cube: Option<&CubeInfo>,
) -> Result<Caches, EngineError> {
    let cube_x = match select_cubes.first() {
        Some(c) => {
            let (pp, op) = pip_counts(start);
            resolve_cube_x(c, is_race(start), pp, op)
        }
        None => 0.0,
    };
    let workers = plan.threads.min(ROLLS.len());
    let move0 = run_parallel(
        engine,
        plan,
        workers,
        ROLLS.len(),
        1,
        control,
        None,
        &|r, roll| r.select_move0(start, roll, select_cubes, cube_x),
    )?;
    let move1 = if plan.uses_move1_cache() {
        Some(run_parallel(
            engine,
            plan,
            workers,
            ROLLS.len(),
            1,
            control,
            None,
            &|r, roll| r.populate_move1(&move0[roll], select_cubes, x_cube),
        )?)
    } else {
        None
    };
    Ok(Caches { move0, move1 })
}

/// Sums and sums of squares of one statistic in the order the wheel
/// reduces them: `lanes` interleaved partial sums over all but the last
/// few trials, then the rest in order. `fused` squares use a fused
/// multiply-add.
fn reduce(values: &[f64], lanes: usize, fused: bool) -> (f64, f64) {
    let n = values.len();
    let vector = if lanes > 1 && n > lanes {
        let r = n % lanes;
        n - if r == 0 { lanes } else { r }
    } else {
        0
    };
    let mut sums = [0.0f64; 4];
    let mut squares = [0.0f64; 4];
    for (t, &v) in values[..vector].iter().enumerate() {
        let lane = t % lanes;
        sums[lane] += v;
        squares[lane] = v.mul_add(v, squares[lane]);
    }
    let (mut sum, mut sq) = if lanes == 4 {
        (
            (sums[0] + sums[2]) + (sums[1] + sums[3]),
            (squares[0] + squares[2]) + (squares[1] + squares[3]),
        )
    } else {
        (sums[0] + sums[1], squares[0] + squares[1])
    };
    for &v in &values[vector..] {
        sum += v;
        sq = if fused { v.mul_add(v, sq) } else { sq + v * v };
    }
    (sum, sq)
}

/// Mean and standard error from sums (`std_error_from_sums` as the wheel
/// computes it for the first three outputs and the equities; `alt` is the
/// form of the last two outputs).
fn mean_se(sum: f64, sq: f64, n: usize, alt: bool) -> (f64, f64) {
    let inv = 1.0 / n as f64;
    let mean = sum * inv;
    let var = if alt {
        (-mean).mul_add(mean, sq * inv)
    } else {
        sq.mul_add(inv, -(mean * mean))
    };
    let var = if var < 0.0 { 0.0 } else { var };
    (mean, (var * inv).sqrt())
}

/// Cubeless statistics of all trials.
struct CubelessStats {
    probs: Probs,
    prob_std_errors: [f32; 5],
    /// Mean of the trials' equities.
    equity: f64,
    std_error: f64,
}

/// `add_cubeless`/`add_cubeful` followed by `finalize_cubeless`. `lanes`
/// and `fused` select the wheel's reduction for the outputs (indexed
/// 0–4) and the equity (index 5).
fn cubeless_stats(
    trials: &[TrialResult],
    lanes: usize,
    fused: impl Fn(usize) -> bool,
) -> CubelessStats {
    let n = trials.len();
    let mut probs = [0.0f32; 5];
    let mut prob_std_errors = [0.0f32; 5];
    for k in 0..5 {
        let values: Vec<f64> = trials.iter().map(|t| f64::from(t.probs[k])).collect();
        let (sum, sq) = reduce(&values, lanes, fused(k));
        let (mean, se) = mean_se(sum, sq, n, k >= 3);
        probs[k] = mean as f32;
        prob_std_errors[k] = se as f32;
    }
    let equities: Vec<f64> = trials.iter().map(|t| t.equity).collect();
    let (sum, sq) = reduce(&equities, lanes, fused(5));
    let (equity, std_error) = mean_se(sum, sq, n, false);
    CubelessStats {
        probs,
        prob_std_errors,
        equity,
        std_error,
    }
}

/// The cube rollout's results (`CubefulRolloutResult`).
struct CubefulStats {
    nd: f64,
    nd_se: f64,
    dt: f64,
    dt_se: f64,
    has_beaver: bool,
    beaver: f64,
    beaver_se: f64,
    cubeless: CubelessStats,
    /// `cubeless_equity` of the mean probabilities.
    cubeless_equity: f32,
}

/// `mwc_se_to_eq_se`: an MWC standard error as equity through the local
/// slope of the match equity conversion.
fn mwc_se_to_eq_se(se: f32, mean: f32, cube: &CubeInfo) -> f32 {
    let m = cube.match_info;
    let conv = |mwc: f32| mwc2eq(mwc, m.away1, m.away2, cube.cube_value, m.is_crawford);
    let eps = se.max(1e-3);
    let plus = conv(eps + mean);
    let minus = conv(mean - eps);
    ((plus - minus) / (eps + eps)).abs() * se
}

impl CubeContext {
    /// The `CubeInfo` a rollout starts from: no contact cube life.
    fn rollout_cube_info(&self) -> CubeInfo {
        CubeInfo {
            contact_x: -1.0,
            contact_x_pip_slope: 0.0,
            ..self.cube_info(1)
        }
    }
}

impl Engine {
    /// Cubeless rollout of a post-move board (`rollout_position`).
    fn cubeless_rollout(
        &self,
        board: &Board,
        plan: &Plan,
        control: &RolloutControl<'_>,
    ) -> Result<CubelessStats, EngineError> {
        let result = check_game_over(board);
        if result != GameResult::NotOver {
            let probs = terminal_probs(result);
            return Ok(CubelessStats {
                probs,
                prob_std_errors: [0.0; 5],
                equity: f64::from(cubeless_equity_raw(&probs)),
                std_error: 0.0,
            });
        }
        if is_cancelled(control) {
            return Err(EngineError::Cancelled);
        }
        let dice = stratified_dice(plan.trials, plan.max_moves, plan.seed);
        let caches = prefill(self, plan, control, &flip(board), &[], None)?;
        let trials = run_trials(self, plan, control, &|r, t| {
            r.trial(board, true, &mut [], &dice[t], &caches)
        })?;
        Ok(if plan.threads == 1 {
            cubeless_stats(&trials, 1, |k| (1..=4).contains(&k))
        } else {
            cubeless_stats(&trials, 4, |_| true)
        })
    }

    /// No Double and Double/Take rollout of a pre-roll board
    /// (`cubeful_cube_decision`).
    fn cubeful_rollout(
        &self,
        board: &Board,
        cube: &CubeInfo,
        plan: &Plan,
        control: &RolloutControl<'_>,
    ) -> Result<CubefulStats, EngineError> {
        let nd = Branch::new(*cube, cube.cube_value);
        let dt = Branch::new(
            CubeInfo {
                cube_value: 2 * cube.cube_value,
                owner: CubeOwner::Opponent,
                ..*cube
            },
            cube.cube_value,
        );
        let has_dead_beaver = beaver_cube_is_dead(cube);
        let beaver = has_dead_beaver.then(|| {
            Branch::new(
                CubeInfo {
                    cube_value: 4 * cube.cube_value,
                    owner: CubeOwner::Opponent,
                    ..*cube
                },
                cube.cube_value,
            )
        });
        let cube_active = !cube_is_dead(&nd.cube) || !cube_is_dead(&dt.cube);
        let select = if plan.cubeful_trial_moves && cube_active {
            let mut cubes = vec![nd.cube, dt.cube];
            if let Some(b) = beaver {
                cubes.push(b.cube);
            }
            cubes
        } else {
            Vec::new()
        };
        if is_cancelled(control) {
            return Err(EngineError::Cancelled);
        }
        let dice = stratified_dice(plan.trials, plan.max_moves, plan.seed);
        let caches = prefill(self, plan, control, board, &select, Some(&nd.cube))?;
        let trials = run_trials(self, plan, control, &|r, t| {
            let mut branches_buf = [nd, dt, beaver.unwrap_or(dt)];
            let n_branches = if has_dead_beaver { 3 } else { 2 };
            let branches = &mut branches_buf[..n_branches];
            let cubeless = r.trial(board, false, branches, &dice[t], &caches);
            CubeTrial {
                nd: branches[0].final_equity,
                dt: branches[1].final_equity,
                beaver: if has_dead_beaver {
                    branches[2].final_equity
                } else {
                    0.0
                },
                cubeless,
            }
        })?;
        let n = trials.len();
        let column = |f: fn(&CubeTrial) -> f64| trials.iter().map(f).collect::<Vec<f64>>();
        let (sum, sq) = reduce(&column(|t| t.nd), 1, true);
        let (nd_mean, nd_se) = mean_se(sum, sq, n, false);
        let (sum, sq) = reduce(&column(|t| t.dt), 1, true);
        let (dt_mean, dt_se) = mean_se(sum, sq, n, false);
        let (beaver_mean, beaver_se) = if has_dead_beaver {
            let (sum, sq) = reduce(&column(|t| t.beaver), 1, true);
            mean_se(sum, sq, n, false)
        } else {
            (0.0, 0.0)
        };
        let cubeless: Vec<TrialResult> = trials.iter().map(|t| t.cubeless).collect();
        let cubeless = cubeless_stats(&cubeless, 1, |_| true);
        let m = cubeless.probs;
        let cubeless_equity = ((((m[0] + m[0]) + -1.0) + m[1]) + m[2]) - (m[3] + m[4]);
        Ok(CubefulStats {
            nd: nd_mean,
            nd_se,
            dt: dt_mean,
            dt_se,
            has_beaver: has_dead_beaver,
            beaver: beaver_mean,
            beaver_se,
            cubeless,
            cubeless_equity,
        })
    }

    /// Rollout of a post-move board from the mover's perspective
    /// (`post_move_analytics` at `eval_level='rollout'`). With a cube the
    /// trials choose plays and cube actions cubefully and the cubeful
    /// equity includes the opponent's cube action at the start of their
    /// turn (`cubeful_evaluate_board`); without one the rollout is cubeless.
    pub fn rollout_post_move(
        &self,
        board: &Board,
        cube: Option<&CubeContext>,
        config: &RolloutConfig,
        control: &RolloutControl<'_>,
    ) -> Result<PostMoveRollout, EngineError> {
        validate_board(board)?;
        let plan = Plan::new(config)?;
        let Some(cube) = cube else {
            let s = self.cubeless_rollout(board, &plan, control)?;
            return Ok(PostMoveRollout {
                probs: s.probs,
                prob_std_errors: s.prob_std_errors,
                cubeless_equity: s.equity,
                cubeless_se: s.std_error,
                cubeful_equity: s.equity,
                cubeful_se: None,
            });
        };
        cube.validate()?;
        let ci = cube.rollout_cube_info();

        let result = check_game_over(board);
        if result != GameResult::NotOver {
            let t = terminal_probs(result);
            let m = ci.match_info;
            let cubeful = if ci.is_money() {
                // A dead cube ends the Jacoby rule: gammons count (5.0.0).
                if !cube_is_dead(&ci) && ci.jacoby_active() {
                    2.0 * f64::from(t[0]) - 1.0
                } else {
                    f64::from(cubeless_equity_raw(&t))
                }
            } else {
                let mwc = cubeless_mwc(&t, m.away1, m.away2, ci.cube_value, m.is_crawford);
                f64::from(mwc2eq(mwc, m.away1, m.away2, ci.cube_value, m.is_crawford))
            };
            return Ok(PostMoveRollout {
                probs: t,
                prob_std_errors: [0.0; 5],
                cubeless_equity: f64::from(cubeless_equity_raw(&t)),
                cubeless_se: 0.0,
                cubeful_equity: f64::from(cubeful as f32),
                cubeful_se: Some(0.0),
            });
        }

        let opp_cube = ci.flip();
        let s = self.cubeful_rollout(&flip(board), &opp_cube, &plan, control)?;
        let nd_raw = s.nd as f32;
        let dt_raw = s.dt as f32;
        let beaver_raw = s.has_beaver.then_some(s.beaver as f32);
        let cd = decision_from_raw_equities(&opp_cube, nd_raw, dt_raw, true, beaver_raw);
        let se = if cd.should_double && !cd.should_take {
            0.0
        } else if opp_cube.is_money() {
            if cd.should_double {
                let beaver_dropped = cd.is_beaver && cd.equity_dt <= -2.0;
                if beaver_dropped {
                    0.0
                } else if cd.is_beaver {
                    if s.has_beaver {
                        s.beaver_se
                    } else {
                        2.0 * s.dt_se
                    }
                } else {
                    s.dt_se
                }
            } else {
                s.nd_se
            }
        } else if cd.should_double {
            f64::from(mwc_se_to_eq_se(s.dt_se as f32, dt_raw, &opp_cube))
        } else {
            f64::from(mwc_se_to_eq_se(s.nd_se as f32, nd_raw, &opp_cube))
        };
        let e = s.cubeless.prob_std_errors;
        Ok(PostMoveRollout {
            probs: invert_probs(&s.cubeless.probs),
            prob_std_errors: [e[0], e[3], e[4], e[1], e[2]],
            cubeless_equity: -f64::from(s.cubeless_equity),
            cubeless_se: s.cubeless.std_error,
            cubeful_equity: f64::from((-f64::from(cd.optimal_equity)) as f32),
            cubeful_se: Some(f64::from(se as f32)),
        })
    }

    /// Cube-action rollout for the player on roll (`cube_action` at
    /// `eval_level='rollout'`). A bearoff position reports its exact
    /// database probabilities.
    pub fn rollout_cube_action(
        &self,
        board: &Board,
        cube: &CubeContext,
        config: &RolloutConfig,
        control: &RolloutControl<'_>,
    ) -> Result<CubeActionRollout, EngineError> {
        validate_board(board)?;
        if check_game_over(board) != GameResult::NotOver {
            return Err(EngineError::InvalidBoard(
                "the game is over: no cube action".into(),
            ));
        }
        cube.validate()?;
        let plan = Plan::new(config)?;
        let ci = cube.rollout_cube_info();
        let s = self.cubeful_rollout(board, &ci, &plan, control)?;
        let nd_raw = s.nd as f32;
        let dt_raw = s.dt as f32;
        let beaver_raw = s.has_beaver.then_some(s.beaver as f32);
        let decision = decision_from_raw_equities(&ci, nd_raw, dt_raw, true, beaver_raw);
        let (nd_se, dt_se, dt_unbeavered_se) = if ci.is_money() {
            let dt_unbeavered_se = s.dt_se as f32;
            let beaver_dropped = decision.is_beaver && decision.equity_dt <= -2.0;
            let dt_se = if beaver_dropped {
                0.0
            } else if decision.is_beaver {
                if s.has_beaver {
                    s.beaver_se
                } else {
                    2.0 * s.dt_se
                }
            } else {
                s.dt_se
            };
            (s.nd_se as f32, dt_se as f32, dt_unbeavered_se)
        } else {
            let dt_se = mwc_se_to_eq_se(s.dt_se as f32, dt_raw, &ci);
            (mwc_se_to_eq_se(s.nd_se as f32, nd_raw, &ci), dt_se, dt_se)
        };
        let mut result = CubeActionRollout {
            probs: s.cubeless.probs,
            prob_std_errors: s.cubeless.prob_std_errors,
            cubeless_equity: f64::from(s.cubeless_equity),
            cubeless_se: s.cubeless.std_error,
            decision,
            nd_se: f64::from(nd_se),
            dt_se: f64::from(dt_se),
            dt_unbeavered_se: f64::from(dt_unbeavered_se),
        };
        if let Some(db) = self.bearoff.as_deref().filter(|db| db.is_bearoff(board)) {
            let probs = db.lookup_probs(board, false)?;
            result.probs = probs;
            result.cubeless_equity = compute_equity(&probs);
            result.cubeless_se = 0.0;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::STARTING_BOARD;
    use crate::match_equity::MatchInfo;
    use crate::model::Stage11;
    use crate::tree::{Tree, cubeful_equities};
    use std::path::PathBuf;

    fn test_engine() -> Option<Engine> {
        let dir = std::env::var_os("NEONGAMMON_MODELS_DIR")?;
        let dir = PathBuf::from(dir);
        let model = Stage11::load(&dir).unwrap();
        let db = BearoffDb::load(&dir.join("../data/bearoff_1sided.db")).unwrap();
        Some(Engine::new(model, Some(db)))
    }

    #[test]
    fn apply_cube_decision_drops_beaver_on_equity_dt_le_minus_two() {
        let cube = CubeInfo {
            cube_value: 2,
            owner: CubeOwner::Centered,
            beaver: true,
            max_cube_value: 8,
            ..CubeInfo::default()
        };
        let mut branch = Branch::new(cube, 1);
        let dropped_dead_beaver = CubeDecision {
            should_double: true,
            should_take: true,
            is_beaver: true,
            equity_dt: -2.0,
            // Dead beaver dropped even though unbeavered DT >= -1.0.
            equity_dt_unbeavered: -0.9,
            ..CubeDecision::default()
        };
        apply_cube_decision(&mut branch, &dropped_dead_beaver, false, true);
        assert!(branch.finished);
        assert_eq!(branch.final_equity, -4.0);

        // Taken beaver advances cube to 4*cv owned by opponent.
        let mut live = Branch::new(cube, 1);
        let taken_beaver = CubeDecision {
            should_double: true,
            should_take: true,
            is_beaver: true,
            equity_dt: -1.5,
            equity_dt_unbeavered: -0.75,
            ..CubeDecision::default()
        };
        apply_cube_decision(&mut live, &taken_beaver, false, true);
        assert!(!live.finished);
        assert_eq!(live.cube.cube_value, 8);
        assert_eq!(live.cube.owner, CubeOwner::Opponent);
    }

    #[test]
    fn rollout_and_nply_411_fixes_with_assets() {
        let Some(engine) = test_engine() else { return };

        // 1. #171 + #172: Dropped beaver (-2.0 < actual_dt < -1.0) reports dt_se == 0.0
        //    and preserves positive dt_unbeavered_se matching the unbeavered rollout.
        let mut dropped_board = [0; 26];
        dropped_board[4] = 1;
        dropped_board[5] = 2;
        dropped_board[6] = 2;
        dropped_board[23] = -2;
        dropped_board[24] = -3;
        let cfg = RolloutConfig {
            trials: 36,
            truncation_depth: 2,
            decision_ply: 1,
            truncation_ply: 1,
            late_ply: 1,
            seed: 42,
            threads: 1,
            ..RolloutConfig::default()
        };
        let ctx_no_b = CubeContext {
            jacoby: false,
            beaver: false,
            ..CubeContext::default()
        };
        let ctx_b = CubeContext {
            beaver: true,
            ..ctx_no_b
        };
        let r_no_b = engine
            .rollout_cube_action(&dropped_board, &ctx_no_b, &cfg, &RolloutControl::default())
            .unwrap();
        let r_b = engine
            .rollout_cube_action(&dropped_board, &ctx_b, &cfg, &RolloutControl::default())
            .unwrap();
        assert!(r_no_b.decision.equity_dt > -2.0 && r_no_b.decision.equity_dt < -1.0);
        assert!(r_b.decision.is_beaver);
        assert!((r_b.decision.equity_dt - (-2.0)).abs() < 1e-5);
        assert_eq!(r_b.dt_se, 0.0);
        assert!(r_b.dt_unbeavered_se > 0.0);
        assert!((r_b.dt_unbeavered_se - r_no_b.dt_se).abs() < 1e-5);

        // 2. #171: Too good to beaver (guaranteed backgammon loss, actual_dt < -2.0)
        //    does not force a beaver in 1-ply, 2-ply, or rollouts.
        let mut bad_board = [0; 26];
        bad_board[24] = -1;
        bad_board[23] = 15;
        for plies in [1u8, 2] {
            let a = engine.cube_action(&bad_board, &ctx_b, plies).unwrap();
            assert!(!a.decision.is_beaver, "plies={plies}");
            assert!(a.decision.equity_dt < -2.0, "plies={plies}");
        }
        let r_bad = engine
            .rollout_cube_action(&bad_board, &ctx_b, &cfg, &RolloutControl::default())
            .unwrap();
        assert!(!r_bad.decision.is_beaver);
        assert!(r_bad.decision.equity_dt < -2.0);

        // 3. #171: Dead 4*cv beaver cap (cv=2, max_cube_value=8) rolls out the 3rd branch
        //    and never produces a suboptimal beaver across 1-ply, 2-ply, and rollout.
        let mut beaver_board = [0; 26];
        beaver_board[13] = 5;
        beaver_board[8] = 3;
        beaver_board[6] = 5;
        beaver_board[1] = 2;
        beaver_board[24] = -4;
        beaver_board[23] = -4;
        beaver_board[21] = -4;
        beaver_board[20] = -3;
        let dead_cap = CubeContext {
            cube_value: 2,
            owner: CubeOwner::Centered,
            match_info: MatchInfo::MONEY,
            jacoby: true,
            beaver: true,
            max_cube_value: 8,
        };
        let dead_cap_no_b = CubeContext {
            beaver: false,
            ..dead_cap
        };
        let a1 = engine.cube_action(&beaver_board, &dead_cap, 1).unwrap();
        let a2 = engine.cube_action(&beaver_board, &dead_cap, 2).unwrap();
        let a2_no_b = engine
            .cube_action(&beaver_board, &dead_cap_no_b, 2)
            .unwrap();
        let rr = engine
            .rollout_cube_action(&beaver_board, &dead_cap, &cfg, &RolloutControl::default())
            .unwrap();
        let rr_no_b = engine
            .rollout_cube_action(
                &beaver_board,
                &dead_cap_no_b,
                &cfg,
                &RolloutControl::default(),
            )
            .unwrap();
        assert!(a1.decision.equity_dt <= a1.decision.equity_dt_unbeavered + 1e-6);
        assert!(a2.decision.equity_dt <= a2.decision.equity_dt_unbeavered + 1e-6);
        assert!(rr.decision.equity_dt <= rr.decision.equity_dt_unbeavered + 1e-6);
        assert!(!a2.decision.is_beaver);
        assert!((a2.decision.equity_dt - a2_no_b.decision.equity_dt).abs() < 1e-4);
        assert!(!rr.decision.is_beaver);
        assert!((rr.decision.equity_dt - rr_no_b.decision.equity_dt).abs() < 1e-4);

        // 4. #174: Multi-cube default_x isolation in Tree::evaluate at 1-ply and 2-ply.
        let with_cx09 = CubeInfo {
            cube_value: 1,
            owner: CubeOwner::Centered,
            jacoby: true,
            beaver: true,
            contact_x: 0.9,
            ..CubeInfo::default()
        };
        let default_money = CubeInfo {
            contact_x: -1.0,
            ..with_cx09
        };
        for plies in [1u8, 2] {
            let t1 = Tree::new(
                engine.model(),
                engine.bearoff.as_deref(),
                true,
                Some(&STARTING_BOARD),
            );
            let single_cx09 = cubeful_equities(&t1, &STARTING_BOARD, &[with_cx09], plies).0[0];
            let t2 = Tree::new(
                engine.model(),
                engine.bearoff.as_deref(),
                true,
                Some(&STARTING_BOARD),
            );
            let single_default =
                cubeful_equities(&t2, &STARTING_BOARD, &[default_money], plies).0[0];
            let t3 = Tree::new(
                engine.model(),
                engine.bearoff.as_deref(),
                true,
                Some(&STARTING_BOARD),
            );
            let multi =
                cubeful_equities(&t3, &STARTING_BOARD, &[with_cx09, default_money], plies).0;
            assert_ne!(single_cx09.to_bits(), single_default.to_bits());
            assert_eq!(multi[0].to_bits(), single_cx09.to_bits());
            assert_eq!(multi[1].to_bits(), single_default.to_bits());
        }

        // 5. #174: Engine entry points reject invalid boards and contexts.
        let empty = [0; 26];
        assert!(engine.cube_action(&empty, &ctx_no_b, 1).is_err());
        assert!(
            engine
                .checker_play(&empty, 3, 1, &ctx_no_b, 1, &[])
                .is_err()
        );
        assert!(engine.post_move(&empty, &ctx_no_b, 1).is_err());
        let bad_crawford = CubeContext {
            match_info: MatchInfo {
                away1: 0,
                away2: 0,
                is_crawford: true,
            },
            ..ctx_no_b
        };
        assert!(
            engine
                .cube_action(&STARTING_BOARD, &bad_crawford, 1)
                .is_err()
        );
    }
}
