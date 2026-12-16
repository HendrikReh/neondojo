// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0's 2–4 ply analysis:
// `AnalyzerSession::score_checker_position`, `score_checker_endpoints` and
// `evaluate_cube_tree` (`cpp/src/analyzer_session.cpp`), and the N-ply paths
// of the Python analyzer (`_MultiPlyAnalyzer` in `strategies.py`, the
// cubeful wrapper in `cubeful.py`, `post_move_analytics` and
// `top_two_promote` in `facade.py`).
// Original work Copyright (C) 2026 Mark Higgins.

//! N-ply checker play, cube action and post-move evaluation.

use std::cmp::Ordering;

use rayon::prelude::*;

use crate::EngineError;
use crate::analysis::{
    CubeAction, CubeContext, Engine, PostMove, ScoredMove, compare_by_cubeful,
    cubeless_equity_binding, janowski_1ply_equity, set_equity_diffs,
};
use crate::board::{Board, flip, is_race, validate_board};
use crate::cube::CubeInfo;
use crate::moves::possible_boards;
use crate::nn::{Probs, clamp_probs_to_board, compute_equity};
use crate::tree::{Tree, cube_decision, cubeful_equity, cubeless_post_probs};

/// Deepest supported search.
pub const MAX_PLIES: u8 = 4;

/// The 1-ply move filter in front of a 2-ply checker search: at most this
/// many plays within the threshold of the best (`MoveFilters::TINY`).
const FILTER_MAX_MOVES: usize = 5;
const FILTER_THRESHOLD: f32 = 0.08;

/// Depths whose cubeful checker play searches only the filter's survivors
/// (`CUBEFUL_FILTERED_PLIES`). Deeper searches score every play.
const CUBEFUL_FILTERED_PLIES: [u8; 1] = [2];

fn validate_plies(plies: u8) -> Result<(), EngineError> {
    if (1..=MAX_PLIES).contains(&plies) {
        Ok(())
    } else {
        Err(EngineError::InvalidDepth(plies))
    }
}

/// Values of a play from the opponent's cube tree (`apply_cube_tree`).
fn apply_cube_tree(m: &mut ScoredMove, equity: f32, opponent: &Probs, plies: u8) {
    let o = opponent.map(f64::from);
    m.probs = [1.0 - o[0], o[3], o[4], o[1], o[2]];
    let p = m.probs;
    m.cubeless_equity = 2.0 * p[0] - 1.0 + p[1] - p[3] + p[2] - p[4];
    m.cubeful_equity = -f64::from(equity);
    m.plies = plies;
}

/// The analyzer's cubeless ranking: equity descending, then the board.
fn by_equity_then_board(a: (f64, &Board), b: (f64, &Board)) -> Ordering {
    b.0.partial_cmp(&a.0)
        .unwrap_or(Ordering::Equal)
        .then_with(|| a.1.cmp(b.1))
}

impl Engine {
    /// A cube tree over the 1-ply strategy (networks plus database) rooted
    /// at `root`.
    fn checker_tree(&self, root: &Board) -> Tree<'_> {
        Tree::new(&self.model, self.bearoff.as_deref(), false, Some(root))
            .threaded(self.pool.as_deref())
    }

    /// Cubeless N-ply probabilities of a post-move board
    /// (`MultiPlyStrategy::evaluate_probs` with the database attached).
    pub fn cubeless_probs(&self, board: &Board, pre_move: &Board, plies: u8) -> Probs {
        let mut probs = cubeless_post_probs(
            &self.model,
            self.bearoff.as_deref(),
            self.pool.as_deref(),
            board,
            pre_move,
            plies,
        );
        clamp_probs_to_board(&mut probs, board);
        probs
    }

    /// `f` of each item, in order: on the search threads when the engine
    /// has them, serially otherwise. Searches give the same values however
    /// the work is spread, so callers can score independent positions or
    /// plays this way (the wheel's `batch_checker_play` threads its rows).
    pub fn map_on_search_threads<T: Sync, R: Send>(
        &self,
        items: &[T],
        f: impl Fn(&T) -> R + Sync + Send,
    ) -> Vec<R> {
        match self.pool.as_deref() {
            Some(pool) => pool.install(|| items.par_iter().map(f).collect()),
            None => items.iter().map(f).collect(),
        }
    }

    /// Score each play in the opponent's cube tree.
    fn score_plays(
        &self,
        tree: &Tree<'_>,
        moves: &mut [ScoredMove],
        opponent: &CubeInfo,
        plies: u8,
    ) {
        let score = |m: &mut ScoredMove| Self::score_with_tree(tree, m, opponent, plies);
        match self.pool.as_deref() {
            Some(pool) => pool.install(|| moves.par_iter_mut().for_each(score)),
            None => moves.iter_mut().for_each(score),
        }
    }

    /// Score a play by the opponent's cube tree at `opponent` (the
    /// position's cube seen by the opponent).
    fn score_with_tree(tree: &Tree<'_>, m: &mut ScoredMove, opponent: &CubeInfo, plies: u8) {
        let (equity, probs) = cubeful_equity(tree, &flip(&m.board), opponent, plies);
        apply_cube_tree(m, equity, &probs, plies);
    }

    /// Cubeful checker play at `plies` (1–4), best play first
    /// (`checker_play_nply` and `batch_checker_play`).
    ///
    /// At 2-ply only the 1-ply filter's survivors and `force_boards` are
    /// searched, after a cubeless pass decides which plays the cube tree
    /// sees; no play left on its 1-ply value may rank in the top two. At 3
    /// and 4 ply every play goes through the cube tree.
    pub fn checker_play(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
        plies: u8,
        force_boards: &[Board],
    ) -> Result<Vec<ScoredMove>, EngineError> {
        validate_plies(plies)?;
        if plies == 1 {
            return self.checker_play_1ply(board, die1, die2, cube);
        }
        validate_board(board)?;
        cube.validate()?;
        let opponent = cube.cube_info(plies).flip();
        let mut tree = self.checker_tree(board);
        if plies == MAX_PLIES && self.model.uses_money(board, &opponent) {
            tree.batch_money_rolls = true;
        }

        if !CUBEFUL_FILTERED_PLIES.contains(&plies) {
            let mut moves: Vec<ScoredMove> = possible_boards(board, die1, die2)?
                .into_iter()
                .map(|b| ScoredMove {
                    board: b,
                    probs: [0.0; 5],
                    cubeless_equity: 0.0,
                    cubeful_equity: 0.0,
                    equity_diff: 0.0,
                    plies,
                })
                .collect();
            self.score_plays(&tree, &mut moves, &opponent, plies);
            moves.sort_by(compare_by_cubeful);
            set_equity_diffs(&mut moves);
            return Ok(moves);
        }

        let mut out = self.score_checker_1ply(board, die1, die2, cube)?;
        // Stable: equal 1-ply values keep generation order.
        out.sort_by(|a, b| {
            b.cubeful_equity
                .partial_cmp(&a.cubeful_equity)
                .unwrap_or(Ordering::Equal)
        });
        let best = out[0].cubeful_equity;
        let threshold = f64::from(FILTER_THRESHOLD);
        let mut keep = 0;
        while keep < out.len()
            && keep < FILTER_MAX_MOVES
            && best - out[keep].cubeful_equity < threshold
        {
            keep += 1;
        }
        let keep = keep.max(1);

        // The cubeless pass: only which plays it searched is kept.
        struct Cubeless {
            idx: usize,
            equity: f64,
            searched: bool,
        }
        let nply_equity =
            |j: usize| compute_equity(&self.cubeless_probs(&out[j].board, board, plies));
        let first: Vec<usize> = (0..out.len())
            .filter(|&j| j < keep || force_boards.contains(&out[j].board))
            .collect();
        let first_equities = self.map_on_search_threads(&first, |&j| nply_equity(j));
        let mut cubeless: Vec<Cubeless> = (0..out.len())
            .map(|j| Cubeless {
                idx: j,
                equity: out[j].cubeless_equity,
                searched: false,
            })
            .collect();
        for (&j, equity) in first.iter().zip(first_equities) {
            cubeless[j].equity = equity;
            cubeless[j].searched = true;
        }
        let rank = |c: &mut Vec<Cubeless>| {
            c.sort_by(|a, b| {
                by_equity_then_board((a.equity, &out[a.idx].board), (b.equity, &out[b.idx].board))
            });
        };
        rank(&mut cubeless);
        while let Some(k) = (0..cubeless.len().min(2)).find(|&k| !cubeless[k].searched) {
            cubeless[k].equity = nply_equity(cubeless[k].idx);
            cubeless[k].searched = true;
            rank(&mut cubeless);
        }

        let searched: Vec<usize> = cubeless
            .iter()
            .filter(|c| c.searched)
            .map(|c| c.idx)
            .collect();
        let scored = self.map_on_search_threads(&searched, |&j| {
            let mut m = out[j].clone();
            Self::score_with_tree(&tree, &mut m, &opponent, plies);
            m
        });
        for (j, m) in searched.into_iter().zip(scored) {
            out[j] = m;
        }
        out.sort_by(compare_by_cubeful);
        while let Some(k) = (0..out.len().min(2)).find(|&k| out[k].plies == 1) {
            Self::score_with_tree(&tree, &mut out[k], &opponent, plies);
            out.sort_by(compare_by_cubeful);
        }
        set_equity_diffs(&mut out);
        Ok(out)
    }

    /// Score given post-move boards in the opponent's cube tree, best first
    /// (`score_checker_endpoints`; `top_two_promote` uses it at 3-ply).
    pub fn score_endpoints(
        &self,
        board: &Board,
        endpoints: &[Board],
        cube: &CubeContext,
        plies: u8,
    ) -> Result<Vec<ScoredMove>, EngineError> {
        validate_plies(plies)?;
        validate_board(board)?;
        for endpoint in endpoints {
            validate_board(endpoint)?;
        }
        cube.validate()?;
        let opponent = cube.cube_info(plies).flip();
        let tree = self.checker_tree(board);
        let mut moves: Vec<ScoredMove> = endpoints
            .iter()
            .map(|b| ScoredMove {
                board: *b,
                probs: [0.0; 5],
                cubeless_equity: 0.0,
                cubeful_equity: 0.0,
                equity_diff: 0.0,
                plies,
            })
            .collect();
        self.score_plays(&tree, &mut moves, &opponent, plies);
        moves.sort_by(compare_by_cubeful);
        set_equity_diffs(&mut moves);
        Ok(moves)
    }

    /// Cubeless checker play at `plies` (1–4), best play first
    /// (`_OnePlyAnalyzer` and `_MultiPlyAnalyzer.checker_play_analytics`
    /// without a cube owner). `cubeful_equity` and `cubeless_equity` both
    /// hold the cubeless value.
    pub fn checker_play_cubeless(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        plies: u8,
        force_boards: &[Board],
    ) -> Result<Vec<ScoredMove>, EngineError> {
        validate_plies(plies)?;
        validate_board(board)?;
        let candidates = possible_boards(board, die1, die2)?;
        let batch = self
            .model
            .deep
            .as_ref()
            .map(|_| self.candidate_probs(&candidates, board));
        let candidate_probs = |i: usize, c: &Board| {
            batch
                .as_ref()
                .map_or_else(|| self.evaluate_probs(c, board), |rows| rows[i])
        };
        if plies == 1 {
            // Every play at 1-ply (`evaluate_board`): clamped probabilities.
            let mut moves: Vec<ScoredMove> = candidates
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut probs = candidate_probs(i, c);
                    clamp_probs_to_board(&mut probs, c);
                    let equity = compute_equity(&probs);
                    ScoredMove {
                        board: *c,
                        probs: probs.map(f64::from),
                        cubeless_equity: equity,
                        cubeful_equity: equity,
                        equity_diff: 0.0,
                        plies: 1,
                    }
                })
                .collect();
            moves.sort_by(compare_by_cubeful);
            set_equity_diffs(&mut moves);
            return Ok(moves);
        }
        let mut scored: Vec<(f64, Board, Probs)> = candidates
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut probs = candidate_probs(i, c);
                clamp_probs_to_board(&mut probs, c);
                (compute_equity(&probs), *c, probs)
            })
            .collect();
        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));
        let best = scored[0].0;
        let mut survivors: Vec<usize> = (0..scored.len())
            .filter(|&i| best - scored[i].0 < 0.08)
            .take(FILTER_MAX_MOVES)
            .collect();
        for (i, item) in scored.iter().enumerate() {
            if force_boards.contains(&item.1) && !survivors.contains(&i) {
                survivors.push(i);
            }
        }
        let evaluate = |b: &Board, plies: u8| -> ScoredMove {
            let probs = self.cubeless_probs(b, board, plies);
            let equity = compute_equity(&probs);
            ScoredMove {
                board: *b,
                probs: probs.map(f64::from),
                cubeless_equity: equity,
                cubeful_equity: equity,
                equity_diff: 0.0,
                plies,
            }
        };
        let mut results: Vec<ScoredMove> =
            self.map_on_search_threads(&survivors, |&i| evaluate(&scored[i].1, plies));
        for (i, (equity, b, probs)) in scored.iter().enumerate() {
            if !survivors.contains(&i) {
                results.push(ScoredMove {
                    board: *b,
                    probs: probs.map(f64::from),
                    cubeless_equity: *equity,
                    cubeful_equity: *equity,
                    equity_diff: 0.0,
                    plies: 1,
                });
            }
        }
        results.sort_by(compare_by_cubeful);
        while let Some(k) = (0..results.len().min(2)).find(|&k| results[k].plies == 1) {
            results[k] = evaluate(&results[k].board, plies);
            results.sort_by(compare_by_cubeful);
        }
        set_equity_diffs(&mut results);
        Ok(results)
    }

    /// Cube action for the player on roll at `plies` (1–4)
    /// (`cube_decision_nply_unified`). Probabilities come from the
    /// decision's own tree, exact for a bearoff position. `cube_x` is the
    /// 1-ply cube life, or -1 for a tree.
    pub fn cube_action(
        &self,
        board: &Board,
        cube: &CubeContext,
        plies: u8,
    ) -> Result<CubeAction, EngineError> {
        validate_plies(plies)?;
        if plies == 1 {
            return self.cube_action_1ply(board, cube);
        }
        validate_board(board)?;
        cube.validate()?;
        let ci = cube.cube_info(plies);
        let tree = Tree::new(&self.model, self.bearoff.as_deref(), true, Some(board))
            .threaded(self.pool.as_deref());
        let (decision, probs) = cube_decision(&tree, board, &ci, plies);
        Ok(CubeAction {
            probs,
            cubeless_equity: cubeless_equity_binding(&probs),
            cube_x: -1.0,
            is_race: is_race(board),
            decision,
        })
    }

    /// Post-move evaluation at `plies` (1–4) with the root Janowski
    /// conversion (`post_move_analytics`).
    pub fn post_move(
        &self,
        board: &Board,
        cube: &CubeContext,
        plies: u8,
    ) -> Result<PostMove, EngineError> {
        validate_plies(plies)?;
        if plies == 1 {
            return self.post_move_1ply(board, cube);
        }
        validate_board(board)?;
        cube.validate()?;
        let probs = self.cubeless_probs(board, board, plies);
        let ci = cube.cube_info(plies);
        let equity = if self.model.uses_money(board, &ci) {
            let (value, _) =
                cubeful_equity(&self.checker_tree(board), &flip(board), &ci.flip(), plies);
            -f64::from(value)
        } else {
            janowski_1ply_equity(&probs, board, cube)
        };
        Ok(PostMove {
            probs,
            cubeless_equity: compute_equity(&probs),
            cubeful_equity: equity,
        })
    }
}
