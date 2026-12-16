// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0's cube-aware search tree
// (`cpp/src/cube_eval.cpp`): `cubeful_eval_recursive`, `eval_roll_node`,
// `leaf_from_post_probs`, the batched candidate kernel and the entry points
// `cubeful_equity_nply_multi`, `cube_decision_nply_multi` and
// `cubeless_post_probs`.
// Original work Copyright (C) 2026 Mark Higgins.

//! The N-ply search behind every 2–4 ply result.
//!
//! One tree serves cubeful and cubeless analysis. Each node rolls all 21
//! dice, lets the mover pick the play with the best 1-ply cubeful equity
//! against the node's primary cube state, and recurses into the opponent's
//! pre-roll position. At the leaves the networks' probabilities go through
//! the Janowski conversion per cube state; internal nodes collapse the
//! doubled branches with the take/pass/no-double rule (`get_ecf3`). A dead
//! cube turns the tree into a cubeless N-ply evaluation.
//!
//! Like the wheel, a threaded search evaluates a node's rolls in parallel
//! and adds the per-roll results in roll order, so its values do not depend
//! on the thread count or the scheduling. The node cache returns values
//! identical to a fresh evaluation; this port keeps one per search, shared
//! by its threads.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use rayon::ThreadPool;
use rayon::prelude::*;

use crate::bearoff::BearoffDb;
use crate::board::{Board, GameResult, check_game_over, flip, is_race, pip_counts};
use crate::cube::{
    CubeDecision, CubeInfo, CubeOwner, beaver_cube_is_dead, can_beaver_after_double, can_double,
    cl2cf, cl2cf_raw, cube_efficiency, cube_is_dead, cubeless_equity_raw,
    decision_from_raw_equities, is_dead_cube_for_eval, is_post_crawford_auto_double,
    resolve_cube_x,
};
use crate::match_equity::{cubeless_mwc, dp_mwc, mwc2eq};
use crate::model::{Stage11, terminal_probs};
use crate::moves::possible_boards_unsorted;
use crate::nn::{Probs, clamp_probs_to_board, invert_probs};
use crate::pubeval::pubeval;

/// A cube state of the search; `None` is an unused slot (`cube_value == -1`).
pub(crate) type CubeState = Option<CubeInfo>;

/// The 21 distinct rolls with their weight out of 36.
pub(crate) const ROLLS: [(i32, i32, i32); 21] = [
    (1, 1, 1),
    (2, 2, 1),
    (3, 3, 1),
    (4, 4, 1),
    (5, 5, 1),
    (6, 6, 1),
    (1, 2, 2),
    (1, 3, 2),
    (1, 4, 2),
    (1, 5, 2),
    (1, 6, 2),
    (2, 3, 2),
    (2, 4, 2),
    (2, 5, 2),
    (2, 6, 2),
    (3, 4, 2),
    (3, 5, 2),
    (3, 6, 2),
    (4, 5, 2),
    (4, 6, 2),
    (5, 6, 2),
];

/// `1/36` and `-1/36` as the wheel folds `x / 36` (reciprocal math).
const INV_36: f32 = f32::from_bits(0x3ce3_8e39);
const NEG_INV_36: f32 = f32::from_bits(0xbce3_8e39);

/// Rolls with more plays than this are narrowed by PubEval when the search
/// has a move filter (`MOVE_FILTER_THRESHOLD`, `MOVE_FILTER_KEEP`).
const MOVE_FILTER_THRESHOLD: usize = 16;
const MOVE_FILTER_KEEP: usize = 15;

/// The rollout's deep pre-filter (`EvalOptions` defaults): below the entry
/// node, contact rolls with more plays than this keep PubEval's best 14.
const DEEP_PREFILTER_THRESHOLD: usize = 16;
const DEEP_PREFILTER_KEEP: usize = 14;

/// Node values kept per search before the cache starts over; a cache hit
/// returns exactly what a fresh evaluation would.
const CACHE_LIMIT: usize = 1 << 17;

/// [`Tree::pinned`] without a pin.
const NO_PIN: usize = usize::MAX;

/// Selection values within this of the best count as tied.
const MOVE_TIE_EPSILON: f32 = 1e-6;

/// `cubeless_equity` (cube.h) as every inlined copy in the tree computes it:
/// `(((p0 + p0) + (-1 + p1)) + p2) - (p3 + p4)`.
fn cubeless_equity(p: &Probs) -> f32 {
    cubeless_equity_raw(p)
}

/// Cubeless value in the cube's unit: equity for money, MWC for a match.
fn cubeless_value(p: &Probs, ci: &CubeInfo) -> f32 {
    if ci.is_money() {
        return cubeless_equity(p);
    }
    let m = ci.match_info;
    cubeless_mwc(p, m.away1, m.away2, ci.cube_value, m.is_crawford)
}

/// Whether the cubeful conversion consults its cube life.
fn cube_uses_efficiency(ci: &CubeInfo) -> bool {
    !is_dead_cube_for_eval(ci) && !is_post_crawford_auto_double(ci)
}

/// Best index by selection value, ties (within [`MOVE_TIE_EPSILON`]) broken
/// on money cubeless equity, first index winning exact ties.
pub(crate) fn pick_best_with_tiebreak(values: &[f32], probs: &[Probs]) -> usize {
    let mut best_v = values[0];
    for &v in &values[1..] {
        if v > best_v {
            best_v = v;
        }
    }
    let mut best = 0;
    let mut best_cl = -1e30f32;
    for (i, (&v, p)) in values.iter().zip(probs).enumerate() {
        if v < best_v - MOVE_TIE_EPSILON {
            continue;
        }
        let cl = cubeless_equity(p);
        if cl > best_cl {
            best_cl = cl;
            best = i;
        }
    }
    best
}

/// Each state followed by its doubled (Double/Take) state when the player
/// on roll may double below the top, optionally seen by the opponent
/// (`make_cube_pos_local`).
fn expand(states: &[CubeState], top: bool, invert: bool) -> Vec<CubeState> {
    let view = |c: CubeInfo| if invert { c.flip() } else { c };
    let mut out = Vec::with_capacity(2 * states.len());
    for state in states {
        out.push(state.map(view));
        out.push(match state {
            Some(ci) if !top && can_double(ci) => Some(view(CubeInfo {
                cube_value: 2 * ci.cube_value,
                owner: CubeOwner::Opponent,
                ..*ci
            })),
            _ => None,
        });
    }
    out
}

/// Collapse each state and its doubled state into the value of the
/// optimal cube action (`get_ecf3_local`).
fn collapse(values: &[f32], expanded: &[CubeState], pre_roll_probs: &Probs) -> Vec<f32> {
    (0..expanded.len() / 2)
        .map(|s| {
            let i = 2 * s;
            let (Some(nd), Some(_)) = (expanded[i], expanded[i + 1]) else {
                return values[i];
            };
            let r_nd = values[i];
            let money = nd.is_money();
            let mut r_dt = if money {
                2.0 * values[i + 1]
            } else {
                values[i + 1]
            };
            if can_beaver_after_double(&nd) {
                let beaver_take_eq = if beaver_cube_is_dead(&nd) {
                    4.0 * cubeless_equity(pre_roll_probs)
                } else {
                    2.0 * r_dt
                };
                let beaver_eq = if -2.0 < beaver_take_eq {
                    beaver_take_eq
                } else {
                    -2.0
                };
                if beaver_eq < r_dt {
                    r_dt = beaver_eq;
                }
            }
            let r_dp = if money {
                1.0
            } else {
                let m = nd.match_info;
                dp_mwc(m.away1, m.away2, nd.cube_value, m.is_crawford)
            };
            if r_dt >= r_nd && r_dp >= r_nd {
                if r_dt >= r_dp { r_dp } else { r_dt }
            } else {
                r_nd
            }
        })
        .collect()
}

/// Values of a finished game (probabilities from the next mover's view),
/// times `weight` (`accumulate_terminal`).
fn terminal_values(tp: &Probs, states: &[CubeState], weight: i32) -> Vec<f32> {
    let w = weight as f32;
    states
        .iter()
        .map(|state| {
            let Some(ci) = state else { return 0.0 };
            if cube_is_dead(ci) {
                return w * cubeless_value(tp, ci);
            }
            if ci.is_money() {
                if ci.jacoby_active() {
                    w * (2.0 * tp[0] - 1.0)
                } else {
                    w * cubeless_equity(tp)
                }
            } else {
                let m = ci.match_info;
                w * cubeless_mwc(tp, m.away1, m.away2, ci.cube_value, m.is_crawford)
            }
        })
        .collect()
}

/// Hashable identity of a node: board, depth, top flag, cube states and the
/// search context that changes values below it (pin, deep pruning).
#[derive(Clone, PartialEq, Eq, Hash)]
struct NodeKey {
    board: Board,
    plies: u8,
    top: bool,
    pinned: Option<usize>,
    deep: bool,
    states: Vec<[u32; 11]>,
}

fn state_key(state: &CubeState) -> [u32; 11] {
    let Some(c) = state else { return [0; 11] };
    let m = c.match_info;
    [
        1,
        c.cube_value as u32,
        c.owner as u32,
        m.away1 as u32,
        m.away2 as u32,
        u32::from(m.is_crawford),
        c.cube_x_override.to_bits(),
        u32::from(c.jacoby) | u32::from(c.beaver) << 1,
        c.max_cube_value as u32,
        c.contact_x.to_bits(),
        c.contact_x_pip_slope.to_bits(),
    ]
}

/// One search context: the evaluator, its bearoff layer, the move filter,
/// the rollout's deep pre-filter and the current root's network pin.
pub(crate) struct Tree<'a> {
    model: &'a Stage11,
    /// The database of the evaluating strategy (`BearoffStrategy`).
    bearoff: Option<&'a BearoffDb>,
    /// PubEval narrows rolls with many plays (cube decisions and cubeless
    /// searches; checker play's cube trees search every play).
    move_filter: bool,
    /// Rollout-internal searches prune contact rolls harder below the entry
    /// node (`deep_prefilter`).
    deep_prefilter: bool,
    /// Evaluates each node's rolls on these threads; serial without.
    pool: Option<&'a ThreadPool>,
    /// Root routing: the network every contact node uses ([`NO_PIN`] for
    /// none). Changed only between searches.
    pinned: AtomicUsize,
    /// Depth of the entry node of the current search.
    top_plies: AtomicU8,
    cache: Mutex<HashMap<NodeKey, (Vec<f32>, Probs)>>,
    pub(crate) batch_money_rolls: bool,
}

impl<'a> Tree<'a> {
    pub(crate) fn new(
        model: &'a Stage11,
        bearoff: Option<&'a BearoffDb>,
        move_filter: bool,
        root: Option<&Board>,
    ) -> Self {
        Self {
            model,
            bearoff,
            move_filter,
            deep_prefilter: false,
            pool: None,
            pinned: AtomicUsize::new(Self::pin_for(model, root)),
            top_plies: AtomicU8::new(0),
            cache: Mutex::new(HashMap::new()),
            batch_money_rolls: false,
        }
    }

    /// The tree evaluating each node's rolls on `pool`'s threads.
    pub(crate) fn threaded(self, pool: Option<&'a ThreadPool>) -> Self {
        Self { pool, ..self }
    }

    fn pin_for(model: &Stage11, root: Option<&Board>) -> usize {
        root.and_then(|r| model.routing().root_pin_for(r))
            .unwrap_or(NO_PIN)
    }

    fn pinned(&self) -> Option<usize> {
        Some(self.pinned.load(Ordering::Relaxed)).filter(|&p| p != NO_PIN)
    }

    /// The searches inside rollout trials: no entry move filter, the deep
    /// PubEval pre-filter, and a pin set per search with [`Tree::enter`].
    pub(crate) fn rollout(model: &'a Stage11, bearoff: Option<&'a BearoffDb>) -> Self {
        Self {
            deep_prefilter: true,
            ..Self::new(model, bearoff, false, None)
        }
    }

    /// Start a search of depth `plies` routed by `root` (no pin without one).
    pub(crate) fn enter(&self, root: Option<&Board>, plies: u8) {
        self.pinned
            .store(Self::pin_for(self.model, root), Ordering::Relaxed);
        self.top_plies.store(plies, Ordering::Relaxed);
    }

    fn lookup(db: &BearoffDb, board: &Board) -> Probs {
        db.lookup_probs(board, true)
            .expect("is_bearoff was checked")
    }

    /// `evaluate_pinned_probs`: exact bearoff, else the pinned network for
    /// contact boards, else the routed networks by the board itself.
    fn pinned_probs(&self, board: &Board, race: bool) -> Probs {
        if let Some(db) = self.bearoff.filter(|db| db.is_bearoff(board)) {
            return Self::lookup(db, board);
        }
        match self.pinned() {
            Some(slot) if !race => self.model.probs_with_slot(board, slot),
            _ => self.model.evaluate_probs(board, board),
        }
    }

    /// The batched interior kernel (`eval_each_impl`, `eval_groups_pair`):
    /// bearoff boards from the database, the rest grouped by network (the
    /// pin for contact boards, else each board's own routing) in order of
    /// first appearance and evaluated one group at a time.
    fn candidate_probs(&self, candidates: &[Board], live: &[usize], out: &mut [Probs]) {
        let mut rest: Vec<usize> = Vec::with_capacity(live.len());
        for &i in live {
            match self.bearoff {
                Some(db) if db.is_bearoff(&candidates[i]) => {
                    out[i] = Self::lookup(db, &candidates[i]);
                }
                _ => rest.push(i),
            }
        }
        let slots: Vec<usize> = rest
            .iter()
            .map(|&i| match self.pinned() {
                Some(pin) if !is_race(&candidates[i]) => pin,
                _ => self.model.select(&candidates[i]),
            })
            .collect();
        let mut done = vec![false; rest.len()];
        let mut members = Vec::new();
        let mut group_out = Vec::new();
        for j in 0..rest.len() {
            if done[j] {
                continue;
            }
            let slot = slots[j];
            members.clear();
            for k in j..rest.len() {
                if !done[k] && slots[k] == slot {
                    members.push(rest[k]);
                    done[k] = true;
                }
            }
            let boards: Vec<&Board> = members.iter().map(|&i| &candidates[i]).collect();
            group_out.clear();
            group_out.resize(boards.len(), [0.0; 5]);
            self.model.evaluate_group(slot, &boards, &mut group_out);
            for (&i, p) in members.iter().zip(&group_out) {
                out[i] = *p;
            }
        }
    }

    /// Leaf values from the previous mover's post-move probabilities
    /// (`leaf_from_post_probs`). `board` is the leaf's pre-roll position.
    fn leaf(
        &self,
        board: &Board,
        states: &[CubeState],
        top: bool,
        post: &Probs,
    ) -> (Vec<f32>, Probs) {
        let race = is_race(board);
        let mut pre = invert_probs(post);
        clamp_probs_to_board(&mut pre, board);
        let (pp, op) = pip_counts(board);
        let default_x = cube_efficiency(race, pp, op);
        let expanded = expand(states, top, false);
        let money = expanded
            .first()
            .copied()
            .flatten()
            .filter(|_| self.pinned().is_none())
            .and_then(|ci| self.model.money_leaf(board, self.bearoff, &ci));
        let values: Vec<f32> = expanded
            .iter()
            .map(|state| {
                let Some(ci) = state else { return 0.0 };
                if let Some(values) = money
                    && self.model.uses_money(board, ci)
                {
                    return values[ci.owner as usize];
                }
                if cube_is_dead(ci) {
                    return cubeless_value(&pre, ci);
                }
                let has_override =
                    ci.cube_x_override >= 0.0 || (ci.is_money() && !race && ci.contact_x >= 0.0);
                let x = if has_override {
                    resolve_cube_x(ci, race, pp, op)
                } else {
                    default_x
                };
                cl2cf_raw(&pre, ci, x)
            })
            .collect();
        (collapse(&values, &expanded, &pre), pre)
    }

    /// Whether the rollout's deep pre-filter applies at a node of `plies`.
    fn deep_node(&self, plies: u8) -> bool {
        self.deep_prefilter && plies < self.top_plies.load(Ordering::Relaxed)
    }

    /// The candidates PubEval keeps: the best 15 by its score (14 at a deep
    /// rollout node), finished games first, ties in generation order
    /// (`prefilter_roll_candidates`).
    fn prefilter(&self, board: &Board, candidates: Vec<Board>, plies: u8) -> Vec<Board> {
        let (active, threshold, keep) = if self.deep_node(plies) && !is_race(board) {
            (true, DEEP_PREFILTER_THRESHOLD, DEEP_PREFILTER_KEEP)
        } else {
            (self.move_filter, MOVE_FILTER_THRESHOLD, MOVE_FILTER_KEEP)
        };
        if !active || candidates.len() <= threshold {
            return candidates;
        }
        let race = is_race(board);
        let mut scores: Vec<(f64, usize)> = candidates
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let eq = match check_game_over(c) {
                    GameResult::NotOver => pubeval(c, race),
                    _ => 1e30,
                };
                (-eq, i)
            })
            .collect();
        scores.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        scores
            .iter()
            .take(keep.min(candidates.len()))
            .map(|&(_, i)| candidates[i])
            .collect()
    }

    /// One roll of an internal node (`eval_roll_node`): the weighted values
    /// per expanded state and the weighted probabilities of the child.
    fn roll(
        &self,
        board: &Board,
        states: &[CubeState],
        expanded: &[CubeState],
        plies: u8,
        roll: usize,
    ) -> (Vec<f32>, Probs) {
        let (d1, d2, weight) = ROLLS[roll];
        let mut all = Vec::with_capacity(32);
        possible_boards_unsorted(board, d1, d2, &mut all).expect("valid dice");
        let candidates = self.prefilter(board, all, plies);
        let (chosen, post) = self.choose(board, states[0], &candidates, None, plies == 2);
        self.finish_roll(expanded, plies, weight, chosen, post)
    }

    // Only the last decision in an unfiltered 4-ply money checker tree.
    // The 21 rolls share a cube context. Score each distinct afterstate
    // once, keeping the order and weights of the individual rolls intact.
    fn money_rolls(
        &self,
        board: &Board,
        primary: CubeInfo,
        expanded: &[CubeState],
    ) -> Vec<(Vec<f32>, Probs)> {
        let rolls = ROLLS.map(|(d1, d2, _)| {
            let mut plays = Vec::with_capacity(32);
            possible_boards_unsorted(board, d1, d2, &mut plays).expect("valid dice");
            plays
        });
        let mut unique = Vec::new();
        let mut lookup = HashMap::with_capacity(rolls.iter().map(Vec::len).sum());
        let mut indices = Vec::new();
        for plays in &rolls {
            if plays.len() > 1 {
                for &play in plays {
                    let i = lookup.entry(play.map(|p| p as i8)).or_insert_with(|| {
                        unique.push(play);
                        unique.len() - 1
                    });
                    indices.push(*i);
                }
            }
        }
        let scores = self
            .model
            .money_scores(board, &unique, self.bearoff, &primary);
        let mut indices = indices.into_iter();
        let mut direct = Vec::new();
        let mut winners = [[0; 26]; ROLLS.len()];
        let mut probs = [[0.0; 5]; ROLLS.len()];
        let mut pending = Vec::new();
        for (i, plays) in rolls.iter().enumerate() {
            if plays.len() == 1 {
                winners[i] = plays[0];
                continue;
            }
            direct.clear();
            direct.extend(indices.by_ref().take(plays.len()).map(|j| scores.get(j)));
            let (winner, post) = self.choose(board, Some(primary), plays, Some(&direct), true);
            winners[i] = winner;
            if let Some(p) = post {
                probs[i] = p;
            } else if self.model.select(&winner) != 0 {
                // A contact play can enter Snake. Its arithmetic depends on
                // group size, so keep the original single-winner evaluation.
                self.candidate_probs(&winners, &[i], &mut probs);
                clamp_probs_to_board(&mut probs[i], &winner);
            } else {
                pending.push(i);
            }
        }
        // PureTD's Prob5 rows are bit-identical across batch sizes. Ties
        // already used their probabilities in the original per-roll groups.
        self.candidate_probs(&winners, &pending, &mut probs);
        for i in pending {
            clamp_probs_to_board(&mut probs[i], &winners[i]);
        }
        rolls
            .iter()
            .enumerate()
            .map(|(i, plays)| {
                let post = (plays.len() > 1).then_some(probs[i]);
                self.finish_roll(expanded, 2, ROLLS[i].2, winners[i], post)
            })
            .collect()
    }

    fn choose(
        &self,
        board: &Board,
        state: CubeState,
        candidates: &[Board],
        batch: Option<&[Option<f32>]>,
        leaf: bool,
    ) -> (Board, Option<Probs>) {
        if candidates.len() == 1 {
            return (candidates[0], None);
        }
        let primary = &state.expect("the primary cube state is live");
        let mut probs = vec![[0.0f32; 5]; candidates.len()];
        let mut live = Vec::with_capacity(candidates.len());
        for (i, c) in candidates.iter().enumerate() {
            match check_game_over(c) {
                GameResult::NotOver => live.push(i),
                result => probs[i] = terminal_probs(result),
            }
        }
        let single;
        let direct = if let Some(scores) = batch {
            scores
        } else if self.pinned().is_some() && !is_race(board) {
            &[]
        } else {
            single = self
                .model
                .money_scores(board, candidates, self.bearoff, primary);
            single.as_slice()
        };
        // Scalar money values already rank these plays. Only the winner
        // at a leaf and any tied plays need the second network.
        if !direct.is_empty() {
            live.retain(|&i| direct[i].is_none());
        }
        if !live.is_empty() {
            self.candidate_probs(candidates, &live, &mut probs);
        }
        let needs_x = cube_uses_efficiency(primary) && primary.cube_x_override < 0.0;
        let fixed_x = if primary.cube_x_override >= 0.0 {
            primary.cube_x_override
        } else {
            0.0
        };
        let values: Vec<f32> = candidates
            .iter()
            .zip(probs.iter_mut())
            .enumerate()
            .map(|(i, (c, p))| {
                clamp_probs_to_board(p, c);
                if let Some(&Some(value)) = direct.get(i) {
                    return value;
                }
                let x = if needs_x {
                    let (pp, op) = pip_counts(c);
                    resolve_cube_x(primary, is_race(c), pp, op)
                } else {
                    fixed_x
                };
                cl2cf(p, primary, x)
            })
            .collect();
        let mut deferred = false;
        if !direct.is_empty() {
            let best_value = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let tied = |v: f32| v >= best_value - MOVE_TIE_EPSILON;
            deferred = (!leaf || batch.is_some())
                && values.iter().filter(|&&v| tied(v)).take(2).count() == 1;
            if !deferred {
                live.clear();
                live.extend((0..values.len()).filter(|&i| tied(values[i]) && direct[i].is_some()));
                if !live.is_empty() {
                    self.candidate_probs(candidates, &live, &mut probs);
                    for &i in &live {
                        clamp_probs_to_board(&mut probs[i], &candidates[i]);
                    }
                }
            }
        }
        let best = pick_best_with_tiebreak(&values, &probs);
        let pending = deferred && direct[best].is_some();
        (candidates[best], (!pending).then_some(probs[best]))
    }

    fn finish_roll(
        &self,
        expanded: &[CubeState],
        plies: u8,
        weight: i32,
        chosen: Board,
        chosen_post: Option<Probs>,
    ) -> (Vec<f32>, Probs) {
        let w = weight as f32;

        let result = check_game_over(&chosen);
        if result != GameResult::NotOver {
            let tp = invert_probs(&terminal_probs(result));
            return (terminal_values(&tp, expanded, weight), tp.map(|p| w * p));
        }
        let opponent = flip(&chosen);
        let (values, probs) = if plies - 1 <= 1 {
            let post =
                chosen_post.unwrap_or_else(|| self.pinned_probs(&chosen, is_race(&opponent)));
            self.leaf(&opponent, expanded, false, &post)
        } else {
            self.evaluate(&opponent, expanded, plies - 1, false)
        };
        (values.iter().map(|v| w * v).collect(), probs.map(|p| w * p))
    }

    /// Cubeful values per state and pre-roll probabilities of `board` for
    /// the player on roll (`cubeful_eval_recursive`). Values are equity for
    /// money states and MWC for match states.
    pub(crate) fn evaluate(
        &self,
        board: &Board,
        states: &[CubeState],
        plies: u8,
        top: bool,
    ) -> (Vec<f32>, Probs) {
        let cacheable = plies >= 2 && !states.is_empty() && states.len() <= 16;
        let key = cacheable.then(|| NodeKey {
            board: *board,
            plies,
            top,
            pinned: self.pinned(),
            deep: self.deep_node(plies),
            states: states.iter().map(state_key).collect(),
        });
        let cache = || self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = key.as_ref().and_then(|k| cache().get(k).cloned()) {
            return hit;
        }
        // Threads may evaluate the same node at once; both get its one value.
        let result = self.evaluate_uncached(board, states, plies, top);
        if let Some(k) = key {
            let mut cache = cache();
            if cache.len() >= CACHE_LIMIT {
                cache.clear();
            }
            cache.insert(k, result.clone());
        }
        result
    }

    fn evaluate_uncached(
        &self,
        board: &Board,
        states: &[CubeState],
        plies: u8,
        top: bool,
    ) -> (Vec<f32>, Probs) {
        let result = check_game_over(board);
        if result != GameResult::NotOver {
            let tp = terminal_probs(result);
            return (terminal_values(&tp, states, 1), tp);
        }
        if plies <= 1 {
            let post = self.pinned_probs(&flip(board), is_race(board));
            return self.leaf(board, states, top, &post);
        }
        let money = states[0].is_none_or(|c| c.is_money());
        let all_dead = !top && states.len() <= 16 && states.iter().flatten().all(cube_is_dead);

        let expanded = expand(states, top, true);
        let roll = |r| self.roll(board, states, &expanded, plies, r);
        let rolls: Vec<(Vec<f32>, Probs)> = if plies == 2
            && self.batch_money_rolls
            && let Some(primary) = states[0]
            && self.model.uses_money(board, &primary)
        {
            self.money_rolls(board, primary, &expanded)
        } else {
            match self.pool {
                // Collected in roll order; inside the pool `install` runs inline.
                Some(pool) => pool.install(|| (0..ROLLS.len()).into_par_iter().map(roll).collect()),
                None => (0..ROLLS.len()).map(roll).collect(),
            }
        };

        let mut sums = vec![0.0f32; expanded.len()];
        let mut probs = [0.0f32; 5];
        for (values, p) in &rolls {
            for (s, v) in sums.iter_mut().zip(values) {
                *s += v;
            }
            for (s, v) in probs.iter_mut().zip(p) {
                *s += v;
            }
        }
        // Average over 36 and return to the player on roll's perspective.
        for s in &mut sums {
            *s = if money {
                *s * NEG_INV_36
            } else {
                s.mul_add(NEG_INV_36, 1.0)
            };
        }
        let probs = [
            probs[0].mul_add(NEG_INV_36, 1.0),
            probs[3] * INV_36,
            probs[4] * INV_36,
            probs[1] * INV_36,
            probs[2] * INV_36,
        ];
        let own = expand(states, top, false);
        let mut values = collapse(&sums, &own, &probs);
        if all_dead {
            for (v, state) in values.iter_mut().zip(states) {
                *v = state.map_or(0.0, |ci| cubeless_value(&probs, &ci));
            }
        }
        (values, probs)
    }

    /// Exact database probabilities of a bearoff position for the player
    /// on roll (`exact_bearoff_pre_roll`).
    fn exact_bearoff_pre_roll(&self, board: &Board) -> Option<Probs> {
        let opponent = flip(board);
        let db = self.bearoff.filter(|db| db.is_bearoff(&opponent))?;
        let mut probs = Self::lookup(db, &opponent);
        clamp_probs_to_board(&mut probs, &opponent);
        Some(invert_probs(&probs))
    }
}

/// Cubeful equity of `board` for the player on roll at `plies` (2 or more),
/// normalised to the cube, with the tree's pre-roll probabilities
/// (`cubeful_equity_nply_multi` with one cube, `cubeful_probs_and_equity_nply`).
pub(crate) fn cubeful_equity(
    tree: &Tree<'_>,
    board: &Board,
    cube: &CubeInfo,
    plies: u8,
) -> (f32, Probs) {
    let (values, probs) = tree.evaluate(board, &[Some(*cube)], plies, false);
    let value = if cube.is_money() {
        values[0]
    } else {
        let m = cube.match_info;
        mwc2eq(values[0], m.away1, m.away2, cube.cube_value, m.is_crawford)
    };
    (value, probs)
}

/// N-ply cube decision of the player on roll with the tree's pre-roll
/// probabilities (`cube_decision_nply_multi`, `evaluate_cube_tree`).
pub(crate) fn cube_decision(
    tree: &Tree<'_>,
    board: &Board,
    ci: &CubeInfo,
    plies: u8,
) -> (CubeDecision, Probs) {
    let mut states = vec![
        Some(*ci),
        Some(CubeInfo {
            cube_value: 2 * ci.cube_value,
            owner: CubeOwner::Opponent,
            ..*ci
        }),
    ];
    let beaver = beaver_cube_is_dead(ci);
    if beaver {
        states.push(Some(CubeInfo {
            cube_value: 4 * ci.cube_value,
            owner: CubeOwner::Opponent,
            ..*ci
        }));
    }
    let (values, mut probs) = tree.evaluate(board, &states, plies, true);
    if let Some(exact) = tree.exact_bearoff_pre_roll(board) {
        probs = exact;
    }
    let decision =
        decision_from_raw_equities(ci, values[0], values[1], false, beaver.then(|| values[2]));
    (decision, probs)
}

/// Cubeless N-ply probabilities of a post-move board from the mover's
/// perspective (`MultiPlyStrategy::cubeless_tree_probs`): exact for a
/// bearoff position, else a dead-cube tree of the opponent's pre-roll
/// position with PubEval narrowing. `set_bearoff_db` wraps the search's
/// networks in the database too.
pub(crate) fn cubeless_post_probs(
    model: &Stage11,
    bearoff: Option<&BearoffDb>,
    pool: Option<&ThreadPool>,
    board: &Board,
    pre_move: &Board,
    plies: u8,
) -> Probs {
    if let Some(db) = bearoff.filter(|db| db.is_bearoff(board)) {
        let mut probs = db
            .lookup_probs(board, true)
            .expect("is_bearoff was checked");
        clamp_probs_to_board(&mut probs, board);
        return probs;
    }
    if plies <= 1 {
        let mut probs = model.evaluate_probs(board, pre_move);
        clamp_probs_to_board(&mut probs, board);
        return probs;
    }
    let result = check_game_over(board);
    if result != GameResult::NotOver {
        return terminal_probs(result);
    }
    let dead = CubeInfo {
        max_cube_value: 1,
        ..CubeInfo::default()
    };
    let tree = Tree::new(model, bearoff, true, Some(pre_move)).threaded(pool);
    let (_, tree_probs) = cubeful_equity(&tree, &flip(board), &dead, plies);
    let mut probs = invert_probs(&tree_probs);
    clamp_probs_to_board(&mut probs, board);
    probs
}

/// Cubeful equities of `board` for the player on roll against each cube at
/// `plies` (2 or more), normalised to each cube, with the tree's pre-roll
/// probabilities (`cubeful_equity_nply_multi`, not at the top).
pub(crate) fn cubeful_equities(
    tree: &Tree<'_>,
    board: &Board,
    cubes: &[CubeInfo],
    plies: u8,
) -> (Vec<f32>, Probs) {
    let states: Vec<CubeState> = cubes.iter().map(|c| Some(*c)).collect();
    let (values, probs) = tree.evaluate(board, &states, plies, false);
    let equities = cubes
        .iter()
        .zip(values)
        .map(|(cube, v)| {
            if cube.is_money() {
                v
            } else {
                let m = cube.match_info;
                mwc2eq(v, m.away1, m.away2, cube.cube_value, m.is_crawford)
            }
        })
        .collect();
    (equities, probs)
}

/// N-ply cube decisions of the player on roll for several cubes in one
/// tree (`cube_decision_nply_multi`): each cube and its doubled state, then
/// the beavered states of capped beaver cubes.
pub(crate) fn cube_decisions(
    tree: &Tree<'_>,
    board: &Board,
    cubes: &[CubeInfo],
    plies: u8,
) -> Vec<CubeDecision> {
    let doubled = |ci: &CubeInfo, factor: i32| CubeInfo {
        cube_value: factor * ci.cube_value,
        owner: CubeOwner::Opponent,
        ..*ci
    };
    let mut states: Vec<CubeState> = cubes
        .iter()
        .flat_map(|c| [Some(*c), Some(doubled(c, 2))])
        .collect();
    let mut beaver_slot = vec![None; cubes.len()];
    for (slot, c) in beaver_slot.iter_mut().zip(cubes) {
        if beaver_cube_is_dead(c) {
            *slot = Some(states.len());
            states.push(Some(doubled(c, 4)));
        }
    }
    let (values, _) = tree.evaluate(board, &states, plies, true);
    cubes
        .iter()
        .enumerate()
        .map(|(i, c)| {
            decision_from_raw_equities(
                c,
                values[2 * i],
                values[2 * i + 1],
                false,
                beaver_slot[i].map(|s| values[s]),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::STARTING_BOARD;
    use crate::cube::cube_efficiency;

    #[test]
    fn batched_money_rolls_match_each_individual_roll() {
        let (Some(dir), Some(home)) = (
            std::env::var_os("NEONDOJO_NEONGAMMON_ASSETS"),
            std::env::var_os("NEONDOJO_PURETD_HOME"),
        ) else {
            return;
        };
        let assets = crate::Assets::load_stage12(dir.as_ref(), home.as_ref()).unwrap();
        let engine = assets.engine(true);
        let mut closed = [0; 26];
        closed[25] = 1;
        closed[13] = 14;
        closed[19..25].fill(-2);
        let mut race = [0; 26];
        race[2] = 2;
        race[23] = -3;
        for board in [STARTING_BOARD, closed, race] {
            let tree = Tree::new(
                &engine.model,
                engine.bearoff.as_deref(),
                false,
                Some(&board),
            );
            for owner in [CubeOwner::Centered, CubeOwner::Player, CubeOwner::Opponent] {
                let ci = CubeInfo {
                    owner,
                    cube_value: if owner == CubeOwner::Centered { 1 } else { 2 },
                    jacoby: true,
                    beaver: false,
                    ..CubeInfo::default()
                };
                assert!(tree.model.uses_money(&board, &ci));
                let states = [Some(ci)];
                let expanded = expand(&states, false, true);
                let batch = tree.money_rolls(&board, ci, &expanded);
                assert_eq!(batch.len(), ROLLS.len());
                for (i, (values, probs)) in batch.into_iter().enumerate() {
                    let (v, p) = tree.roll(&board, &states, &expanded, 2, i);
                    assert_eq!(
                        values.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                        v.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
                    );
                    assert_eq!(probs.map(f32::to_bits), p.map(f32::to_bits));
                }
            }
        }
    }

    #[test]
    fn collapse_uses_optimal_beaver_and_dead_beaver_4cv() {
        let uncapped = CubeInfo {
            cube_value: 1,
            owner: CubeOwner::Centered,
            beaver: true,
            ..CubeInfo::default()
        };
        let expanded = expand(&[Some(uncapped)], false, false);
        let probs = [0.0, 0.0, 0.0, 1.0, 1.0]; // cubeless = -3.0

        // Too good to beaver: r_nd = -2.6, r_dt = 2 * (-1.2) = -2.4 (< -2.0).
        // Opponent must NOT beaver (which would raise r_dt to -2.0 and hand mover +0.4).
        // Mover doubles into -2.4 > -2.6, so collapsed value must be -2.4, not -2.0.
        let out = collapse(&[-2.6, -1.2], &expanded, &probs);
        assert_eq!(out, vec![-2.4]);

        // Capped dead-beaver (cv=1, max_cube_value=4): beaver_take_eq = 4 * cubeless(probs).
        let capped = CubeInfo {
            max_cube_value: 4,
            ..uncapped
        };
        let expanded_cap = expand(&[Some(capped)], false, false);
        // probs with cubeless = -0.10 -> dead 4-cube beaver = -0.40.
        // Plain r_dt = 2 * (-0.30) = -0.60, which is already better for opponent than -0.40.
        // With r_nd = -0.70, mover doubles and opponent takes without beavering -> -0.60.
        let mild_loss = [0.45, 0.0, 0.0, 0.0, 0.0]; // cubeless = -0.10
        let out_no_beaver = collapse(&[-0.70, -0.30], &expanded_cap, &mild_loss);
        assert!(
            (out_no_beaver[0] - (-0.60)).abs() < 1e-6,
            "{out_no_beaver:?}"
        );

        // probs with cubeless = -0.25 -> dead 4-cube beaver = -1.00 < r_dt (-0.60).
        // Opponent beavers to -1.00; mover prefers No Double (-0.70 > -1.00).
        let deeper_loss = [0.375, 0.0, 0.0, 0.0, 0.0]; // cubeless = -0.25
        let out_beaver = collapse(&[-0.70, -0.30], &expanded_cap, &deeper_loss);
        assert!((out_beaver[0] - (-0.70)).abs() < 1e-6, "{out_beaver:?}");
    }

    #[test]
    fn leaf_isolates_default_x_across_multi_cube_slots() {
        // Test the exact logic of Tree::leaf's cube_x selection without needing weights:
        // slot 0 sets contact_x = 0.9, slot 1 uses default cube efficiency (-1.0).
        let post = [0.38f32, 0.09, 0.01, 0.22, 0.02];
        let board = STARTING_BOARD;
        let race = is_race(&board);
        let mut pre = invert_probs(&post);
        clamp_probs_to_board(&mut pre, &board);
        let (pp, op) = pip_counts(&board);

        let with_cx09 = CubeInfo {
            cube_value: 1,
            owner: CubeOwner::Centered,
            jacoby: true,
            beaver: true,
            contact_x: 0.9,
            ..CubeInfo::default()
        };
        let default_money = CubeInfo {
            cube_value: 1,
            owner: CubeOwner::Centered,
            jacoby: true,
            beaver: true,
            contact_x: -1.0,
            ..CubeInfo::default()
        };

        let eval_leaf = |states: &[CubeState]| -> Vec<f32> {
            let default_x = cube_efficiency(race, pp, op);
            let expanded = expand(states, false, false);
            let values: Vec<f32> = expanded
                .iter()
                .map(|state| {
                    let Some(ci) = state else { return 0.0 };
                    if cube_is_dead(ci) {
                        return cubeless_value(&pre, ci);
                    }
                    let has_override = ci.cube_x_override >= 0.0
                        || (ci.is_money() && !race && ci.contact_x >= 0.0);
                    let x = if has_override {
                        resolve_cube_x(ci, race, pp, op)
                    } else {
                        default_x
                    };
                    cl2cf_raw(&pre, ci, x)
                })
                .collect();
            collapse(&values, &expanded, &pre)
        };

        let single_cx09 = eval_leaf(&[Some(with_cx09)]);
        let single_default = eval_leaf(&[Some(default_money)]);
        let multi = eval_leaf(&[Some(with_cx09), Some(default_money)]);

        assert_ne!(single_cx09[0].to_bits(), single_default[0].to_bits());
        assert_eq!(multi[0].to_bits(), single_cx09[0].to_bits());
        assert_eq!(multi[1].to_bits(), single_default[0].to_bits());
    }
}
