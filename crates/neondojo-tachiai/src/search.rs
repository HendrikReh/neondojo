//! TachiAI's multi-ply search (`bgblitz.bot.tachiai.i`): `evaluate` at
//! ply >= 2, `chooseMove1ply` and `chooseMove`, transcribed in BGBlitz's
//! order of operations, for money play or, with a [`MatchContext`], for
//! match play. No noise, no cache.
//!
//! * `evaluate(P)`, P >= 2: for each of the 21 rolls (1-1, 1-2, ..., 6-6, low
//!   die first, doubles weighted 1 and the rest 2) the play that is best at
//!   1-ply is evaluated at P - 1; a roll without a play evaluates the same
//!   board with the opponent on roll. The weighted sum is multiplied by the
//!   double nearest 1/36. The `equity` field is the weighted mean of the
//!   children's, not recomputed from the probabilities.
//! * `chooseMove`: every play ranked at 1-ply, then deepened level by level,
//!   keeping candidates by the search filter's count and equity threshold.
//!
//! Exact ties keep the first play in BGBlitz's generation order
//! ([`crate::movegen`]); plays reaching a position already seen for the roll
//! are skipped by BGBlitz's 32-bit position hash ([`crate::zobrist`]).
//! Threads change nothing: results are combined in index order.
//!
//! Match play changes no probability. Every node also gets its cubeless
//! match equity, computed from its own (averaged) probabilities; plays are
//! ranked by it, neighbours within 1e-6 of each other by money equity, and
//! `chooseMove` prunes candidates in EMG units (by money equity past 50
//! points).
//!
//! BGBlitz's own cache (on in the app) is not reproduced: its key leaves out
//! the viewing side, so the app's results depend on what it analysed before.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

use crate::board::{Board, Side};
use crate::met::MatchContext;
use crate::outputs::Equity;
use crate::{Evaluator, movegen, zobrist};

/// The 21 rolls in BGBlitz's order (`i.k`, `i.l`) with their weights (`i.m`).
pub(crate) const ROLLS: [(i32, i32, i32); 21] = {
    let mut rolls = [(0, 0, 0); 21];
    let mut n = 0;
    let mut a = 1;
    while a <= 6 {
        let mut b = a;
        while b <= 6 {
            rolls[n] = (a, b, if a == b { 1 } else { 2 });
            n += 1;
            b += 1;
        }
        a += 1;
    }
    rolls
};

/// BGBlitz multiplies by this (`ldc2_w`) instead of dividing by 36.
const ONE_36TH: f64 = 0.027777777777777776;

/// An evaluation at some depth: probabilities and cubeless equity for the
/// requested view, the standard deviation of the equity over the rolls of
/// the first ply (0 at 1-ply) and, in match play, the view's cubeless match
/// winning chance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchEquity {
    pub equity: Equity,
    pub std_dev: f64,
    /// `None` in money play.
    pub match_equity: Option<f64>,
}

impl SearchEquity {
    const ZERO: Self = Self {
        equity: Equity {
            win: 0.0,
            gammon: 0.0,
            backgammon: 0.0,
            lose: 0.0,
            gammon_lost: 0.0,
            backgammon_lost: 0.0,
            equity: 0.0,
        },
        std_dev: 0.0,
        match_equity: None,
    };

    /// `Equity.getEquity(same_view)`.
    fn get(&self, same_view: bool) -> f64 {
        if same_view {
            self.equity.equity
        } else {
            -self.equity.equity
        }
    }

    /// `Equity.getEffectiveEquity(same_view)`: the match equity when set
    /// (the opponent's as `1 - me`), else the money equity.
    pub(crate) fn effective(&self, same_view: bool) -> f64 {
        match self.match_equity {
            Some(me) if same_view => me,
            Some(me) => 1.0 - me,
            None => self.get(same_view),
        }
    }

    /// `Equity.calcMatchEquity(mec, y)`.
    fn calc_match_equity(&mut self, game: Option<&MatchContext>, y: i32) {
        self.match_equity = game.map(|g| g.match_equity(&self.equity, side(y)));
    }

    /// `Equity.addMult(e, m)`; the standard deviation is left alone.
    fn add_mult(&mut self, other: &Self, m: f64) {
        let (e, o) = (&mut self.equity, &other.equity);
        e.equity += o.equity * m;
        e.win += o.win * m;
        e.gammon += o.gammon * m;
        e.backgammon += o.backgammon * m;
        e.lose += o.lose * m;
        e.gammon_lost += o.gammon_lost * m;
        e.backgammon_lost += o.backgammon_lost * m;
    }

    /// `Equity.mult(m)`; the standard deviation is left alone.
    fn mult(&mut self, m: f64) {
        let e = &mut self.equity;
        e.equity *= m;
        e.win *= m;
        e.gammon *= m;
        e.backgammon *= m;
        e.lose *= m;
        e.gammon_lost *= m;
        e.backgammon_lost *= m;
    }
}

/// `fbut.math.l`: a weight of 2 adds the value twice.
#[derive(Default)]
struct Variance {
    sum: f64,
    squares: f64,
    weight: i32,
}

impl Variance {
    fn add(&mut self, v: f64, w: i32) {
        self.weight += w;
        for _ in 0..w {
            self.sum += v;
            self.squares += v * v;
        }
    }

    fn std_dev(&self) -> f64 {
        let n = self.weight as f64;
        let variance = (self.squares - self.sum * self.sum / n) / (self.weight - 1) as f64;
        variance.max(0.0).sqrt()
    }
}

/// One level of a search filter (`bgblitz.bot.b`): keep at least `min`
/// and at most `max` candidates, dropping those `threshold` or more worse
/// than the leader.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterLevel {
    pub min: usize,
    pub max: usize,
    pub threshold: f64,
}

/// A move-search filter (`bgblitz.bot.a`). Searching at ply L uses level
/// L - 1 for L >= 3 and level 1 at L = 2, which also sets how many plays
/// the 1-ply ranking keeps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchFilter {
    pub levels: [FilterLevel; 4],
}

const fn level(min: usize, max: usize, threshold: f64) -> FilterLevel {
    FilterLevel {
        min,
        max,
        threshold,
    }
}

impl SearchFilter {
    /// The filter `setMultiSearchFilter(index)` selects: 0, 1 and 3 pick
    /// BGBlitz's alternatives, anything else its default.
    pub const fn bgblitz(index: i32) -> Self {
        let levels = match index {
            0 => [
                level(4, 15, 0.16),
                level(2, 5, 0.12),
                level(1, 1, 0.1),
                level(1, 1, 0.1),
            ],
            1 => [
                level(5, 20, 0.16),
                level(3, 7, 0.14),
                level(1, 2, 0.1),
                level(1, 1, 0.1),
            ],
            3 => [
                level(7, 200, 0.16),
                level(7, 15, 0.16),
                level(1, 4, 0.14),
                level(1, 2, 0.1),
            ],
            _ => [
                level(7, 200, 0.16),
                level(4, 10, 0.15),
                level(1, 3, 0.14),
                level(1, 1, 0.14),
            ],
        };
        Self { levels }
    }
}

impl Default for SearchFilter {
    fn default() -> Self {
        Self::bgblitz(2)
    }
}

/// A legal play and its evaluation for the requested view.
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    /// The checker steps in the mover's numbering (25 = bar, 0 = borne
    /// off), in the order BGBlitz plays them.
    pub steps: Vec<(i32, i32)>,
    /// The position after the play.
    pub position: Board,
    pub equity: SearchEquity,
    /// The depth `equity` comes from: below the requested one when the
    /// search stops early in a race.
    pub ply: u32,
}

/// One entry of BGBlitz's top-n array while plays are ranked.
#[derive(Clone)]
struct Candidate {
    steps: movegen::Steps,
    position: Board,
    equity: SearchEquity,
    ply: u32,
}

impl Candidate {
    fn into_play(self) -> Play {
        let steps = (0..4)
            .take_while(|&t| self.steps.from[t] != -1)
            .map(|t| (self.steps.from[t], self.steps.to[t]))
            .collect();
        Play {
            steps,
            position: self.position,
            equity: self.equity,
            ply: self.ply,
        }
    }
}

thread_local! {
    /// Set on a thread that is one of several running searches side by
    /// side (rollout trials): its searches stay on that thread.
    static SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `work` with every search inside it on the calling thread.
pub(crate) fn serially<R>(work: impl FnOnce() -> R) -> R {
    let before = SERIAL.replace(true);
    let result = work();
    SERIAL.set(before);
    result
}

const fn side(color: i32) -> Side {
    if color > 0 { Side::White } else { Side::Black }
}

/// `i.a(MoveEquityPair[], int)`: the first `n` entries.
fn truncate<T>(mut entries: Vec<T>, n: usize) -> Vec<T> {
    entries.truncate(n);
    entries
}

/// `MoveEquityPair.compareTo`: descending by y-view equity.
fn by_equity_descending(a: f64, b: f64) -> Ordering {
    let d = a - b;
    if d < 0.0 {
        Ordering::Greater
    } else if d > 0.0 {
        Ordering::Less
    } else {
        Ordering::Equal
    }
}

impl Evaluator {
    /// `evaluate(board, on_roll, view, ply)`: `ply` = 1 is the network (or
    /// Bebop) alone, as in BGBlitz and XG numbering. `game`: the match, or
    /// `None` for money play.
    pub fn evaluate_ply(
        &self,
        board: &Board,
        on_roll: Side,
        view: Side,
        ply: u32,
        game: Option<&MatchContext>,
    ) -> SearchEquity {
        self.search(board, on_roll.sign(), view.sign(), ply as i32, true, game)
    }

    /// `chooseMove(board, on_roll, view, dice, ply, results)`: the best
    /// `results` plays of `on_roll` for `dice`, best for the mover first,
    /// with their equities at `ply` for `view`. BGBlitz generates plays with
    /// the dice in the order given. Empty when no checker can move. In match
    /// play (`game`) plays are ranked by match equity.
    ///
    /// # Panics
    ///
    /// If `ply` is above 5: BGBlitz's filters have levels up to ply 5.
    #[allow(clippy::too_many_arguments)]
    pub fn choose_move(
        &self,
        board: &Board,
        on_roll: Side,
        view: Side,
        dice: (i32, i32),
        ply: u32,
        results: usize,
        game: Option<&MatchContext>,
    ) -> Vec<Play> {
        assert!(ply <= 5, "chooseMove searches at most 5 plies, not {ply}");
        let (x, y) = (on_roll.sign(), view.sign());
        self.choose(board, x, y, dice, ply as i32, results, results, game)
            .into_iter()
            .map(Candidate::into_play)
            .collect()
    }

    /// Every play the search keeps to the end when it looks for the best
    /// one (`chooseMove` with one result): the plays within the filter's
    /// reach at the last depth, best for the mover first, with their
    /// equities for the mover. Empty when no checker can move.
    ///
    /// # Panics
    ///
    /// If `ply` is above 5.
    pub fn search_plays(
        &self,
        board: &Board,
        on_roll: Side,
        dice: (i32, i32),
        ply: u32,
        game: Option<&MatchContext>,
    ) -> Vec<Play> {
        assert!(ply <= 5, "chooseMove searches at most 5 plies, not {ply}");
        let x = on_roll.sign();
        self.choose(board, x, x, dice, ply as i32, 1, usize::MAX, game)
            .into_iter()
            .map(Candidate::into_play)
            .collect()
    }

    /// `chooseMove1ply` with `n` > 0: the top `n` plays at 1-ply.
    pub fn choose_move_1ply(
        &self,
        board: &Board,
        on_roll: Side,
        view: Side,
        dice: (i32, i32),
        n: usize,
        game: Option<&MatchContext>,
    ) -> Vec<Play> {
        self.rank_1ply(board, on_roll.sign(), view.sign(), dice, n, game)
            .into_iter()
            .flatten()
            .flatten()
            .map(Candidate::into_play)
            .collect()
    }

    /// `i.a(Board, x, y, Equity, MatchEquityCalculator)`.
    fn one_ply(&self, board: &Board, x: i32, y: i32, game: Option<&MatchContext>) -> SearchEquity {
        let mut equity = SearchEquity {
            equity: self.evaluate(board, side(x), side(y)).equity,
            std_dev: 0.0,
            match_equity: None,
        };
        equity.calc_match_equity(game, y);
        equity
    }

    /// `chooseMove1ply(board, x, y, d1, d2, eq, n, ctx)`, n > 0: the top `n`
    /// by the mover's (match) equity, stable for ties; `None` when there is
    /// no play.
    fn rank_1ply(
        &self,
        board: &Board,
        x: i32,
        y: i32,
        (d1, d2): (i32, i32),
        n: usize,
        game: Option<&MatchContext>,
    ) -> Option<Vec<Option<Candidate>>> {
        let same_view = x == y;
        let plays = movegen::plays(board, x, d1, d2);
        if plays.is_empty() || n == 0 {
            return None;
        }
        let mut top: Vec<Option<Candidate>> = vec![None; n];
        let mut count = 0;
        let mut seen = HashSet::new();
        for (steps, position) in plays {
            if !seen.insert(zobrist::hash(&position)) {
                continue;
            }
            let equity = self.one_ply(&position, -x, y, game);
            let value = equity.effective(same_view);
            if let Some(last) = &top[n - 1]
                && value <= last.equity.effective(same_view)
            {
                continue;
            }
            let candidate = Candidate {
                steps,
                position,
                equity,
                ply: 1,
            };
            if top[n - 1].is_none() {
                top[count] = Some(candidate);
                count += 1;
            } else {
                top[n - 1] = Some(candidate);
            }
            // One bubble pass upwards, no early exit.
            for j in (1..count).rev() {
                let value = |k: usize| top[k].as_ref().map(|c| c.equity.effective(same_view));
                if value(j) > value(j - 1) {
                    top.swap(j, j - 1);
                }
            }
        }
        // Offsets 462-615: in match play, neighbours whose match equities
        // are within 1e-6 are ordered by money equity, until nothing moves.
        if game.is_some() && top.len() > 1 {
            loop {
                let mut swapped = false;
                for k in 0..top.len() - 1 {
                    let (Some(a), Some(b)) = (&top[k], &top[k + 1]) else {
                        break;
                    };
                    let (a, b) = (&a.equity, &b.equity);
                    if (a.effective(same_view) - b.effective(same_view)).abs() < 1.0e-6
                        && a.get(same_view) < b.get(same_view)
                    {
                        top.swap(k, k + 1);
                        swapped = true;
                    }
                }
                if !swapped {
                    break;
                }
            }
        }
        Some(top)
    }

    /// `i.a(board, x, y, d1, d2, eq, ply, ctx)`: the play that is best at
    /// 1-ply for one roll, valued `ply` deep.
    fn best_play(
        &self,
        board: &Board,
        x: i32,
        y: i32,
        dice: (i32, i32),
        ply: i32,
        game: Option<&MatchContext>,
    ) -> Option<SearchEquity> {
        let top = self.rank_1ply(board, x, y, dice, 1, game)?;
        let best = top.into_iter().next().flatten()?;
        if ply == 1 {
            return Some(best.equity);
        }
        Some(self.search(&best.position, -x, y, ply, false, game))
    }

    /// `evaluate` / `i.a(Board, x, y, Equity, ply, ctx)`.
    fn search(
        &self,
        board: &Board,
        x: i32,
        y: i32,
        ply: i32,
        parallel: bool,
        game: Option<&MatchContext>,
    ) -> SearchEquity {
        if ply <= 1 || board.is_game_over() {
            return self.one_ply(board, x, y, game);
        }
        let roll = |&(d1, d2, _): &(i32, i32, i32)| {
            self.best_play(board, x, y, (d1, d2), ply - 1, game)
                .unwrap_or_else(|| self.search(board, -x, y, ply - 1, false, game))
        };
        let values = if parallel {
            self.map(&ROLLS, roll)
        } else {
            ROLLS.iter().map(roll).collect()
        };
        let mut sum = SearchEquity::ZERO;
        let mut variance = Variance::default();
        for (value, &(_, _, weight)) in values.iter().zip(&ROLLS) {
            sum.add_mult(value, weight as f64);
            variance.add(value.get(true), weight);
        }
        sum.mult(ONE_36TH);
        sum.std_dev = variance.std_dev();
        // From the averaged probabilities, not the children's match equities.
        sum.calc_match_equity(game, y);
        sum
    }

    /// `chooseMove(board, x, y, d1, d2, eq, ply, nResults, ctx)`, returning
    /// at most `output` of the plays left at the end.
    #[allow(clippy::too_many_arguments)]
    fn choose(
        &self,
        board: &Board,
        x: i32,
        y: i32,
        dice: (i32, i32),
        ply: i32,
        results: usize,
        output: usize,
        game: Option<&MatchContext>,
    ) -> Vec<Candidate> {
        let same_view = x == y;
        let contact = board.has_contact();
        let filter = &self.search_filter.levels;
        // `matchFlag`: prune in EMG units, `EMG.a(MEC.b(eq, y))`, both
        // sides of the test from y's view.
        let pruning = game.filter(|g| g.in_range()).map(|g| (g, g.emg(side(y))));
        let prune_value = |e: &SearchEquity, same: bool| match pruning {
            Some((g, emg)) => emg.to_money(g.match_equity_unclamped(&e.equity, side(y))),
            None => e.get(same),
        };
        let Some(mut top) = self.rank_1ply(board, x, y, dice, filter[0].max, game) else {
            return Vec::new();
        };
        if top[0].is_none() {
            return Vec::new();
        }
        if ply > 1 {
            let max_ply = if ply >= 4 && !contact { ply - 1 } else { ply };
            for level in 2..=max_ply {
                let leader = prune_value(&top[0].as_ref().expect("a leader").equity, true);
                let magnitude = leader.abs();
                if level > 3
                    && ply > 3
                    && !contact
                    && ((magnitude > 0.92 && magnitude < 1.03) || magnitude > 1.9)
                {
                    break;
                }
                // BGBlitz reads z[level - 2]: ply 2 reuses the first level.
                let FilterLevel {
                    min,
                    max,
                    threshold,
                } = filter[(level - 2) as usize];
                let count = max.max(results);
                top = truncate(top, count);
                let keep = min.max(results);
                let mut children = Vec::new();
                let mut i = 0;
                while i < count && i < top.len() {
                    let Some(candidate) = &top[i] else { break };
                    // For view != mover the leader is y's equity and the
                    // candidate the mover's: BGBlitz compares them as is.
                    if i >= keep && leader - prune_value(&candidate.equity, same_view) >= threshold
                    {
                        top = truncate(top, i);
                        break;
                    }
                    children.push(candidate.position);
                    i += 1;
                }
                let values = self.map(&children, |child| {
                    self.search(child, -x, y, level, false, game)
                });
                for (slot, value) in top.iter_mut().zip(values) {
                    let candidate = slot.as_mut().expect("an evaluated candidate");
                    candidate.equity = value;
                    candidate.ply = level as u32;
                }
                if i < top.len() && top[i].is_none() {
                    top = truncate(top, i);
                }
                let key =
                    |c: &Option<Candidate>| c.as_ref().expect("a candidate").equity.effective(true);
                if same_view {
                    top.sort_by(|a, b| by_equity_descending(key(a), key(b)));
                } else {
                    top.sort_by(|a, b| by_equity_descending(key(b), key(a)));
                }
            }
        }
        truncate(top, output).into_iter().flatten().collect()
    }

    /// Applies `f` to every item on up to `self.threads` threads; the
    /// results come back in item order.
    pub(crate) fn map<T: Sync, R: Send>(&self, items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
        let threads = self.threads.min(items.len());
        if threads <= 1 || SERIAL.get() {
            return items.iter().map(f).collect();
        }
        let next = AtomicUsize::new(0);
        let mut results: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
        let done: Vec<Vec<(usize, R)>> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let i = next.fetch_add(1, AtomicOrdering::Relaxed);
                            if i >= items.len() {
                                break out;
                            }
                            out.push((i, f(&items[i])));
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|w| w.join().expect("search thread"))
                .collect()
        });
        for (i, r) in done.into_iter().flatten() {
            results[i] = Some(r);
        }
        results
            .into_iter()
            .map(|r| r.expect("every item evaluated"))
            .collect()
    }
}
