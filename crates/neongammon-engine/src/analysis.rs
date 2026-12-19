// SPDX-License-Identifier: MPL-2.0
//! High-level NeonGammon 6.0.0 (`Stage 13`, `DCFN v6.3`) analysis and rollout API.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rayon::prelude::*;

use crate::EngineError;
use crate::board::{Board, flip};
use crate::cube::{CubeContext, CubeDecision};
use crate::stage13::{NgMoveEval, Probs, Stage13Model, flip_probs};

/// Maximum search depth supported by NeonGammon.
pub const MAX_PLIES: u8 = 4;

const DEFAULT_FILTER_MAX_MOVES: i32 = 5;
const DEFAULT_FILTER_THRESHOLD: f32 = 0.08;

/// One ranked legal play from a checker-play analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoredMove {
    pub board: Board,
    pub probs: [f64; 5],
    pub cubeless_equity: f64,
    pub cubeful_equity: f64,
    pub equity_diff: f64,
    pub plies: u8,
}

impl From<NgMoveEval> for ScoredMove {
    fn from(m: NgMoveEval) -> Self {
        Self {
            board: m.board,
            probs: m.probs.map(f64::from),
            cubeless_equity: f64::from(m.cubeless_equity),
            cubeful_equity: f64::from(m.equity),
            equity_diff: f64::from(m.equity_diff),
            plies: u8::try_from(m.eval_ply.max(0)).unwrap_or(1),
        }
    }
}

/// Result of a cube analysis: decision equities plus pre-roll cubeless probabilities.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeAction {
    pub decision: CubeDecision,
    pub probs: Probs,
    pub cubeless_equity: f64,
}

/// Evaluation of a position after a checker play (mover's perspective).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostMove {
    pub probs: Probs,
    pub cubeless_equity: f64,
    pub cubeful_equity: f64,
}

/// Configuration for a fixed-trial Stage 13 rollout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RolloutConfig {
    pub trials: usize,
    /// `0` means full game rollout; `> 0` truncates after that many half-moves.
    pub truncation_depth: usize,
    pub decision_ply: u8,
    pub truncation_ply: u8,
    pub late_ply: u8,
    pub late_threshold: i32,
    pub seed: u32,
    pub threads: usize,
}

impl Default for RolloutConfig {
    fn default() -> Self {
        Self {
            trials: 1296,
            truncation_depth: 0,
            decision_ply: 1,
            truncation_ply: 1,
            late_ply: 1,
            late_threshold: 20,
            seed: 42,
            threads: 4,
        }
    }
}

/// Progress callback and cancellation flag for an in-progress rollout.
#[derive(Default)]
pub struct RolloutControl<'a> {
    pub progress: Option<&'a (dyn Fn(usize, usize) + Sync)>,
    pub cancel: Option<&'a AtomicBool>,
}

/// Result of a post-move (checker) rollout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostMoveRollout {
    pub probs: Probs,
    pub cubeless_equity: f64,
    pub cubeful_equity: f64,
    pub cubeful_se: Option<f64>,
    pub cubeless_se: f64,
}

/// Result of a cube-action rollout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeActionRollout {
    pub decision: CubeDecision,
    pub probs: Probs,
    pub nd_se: f64,
    pub dt_se: f64,
    pub dt_unbeavered_se: f64,
    pub double_gap_se: f64,
}

/// Stage 13 (`DCFN v6.3`) evaluation, multi-ply search, and rollout engine.
pub struct Engine {
    model: Arc<Stage13Model>,
    search_threads: usize,
    pool: Option<Arc<rayon::ThreadPool>>,
}

impl Engine {
    pub fn shared(model: Arc<Stage13Model>) -> Self {
        Self {
            model,
            search_threads: 1,
            pool: None,
        }
    }

    /// Configure the worker thread budget for N-ply search and batch mapping.
    pub fn with_search_threads(mut self, threads: usize) -> Result<Self, EngineError> {
        let threads = threads.max(1);
        self.search_threads = threads;
        self.pool = if threads > 1 {
            Some(Arc::new(
                rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .build()
                    .map_err(|e| EngineError::Threads(e.to_string()))?,
            ))
        } else {
            None
        };
        Ok(self)
    }

    /// Map independent items across this engine's thread budget.
    pub fn map_on_search_threads<T, R, F>(&self, items: &[T], f: F) -> Vec<R>
    where
        T: Sync,
        R: Send,
        F: Fn(&T) -> R + Sync,
    {
        if items.len() <= 1 || self.pool.is_none() {
            return items.iter().map(f).collect();
        }
        self.pool
            .as_ref()
            .expect("checked above")
            .install(|| items.par_iter().map(&f).collect())
    }

    /// 1-ply checker play for all legal plays (used by dice luck and presets).
    pub fn checker_play_1ply(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
    ) -> Result<Vec<ScoredMove>, EngineError> {
        self.checker_play(board, die1, die2, cube, 1, &[])
    }

    /// 1–4 ply cubeful checker play (pass `force_boards` for played move or all legal moves).
    pub fn checker_play(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
        plies: u8,
        force_boards: &[Board],
    ) -> Result<Vec<ScoredMove>, EngineError> {
        let raw = self.model.checker_play(
            board,
            die1,
            die2,
            cube,
            plies,
            DEFAULT_FILTER_MAX_MOVES,
            DEFAULT_FILTER_THRESHOLD,
            force_boards,
            self.search_threads,
        )?;
        Ok(raw.into_iter().map(ScoredMove::from).collect())
    }

    /// 1–4 ply cubeless money checker play (uses Stage 13 with a structurally dead cube).
    pub fn checker_play_cubeless(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        plies: u8,
        force_boards: &[Board],
    ) -> Result<Vec<ScoredMove>, EngineError> {
        let dead = CubeContext {
            cube_value: 1,
            owner: crate::CubeOwner::Centered,
            match_info: crate::MatchInfo::money(),
            jacoby: false,
            beaver: false,
            max_cube_value: 1,
            gammonless: false,
        };
        self.checker_play(board, die1, die2, &dead, plies, force_boards)
    }

    /// Score specific post-move endpoint boards at `plies` (e.g. Top-2 promotion at 3-ply).
    pub fn score_endpoints(
        &self,
        _root_board: &Board,
        endpoints: &[Board],
        cube: &CubeContext,
        plies: u8,
    ) -> Result<Vec<ScoredMove>, EngineError> {
        let raw = self
            .model
            .score_endpoints(endpoints, cube, plies, self.search_threads)?;
        Ok(raw.into_iter().map(ScoredMove::from).collect())
    }

    /// 1–4 ply pre-roll cube action and cubeless probabilities.
    pub fn cube_action(
        &self,
        board: &Board,
        cube: &CubeContext,
        plies: u8,
    ) -> Result<CubeAction, EngineError> {
        let raw = self
            .model
            .cube_action(board, cube, plies, self.search_threads)?;
        Ok(CubeAction {
            decision: raw.to_cube_decision(),
            probs: raw.probs,
            cubeless_equity: f64::from(raw.cubeless_equity),
        })
    }

    /// Evaluate a post-move board (mover's perspective) including opponent's cube option.
    pub fn post_move(
        &self,
        board: &Board,
        cube: &CubeContext,
        plies: u8,
    ) -> Result<PostMove, EngineError> {
        let (cubeful_equity, probs, cubeless_equity) =
            self.model
                .post_move(board, cube, plies, self.search_threads)?;
        Ok(PostMove {
            probs,
            cubeless_equity,
            cubeful_equity,
        })
    }

    /// Roll out a post-move board (mover's perspective). Pass `cube = None` for
    /// cubeless money rollouts.
    pub fn rollout_post_move(
        &self,
        board: &Board,
        cube: Option<&CubeContext>,
        config: &RolloutConfig,
        control: &RolloutControl<'_>,
    ) -> Result<PostMoveRollout, EngineError> {
        let effective_cube = match cube {
            Some(c) => *c,
            None => CubeContext {
                cube_value: 1,
                owner: crate::CubeOwner::Centered,
                match_info: crate::MatchInfo::money(),
                jacoby: false,
                beaver: false,
                max_cube_value: 1,
                gammonless: false,
            },
        };
        let opp_board = flip(board);
        let opp_cube = effective_cube.flip();
        let opp_cd = self.model.rollout_cube(
            &opp_board,
            &opp_cube,
            config.trials,
            config.truncation_depth,
            config.decision_ply,
            config.late_ply,
            config.late_threshold,
            config.truncation_ply,
            config.seed,
            config.threads,
            control.progress,
            control.cancel,
        )?;
        let se = if opp_cd.should_double == 0 {
            f64::from(opp_cd.equity_nd_se)
        } else if opp_cd.should_take != 0 {
            f64::from(opp_cd.equity_dt_se)
        } else {
            0.0
        };
        let equity = -f64::from(opp_cd.optimal_equity);
        let probs = flip_probs(opp_cd.probs);
        let cubeless_equity = -f64::from(opp_cd.cubeless_equity);
        Ok(PostMoveRollout {
            probs,
            cubeless_equity: if cube.is_some() {
                cubeless_equity
            } else {
                equity
            },
            cubeful_equity: equity,
            cubeful_se: Some(se),
            cubeless_se: se,
        })
    }

    /// Roll out a pre-roll cube decision.
    pub fn rollout_cube_action(
        &self,
        board: &Board,
        cube: &CubeContext,
        config: &RolloutConfig,
        control: &RolloutControl<'_>,
    ) -> Result<CubeActionRollout, EngineError> {
        let raw = self.model.rollout_cube(
            board,
            cube,
            config.trials,
            config.truncation_depth,
            config.decision_ply,
            config.late_ply,
            config.late_threshold,
            config.truncation_ply,
            config.seed,
            config.threads,
            control.progress,
            control.cancel,
        )?;
        Ok(CubeActionRollout {
            decision: raw.to_cube_decision(),
            probs: raw.probs,
            nd_se: f64::from(raw.equity_nd_se),
            dt_se: f64::from(raw.equity_dt_se),
            dt_unbeavered_se: f64::from(raw.equity_dt_unbeavered_se),
            double_gap_se: f64::from(raw.equity_double_gap_se),
        })
    }
}
