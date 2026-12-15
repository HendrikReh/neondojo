// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0's 1-ply analysis: `BearoffStrategy`
// (`cpp/src/bearoff_strategy.cpp`), `score_checker_1ply` and
// `evaluate_cube_leaf` (`cpp/src/analyzer_session.cpp`), and the 1-ply paths
// of the Python analyzer (`facade.py`, `cubeful.py`, `strategies.py`).
// Original work Copyright (C) 2026 Mark Higgins.

//! 1-ply cubeful analysis: checker play, cube action and post-move
//! evaluation, with exact bearoff probabilities where the database covers a
//! position.

use std::cmp::Ordering;
use std::sync::Arc;

use crate::EngineError;
use crate::bearoff::BearoffDb;
use crate::board::{Board, GameResult, check_game_over, flip, is_race, pip_counts, validate_board};
use crate::cube::{
    CubeDecision, CubeInfo, CubeOwner, cl2cf, cl2cf_money, contact_cube_x, cube_decision_1ply,
    cube_efficiency, resolve_cube_x, validate_crawford, validate_cube_value,
    validate_max_cube_value,
};
use crate::match_equity::{MatchInfo, cubeless_mwc, mwc2eq};
use crate::model::{Stage11, terminal_probs};
use crate::moves::possible_boards;
use crate::nn::{Probs, clamp_probs_to_board, compute_equity, invert_probs};

/// Money-game contact cube life by tree depth (`MONEY_CONTACT_CUBE_LIFE`).
pub const MONEY_CONTACT_CUBE_LIFE: [(u8, f64); 2] = [(1, 0.7375), (2, 0.7625)];
/// Its pip-count slope (`MONEY_CONTACT_CUBE_LIFE_PIP_SLOPE`).
pub const MONEY_CONTACT_CUBE_LIFE_PIP_SLOPE: [(u8, f64); 2] = [(1, 0.00175), (2, 0.00125)];

/// Contact cube life and slope for a cube tree of `plies` depth, as the
/// analyzer passes them to the native code (`contact_cube_life` and
/// `contact_cube_slope`): money games only, -1 and 0 otherwise.
pub fn contact_cube_life(plies: u8, match_info: &MatchInfo) -> (f32, f32) {
    if !match_info.is_money() {
        return (-1.0, 0.0);
    }
    let lookup = |table: &[(u8, f64)]| table.iter().find(|(p, _)| *p == plies).map(|(_, v)| *v);
    match lookup(&MONEY_CONTACT_CUBE_LIFE) {
        Some(life) => (
            life as f32,
            lookup(&MONEY_CONTACT_CUBE_LIFE_PIP_SLOPE).unwrap_or(0.0) as f32,
        ),
        None => (-1.0, 0.0),
    }
}

/// Cube context of an analysis request, as the analyzer normalises it: Jacoby
/// and beaver apply to money games only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CubeContext {
    pub cube_value: i32,
    pub owner: CubeOwner,
    pub match_info: MatchInfo,
    pub jacoby: bool,
    pub beaver: bool,
    /// 0 = unlimited.
    pub max_cube_value: i32,
}

impl Default for CubeContext {
    fn default() -> Self {
        Self {
            cube_value: 1,
            owner: CubeOwner::Centered,
            match_info: MatchInfo::MONEY,
            jacoby: true,
            beaver: true,
            max_cube_value: 0,
        }
    }
}

impl CubeContext {
    pub(crate) fn validate(&self) -> Result<(), EngineError> {
        validate_cube_value(self.cube_value)?;
        let m = self.match_info;
        crate::match_equity::validate_met_away_scores(m.away1, m.away2)?;
        validate_max_cube_value(self.cube_value, self.max_cube_value)?;
        validate_crawford(m, self.cube_value, self.owner)
    }

    fn jacoby(&self) -> bool {
        self.jacoby && self.match_info.is_money()
    }

    fn beaver(&self) -> bool {
        self.beaver && self.match_info.is_money()
    }

    /// The `CubeInfo` the native analyzer builds for a depth-`plies` tree.
    pub(crate) fn cube_info(&self, plies: u8) -> CubeInfo {
        let (contact_x, contact_x_pip_slope) = contact_cube_life(plies, &self.match_info);
        CubeInfo {
            cube_value: self.cube_value,
            owner: self.owner,
            match_info: self.match_info,
            cube_x_override: -1.0,
            jacoby: self.jacoby(),
            beaver: self.beaver(),
            max_cube_value: self.max_cube_value,
            contact_x,
            contact_x_pip_slope,
        }
    }
}

/// One candidate play with its 1-ply values, from the mover's perspective.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoredMove {
    /// Post-move board, mover's perspective.
    pub board: Board,
    /// Probabilities widened to `f64` as the wheel reports them.
    pub probs: [f64; 5],
    pub cubeless_equity: f64,
    pub cubeful_equity: f64,
    /// `cubeful_equity` minus the best move's.
    pub equity_diff: f64,
    /// Depth of the values: the search depth, or 1 for a play the move
    /// filter left on its 1-ply values.
    pub plies: u8,
}

/// A 1-ply cube action for the player on roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeAction {
    /// Pre-roll probabilities of the player on roll.
    pub probs: Probs,
    pub cubeless_equity: f32,
    pub cube_x: f32,
    pub is_race: bool,
    pub decision: CubeDecision,
}

/// A post-move evaluation from the perspective of the player who moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PostMove {
    pub probs: Probs,
    pub cubeless_equity: f64,
    pub cubeful_equity: f64,
}

/// The selected NeonGammon evaluator with optional bearoff tables.
#[derive(Clone)]
pub struct Engine {
    pub(crate) model: Arc<Stage11>,
    pub(crate) bearoff: Option<Arc<BearoffDb>>,
    /// Threads for the rolls of 2–4 ply searches; `None` searches serially.
    pub(crate) pool: Option<Arc<rayon::ThreadPool>>,
}

impl Engine {
    pub fn new(model: Stage11, bearoff: Option<BearoffDb>) -> Self {
        Self::shared(Arc::new(model), bearoff.map(Arc::new))
    }

    /// An engine over networks and a database other engines also use.
    pub fn shared(model: Arc<Stage11>, bearoff: Option<Arc<BearoffDb>>) -> Self {
        Self {
            model,
            bearoff,
            pool: None,
        }
    }

    /// The engine with its 2–4 ply searches spread over `threads` threads
    /// (serial for 1). Results do not depend on the count: each node adds
    /// its rolls' values in roll order. Rollouts keep their own threads.
    pub fn with_search_threads(mut self, threads: usize) -> Result<Self, crate::EngineError> {
        self.pool = if threads > 1 {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .thread_name(|i| format!("neongammon-search-{i}"))
                .build()
                .map_err(|e| crate::EngineError::Threads(e.to_string()))?;
            Some(Arc::new(pool))
        } else {
            None
        };
        Ok(self)
    }

    pub fn model(&self) -> &Stage11 {
        &self.model
    }

    fn bearoff_for(&self, board: &Board) -> Option<&BearoffDb> {
        self.bearoff.as_deref().filter(|db| db.is_bearoff(board))
    }

    fn lookup(db: &BearoffDb, board: &Board) -> Probs {
        db.lookup_probs(board, true)
            .expect("is_bearoff was checked")
    }

    /// Unclamped probabilities of a post-move board, routed by `pre_move`.
    pub fn evaluate_probs(&self, board: &Board, pre_move: &Board) -> Probs {
        match self.bearoff_for(board) {
            Some(db) => Self::lookup(db, board),
            None => self.model.evaluate_probs(board, pre_move),
        }
    }

    /// Unclamped probabilities of each candidate, evaluated as one batch
    /// (`batch_evaluate_candidates_equity_probs`).
    pub fn candidate_probs(&self, candidates: &[Board], pre_move: &Board) -> Vec<Probs> {
        let Some(db) = self.bearoff.as_deref() else {
            return self.model.score_candidates(candidates, pre_move).probs;
        };
        if !candidates.iter().any(|c| db.is_bearoff(c)) {
            return self.model.score_candidates(candidates, pre_move).probs;
        }
        let mut out = vec![[0.0; 5]; candidates.len()];
        let mut network = Vec::new();
        let mut network_boards = Vec::new();
        for (i, c) in candidates.iter().enumerate() {
            match check_game_over(c) {
                GameResult::NotOver if db.is_bearoff(c) => out[i] = Self::lookup(db, c),
                GameResult::NotOver => {
                    network.push(i);
                    network_boards.push(*c);
                }
                result => out[i] = terminal_probs(result),
            }
        }
        if !network.is_empty() {
            let scored = self.model.score_candidates(&network_boards, pre_move);
            for (i, p) in network.into_iter().zip(scored.probs) {
                out[i] = p;
            }
        }
        out
    }

    /// 1-ply cubeful checker play (`batch_checker_play` at 1-ply), best move
    /// first.
    pub fn checker_play_1ply(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
    ) -> Result<Vec<ScoredMove>, EngineError> {
        validate_board(board)?;
        cube.validate()?;
        let mut moves = self.score_checker_1ply(board, die1, die2, cube)?;
        moves.sort_by(compare_by_cubeful);
        set_equity_diffs(&mut moves);
        Ok(moves)
    }

    /// 1-ply cubeful values of every legal play in generation (board) order
    /// (`score_checker_1ply`).
    pub(crate) fn score_checker_1ply(
        &self,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
    ) -> Result<Vec<ScoredMove>, EngineError> {
        let candidates = possible_boards(board, die1, die2)?;
        let probs_per = self.candidate_probs(&candidates, board);
        let ci = cube.cube_info(1);
        let direct = self
            .model
            .money_scores(board, &candidates, self.bearoff.as_deref(), &ci);
        let m = cube.match_info;
        let money = m.is_money();
        let dead_cube = cube.max_cube_value > 0 && cube.cube_value >= cube.max_cube_value;
        Ok(candidates
            .iter()
            .zip(probs_per)
            .enumerate()
            .map(|(i, (candidate, mut probs))| {
                clamp_probs_to_board(&mut probs, candidate);
                let cl = compute_equity(&probs);
                let cf = if let Some(value) = direct.get(i) {
                    f64::from(value)
                } else if dead_cube {
                    if money {
                        cl
                    } else {
                        let mwc =
                            cubeless_mwc(&probs, m.away1, m.away2, cube.cube_value, m.is_crawford);
                        f64::from(mwc2eq(
                            mwc,
                            m.away1,
                            m.away2,
                            cube.cube_value,
                            m.is_crawford,
                        ))
                    }
                } else {
                    let (pp, op) = pip_counts(candidate);
                    let x = resolve_cube_x(&ci, is_race(candidate), pp, op);
                    f64::from(cl2cf(&probs, &ci, x))
                };
                ScoredMove {
                    board: *candidate,
                    probs: probs.map(f64::from),
                    cubeless_equity: cl,
                    cubeful_equity: cf,
                    equity_diff: 0.0,
                    plies: 1,
                }
            })
            .collect())
    }

    /// 1-ply cube action for the player on roll (`evaluate_cube_decision_unified`).
    pub fn cube_action_1ply(
        &self,
        board: &Board,
        cube: &CubeContext,
    ) -> Result<CubeAction, EngineError> {
        validate_board(board)?;
        cube.validate()?;
        let ci = cube.cube_info(1);
        let race = is_race(board);
        let opponent = flip(board);
        // `BearoffStrategy::evaluate_probs(board, is_race)`: the routed
        // networks select by the board itself.
        let mut probs = invert_probs(&self.evaluate_probs(&opponent, &opponent));
        clamp_probs_to_board(&mut probs, board);
        let (pp, op) = pip_counts(board);
        let cube_x = resolve_cube_x(&ci, race, pp, op);
        Ok(CubeAction {
            probs,
            cubeless_equity: cubeless_equity_binding(&probs),
            cube_x,
            is_race: race,
            decision: self
                .model
                .money_decision(board, self.bearoff.as_deref(), &ci)
                .unwrap_or_else(|| cube_decision_1ply(&probs, &ci, cube_x)),
        })
    }

    /// 1-ply post-move evaluation with the root Janowski conversion
    /// (`post_move_analytics` at 1-ply).
    pub fn post_move_1ply(
        &self,
        board: &Board,
        cube: &CubeContext,
    ) -> Result<PostMove, EngineError> {
        validate_board(board)?;
        cube.validate()?;
        let mut probs = self.evaluate_probs(board, board);
        clamp_probs_to_board(&mut probs, board);
        let cubeless_equity = compute_equity(&probs);
        Ok(PostMove {
            probs,
            cubeless_equity,
            cubeful_equity: self
                .model
                .money_scores(
                    board,
                    std::slice::from_ref(board),
                    self.bearoff.as_deref(),
                    &cube.cube_info(1),
                )
                .get(0)
                .map(f64::from)
                .unwrap_or_else(|| janowski_1ply_equity(&probs, board, cube)),
        })
    }
}

/// Set each play's `equity_diff` against the first (best) play.
pub(crate) fn set_equity_diffs(moves: &mut [ScoredMove]) {
    let best = moves.first().map_or(0.0, |m| m.cubeful_equity);
    for m in moves {
        m.equity_diff = m.cubeful_equity - best;
    }
}

/// `cubeless_equity` as the `evaluate_cube_decision_unified` binding computes it.
pub(crate) fn cubeless_equity_binding(p: &Probs) -> f32 {
    2.0 * p[0] - 1.0 + p[1] - p[3] + p[2] - p[4]
}

/// The analyzer's `_move_order_key`: cubeful equity, then cubeless equity,
/// both descending, then the board ascending.
pub(crate) fn compare_by_cubeful(a: &ScoredMove, b: &ScoredMove) -> Ordering {
    b.cubeful_equity
        .partial_cmp(&a.cubeful_equity)
        .unwrap_or(Ordering::Equal)
        .then_with(|| {
            b.cubeless_equity
                .partial_cmp(&a.cubeless_equity)
                .unwrap_or(Ordering::Equal)
        })
        .then_with(|| a.board.cmp(&b.board))
}

/// The Python analyzer's `_janowski_1ply_equity` for a post-move board.
pub fn janowski_1ply_equity(probs: &Probs, board: &Board, cube: &CubeContext) -> f64 {
    let m = cube.match_info;
    if cube.max_cube_value != 0 && cube.cube_value >= cube.max_cube_value {
        return if m.is_money() {
            compute_equity(probs)
        } else {
            let mwc = cubeless_mwc(probs, m.away1, m.away2, cube.cube_value, m.is_crawford);
            f64::from(mwc2eq(
                mwc,
                m.away1,
                m.away2,
                cube.cube_value,
                m.is_crawford,
            ))
        };
    }
    let race = is_race(board);
    let (pp, op) = pip_counts(board);
    let (life, slope) = contact_cube_life(1, &m);
    let x = if !race && life >= 0.0 {
        contact_cube_x(life, slope, pp, op)
    } else {
        cube_efficiency(race, pp, op)
    };
    if !m.is_money() {
        let ci = CubeInfo {
            cube_value: cube.cube_value,
            owner: cube.owner,
            match_info: m,
            jacoby: cube.jacoby(),
            max_cube_value: cube.max_cube_value,
            ..CubeInfo::default()
        };
        return f64::from(cl2cf(probs, &ci, x));
    }
    let jacoby_active = cube.jacoby() && cube.owner == CubeOwner::Centered;
    f64::from(cl2cf_money(probs, cube.owner, x, jacoby_active))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::STARTING_BOARD;

    #[test]
    fn janowski_1ply_forwards_max_cube_value_in_match_play() {
        let mut board = STARTING_BOARD;
        board[8] -= 1;
        board[6] -= 1;
        board[5] += 2;
        let probs = [0.58f32, 0.16, 0.01, 0.11, 0.005];
        let match_info = MatchInfo::new(9, 9, false).unwrap();
        let cap2 = CubeContext {
            cube_value: 1,
            owner: CubeOwner::Centered,
            match_info,
            jacoby: false,
            beaver: false,
            max_cube_value: 2,
        };
        let unlim = CubeContext {
            max_cube_value: 0,
            ..cap2
        };

        let eq_cap2 = janowski_1ply_equity(&probs, &board, &cap2);
        let eq_unlim = janowski_1ply_equity(&probs, &board, &unlim);
        assert!(
            (eq_cap2 - eq_unlim).abs() > 1e-4,
            "cap2={eq_cap2} must differ from unlim={eq_unlim}"
        );

        // Must agree bit-for-bit with cl2cf when max_cube_value is forwarded.
        let (pp, op) = pip_counts(&board);
        let x = cube_efficiency(is_race(&board), pp, op);
        let expected = f64::from(cl2cf(&probs, &cap2.cube_info(1), x));
        assert_eq!(eq_cap2.to_bits(), expected.to_bits());
    }

    #[test]
    fn cube_context_validate_rejects_invalid_cap_and_crawford() {
        assert!(CubeContext::default().validate().is_ok());

        assert!(
            CubeContext {
                max_cube_value: -1,
                ..CubeContext::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeContext {
                max_cube_value: 3,
                ..CubeContext::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeContext {
                cube_value: 4,
                max_cube_value: 2,
                ..CubeContext::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeContext {
                match_info: MatchInfo {
                    away1: 0,
                    away2: 0,
                    is_crawford: true,
                },
                ..CubeContext::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeContext {
                owner: CubeOwner::Opponent,
                match_info: MatchInfo {
                    away1: 1,
                    away2: 4,
                    is_crawford: true,
                },
                ..CubeContext::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeContext {
                match_info: MatchInfo {
                    away1: 1,
                    away2: 4,
                    is_crawford: true,
                },
                ..CubeContext::default()
            }
            .validate()
            .is_ok()
        );
    }
}
