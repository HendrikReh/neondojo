//! BGBlitz's rollouts (`bgblitz.play.f`: the job `r`/`s`, its candidates
//! `g`, statistics `q`, dice `d` and luck `j`), in BGBlitz's order of
//! operations.
//!
//! A rollout plays a position out `trials` times with the evaluator
//! choosing every play (and, with the cube, every cube action) at `ply`,
//! and averages the results:
//!
//! * a **position** rollout plays on from a position before the roll. With
//!   the cube in use and cube access for the side on roll it is a **cube
//!   decision** rollout: every trial plays a No Double game and a
//!   Double/Take game on the same dice.
//! * a **checker play** rollout rolls out the position after each
//!   candidate play, all candidates on the same dice.
//!
//! Dice: a Mersenne Twister reseeded with `seed + 3 * trial` before each
//! trial, and first rolls taken from a table when the trial count is a
//! multiple of 36 (or the first two rolls for a multiple of 1296).
//!
//! What differs from BGBlitz on purpose:
//!
//! * BGBlitz's evaluator cache is off, as everywhere in this port. The
//!   cache is shared by every evaluator of the app, so BGBlitz's own
//!   results at 2-ply and above depend on what it evaluated before.
//! * Seed 0 means "seed from the clock" to BGBlitz, for a rollout and for
//!   a single trial whose `seed + 3 * trial` is 0. The port refuses a
//!   rollout seed of 0 and seeds such a trial with [`ZERO_SEED`].
//! * Trials run on several threads and are added up in trial order, which
//!   gives the sums BGBlitz gets on one thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::{
    Board, CubeDecision, CubeResponse, CubeState, Equity, Evaluator, GameState, MatchContext, Met,
    MetError, Play, Scoring, SearchEquity, Side,
};

/// The seed of a trial whose own seed is 0, where BGBlitz reads the clock:
/// the default seed of the 1998 Mersenne Twister.
pub const ZERO_SEED: i32 = 4357;

/// BGBlitz's "not computed" value of a cube decision.
const UNSET: f64 = -999.9;

// ------------------------------------------------------------------ dice

/// `fbut.math.h`: MT19937 with the 1998 `sgenrand` seeding.
struct MersenneTwister {
    mt: [u32; 624],
    index: usize,
}

impl MersenneTwister {
    fn new(seed: i32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed as u32;
        for i in 1..624 {
            mt[i] = 69069u32.wrapping_mul(mt[i - 1]);
        }
        Self { mt, index: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.index >= 624 {
            for k in 0..624 {
                let y = (self.mt[k] & 0x8000_0000) | (self.mt[(k + 1) % 624] & 0x7fff_ffff);
                let mag = if y & 1 == 0 { 0 } else { 0x9908_b0df };
                self.mt[k] = self.mt[(k + 397) % 624] ^ (y >> 1) ^ mag;
            }
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// `nextInt(6) + 1`, with `java.util.Random`'s rejection rule.
    fn die(&mut self) -> i32 {
        loop {
            let bits = (self.next() >> 1) as i32;
            let value = bits % 6;
            if bits.wrapping_sub(value).wrapping_add(5) >= 0 {
                return value + 1;
            }
        }
    }
}

/// `bgblitz.play.f.e`: which first rolls come from the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stratification {
    None,
    /// The first roll (`M_36`).
    First,
    /// The first two rolls (`M_1296`).
    FirstTwo,
}

impl Stratification {
    /// `d.b(trials)`.
    fn of(trials: u32) -> Self {
        if trials.is_multiple_of(1296) {
            Stratification::FirstTwo
        } else if trials.is_multiple_of(36) {
            Stratification::First
        } else {
            Stratification::None
        }
    }
}

/// `d.a[i]`: (red, green) of table entry `i`.
const fn table_roll(i: usize) -> (i32, i32) {
    ((i / 6 + 1) as i32, (i % 6 + 1) as i32)
}

/// The dice of one trial (`bgblitz.play.f.d` between two reseeds). BGBlitz
/// keeps the table indexes across trials: `second` is its index `g` at the
/// start of this trial, which advances with each trial that draws a table
/// roll through it.
struct TrialDice {
    mt: MersenneTwister,
    mode: Stratification,
    /// Rolls drawn in this trial (`d.e`).
    drawn: u32,
    trial: usize,
    second: usize,
    used_second: bool,
}

impl TrialDice {
    fn new(mode: Stratification, seed: i32, trial: usize, second: usize) -> Self {
        Self {
            mt: MersenneTwister::new(if seed == 0 { ZERO_SEED } else { seed }),
            mode,
            drawn: 0,
            trial,
            second,
            used_second: false,
        }
    }

    /// `d.a(Roll)`: (red, green). A table roll draws nothing from the
    /// twister; a twister roll draws green first.
    fn roll(&mut self) -> (i32, i32) {
        let n = self.drawn;
        self.drawn += 1;
        match (self.mode, n) {
            (Stratification::First, 0) => table_roll(self.trial % 36),
            (Stratification::FirstTwo, 0) => table_roll(self.trial / 36 % 36),
            (Stratification::FirstTwo, 1) => {
                self.used_second = true;
                table_roll(self.second)
            }
            _ => {
                let green = self.mt.die();
                let red = self.mt.die();
                (red, green)
            }
        }
    }
}

/// The dice of a trial as its game variants see them (`s.a(g, Roll,
/// first)`): the first variant draws and records, later ones replay the
/// record and then go on drawing.
struct Rolls {
    dice: TrialDice,
    recorded: Vec<(i32, i32)>,
    replayed: usize,
}

impl Rolls {
    fn next(&mut self, first: bool, record: bool) -> (i32, i32) {
        if first {
            let roll = self.dice.roll();
            if record {
                self.recorded.push(roll);
            }
            roll
        } else if self.replayed < self.recorded.len() {
            self.replayed += 1;
            self.recorded[self.replayed - 1]
        } else {
            self.dice.roll()
        }
    }
}

/// The first `rolls` rolls, as (red, green), of the first `count` trials of
/// a rollout of `trials` trials, when every game is longer than that: for
/// checking the dice against BGBlitz.
#[doc(hidden)]
pub fn rollout_dice(trials: u32, seed: i32, count: usize, rolls: usize) -> Vec<Vec<(i32, i32)>> {
    let mode = Stratification::of(trials);
    (0..count)
        .map(|t| {
            let mut dice = TrialDice::new(mode, trial_seed(seed, t), t, t % 36);
            (0..rolls).map(|_| dice.roll()).collect()
        })
        .collect()
}

/// `r.b(g)`: the seed of trial `t`, in Java's int arithmetic.
fn trial_seed(seed: i32, t: usize) -> i32 {
    seed.wrapping_add(3i32.wrapping_mul(t as i32))
}

// ------------------------------------------------------------ the inputs

/// How the rolled-out game is scored.
#[derive(Debug, Clone)]
pub enum RolloutGame {
    Money {
        jacoby: bool,
    },
    Match {
        met: Arc<Met>,
        away_white: i32,
        away_black: i32,
        crawford: bool,
    },
}

impl RolloutGame {
    /// A match in which White needs `away_white` points and Black
    /// `away_black`, on `met`, grown to hold the score.
    pub fn match_play(met: Arc<Met>, away_white: i32, away_black: i32, crawford: bool) -> Self {
        let need = away_white.max(away_black).max(1) as usize;
        let met = if need > met.size() {
            Arc::new((*met).clone().with_size(need))
        } else {
            met
        };
        RolloutGame::Match {
            met,
            away_white,
            away_black,
            crawford,
        }
    }

    fn context(&self, cube: i32) -> Option<MatchContext> {
        match self {
            RolloutGame::Money { .. } => None,
            RolloutGame::Match {
                met,
                away_white,
                away_black,
                crawford,
            } => Some(MatchContext::new(
                met.clone(),
                *away_white,
                *away_black,
                cube,
                *crawford,
            )),
        }
    }

    fn is_match(&self) -> bool {
        matches!(self, RolloutGame::Match { .. })
    }
}

/// A position before the roll.
#[derive(Debug, Clone)]
pub struct RolloutPosition {
    pub board: Board,
    pub on_roll: Side,
    pub cube: CubeState,
    pub game: RolloutGame,
}

impl RolloutPosition {
    /// `board` with `on_roll` to roll, scored as an analysis scores it.
    pub fn new(board: Board, on_roll: Side, scoring: &Scoring) -> Self {
        match scoring {
            Scoring::Money { cube, jacoby } => Self {
                board,
                on_roll,
                cube: *cube,
                game: RolloutGame::Money { jacoby: *jacoby },
            },
            Scoring::Match { game, owner } => {
                let (away_white, _) = game.aways(Side::White);
                let (away_black, _) = game.aways(Side::Black);
                Self {
                    board,
                    on_roll,
                    cube: CubeState {
                        value: game.cube(),
                        owner: *owner,
                    },
                    game: RolloutGame::Match {
                        met: game.table(),
                        away_white,
                        away_black,
                        crawford: game.game_state() == GameState::Crawford,
                    },
                }
            }
        }
    }

    /// A result of rolling out this position (or a play in it) as an
    /// analysis shows equities: the equity and its standard error for the
    /// side on roll, per cube value in money play and as EMG at this
    /// position's cube in match play.
    pub fn shown(&self, stat: &RolloutStat) -> (f64, f64) {
        match (
            self.game.context(self.cube.value),
            stat.match_equity,
            stat.match_std_error(),
        ) {
            (Some(game), Some(match_equity), Some(error)) => {
                let emg = game.emg(self.on_roll);
                // `to_money` is linear in the match winning chance.
                let slope = emg.to_money(1.0) - emg.to_money(0.0);
                (emg.to_money(match_equity), error * slope.abs())
            }
            _ => (stat.equity.equity, stat.std_error()),
        }
    }

    /// The standard error of the difference between two plays in this
    /// position that were rolled out on the same dice, in the unit of
    /// [`RolloutPosition::shown`]: that of the mean difference per trial,
    /// which the shared luck drops out of. `None` unless both have the same
    /// trials, at least two.
    pub fn shown_gap_error(&self, a: &Rollout, b: &Rollout) -> Option<f64> {
        let n = a.samples.len();
        if n < 2 || b.samples.len() != n {
            return None;
        }
        let count = n as f64;
        let differences = a.samples.iter().zip(&b.samples).map(|(x, y)| x - y);
        let mean = differences.clone().sum::<f64>() / count;
        let variance = differences.map(|d| (d - mean) * (d - mean)).sum::<f64>() / (count - 1.0);
        let slope = match self.game.context(self.cube.value) {
            Some(game) => {
                let emg = game.emg(self.on_roll);
                (emg.to_money(1.0) - emg.to_money(0.0)).abs()
            }
            None => 1.0,
        };
        Some((variance / count).sqrt() * slope)
    }
}

/// `bgblitz.play.f.m`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolloutSettings {
    pub trials: u32,
    /// The depth of every play and cube action in the trials, 1 to 5.
    pub ply: u32,
    /// Not 0 (see the module documentation).
    pub seed: i32,
    /// Stop each game after this many half-moves and take the evaluation
    /// of the last play.
    pub truncation: Option<u32>,
    /// Subtract each roll's luck from the result. Not with `cubeful`.
    pub variance_reduction: bool,
    /// Play with the doubling cube.
    pub cubeful: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RolloutError {
    /// Settings BGBlitz does not roll out.
    Settings(&'static str),
    /// The match equity table has no value for the score.
    Met(MetError),
}

impl std::fmt::Display for RolloutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RolloutError::Settings(message) => f.write_str(message),
            RolloutError::Met(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RolloutError {}

impl From<MetError> for RolloutError {
    fn from(error: MetError) -> Self {
        RolloutError::Met(error)
    }
}

impl RolloutSettings {
    fn check(&self) -> Result<(), RolloutError> {
        if self.trials == 0 {
            return Err(RolloutError::Settings("A rollout needs at least one trial"));
        }
        if !(1..=5).contains(&self.ply) {
            return Err(RolloutError::Settings("Rollouts play at 1 to 5 ply"));
        }
        if self.seed == 0 {
            return Err(RolloutError::Settings(
                "A rollout needs a seed other than 0",
            ));
        }
        if self.truncation == Some(0) {
            return Err(RolloutError::Settings(
                "A truncated rollout plays at least one half-move",
            ));
        }
        if self.variance_reduction && self.cubeful {
            // BGBlitz: RuntimeException("NYI").
            return Err(RolloutError::Settings(
                "BGBlitz has no variance reduction for cubeful rollouts",
            ));
        }
        Ok(())
    }
}

/// Lets another thread stop a rollout and follow it.
#[derive(Debug, Default)]
pub struct RolloutControl {
    cancelled: AtomicBool,
    trials_done: AtomicU64,
}

impl RolloutControl {
    /// Stops the rollout after the trials in progress; it then reports the
    /// trials it finished.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Trials played so far, over all candidates.
    pub fn trials_done(&self) -> u64 {
        self.trials_done.load(Ordering::Relaxed)
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

// ------------------------------------------------------------ the results

/// The mean of one statistic (`q.c()` and `q.d()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RolloutStat {
    /// Samples added.
    pub count: u32,
    /// Mean probabilities, not scaled by the cube, and the mean equity in
    /// points per cube value of the rolled-out position.
    pub equity: Equity,
    /// The mean match winning chance, in match play.
    pub match_equity: Option<f64>,
    /// The sample variance (n - 1) of the equity per trial.
    pub variance: f64,
    /// The sample variance of the match winning chance per trial, in match
    /// play. Not in BGBlitz, whose deviation is that of the money equity
    /// in match play too.
    pub match_variance: Option<f64>,
}

impl RolloutStat {
    /// The standard deviation of the equity per trial. Rounding can leave
    /// the variance of equal samples just below zero: that is none.
    pub fn std_dev(&self) -> f64 {
        self.variance.max(0.0).sqrt()
    }

    /// The standard error of the mean equity; BGBlitz shows 1.96 times it.
    pub fn std_error(&self) -> f64 {
        self.std_dev() / f64::from(self.count).sqrt()
    }

    /// The standard error of the mean match winning chance.
    pub fn match_std_error(&self) -> Option<f64> {
        self.match_variance
            .map(|variance| variance.max(0.0).sqrt() / f64::from(self.count).sqrt())
    }

    /// `getEffectiveEquity(true)`: what BGBlitz compares results by.
    pub fn effective(&self) -> f64 {
        self.match_equity.unwrap_or(self.equity.equity)
    }
}

/// The line a cube-decision rollout comes out with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeLine {
    NoDouble,
    DoubleTake,
    DoublePass,
}

/// The three lines of a cube-decision rollout, for the side on roll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubeRollout {
    pub no_double: RolloutStat,
    pub double_take: RolloutStat,
    /// Always +1 per cube value.
    pub double_pass: RolloutStat,
    /// The cubeless result of the Double/Take games, per cube value before
    /// the double.
    pub double_take_cubeless: RolloutStat,
    /// `g.c()`: the cubeful result of correct play by both sides.
    pub best: CubeLine,
}

/// One rolled-out position. Every value is from the view of the side that
/// decides: the side on roll of a position rollout, the mover of a checker
/// play.
#[derive(Debug, Clone, PartialEq)]
pub struct Rollout {
    /// The position rolled out (after the play, for a checker play) and
    /// its side on roll.
    pub position: Board,
    pub on_roll: Side,
    /// Trials played; below the requested number after a cancel.
    pub trials: u32,
    /// The cubeless result of the game (in a cube decision, the No Double
    /// game), which is played with the cube when the cube is in use.
    pub cubeless: RolloutStat,
    /// The cubeful result; in a cube decision the line of
    /// [`CubeRollout::best`].
    pub cubeful: Option<RolloutStat>,
    pub cube: Option<CubeRollout>,
    /// Not in BGBlitz: the result of each trial, in trial order, behind
    /// `cubeful` (without the cube, `cubeless`): the match winning chance
    /// in match play, else the points per cube value. Plays rolled out on
    /// the same dice are compared trial by trial with it. Empty for a cube
    /// decision.
    pub samples: Vec<f64>,
}

// ---------------------------------------------------------- statistics

/// `bgblitz.play.f.q`.
#[derive(Clone)]
struct Stat {
    invert: bool,
    base: i32,
    counts: [u32; 6],
    /// Wins, gammons, backgammons, losses, gammons lost, backgammons lost.
    sums: [[f64; 6]; 6],
    sum: f64,
    squares: f64,
    match_sum: f64,
    /// Not in BGBlitz: for [`RolloutStat::match_variance`].
    match_squares: f64,
    has_match: bool,
    /// Not in BGBlitz: each sample as it enters the sums (the match winning
    /// chance in match play), for [`Rollout::samples`].
    samples: Vec<f64>,
    /// `q.o` and `q.p`: recomputes each sample's match equity.
    calculator: Option<(MatchContext, Side)>,
}

impl Stat {
    fn new(base: i32, invert: bool, calculator: Option<(MatchContext, Side)>) -> Self {
        Self {
            invert,
            base,
            counts: [0; 6],
            sums: [[0.0; 6]; 6],
            sum: 0.0,
            squares: 0.0,
            match_sum: 0.0,
            match_squares: 0.0,
            has_match: false,
            samples: Vec::new(),
            calculator,
        }
    }

    /// `q.a(Equity, int)`.
    fn add(&mut self, e: &SearchEquity, cube: i32) {
        // `q.a(int)`: cubes above 32 share the last bucket.
        let bucket = cube.clamp(1, 32).trailing_zeros() as usize;
        self.counts[bucket] += 1;
        let p = &e.equity;
        let (mine, theirs) = (
            [p.win, p.gammon, p.backgammon],
            [p.lose, p.gammon_lost, p.backgammon_lost],
        );
        let (first, second) = if self.invert {
            (theirs, mine)
        } else {
            (mine, theirs)
        };
        for k in 0..3 {
            self.sums[k][bucket] += first[k];
        }
        for k in 0..3 {
            self.sums[k + 3][bucket] += second[k];
        }
        let mut sample = None;
        if let Some(match_equity) = e.match_equity {
            self.has_match = true;
            let me = match &self.calculator {
                Some((game, side)) => game.match_equity_unclamped(p, *side),
                None => match_equity,
            };
            let me = if self.invert { 1.0 - me } else { me };
            self.match_sum += me;
            self.match_squares += me * me;
            sample = Some(me);
        }
        let equity = if self.invert { -p.equity } else { p.equity };
        let x = equity * f64::from(cube / self.base);
        self.sum += x;
        self.squares += x * x;
        self.samples.push(sample.unwrap_or(x));
    }

    /// `q.c()` and `q.d()`.
    fn mean(&self) -> RolloutStat {
        let mut n = 0u32;
        let mut total = [0.0f64; 6];
        let mut equity = 0.0;
        for bucket in 0..6 {
            if self.counts[bucket] == 0 {
                continue;
            }
            n += self.counts[bucket];
            let s = |k: usize| self.sums[k][bucket];
            // Wins, losses, gammons, gammons lost, backgammons, backgammons lost.
            for k in [0, 3, 1, 4, 2, 5] {
                total[k] += s(k);
            }
            equity += (s(0) - s(3) + s(1) - s(4) + s(2) - s(5)) * f64::from(1u32 << bucket);
        }
        let count = n;
        let n = f64::from(n.max(1));
        let variance = if count == 0 {
            0.0
        } else {
            let c = f64::from(count);
            (self.squares - self.sum * self.sum / c) / f64::from(count as i32 - 1)
        };
        RolloutStat {
            count,
            equity: Equity {
                win: total[0] / n,
                gammon: total[1] / n,
                backgammon: total[2] / n,
                lose: total[3] / n,
                gammon_lost: total[4] / n,
                backgammon_lost: total[5] / n,
                equity: equity / f64::from(self.base * count.max(1) as i32),
            },
            match_equity: self.has_match.then(|| self.match_sum / n),
            variance,
            match_variance: self.has_match.then(|| {
                (self.match_squares - self.match_sum * self.match_sum / n)
                    / f64::from(count as i32 - 1)
            }),
        }
    }
}

/// `Equity.switchView()`.
fn switch_view(e: &mut SearchEquity) {
    let p = &mut e.equity;
    p.equity = -p.equity;
    std::mem::swap(&mut p.win, &mut p.lose);
    std::mem::swap(&mut p.gammon, &mut p.gammon_lost);
    std::mem::swap(&mut p.backgammon, &mut p.backgammon_lost);
    if let Some(me) = &mut e.match_equity {
        *me = 1.0 - *me;
    }
}

/// `r.a` and `r.b`: a plain win or loss.
fn single_game(won: bool) -> SearchEquity {
    let (win, lose) = if won { (1.0, 0.0) } else { (0.0, 1.0) };
    SearchEquity {
        equity: Equity {
            win,
            gammon: 0.0,
            backgammon: 0.0,
            lose,
            gammon_lost: 0.0,
            backgammon_lost: 0.0,
            equity: win - lose,
        },
        std_dev: 0.0,
        match_equity: None,
    }
}

/// `bgblitz.play.f.j`: the luck of a trial's rolls, per probability, from
/// the view the trial is scored in.
#[derive(Default)]
struct Luck {
    win: f64,
    gammon: f64,
    backgammon: f64,
    lose: f64,
    gammon_lost: f64,
    backgammon_lost: f64,
}

impl Luck {
    /// `j.a(prior, post, same)`: `prior` is in the scoring view, `post` in
    /// the mover's, and `same` says whether those are the same side.
    fn add(&mut self, prior: &Equity, post: &Equity, same: bool) {
        let (mine, theirs) = if same {
            (
                [post.win, post.gammon, post.backgammon],
                [post.lose, post.gammon_lost, post.backgammon_lost],
            )
        } else {
            (
                [post.lose, post.gammon_lost, post.backgammon_lost],
                [post.win, post.gammon, post.backgammon],
            )
        };
        self.win += mine[0] - prior.win;
        self.gammon += mine[1] - prior.gammon;
        self.backgammon += mine[2] - prior.backgammon;
        self.lose += theirs[0] - prior.lose;
        self.gammon_lost += theirs[1] - prior.gammon_lost;
        self.backgammon_lost += theirs[2] - prior.backgammon_lost;
    }

    /// `j.a(Equity, Position, same)`: the result without the luck.
    fn remove_from(&self, e: &Equity) -> Equity {
        let mut r = Equity {
            win: e.win - self.win,
            gammon: e.gammon - self.gammon,
            backgammon: e.backgammon - self.backgammon,
            lose: e.lose - self.lose,
            gammon_lost: e.gammon_lost - self.gammon_lost,
            backgammon_lost: e.backgammon_lost - self.backgammon_lost,
            equity: 0.0,
        };
        r.equity = r.win + r.gammon + r.backgammon - r.lose - r.gammon_lost - r.backgammon_lost;
        r
    }
}

// ------------------------------------------------------------- the games

/// The statistic a sample belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Cubeless,
    /// The cubeless result of the Double/Take game.
    Cubeless2,
    Cubeful,
    NoDouble,
    DoubleTake,
}

type Sample = (Slot, SearchEquity, i32);

/// `bgblitz.play.f.c`: one game of a trial.
struct Variant {
    board: Board,
    on_roll: Side,
    cube: CubeState,
    /// The cube when the game started (`c.g`).
    start_cube: i32,
    cubeless: Slot,
    cubeful: Option<Slot>,
    /// The cube is still in play (`c.e`).
    cube_active: bool,
    /// Skip the first cube decision (`c.f`): the No Double game.
    skip_first: bool,
}

/// What a candidate rolls out (`bgblitz.play.f.g`).
#[derive(Clone)]
struct Candidate {
    board: Board,
    /// The side on roll, whose view the trials are scored in (`r.j`).
    on_roll: Side,
    cube: CubeState,
    /// Results are turned to the other side (`g.j`).
    invert: bool,
    cube_decision: bool,
}

struct Job<'a> {
    evaluator: &'a Evaluator,
    settings: &'a RolloutSettings,
    game: &'a RolloutGame,
}

impl Job<'_> {
    /// `TachiAIPosEvaluator.calcCubefulEquity` for `on_roll` at `cube`.
    fn decide(
        &self,
        board: &Board,
        on_roll: Side,
        equity: &SearchEquity,
        cube: CubeState,
        context: Option<&MatchContext>,
    ) -> Result<CubeDecision, MetError> {
        match (self.game, context) {
            (RolloutGame::Money { jacoby }, _) => Ok(self
                .evaluator
                .money_cube_decision(board, on_roll, equity, cube, *jacoby)),
            (RolloutGame::Match { .. }, Some(game)) => self
                .evaluator
                .match_cube_decision(board, on_roll, equity, game, cube.owner),
            (RolloutGame::Match { .. }, None) => unreachable!("a match has a context"),
        }
    }

    /// `CubeDecision.c(match)` applied to the cubeful equity.
    fn turned(&self, cubeful: f64) -> f64 {
        if cubeful == UNSET {
            cubeful
        } else if self.game.is_match() {
            1.0 - cubeful
        } else {
            -cubeful
        }
    }

    /// `getBestMoves(pos, flags)[0]`: the play of `v.on_roll` for `dice`
    /// (red, green). Cubeless: `chooseMove`'s best. With the cube: the best
    /// of its top five by cubeful equity (comparator `aJ`).
    fn best_play(
        &self,
        v: &Variant,
        dice: (i32, i32),
        context: Option<&MatchContext>,
    ) -> Result<Option<Play>, MetError> {
        let mover = v.on_roll;
        let plays =
            self.evaluator
                .choose_move(&v.board, mover, mover, dice, self.settings.ply, 5, context);
        if !self.settings.cubeful {
            return Ok(plays.into_iter().next());
        }
        let mut keyed = Vec::with_capacity(plays.len());
        for play in plays {
            // The mover's own cube decision on the position after the play...
            let own = self.decide(&play.position, mover, &play.equity, v.cube, context)?;
            // ...unless the opponent, now on roll, doubles.
            let mut theirs = play.equity;
            switch_view(&mut theirs);
            let reply = self.decide(&play.position, mover.opponent(), &theirs, v.cube, context)?;
            let cubeful = if reply.is_double() {
                self.turned(reply.cubeful)
            } else {
                own.cubeful
            };
            keyed.push((cubeful, play.equity.effective(true), play));
        }
        // `(int) signum(b - a)`, then the same on the cubeless value.
        let descending = |a: f64, b: f64| {
            let d = b - a;
            if d > 0.0 {
                std::cmp::Ordering::Greater
            } else if d < 0.0 {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        };
        keyed.sort_by(|a, b| descending(a.0, b.0).then_with(|| descending(a.1, b.1)));
        Ok(keyed.into_iter().next().map(|(_, _, play)| play))
    }

    /// `s.a(Position, PosEvaluator)`: the mover's view of a position it
    /// cannot move in, from an evaluation with the opponent on roll.
    fn no_move(&self, v: &Variant, ply: u32, context: Option<&MatchContext>) -> SearchEquity {
        let opponent = v.on_roll.opponent();
        let mut e = self
            .evaluator
            .evaluate_ply(&v.board, opponent, opponent, ply, context);
        switch_view(&mut e);
        e
    }

    /// `r.a(pos, ev, cube)`: the 2-ply evaluation before the roll, in the
    /// scoring view, and the best 1-ply play for the roll, in the mover's.
    fn luck_pair(
        &self,
        v: &Variant,
        dice: (i32, i32),
        view: Side,
        context: Option<&MatchContext>,
    ) -> (SearchEquity, SearchEquity) {
        let mover = v.on_roll;
        let mut prior = self
            .evaluator
            .evaluate_ply(&v.board, mover, mover, 2, context);
        let post = match self
            .evaluator
            .choose_move(&v.board, mover, mover, dice, 1, 5, context)
            .into_iter()
            .next()
        {
            Some(play) => play.equity,
            None => self.no_move(v, 1, context),
        };
        if mover != view {
            switch_view(&mut prior);
        }
        (prior, post)
    }

    /// `s.a(c, ev, j)`: the cube action of the side on roll, before it
    /// rolls.
    fn cube_action(
        &self,
        view: Side,
        v: &mut Variant,
        samples: &mut Vec<Sample>,
    ) -> Result<(), MetError> {
        let mover = v.on_roll;
        if !v.cube_active || !v.cube.has_access(mover) {
            return Ok(());
        }
        if v.skip_first {
            v.skip_first = false;
            return Ok(());
        }
        let context = self.game.context(v.cube.value);
        let equity = self.evaluator.evaluate_ply(
            &v.board,
            mover,
            mover,
            self.settings.ply,
            context.as_ref(),
        );
        let decision = self.decide(&v.board, mover, &equity, v.cube, context.as_ref())?;
        if !decision.is_double() {
            return Ok(());
        }
        if decision.response == CubeResponse::Take {
            v.cube = CubeState {
                value: v.cube.value.saturating_mul(2),
                owner: Some(mover.opponent()),
            };
        } else {
            // `s.a(j, Position, q)`: the doubler wins the cube as it stands.
            let mut result = single_game(mover == view);
            if let Some(game) = &context {
                result.match_equity = Some(game.match_equity(&result.equity, view));
            }
            let slot = v
                .cubeful
                .expect("a game with the cube has a cubeful result");
            samples.push((slot, result, v.cube.value));
            v.cube_active = false;
        }
        Ok(())
    }

    /// `s.a(g, Position)` for one variant: plays the game out and adds its
    /// results.
    fn play(
        &self,
        view: Side,
        v: &mut Variant,
        rolls: &mut Rolls,
        first: bool,
        record: bool,
        samples: &mut Vec<Sample>,
    ) -> Result<(), MetError> {
        let s = self.settings;
        let mut half_moves: i64 = if s.truncation.is_some() { 0 } else { -99_999 };
        let horizon = s.truncation.map_or(i64::MAX, i64::from);
        let mut luck = Luck::default();
        loop {
            if s.cubeful {
                self.cube_action(view, v, samples)?;
            }
            let dice = rolls.next(first, record);
            let context = self.game.context(v.cube.value);
            let pair = s
                .variance_reduction
                .then(|| self.luck_pair(v, dice, view, context.as_ref()));
            let mut e = match self.best_play(v, dice, context.as_ref())? {
                Some(play) => {
                    v.board = play.position;
                    play.equity
                }
                None => self.no_move(v, s.ply, context.as_ref()),
            };
            let same = v.on_roll == view;
            if let Some((prior, post)) = &pair {
                luck.add(&prior.equity, &post.equity, same);
            }
            half_moves += 1;
            if half_moves >= horizon || v.board.borne_off(v.on_roll) == 15 {
                if !same {
                    switch_view(&mut e);
                }
                if s.variance_reduction {
                    let equity = luck.remove_from(&e.equity);
                    e = SearchEquity {
                        equity,
                        std_dev: 0.0,
                        match_equity: context
                            .as_ref()
                            .map(|game| game.match_equity(&equity, view)),
                    };
                }
                samples.push((v.cubeless, e, v.start_cube));
                if let (true, Some(slot)) = (v.cube_active, v.cubeful) {
                    samples.push((slot, e, v.cube.value));
                }
                return Ok(());
            }
            v.on_roll = v.on_roll.opponent();
        }
    }

    /// One trial of `candidate` (`s.a(g, Position)`): every variant of the
    /// game, on `dice`.
    fn trial(&self, candidate: &Candidate, dice: TrialDice) -> Result<Trial, MetError> {
        let variant = |cube: CubeState, cubeless, cubeful, skip_first| Variant {
            board: candidate.board,
            on_roll: candidate.on_roll,
            cube,
            start_cube: cube.value,
            cubeless,
            cubeful,
            cube_active: cubeful.is_some(),
            skip_first,
        };
        let mut variants = if !self.settings.cubeful {
            vec![variant(candidate.cube, Slot::Cubeless, None, false)]
        } else if !candidate.cube_decision {
            vec![variant(
                candidate.cube,
                Slot::Cubeless,
                Some(Slot::Cubeful),
                false,
            )]
        } else {
            // `Position.doubleVal(whosOn)`.
            let doubled = CubeState {
                value: candidate.cube.value.saturating_mul(2),
                owner: Some(candidate.on_roll.opponent()),
            };
            vec![
                variant(candidate.cube, Slot::Cubeless, Some(Slot::NoDouble), true),
                variant(doubled, Slot::Cubeless2, Some(Slot::DoubleTake), false),
            ]
        };
        let record = variants.len() > 1;
        let mut rolls = Rolls {
            dice,
            recorded: Vec::new(),
            replayed: 0,
        };
        let mut samples = Vec::with_capacity(4);
        for (i, v) in variants.iter_mut().enumerate() {
            self.play(
                candidate.on_roll,
                v,
                &mut rolls,
                i == 0,
                record,
                &mut samples,
            )?;
        }
        Ok(Trial {
            samples,
            used_second: rolls.dice.used_second,
        })
    }
}

struct Trial {
    samples: Vec<Sample>,
    /// The trial drew its second roll from the table.
    used_second: bool,
}

/// The statistics of a candidate (`g.a` to `g.f`).
struct Stats {
    cubeless: Stat,
    cubeless2: Option<Stat>,
    cubeful: Option<Stat>,
    no_double: Option<Stat>,
    double_take: Option<Stat>,
    double_pass: Option<Stat>,
}

impl Stats {
    /// `g.a(invert, p, trials)`.
    fn new(candidate: &Candidate, job: &Job) -> Self {
        let base = candidate.cube.value;
        let invert = candidate.invert;
        let calculator = |cube: i32| job.game.context(cube).map(|game| (game, candidate.on_roll));
        let cubeful = job.settings.cubeful;
        let decision = cubeful && candidate.cube_decision;
        let double_pass = decision.then(|| {
            let mut stat = Stat::new(base, invert, calculator(base));
            let mut won = single_game(true);
            // A placeholder: the statistic computes its own.
            won.match_equity = job.game.is_match().then_some(0.888);
            for _ in 0..job.settings.trials {
                stat.add(&won, base);
            }
            stat
        });
        Self {
            cubeless: Stat::new(base, invert, calculator(base)),
            // `DT.cubelessQ.a(DT.pos)`: on the doubled cube.
            cubeless2: decision
                .then(|| Stat::new(base, invert, calculator(base.saturating_mul(2)))),
            cubeful: (cubeful && !decision).then(|| Stat::new(base, invert, None)),
            no_double: decision.then(|| Stat::new(base, invert, None)),
            double_take: decision.then(|| Stat::new(base, invert, None)),
            double_pass,
        }
    }

    fn add(&mut self, trial: &Trial) {
        for (slot, equity, cube) in &trial.samples {
            let stat = match slot {
                Slot::Cubeless => Some(&mut self.cubeless),
                Slot::Cubeless2 => self.cubeless2.as_mut(),
                Slot::Cubeful => self.cubeful.as_mut(),
                Slot::NoDouble => self.no_double.as_mut(),
                Slot::DoubleTake => self.double_take.as_mut(),
            };
            stat.expect("the statistic of a sample exists")
                .add(equity, *cube);
        }
    }

    fn rollout(&self, candidate: &Candidate, trials: u32) -> Rollout {
        let cube = match (
            &self.no_double,
            &self.double_take,
            &self.double_pass,
            &self.cubeless2,
        ) {
            (Some(nd), Some(dt), Some(dp), Some(cubeless2)) => {
                let (no_double, double_take, double_pass) = (nd.mean(), dt.mean(), dp.mean());
                // `g.c()`.
                let (nd, dt, dp) = (
                    no_double.effective(),
                    double_take.effective(),
                    double_pass.effective(),
                );
                let best = if dt > nd {
                    if dt < dp {
                        CubeLine::DoubleTake
                    } else if nd > dp {
                        CubeLine::NoDouble
                    } else {
                        CubeLine::DoublePass
                    }
                } else {
                    CubeLine::NoDouble
                };
                Some(CubeRollout {
                    no_double,
                    double_take,
                    double_pass,
                    double_take_cubeless: cubeless2.mean(),
                    best,
                })
            }
            _ => None,
        };
        let cubeful = match &cube {
            Some(cube) => Some(match cube.best {
                CubeLine::NoDouble => cube.no_double,
                CubeLine::DoubleTake => cube.double_take,
                CubeLine::DoublePass => cube.double_pass,
            }),
            None => self.cubeful.as_ref().map(Stat::mean),
        };
        let samples = match (&cube, &self.cubeful) {
            (Some(_), _) => Vec::new(),
            (None, Some(cubeful)) => cubeful.samples.clone(),
            (None, None) => self.cubeless.samples.clone(),
        };
        Rollout {
            position: candidate.board,
            on_roll: candidate.on_roll,
            trials,
            cubeless: self.cubeless.mean(),
            cubeful,
            cube,
            samples,
        }
    }
}

impl Job<'_> {
    /// `r.run()` for one candidate: its trials, added up in trial order.
    fn run(&self, candidate: &Candidate, control: &RolloutControl) -> Result<Rollout, MetError> {
        let trials = self.settings.trials as usize;
        let mode = Stratification::of(self.settings.trials);
        let seed = self.settings.seed;
        let mut stats = Stats::new(candidate, self);
        let threads = self.evaluator.threads().min(trials);

        // Every trial on the dice BGBlitz gives it when each earlier trial
        // drew its second roll from the table (the second table index then
        // is the trial number).
        let next = AtomicUsize::new(0);
        let worker = || {
            crate::search::serially(|| {
                let mut out = Vec::new();
                loop {
                    if control.is_cancelled() {
                        break;
                    }
                    let t = next.fetch_add(1, Ordering::Relaxed);
                    if t >= trials {
                        break;
                    }
                    let dice = TrialDice::new(mode, trial_seed(seed, t), t, t % 36);
                    let trial = self.trial(candidate, dice);
                    control.trials_done.fetch_add(1, Ordering::Relaxed);
                    let failed = trial.is_err();
                    out.push((t, trial));
                    if failed {
                        break;
                    }
                }
                out
            })
        };
        let finished: Vec<(usize, Result<Trial, MetError>)> = if threads <= 1 {
            worker()
        } else {
            std::thread::scope(|scope| {
                let workers: Vec<_> = (0..threads).map(|_| scope.spawn(worker)).collect();
                workers
                    .into_iter()
                    .flat_map(|w| w.join().expect("rollout thread"))
                    .collect()
            })
        };
        let mut by_trial: Vec<Option<Trial>> = (0..trials).map(|_| None).collect();
        for (t, trial) in finished {
            by_trial[t] = Some(trial?);
        }

        let mut done = 0u32;
        // The second table index BGBlitz has reached.
        let mut second = 0usize;
        for (t, slot) in by_trial.into_iter().enumerate() {
            // A game that ended on its first roll left the table index
            // behind: BGBlitz's dice differ from there on.
            let on_bgblitz_dice = mode != Stratification::FirstTwo || second == t % 36;
            let trial = match slot {
                Some(trial) if on_bgblitz_dice => trial,
                _ if control.is_cancelled() => break,
                Some(_) => {
                    let dice = TrialDice::new(mode, trial_seed(seed, t), t, second);
                    crate::search::serially(|| self.trial(candidate, dice))?
                }
                None => break,
            };
            if trial.used_second {
                second = (second + 1) % 36;
            }
            stats.add(&trial);
            done += 1;
        }
        Ok(stats.rollout(candidate, done))
    }
}

impl Evaluator {
    /// The plays BGBlitz rolls out for `dice` (red, green) when it is given
    /// none (`r.a(MoveEquityPair[], Position, false)`): the best two at
    /// 1-ply and up to three more within 0.04 of the best, in EMG in match
    /// play. Empty when no checker can move.
    pub fn rollout_candidates(&self, position: &RolloutPosition, dice: (i32, i32)) -> Vec<Play> {
        let context = position.game.context(position.cube.value);
        let mover = position.on_roll;
        let plays = self.choose_move(&position.board, mover, mover, dice, 1, 5, context.as_ref());
        let emg = context.as_ref().map(|game| game.emg(mover));
        let value = |play: &Play| {
            let e = play.equity.effective(true);
            emg.map_or(e, |emg| emg.to_money(e))
        };
        let Some(best) = plays.first().map(value) else {
            return plays;
        };
        let keep = plays
            .iter()
            .enumerate()
            .position(|(i, play)| i >= 2 && best - value(play) > 0.04)
            .unwrap_or(plays.len());
        plays.into_iter().take(keep).collect()
    }

    /// Rolls out `position` before the roll: with the cube in use and cube
    /// access for the side on roll a cube decision, else the position as
    /// it stands.
    ///
    /// # Errors
    ///
    /// For settings BGBlitz does not roll out, and when the match equity
    /// table has no value for the score.
    pub fn rollout_position(
        &self,
        position: &RolloutPosition,
        settings: &RolloutSettings,
        control: &RolloutControl,
    ) -> Result<Rollout, RolloutError> {
        settings.check()?;
        let job = Job {
            evaluator: self,
            settings,
            game: &position.game,
        };
        let candidate = Candidate {
            board: position.board,
            on_roll: position.on_roll,
            cube: position.cube,
            invert: false,
            // `Board.c(whosOn) && m.i()`.
            cube_decision: settings.cubeful && position.cube.has_access(position.on_roll),
        };
        Ok(job.run(&candidate, control)?)
    }

    /// Rolls out the positions `after` plays of the side on roll in
    /// `position`, all on the same dice, and returns them best first
    /// (BGBlitz's comparator `h`: by cubeful result when there is one, else
    /// by cubeless result). Without a play (no checker can move) it rolls
    /// out the position with the opponent on roll.
    ///
    /// # Errors
    ///
    /// As [`Evaluator::rollout_position`].
    pub fn rollout_plays(
        &self,
        position: &RolloutPosition,
        after: &[Board],
        settings: &RolloutSettings,
        control: &RolloutControl,
    ) -> Result<Vec<Rollout>, RolloutError> {
        settings.check()?;
        let job = Job {
            evaluator: self,
            settings,
            game: &position.game,
        };
        let candidate = |board: Board| Candidate {
            board,
            on_roll: position.on_roll.opponent(),
            cube: position.cube,
            invert: true,
            cube_decision: false,
        };
        let candidates: Vec<Candidate> = if after.is_empty() {
            vec![candidate(position.board)]
        } else {
            after.iter().copied().map(candidate).collect()
        };
        let mut rollouts = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            rollouts.push(job.run(candidate, control)?);
        }
        // `Collections.sort` with comparator `h`, stable.
        let descending = |a: f64, b: f64| b.partial_cmp(&a).unwrap_or(std::cmp::Ordering::Equal);
        rollouts.sort_by(|a, b| match (&a.cubeful, &b.cubeful) {
            (Some(x), Some(y)) => descending(x.effective(), y.effective())
                .then_with(|| descending(a.cubeless.effective(), b.cubeless.effective())),
            _ => descending(a.cubeless.effective(), b.cubeless.effective()),
        });
        Ok(rollouts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_twister_rolls_bgblitz_dice() {
        // BGBlitz's rollout dice for seed 7 without a table roll, as
        // (red, green): the rollout oracle's `dice 5 7 2 4`.
        assert_eq!(
            rollout_dice(5, 7, 2, 4),
            [
                [(4, 4), (2, 4), (5, 4), (1, 4)],
                [(3, 3), (2, 4), (2, 1), (2, 3)]
            ]
        );
    }

    #[test]
    fn first_rolls_come_from_the_table() {
        assert_eq!(Stratification::of(108), Stratification::First);
        assert_eq!(Stratification::of(1296), Stratification::FirstTwo);
        assert_eq!(Stratification::of(100), Stratification::None);
        assert_eq!(table_roll(0), (1, 1));
        assert_eq!(table_roll(7), (2, 2));
        assert_eq!(table_roll(35), (6, 6));
        // Trial 37 of a 1296-trial rollout: rolls 0 and 1 from the table.
        let mut dice = TrialDice::new(Stratification::FirstTwo, 5, 37, 1);
        assert_eq!(dice.roll(), table_roll(1));
        assert_eq!(dice.roll(), table_roll(1));
        assert!(dice.used_second);
    }

    #[test]
    fn the_variance_is_the_sample_variance() {
        let mut stat = Stat::new(1, false, None);
        stat.add(&single_game(true), 1);
        stat.add(&single_game(false), 1);
        stat.add(&single_game(true), 2);
        let mean = stat.mean();
        assert_eq!(mean.count, 3);
        // Equities 1, -1 and 2: mean 2/3, variance 7/3.
        assert_eq!(mean.equity.equity, 2.0 / 3.0);
        assert!((mean.variance - 7.0 / 3.0).abs() < 1e-12);
        assert_eq!(mean.equity.win, 2.0 / 3.0);
    }

    #[test]
    fn plays_on_the_same_dice_are_compared_trial_by_trial() {
        let rollout = |results: &[bool]| {
            let mut stat = Stat::new(1, false, None);
            for &won in results {
                stat.add(&single_game(won), 1);
            }
            Rollout {
                position: Board::from_absolute(&[0; 26]).expect("an empty board"),
                on_roll: Side::White,
                trials: results.len() as u32,
                cubeless: stat.mean(),
                cubeful: None,
                cube: None,
                samples: stat.samples,
            }
        };
        let position = RolloutPosition {
            board: Board::from_absolute(&[0; 26]).expect("an empty board"),
            on_roll: Side::White,
            cube: CubeState {
                value: 1,
                owner: None,
            },
            game: RolloutGame::Money { jacoby: false },
        };
        // The same result in every trial: no doubt about the difference,
        // whatever the luck of the trials.
        let a = rollout(&[true, false, true, true]);
        assert_eq!(a.samples, [1.0, -1.0, 1.0, 1.0]);
        assert!(a.cubeless.std_error() > 0.4);
        assert_eq!(position.shown_gap_error(&a, &a.clone()), Some(0.0));
        // Differences 0, 2, 0, 0: mean 0.5, variance 1, error 0.5.
        let b = rollout(&[true, true, true, true]);
        assert_eq!(position.shown_gap_error(&b, &a), Some(0.5));
        assert_eq!(position.shown_gap_error(&a, &rollout(&[true])), None);
    }

    #[test]
    fn equal_samples_have_no_error() {
        let mut stat = Stat::new(1, false, None);
        stat.add(&single_game(true), 1);
        stat.add(&single_game(true), 1);
        let mut mean = stat.mean();
        assert_eq!(mean.std_error(), 0.0);
        // What rounding can leave of equal samples.
        mean.variance = -1e-17;
        mean.match_variance = Some(-1e-17);
        assert_eq!(mean.std_dev(), 0.0);
        assert_eq!(mean.std_error(), 0.0);
        assert_eq!(mean.match_std_error(), Some(0.0));
    }

    #[test]
    fn settings_bgblitz_refuses_are_refused() {
        let settings = RolloutSettings {
            trials: 36,
            ply: 1,
            seed: 1,
            truncation: None,
            variance_reduction: true,
            cubeful: true,
        };
        assert!(settings.check().is_err());
        assert!(
            RolloutSettings {
                seed: 0,
                cubeful: false,
                ..settings.clone()
            }
            .check()
            .is_err()
        );
        assert!(
            RolloutSettings {
                cubeful: false,
                ..settings
            }
            .check()
            .is_ok()
        );
    }
}
