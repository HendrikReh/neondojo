//! Position analysis as an application shows it: checker plays ranked by
//! cubeful equity and cube decisions, both normalised to the current cube
//! (match winning chances converted to EMG).
//!
//! BGBlitz's analyser (`bgblitz.play.TachiAIPosEvaluator`) runs the search
//! ([`Evaluator::choose_move`], [`Evaluator::evaluate_ply`]) and turns each
//! result into a cubeful value with the cube model before the roll.
//!
//! For a checker play `getBestMoves` asks the cube model twice about the
//! position after the play: once as if the mover were still on roll, once
//! with the opponent on roll. The play is worth the opponent's cubeful
//! equity, turned to the mover's view, when the opponent doubles or
//! redoubles; otherwise it keeps the value of the first question. The list
//! is then ordered by that value, plays of equal value by their cubeless
//! one ([`list_order`]). Without the cube the plays keep the order of the
//! search. `tests/analysis.rs` compares both with BGBlitz.

use std::cmp::Ordering;

use crate::{
    Board, CubeDecision, CubeState, Emg, Equity, Evaluator, MatchContext, MetError, Play,
    SearchEquity, Side,
};

/// How a game is scored.
#[derive(Debug, Clone)]
pub enum Scoring {
    /// Money play. `cube` is the cube value and owner.
    Money { cube: CubeState, jacoby: bool },
    /// Match play: the score and cube value in `game`, the owner here.
    Match {
        game: MatchContext,
        owner: Option<Side>,
    },
}

impl Scoring {
    fn game(&self) -> Option<&MatchContext> {
        match self {
            Scoring::Money { .. } => None,
            Scoring::Match { game, .. } => Some(game),
        }
    }

    /// `side`'s EMG at the current cube, `None` in money play.
    fn emg(&self, side: Side) -> Option<Emg> {
        self.game().map(|game| game.emg(side))
    }
}

/// A play with the value an analysis shows for it.
#[derive(Debug, Clone, PartialEq)]
pub struct RankedPlay {
    pub play: Play,
    /// The mover's equity after the play: cubeful when the analysis uses
    /// the cube, else cubeless; in money play per cube value, in match play
    /// as EMG at the current cube.
    pub equity: f64,
    /// The mover's cubeless probabilities after the play.
    pub probabilities: Equity,
}

/// A cube decision with its equities normalised like [`RankedPlay::equity`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubeAnalysis {
    /// BGBlitz's decision: per cube value in money play, match winning
    /// chances in match play.
    pub decision: CubeDecision,
    /// No double, double/take and double/pass for the side on roll. `None`
    /// where BGBlitz computes no value (the Crawford game).
    pub no_double: Option<f64>,
    pub double_take: Option<f64>,
    pub double_pass: Option<f64>,
    /// The cubeless evaluation for the side on roll.
    pub evaluation: SearchEquity,
}

/// `Equity.switchView()`: `equity` as seen by the other side:
/// probabilities swapped, equity negated, the match winning chance turned.
fn other_view(equity: &SearchEquity) -> SearchEquity {
    let e = &equity.equity;
    SearchEquity {
        equity: Equity {
            win: e.lose,
            gammon: e.gammon_lost,
            backgammon: e.backgammon_lost,
            lose: e.win,
            gammon_lost: e.gammon,
            backgammon_lost: e.backgammon,
            equity: -e.equity,
        },
        std_dev: equity.std_dev,
        match_equity: equity.match_equity.map(|mwc| 1.0 - mwc),
    }
}

/// A play with what BGBlitz orders its list by.
struct Valued {
    ranked: RankedPlay,
    /// `Equity.getCubeful()`: the cubeful equity (money) or match winning
    /// chance.
    cubeful: f64,
    /// `Equity.getEffectiveEquity(true)`: the cubeless equity (money) or
    /// match winning chance.
    cubeless: f64,
}

/// `(int) Math.signum(b - a)` as an ordering: the larger value first.
fn descending(a: f64, b: f64) -> Ordering {
    let d = b - a;
    if d > 0.0 {
        Ordering::Greater
    } else if d < 0.0 {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

/// The order in which BGBlitz lists plays valued with the cube
/// (`bgblitz.play.aJ`, a stable sort): the larger cubeful value first, plays
/// of equal cubeful value by the larger cubeless one, the rest as given.
/// `values` holds each play's `(cubeful, cubeless)` value; the result
/// indexes it.
pub fn list_order(values: &[(f64, f64)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| {
        let ((cubeful_a, cubeless_a), (cubeful_b, cubeless_b)) = (values[a], values[b]);
        descending(cubeful_a, cubeful_b).then(descending(cubeless_a, cubeless_b))
    });
    order
}

impl Evaluator {
    /// The plays of `on_roll` for `dice` that BGBlitz's search keeps to
    /// the end at `ply` ([`Evaluator::search_plays`]), valued as
    /// [`Evaluator::best_plays`] values them and ranked by
    /// [`RankedPlay::equity`], best first. Empty when no checker can move.
    /// The search picks the plays as BGBlitz does (by cubeless equity, or
    /// match equity in match play); `cubeful` then values each one with
    /// the cube model.
    ///
    /// # Errors
    ///
    /// When the match equity table has no value for the score.
    pub fn rank_plays(
        &self,
        board: &Board,
        on_roll: Side,
        dice: (i32, i32),
        ply: u32,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<Vec<RankedPlay>, MetError> {
        let plays = self.search_plays(board, on_roll, dice, ply, scoring.game());
        let mut ranked = self.listed(plays, on_roll, scoring, cubeful)?;
        if !cubeful {
            // The search's order follows the match winning chance, plays
            // within 1e-6 of each other the money equity. Stable: ties
            // keep the search's order.
            ranked.sort_by(|a, b| b.equity.total_cmp(&a.equity));
        }
        Ok(ranked)
    }

    /// `TachiAIPosEvaluator.getBestMoves`: the best `results` plays of
    /// `on_roll` for `dice` at `ply` ([`Evaluator::choose_move`]), valued
    /// and ordered as a BGBlitz analysis lists them.
    ///
    /// # Errors
    ///
    /// When the match equity table has no value for the score.
    #[allow(clippy::too_many_arguments)]
    pub fn best_plays(
        &self,
        board: &Board,
        on_roll: Side,
        dice: (i32, i32),
        ply: u32,
        results: usize,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<Vec<RankedPlay>, MetError> {
        let plays = self.choose_move(board, on_roll, on_roll, dice, ply, results, scoring.game());
        self.listed(plays, on_roll, scoring, cubeful)
    }

    /// The position `after` a play of `mover`, valued at `ply` as
    /// [`Evaluator::rank_plays`] values the plays it keeps: for a play the
    /// search left out. The play's steps are unknown and left empty.
    ///
    /// # Errors
    ///
    /// When the match equity table has no value for the score.
    pub fn rank_position(
        &self,
        after: &Board,
        mover: Side,
        ply: u32,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<RankedPlay, MetError> {
        let equity = self.evaluate_ply(after, mover.opponent(), mover, ply, scoring.game());
        let play = Play {
            steps: Vec::new(),
            position: *after,
            equity,
            ply,
        };
        Ok(self.valued(play, mover, scoring, cubeful)?.ranked)
    }

    /// The search's `plays` as BGBlitz lists them: with the cube in
    /// [`list_order`]; without it in the search's order.
    fn listed(
        &self,
        plays: Vec<Play>,
        mover: Side,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<Vec<RankedPlay>, MetError> {
        let valued = plays
            .into_iter()
            .map(|play| self.valued(play, mover, scoring, cubeful))
            .collect::<Result<Vec<_>, MetError>>()?;
        if !cubeful {
            return Ok(valued.into_iter().map(|v| v.ranked).collect());
        }
        let values: Vec<(f64, f64)> = valued.iter().map(|v| (v.cubeful, v.cubeless)).collect();
        let mut ranked: Vec<Option<RankedPlay>> =
            valued.into_iter().map(|v| Some(v.ranked)).collect();
        Ok(list_order(&values)
            .into_iter()
            .filter_map(|index| ranked[index].take())
            .collect())
    }

    fn valued(
        &self,
        play: Play,
        mover: Side,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<Valued, MetError> {
        let cubeless = match scoring.game() {
            Some(game) => play
                .equity
                .match_equity
                .unwrap_or_else(|| game.match_equity(&play.equity.equity, mover)),
            None => play.equity.equity.equity,
        };
        let value = if cubeful {
            self.cubeful_value(&play, mover, scoring, cubeless)?
        } else {
            cubeless
        };
        Ok(Valued {
            ranked: RankedPlay {
                equity: match scoring.emg(mover) {
                    Some(emg) => emg.to_money(value),
                    None => value,
                },
                probabilities: play.equity.equity,
                play,
            },
            cubeful: value,
            cubeless,
        })
    }

    /// `TachiAIPosEvaluator.a(MoveEquityPair[], ...)` for one play: its
    /// cubeful equity (money) or match winning chance for `mover`.
    /// `cubeless` is the mover's cubeless match winning chance.
    fn cubeful_value(
        &self,
        play: &Play,
        mover: Side,
        scoring: &Scoring,
        cubeless: f64,
    ) -> Result<f64, MetError> {
        let after = &play.position;
        let opponent = mover.opponent();
        Ok(match scoring {
            Scoring::Money { cube, jacoby } => {
                let mine = &play.equity;
                let theirs = other_view(mine);
                let own = self.money_cube_decision(after, mover, mine, *cube, *jacoby);
                let reply = self.money_cube_decision(after, opponent, &theirs, *cube, *jacoby);
                if reply.is_double() {
                    -reply.cubeful
                } else {
                    own.cubeful
                }
            }
            Scoring::Match { game, owner } => {
                let mine = SearchEquity {
                    match_equity: Some(cubeless),
                    ..play.equity
                };
                let theirs = other_view(&mine);
                let own = self.match_cube_decision(after, mover, &mine, game, *owner)?;
                let reply = self.match_cube_decision(after, opponent, &theirs, game, *owner)?;
                if reply.is_double() {
                    1.0 - reply.cubeful
                } else {
                    own.cubeful
                }
            }
        })
    }

    /// The cube decision of `on_roll` before its roll, from an evaluation at
    /// `ply`.
    ///
    /// # Errors
    ///
    /// When the match equity table has no value for the score.
    pub fn analyze_cube(
        &self,
        board: &Board,
        on_roll: Side,
        ply: u32,
        scoring: &Scoring,
    ) -> Result<CubeAnalysis, MetError> {
        let evaluation = self.evaluate_ply(board, on_roll, on_roll, ply, scoring.game());
        let (decision, normalise): (CubeDecision, Box<dyn Fn(f64) -> f64>) = match scoring {
            Scoring::Money { cube, jacoby } => (
                self.money_cube_decision(board, on_roll, &evaluation, *cube, *jacoby),
                Box::new(|v| v),
            ),
            Scoring::Match { game, owner } => {
                let emg = game.emg(on_roll);
                (
                    self.match_cube_decision(board, on_roll, &evaluation, game, *owner)?,
                    Box::new(move |v| emg.to_money(v)),
                )
            }
        };
        Ok(CubeAnalysis {
            no_double: decision.no_double.map(&normalise),
            double_take: decision.double_take.map(&normalise),
            double_pass: decision.double_pass.map(&normalise),
            decision,
            evaluation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_view_swaps_sides() {
        let e = SearchEquity {
            equity: Equity {
                win: 0.6,
                gammon: 0.2,
                backgammon: 0.01,
                lose: 0.4,
                gammon_lost: 0.1,
                backgammon_lost: 0.005,
                equity: 0.305,
            },
            std_dev: 0.3,
            match_equity: Some(0.55),
        };
        let o = other_view(&e);
        assert_eq!(o.equity.win, 0.4);
        assert_eq!(o.equity.gammon_lost, 0.2);
        assert_eq!(o.equity.equity, -0.305);
        assert_eq!(o.std_dev, 0.3);
        assert_eq!(o.match_equity, Some(1.0 - 0.55));
        assert_eq!(other_view(&o).equity, e.equity);
    }
}
