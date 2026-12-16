//! Separate from the BGBlitz port. At these scores a take makes the game
//! decide the match. The opponent cannot profit from doubling in between,
//! so waiting has exactly one more cube opportunity within two rolls.
use crate::{
    Board, CubeAction, CubeAnalysis, CubeResponse, Evaluator, GameState, MatchContext, MetError,
    Scoring, Side, movegen, search::ROLLS,
};

/// Match winning chances for the original roller. Checker choices can differ
/// between a live cube and a game that decides the match.
#[derive(Clone, Copy, Default)]
struct Lines {
    wait: f64,
    take: f64,
}

impl Lines {
    fn average(values: impl IntoIterator<Item = Self>) -> Self {
        let mut sum = Self::default();
        for (v, (_, _, weight)) in values.into_iter().zip(ROLLS) {
            sum.wait += v.wait * f64::from(weight);
            sum.take += v.take * f64::from(weight);
        }
        Self {
            wait: sum.wait / 36.0,
            take: sum.take / 36.0,
        }
    }
}

struct Search<'a> {
    engine: &'a Evaluator,
    game: &'a MatchContext,
    roller: Side,
    cash: f64,
}

impl Search<'_> {
    fn leaf(&self, board: &Board) -> Lines {
        let p = self.engine.evaluate(board, self.roller, self.roller).equity;
        Lines {
            wait: self.continuation(board, &p, p.win),
            take: p.win,
        }
    }

    fn continuation(&self, board: &Board, p: &crate::Equity, take: f64) -> f64 {
        // A single wins the pass value. A gammon or backgammon wins the
        // match. No further offer is possible after the last checker is off.
        let play_on = self.game.match_equity(p, self.roller);
        if board.is_game_over() {
            return play_on;
        }
        let offer = take.min(self.cash);
        if p.win <= self.cash {
            return offer.max(play_on);
        }
        // Interpolate above the cash point. At a certain win the conditional
        // gammon rate determines the extra equity. Use TachiAI's bearoff
        // factor to discount the option to cash later as the game runs out.
        let live = self.cash + (p.win - self.cash) * p.gammon / p.win;
        let floor = offer.max(play_on);
        let life = self.engine.race_factor(board);
        floor + life * (live - floor).max(0.0)
    }

    /// With a fourth ply, refine each branch's best checker play per
    /// roll. Keep the extra lookahead inside the root roll's worker.
    fn refine(&self, board: &Board, doubled: &MatchContext) -> Lines {
        if board.is_game_over() {
            return self.leaf(board);
        }
        let side = self.roller;
        crate::search::serially(|| {
            let p = self
                .engine
                .evaluate_ply(board, side, side, 2, Some(self.game))
                .equity;
            let take = self
                .engine
                .evaluate_ply(board, side, side, 2, Some(doubled))
                .equity
                .win;
            Lines {
                wait: self.continuation(board, &p, take),
                take,
            }
        })
    }

    fn next(&self, after: &Board, first: bool, refine: Option<&MatchContext>) -> Lines {
        if first && !after.is_game_over() {
            Lines::average(ROLLS.map(|dice| self.roll(after, false, dice, refine)))
        } else if let Some(game) = refine {
            self.refine(after, game)
        } else {
            self.leaf(after)
        }
    }

    fn roll(
        &self,
        board: &Board,
        first: bool,
        (a, b, _): (i32, i32, i32),
        refine: Option<&MatchContext>,
    ) -> Lines {
        let mover = if first {
            self.roller
        } else {
            self.roller.opponent()
        };
        let plays = movegen::plays(board, mover.sign(), a, b);
        let mut plays = plays.iter().map(|(_, after)| after);
        let Some(initial) = plays.next() else {
            return self.next(board, first, refine); // blocked on the bar
        };
        let mut best = self.next(initial, first, None);
        let (mut wait_play, mut take_play) = (initial, initial);
        let better = |v, old| if first { v > old } else { v < old };
        for after in plays {
            let value = self.next(after, first, None);
            if better(value.wait, best.wait) {
                best.wait = value.wait;
                wait_play = after;
            }
            if better(value.take, best.take) {
                best.take = value.take;
                take_play = after;
            }
        }
        if refine.is_some() {
            best = self.next(wait_play, first, refine);
            if wait_play != take_play {
                best.take = self.next(take_play, first, refine).take;
            }
        }
        best
    }
}

impl Evaluator {
    /// TachiAI Enhanced explicitly searches through the next cube decision
    /// when a single loses the match but only a gammon wins it. Other scores
    /// and depths below three retain the original TachiAI evaluation.
    ///
    /// # Errors
    ///
    /// When the match equity table has no value for the score.
    pub fn analyze_cube_enhanced(
        &self,
        board: &Board,
        side: Side,
        ply: u32,
        scoring: &Scoring,
    ) -> Result<CubeAnalysis, MetError> {
        let mut result = self.analyze_cube(board, side, ply, scoring)?;
        let Scoring::Match { game, owner } = scoring else {
            return Ok(result);
        };
        let (ours, theirs) = game.aways(side);
        let cube = game.cube();
        if ply < 3
            || board.is_game_over()
            || game.game_state() == GameState::Crawford
            || owner.is_some_and(|s| s != side)
            || (owner.is_none() && cube != 1)
            || theirs > cube
            || ours <= cube
            || ours - cube > cube
        {
            return Ok(result);
        }
        let emg = game.emg(side);
        let cash = emg.win_single;
        let search = Search {
            engine: self,
            game,
            roller: side,
            cash,
        };
        let doubled = (ply >= 4).then(|| {
            let (white, black) = game.aways(Side::White);
            MatchContext::new(game.table(), white, black, cube * 2, false)
        });
        let Lines { wait, take } = Lines::average(self.map(&ROLLS, |&dice| {
            search.roll(board, true, dice, doubled.as_ref())
        }));
        let offer = take.min(cash);
        let d = &mut result.decision;
        d.no_double = Some(wait);
        d.double_take = Some(take);
        d.double_pass = Some(cash);
        d.cubeful = wait.max(offer);
        d.action = if wait > cash {
            CubeAction::TooGood
        } else if wait > offer {
            CubeAction::NoDouble
        } else if cube == 1 {
            CubeAction::Double
        } else {
            CubeAction::Redouble
        };
        d.response = if take <= cash {
            CubeResponse::Take
        } else {
            CubeResponse::Pass
        };
        let nd = emg.to_money(wait);
        let dt = emg.to_money(take);
        result.no_double = Some(nd);
        result.double_take = Some(dt);
        result.double_pass = Some(1.0);
        d.close = (nd - dt).abs() < 0.06 || (dt - 1.0).abs() < 0.06 || (nd - 1.0).abs() < 0.06;
        Ok(result)
    }
}
