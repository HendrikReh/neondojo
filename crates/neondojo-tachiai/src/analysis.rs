//! Position analysis as an application shows it: checker plays ranked by
//! cubeful equity and cube decisions, both normalised to the current cube
//! (match winning chances converted to EMG).
//!
//! BGBlitz's analyser runs the search ([`Evaluator::choose_move`],
//! [`Evaluator::evaluate_ply`]) and turns each result into a cubeful value
//! with the cube model before the roll. That second step for checker
//! plays (the cube model applied to the position after each play, with
//! the opponent on roll) has not been compared with BGBlitz; the search
//! and the cube model it combines have.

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

/// `equity` as seen by the other side: probabilities swapped, equity
/// negated. The match equity is dropped for the caller to compute from the
/// other side's view.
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
        match_equity: None,
    }
}

impl Evaluator {
    /// The plays of `on_roll` for `dice` that BGBlitz's search keeps to
    /// the end at `ply` ([`Evaluator::search_plays`]), ranked by
    /// [`RankedPlay::equity`], best first. Empty when no checker can move.
    /// The search picks the plays as BGBlitz does (by cubeless equity, or
    /// match equity in match play); `cubeful` then values each one with
    /// the cube model, the opponent on roll.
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
        let mut ranked = plays
            .into_iter()
            .map(|play| self.ranked(play, on_roll, scoring, cubeful))
            .collect::<Result<Vec<_>, MetError>>()?;
        // Stable: ties keep the search's order.
        ranked.sort_by(|a, b| b.equity.total_cmp(&a.equity));
        Ok(ranked)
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
        self.ranked(play, mover, scoring, cubeful)
    }

    fn ranked(
        &self,
        play: Play,
        mover: Side,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<RankedPlay, MetError> {
        Ok(RankedPlay {
            equity: self.play_equity(&play, mover, scoring, cubeful)?,
            probabilities: play.equity.equity,
            play,
        })
    }

    fn play_equity(
        &self,
        play: &Play,
        mover: Side,
        scoring: &Scoring,
        cubeful: bool,
    ) -> Result<f64, MetError> {
        let mover_emg = scoring.emg(mover);
        let cubeless = |e: &SearchEquity| match (scoring.game(), mover_emg) {
            (Some(game), Some(emg)) => emg.to_money(
                e.match_equity
                    .unwrap_or_else(|| game.match_equity(&e.equity, mover)),
            ),
            _ => e.equity.equity,
        };
        if !cubeful || play.position.is_game_over() {
            return Ok(cubeless(&play.equity));
        }
        let opponent = mover.opponent();
        let theirs = other_view(&play.equity);
        Ok(match scoring {
            Scoring::Money { cube, jacoby } => {
                -self
                    .money_cube_decision(&play.position, opponent, &theirs, *cube, *jacoby)
                    .cubeful
            }
            Scoring::Match { game, owner } => {
                let decision =
                    self.match_cube_decision(&play.position, opponent, &theirs, game, *owner)?;
                mover_emg
                    .expect("match play has an EMG")
                    .to_money(1.0 - decision.cubeful)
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
        assert_eq!(o.match_equity, None);
        assert_eq!(other_view(&o).equity, e.equity);
    }
}
