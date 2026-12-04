//! Cube decisions: `bgblitz.cube.JCube` as
//! `bgblitz.play.TachiAIPosEvaluator.calcCubefulEquity` calls it for a
//! position before the roll, transcribed in BGBlitz's order of operations.
//!
//! The input is TachiAI's cubeless evaluation of the position at some ply,
//! from the side on roll's view, with its standard deviation over the first
//! ply's rolls. The cube life `x` comes from that standard deviation and is
//! shortened in short bearoffs by Bebop's expected rolls.
//!
//! * Money play: piecewise linear Janowski-style equity curves through the
//!   low, cash and too-good points (`bgblitz.cube.q` for the SIMPLE
//!   parameters, `bgblitz.cube.r` for ASYMETRIC, where the opponent's cube is
//!   less alive).
//! * Match play: the same idea on a match equity table, before Crawford
//!   (`bgblitz.cube.g`), and BGBlitz's own rules for the Crawford game and
//!   after it (`bgblitz.cube.h`).
//!
//! Quirks kept from BGBlitz: with the opponent owning the cube in money
//! play, the decision is the opponent's and only `cubeless` and `cubeful`
//! are turned to the side on roll's view; in match play every value is
//! turned (`1 - v`). Too good is not a double, so its cubeful equity is the
//! no-double equity.

use std::fmt;

use crate::board::{Board, Side};
use crate::search::SearchEquity;

/// `CubeDecision`'s "not computed" marker.
const UNSET: f64 = -999.9;

/// `Math.max(double, double)`: NaN wins, `+0.0` beats `-0.0`.
fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && a.is_sign_negative() {
        b
    } else if a >= b {
        a
    } else {
        b
    }
}

/// `Math.min(double, double)`: NaN wins, `-0.0` beats `+0.0`.
fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        a
    } else if a == 0.0 && b == 0.0 && b.is_sign_negative() {
        b
    } else if a <= b {
        a
    } else {
        b
    }
}

/// `fbut.math.f.a(x0, y0, x1, y1, x)`: the line through two points at x.
fn lerp(x0: f64, y0: f64, x1: f64, y1: f64, x: f64) -> f64 {
    (x - x0) * (y1 - y0) / (x1 - x0) + y0
}

/// The cube model's parameters (`bgblitz.cube.d`, as `new JCube(d)` copies
/// them).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubeParams {
    /// Money cube life without a standard deviation, and its upper bound.
    pub max_life: f64,
    /// Lower bound of the cube life from the standard deviation.
    pub min_life: f64,
    /// Cube life = 1 - standard deviation * this.
    pub std_dev_factor: f64,
    /// The opponent's cube life is the own one times this (asymmetric only).
    pub opponent_factor: f64,
    /// Cube life in match play (before the bearoff reduction).
    pub match_life: f64,
    /// The asymmetric money model (`r`) instead of the simple one (`q`).
    pub asymmetric: bool,
}

impl CubeParams {
    /// BGBlitz's static default (`bgblitz.cube.b.b`).
    pub const SIMPLE: Self = Self {
        max_life: 0.7886,
        min_life: 0.3,
        std_dev_factor: 1.3335,
        opponent_factor: -1.0,
        match_life: 0.68,
        asymmetric: false,
    };

    /// What the BGBlitz app runs with: its start-up (`bgblitz.h.d`)
    /// selects `b.c`, ASYMETRIC.
    pub const ASYMMETRIC: Self = Self {
        max_life: 0.7997,
        min_life: 0.3174,
        std_dev_factor: 1.2619,
        opponent_factor: 0.9173,
        match_life: 0.68,
        asymmetric: true,
    };

    /// `JCube.b(match)`.
    fn base_life(&self, match_play: bool) -> f64 {
        if match_play {
            self.match_life
        } else {
            self.max_life
        }
    }

    /// `JCube.a(Board, Equity, match)` given `JCube.a(Board)` = `race`.
    fn cube_life(&self, race: f64, e: &Cubeless, match_play: bool) -> f64 {
        if e.std_dev == 0.0 {
            self.base_life(match_play) * race
        } else {
            let life = jmax(self.min_life, 1.0 - e.std_dev * self.std_dev_factor);
            jmin(self.base_life(match_play), life) * race
        }
    }
}

impl Default for CubeParams {
    fn default() -> Self {
        Self::ASYMMETRIC
    }
}

/// The cube: its value and who owns it (`None`: centred).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CubeState {
    pub value: i32,
    pub owner: Option<Side>,
}

impl CubeState {
    pub const CENTRED: Self = Self {
        value: 1,
        owner: None,
    };

    fn owned_by(&self, side: Side) -> bool {
        self.owner == Some(side)
    }

    /// `TachiAIPosEvaluator.a(Board, x)`: `side` may double.
    fn accessible_to(&self, side: Side) -> bool {
        self.value < 2 || self.owned_by(side)
    }

    /// `Board.c(side)`.
    fn has_access(&self, side: Side) -> bool {
        self.value <= 1 || self.owned_by(side)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeAction {
    NoDouble,
    Double,
    Redouble,
    /// Too good to double: play on for the gammon. Not a double.
    TooGood,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CubeResponse {
    Take,
    Pass,
}

/// `bgblitz.cube.CubeDecision`. Money equities are in points per cube
/// value; match equities are match winning chances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubeDecision {
    /// No double. `None` where BGBlitz computes none (the Crawford game).
    pub no_double: Option<f64>,
    /// Double, take.
    pub double_take: Option<f64>,
    /// Double, pass.
    pub double_pass: Option<f64>,
    /// The cubeless equity (money) or cubeless match equity it was given.
    pub cubeless: f64,
    /// The cubeful equity of the position.
    pub cubeful: f64,
    pub action: CubeAction,
    pub response: CubeResponse,
    /// Two of the three equities, or the take point, within 0.06.
    pub close: bool,
}

impl CubeDecision {
    /// `CubeDecision.a()`: a double or redouble.
    pub fn is_double(&self) -> bool {
        matches!(self.action, CubeAction::Double | CubeAction::Redouble)
    }
}

/// The decision as BGBlitz holds it, -999.9 for "not computed".
#[derive(Clone, Copy)]
struct Raw {
    no_double: f64,
    double_take: f64,
    double_pass: f64,
    cubeless: f64,
    cubeful: f64,
    action: CubeAction,
    response: CubeResponse,
    close: bool,
}

impl Raw {
    /// `new CubeDecision()`.
    const NEW: Self = Self {
        no_double: UNSET,
        double_take: UNSET,
        double_pass: UNSET,
        cubeless: 0.0,
        cubeful: 0.0,
        action: CubeAction::NoDouble,
        response: CubeResponse::Take,
        close: false,
    };

    fn is_double(&self) -> bool {
        matches!(self.action, CubeAction::Double | CubeAction::Redouble)
    }

    fn is_take(&self) -> bool {
        self.response == CubeResponse::Take
    }

    /// `c(true)`: the other side's view in match play.
    fn flip_match(&mut self) {
        for v in [
            &mut self.no_double,
            &mut self.double_take,
            &mut self.double_pass,
            &mut self.cubeless,
            &mut self.cubeful,
        ] {
            if *v != UNSET {
                *v = 1.0 - *v;
            }
        }
    }

    fn public(self) -> CubeDecision {
        let set = |v: f64| (v != UNSET).then_some(v);
        CubeDecision {
            no_double: set(self.no_double),
            double_take: set(self.double_take),
            double_pass: set(self.double_pass),
            cubeless: self.cubeless,
            cubeful: self.cubeful,
            action: self.action,
            response: self.response,
            close: self.close,
        }
    }
}

/// The `Equity` fields the cube code reads, from the deciding side's view.
#[derive(Debug, Clone, Copy)]
struct Cubeless {
    equity: f64,
    wins: f64,
    gammon: f64,
    backgammon: f64,
    opp_wins: f64,
    opp_gammon: f64,
    opp_backgammon: f64,
    std_dev: f64,
    /// `matchEquity`, -999 in money play.
    match_equity: f64,
    use_match_equity: bool,
}

impl Cubeless {
    fn new(e: &SearchEquity, match_equity: Option<f64>) -> Self {
        let q = &e.equity;
        Self {
            equity: q.equity,
            wins: q.win,
            gammon: q.gammon,
            backgammon: q.backgammon,
            opp_wins: q.lose,
            opp_gammon: q.gammon_lost,
            opp_backgammon: q.backgammon_lost,
            std_dev: e.std_dev,
            match_equity: match_equity.unwrap_or(-999.0),
            use_match_equity: match_equity.is_some(),
        }
    }

    /// `switchView()` on a clone.
    fn switched(&self) -> Self {
        Self {
            equity: -self.equity,
            wins: self.opp_wins,
            gammon: self.opp_gammon,
            backgammon: self.opp_backgammon,
            opp_wins: self.wins,
            opp_gammon: self.gammon,
            opp_backgammon: self.backgammon,
            std_dev: self.std_dev,
            match_equity: if self.use_match_equity {
                1.0 - self.match_equity
            } else {
                self.match_equity
            },
            use_match_equity: self.use_match_equity,
        }
    }

    /// `getEffectiveEquity(true)`.
    fn effective(&self) -> f64 {
        if self.use_match_equity {
            self.match_equity
        } else {
            self.equity
        }
    }

    /// `q.a(Equity)` / `q.b(Equity)`: points per win, 1 without wins.
    fn average_win(w: f64, g: f64, bg: f64) -> f64 {
        if w == 0.0 { 1.0 } else { (w + g + bg) / w }
    }

    /// `getGammonRate(true)`, `getBGammonRate(true)` and the opponent's:
    /// `(p, r, q, s)` of `g.a(Equity)`.
    fn rates(&self) -> (f64, f64, f64, f64) {
        let rate = |n: f64, w: f64| if w > 0.0 { n / w } else { 0.0 };
        (
            rate(self.gammon - self.backgammon, self.wins),
            rate(self.backgammon, self.wins),
            rate(self.opp_gammon - self.opp_backgammon, self.opp_wins),
            rate(self.opp_backgammon, self.opp_wins),
        )
    }
}

// ------------------------------------------------------------- money play

/// `bgblitz.cube.q` / `r` after `a(Equity, x, ..., jacoby)`.
struct MoneyModel {
    asymmetric: bool,
    /// Points per win: mine, the opponent's.
    b: f64,
    c: f64,
    /// Cube life: mine, the opponent's.
    d: f64,
    e: f64,
    jacoby: bool,
    low: f64,
    cash: f64,
    too_good: f64,
}

impl MoneyModel {
    /// `q.a`: cash point.
    fn q_cash(b: f64, c: f64, x: f64) -> f64 {
        (c + 0.5 + 0.5 * x) / (b + c + 0.5 * x)
    }

    /// `q.b`: too-good point.
    fn q_too_good(b: f64, c: f64, x: f64) -> f64 {
        (c + 1.0) / (b + c + 0.5 * x)
    }

    /// `q.c`: low point.
    fn q_low(b: f64, c: f64, x: f64) -> f64 {
        (c - 0.5) / (b + c + 0.5 * x)
    }

    fn new(e: &Cubeless, params: &CubeParams, x: f64, jacoby: bool) -> Self {
        let b = Cubeless::average_win(e.wins, e.gammon, e.backgammon);
        let c = Cubeless::average_win(e.opp_wins, e.opp_gammon, e.opp_backgammon);
        let (d, opp) = if params.asymmetric {
            (x, x * params.opponent_factor)
        } else {
            (x, x)
        };
        Self {
            asymmetric: params.asymmetric,
            b,
            c,
            d,
            e: opp,
            jacoby,
            low: Self::q_low(b, c, d),
            cash: Self::q_cash(b, c, opp),
            too_good: Self::q_too_good(b, c, d),
        }
    }

    /// `a(double)`: no double, centred cube.
    fn no_double_centred(&self, p: f64) -> f64 {
        let (b, c, d, e) = (self.b, self.c, self.d, self.e);
        if p < self.low {
            let v = lerp(0.0, -c, self.low, self.no_double_centred(self.low), p);
            if self.jacoby { jmax(-1.0, v) } else { v }
        } else if p > self.cash {
            let v = lerp(self.cash, self.no_double_centred(self.cash), 1.0, b, p);
            if self.jacoby { jmin(1.0, v) } else { v }
        } else if self.asymmetric {
            let m3 = (b + c + 0.5 * e) / (b + c + 0.5 * d);
            (2.0 * p * (b + c + 0.5 * e) - m3 * (c + 1.0) - (c + 0.5 * e - 1.0))
                / (m3 * (c + 1.0) - (c + 0.5 * e - 1.0))
        } else {
            let v = p * (b + c + 0.5 * d) - c - 0.25 * d;
            4.0 / (4.0 - d) * v
        }
    }

    /// `b(double)`: no double, owning the cube (twice the value).
    fn no_double_owned(&self, p: f64) -> f64 {
        let (b, c, d) = (self.b, self.c, self.d);
        if p > self.cash {
            let at_cash = self.cash * (b + c + 0.5 * d) - c;
            lerp(self.cash, 2.0 * at_cash, 1.0, 2.0 * b, p)
        } else {
            2.0 * (p * (b + c + 0.5 * d) - c)
        }
    }

    /// `c(double)`: double, take.
    fn double_take(&self, p: f64) -> f64 {
        let (b, c, d, e) = (self.b, self.c, self.d, self.e);
        if p > self.low {
            2.0 * (p * (b + c + 0.5 * e) - c - 0.5 * e)
        } else {
            let at_low = self.low * (b + c + 0.5 * d) - c - 0.5 * d;
            lerp(0.0, 2.0 * -c, self.low, 2.0 * at_low, p)
        }
    }
}

/// `JCube.a(Board, Equity, x, cube)`: the decision of the side on roll that
/// may double. `opp_has_access`: the opponent could double later.
fn money_jcube(
    params: &CubeParams,
    race: f64,
    e: &Cubeless,
    cube: i32,
    jacoby: bool,
    opp_has_access: bool,
) -> Raw {
    let mut cd = Raw::NEW;
    let x = params.cube_life(race, e, false);
    let m = MoneyModel::new(e, params, x, jacoby);
    let w = e.wins;
    let l = 1.0 - w;
    let take_point = 1.0 - m.cash;
    cd.cubeless = e.equity;
    if cube == 1 {
        cd.no_double = m.no_double_centred(w);
        cd.double_take = m.double_take(w);
        cd.double_pass = 1.0;
        if cd.double_take > cd.no_double {
            cd.action = CubeAction::Double;
            if cd.no_double > 1.0 && e.gammon > 5.0e-4 && m.too_good <= w && !jacoby {
                cd.action = CubeAction::TooGood;
            }
        }
        if (cd.double_take - cd.no_double).abs() < 0.06
            || (cd.no_double - cd.double_pass).abs() < 0.06
        {
            cd.close = true;
        }
    } else {
        cd.no_double = m.no_double_owned(w) / 2.0;
        cd.double_take = m.double_take(w);
        cd.double_pass = 1.0;
        if cd.double_take > cd.no_double {
            cd.action = CubeAction::Redouble;
            if cd.no_double > 1.0 && m.too_good <= w && e.gammon > 5.0e-4 {
                cd.action = CubeAction::TooGood;
            }
        }
        if (cd.double_take - cd.no_double).abs() < 0.06 || (cd.double_take - 1.0).abs() < 0.06 {
            cd.close = true;
        }
    }
    cd.response = if l >= take_point {
        CubeResponse::Take
    } else {
        CubeResponse::Pass
    };
    if (l - take_point).abs() < 0.06 {
        cd.close = true;
    }
    cd.cubeful = if cd.is_double() {
        if cd.is_take() {
            cd.double_take
        } else {
            cd.double_pass
        }
    } else if w < m.low && opp_has_access {
        jmin(-1.0, cd.no_double)
    } else {
        cd.no_double
    };
    cd
}

/// `TachiAIPosEvaluator.a(Board, Equity, x, jacoby)`.
fn money_decision(
    params: &CubeParams,
    race: f64,
    e: &Cubeless,
    x: Side,
    cube: CubeState,
    jacoby: bool,
) -> Raw {
    if cube.accessible_to(x) {
        money_jcube(
            params,
            race,
            e,
            cube.value,
            jacoby,
            cube.has_access(x.opponent()),
        )
    } else {
        let mut cd = money_jcube(
            params,
            race,
            &e.switched(),
            cube.value,
            jacoby,
            cube.has_access(x),
        );
        cd.cubeless = -cd.cubeless;
        cd.cubeful = -cd.cubeful;
        cd
    }
}

// ------------------------------------------------------------- match play

/// A match equity table as the cube code reads it (`bgblitz.cube.v`): the
/// match winning chance of the side `away` points away against `away_opp`.
/// Only called with both at least 1.
pub trait Met {
    /// `v.b(ax, ay)`: before and in the Crawford game.
    fn pre_crawford(&self, away: i32, away_opp: i32) -> f64;
    /// `v.a(ax, ay)` with one side 1 away: after the Crawford game.
    fn post_crawford(&self, away: i32, away_opp: i32) -> f64;
}

/// BGBlitz's `IllegalArgumentException` from the table lookups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetError(&'static str);

impl fmt::Display for MetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for MetError {}

type R = Result<f64, MetError>;

/// `v.b(int, int)` with BGBlitz's edge handling.
fn pre<M: Met + ?Sized>(met: &M, ax: i32, ay: i32) -> R {
    match (ax <= 0, ay <= 0) {
        (true, true) => Err(MetError("get x,y both <= 0")),
        (true, false) => Ok(1.0),
        (false, true) => Ok(0.0),
        (false, false) => Ok(met.pre_crawford(ax, ay)),
    }
}

/// `v.a(int, int)` with BGBlitz's edge handling.
fn post<M: Met + ?Sized>(met: &M, ax: i32, ay: i32) -> R {
    match (ax <= 0, ay <= 0) {
        (true, true) => Err(MetError("getPC x,y both <= 0")),
        (true, false) => Ok(1.0),
        (false, true) => Ok(0.0),
        (false, false) if ax != 1 && ay != 1 => Err(MetError("getPC x,y both != 1")),
        (false, false) => Ok(met.post_crawford(ax, ay)),
    }
}

/// `v.a(c, ax, ay, Equity)` (pre-Crawford table) / `v.b(...)`
/// (post-Crawford): cubeless match equity with stake `c`.
fn stake(t: impl Fn(i32, i32) -> R, c: i32, ax: i32, ay: i32, e: &Cubeless) -> R {
    let mut s = t(ax - c, ay)? * (e.wins - e.gammon);
    s += t(ax - 2 * c, ay)? * (e.gammon - e.backgammon);
    s += t(ax - 3 * c, ay)? * e.backgammon;
    s += t(ax, ay - c)? * (e.opp_wins - e.opp_gammon);
    s += t(ax, ay - 2 * c)? * (e.opp_gammon - e.opp_backgammon);
    s += t(ax, ay - 3 * c)? * e.opp_backgammon;
    Ok(s)
}

fn stake_pre<M: Met + ?Sized>(met: &M, c: i32, ax: i32, ay: i32, e: &Cubeless) -> R {
    stake(|a, b| pre(met, a, b), c, ax, ay, e)
}

fn stake_post<M: Met + ?Sized>(met: &M, c: i32, ax: i32, ay: i32, e: &Cubeless) -> R {
    stake(|a, b| post(met, a, b), c, ax, ay, e)
}

/// The take-point helpers `bgblitz.cube.g` (pre-Crawford table) and `h`
/// (post-Crawford table) share.
struct Points<'a, M: Met + ?Sized> {
    met: &'a M,
    post: bool,
}

impl<M: Met + ?Sized> Points<'_, M> {
    fn t(&self, a: i32, b: i32) -> R {
        if self.post {
            post(self.met, a, b)
        } else {
            pre(self.met, a, b)
        }
    }

    /// `a(a, b, c, g, bg)`: match equity after a win with stake `c`.
    fn win(&self, a: i32, b: i32, c: i32, g: f64, bg: f64) -> R {
        let mut m = (1.0 - g - bg) * self.t(a - c, b)?;
        m += g * self.t(a - 2 * c, b)?;
        m += bg * self.t(a - 3 * c, b)?;
        Ok(m)
    }

    /// The private `b(a, b, c, g, bg)`.
    fn win2(&self, a: i32, b: i32, c: i32, g: f64, bg: f64) -> R {
        self.win(a, b, 2 * c, g, bg)
    }

    /// `g.e`: the dead-cube take point.
    fn take_point(&self, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        let (p, r, q, s) = e.rates();
        let m5 = self.win2(a, b, c, q, s)?;
        let m7 = self.win2(b, a, c, p, r)?;
        let m9 = 1.0 - m7;
        let m11 = self.t(a, b - c)?;
        Ok((m11 - m9) / (m5 - m9))
    }

    /// `g.c`: the take point with the recursive live-cube correction.
    fn live_take_point(&self, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        let t = self.take_point(e, a, b, c)?;
        if t < 1.0e-5 || a <= 2 * c {
            return Ok(t);
        }
        let (p, r, _, _) = e.rates();
        let m7 = self.t(b - c, a)?;
        let m9 = self.t(b, a - 2 * c)?;
        let m11 = self.win2(b, a, c, p, r)?;
        let m13 = (m7 - m11) / (m9 - m11);
        Ok(m13 * (1.0 - self.live_take_point(&e.switched(), b, a, 2 * c)?))
    }

    /// `g.d`.
    fn dead_take_point(&self, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        let (p, r, q, s) = e.rates();
        let m5 = self.t(a, b - c)?;
        let m7 = self.take_point(e, a, b, c)?;
        let m9 = self.win2(a, b, 2 * c, q, s)?;
        let m11 = self.win2(b, a, 2 * c, p, r)?;
        let m13 = 1.0 - m11;
        let m15 = (m5 - m13) / (m9 - m13);
        Ok(if m15 < m7 { m15 } else { m7 })
    }
}

/// `bgblitz.cube.g` after `a(cube, ax, ay, x, Equity)`: the fields the
/// equity curves read.
struct PreCrawford<'a, M: Met + ?Sized> {
    j: Points<'a, M>,
    ax: i32,
    ay: i32,
    cube: i32,
    life: f64,
    cubeless: f64,
    e: Cubeless,
    switched: Cubeless,
    z: f64,
    cash: f64,
}

impl<'a, M: Met + ?Sized> PreCrawford<'a, M> {
    /// `g.a(E, a, b, c)`.
    fn a4(j: &Points<'a, M>, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        Ok(1.0 - j.live_take_point(e, b, a, c)?)
    }

    /// `g.b(E, a, b, c)`.
    fn b4(j: &Points<'a, M>, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        Ok(1.0 - j.dead_take_point(e, b, a, c)?)
    }

    /// `g.f(E, a, b, c)`: cash point from the cube 2c and 4c estimates.
    fn f4(j: &Points<'a, M>, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        let (p, r, q, s) = e.rates();
        let m5 = j.win(a, b, 2 * c, p, r)?;
        let m9 = 1.0 - j.win(b, a, 2 * c, q, s)?;
        let m11 = j.win(a, b, 4 * c, p, r)?;
        let m15 = 1.0 - j.win(b, a, 4 * c, q, s)?;
        let m17 = j.win(a, b, c, p, r)?;
        let m21 = 1.0 - j.win(b, a, c, q, s)?;
        let m23 = m21 - m9;
        let m25 = m5 - m17;
        let m27 = m23 / (m23 + m25);
        let m29 = m21 - m15;
        let m31 = m11 - m17;
        let m33 = m29 / (m29 + m31);
        Ok(jmax(m27, m33))
    }

    /// `g.h(E, a, b, c)`.
    fn h4(j: &Points<'a, M>, e: &Cubeless, a: i32, b: i32, c: i32) -> R {
        let (p, r, q, s) = e.rates();
        let m5 = j.win(b, a, c, p, r)?;
        let m9 = 1.0 - j.win(a, b, c, q, s)?;
        let m11 = j.t(b - c, a)?;
        let m13 = m11 - m9;
        let m15 = m5 - m11;
        Ok(m13 / (m13 + m15))
    }

    /// `g.a(cube, ax, ay, x, E)`. BGBlitz also computes points that reach
    /// no output (`x`, `y`, `t`, `u`, `v`, `w`); they are kept, in order,
    /// because a table error in them still aborts the decision.
    fn new(
        met: &'a M,
        cube: i32,
        ax: i32,
        ay: i32,
        life: f64,
        e: &Cubeless,
    ) -> Result<Self, MetError> {
        let j = Points { met, post: false };
        let cubeless = stake_pre(met, cube, ax, ay, e)?;
        let switched = e.switched();
        j.dead_take_point(&switched, ax, ay, cube)?;
        Self::b4(&j, e, ax, ay, cube)?;
        let z = j.live_take_point(&switched, ax, ay, cube)?;
        let cash = Self::a4(&j, e, ax, ay, cube)?;
        // v = b5(E, ay, ax), w = a5(E, ax, ay).
        Self::h4(&j, e, ay, ax, cube)?;
        Self::a4(&j, e, ax, ay, cube)?;
        Self::f4(&j, e, ax, ay, cube)?;
        Self::a4(&j, e, ax, ay, cube)?;
        Ok(Self {
            j,
            ax,
            ay,
            cube,
            life,
            cubeless,
            e: *e,
            switched,
            z,
            cash,
        })
    }

    /// `g.f()`: no double, centred cube.
    fn no_double_centred(&self) -> R {
        let (j, m, n, f) = (&self.j, self.ax, self.ay, self.cube);
        let p0 = self.e.wins;
        let (p, r, q, s) = self.e.rates();
        let m3 = 1.0 - j.win(n, m, f, q, s)?;
        let m5 = j.t(m, n - f)?;
        let m7 = j.t(m - f, n)?;
        let m9 = j.win(m, n, f, p, r)?;
        let v = if p0 < self.z {
            lerp(0.0, m3, self.z, m5, p0)
        } else if p0 > self.cash {
            lerp(self.cash, m7, 1.0, m9, p0)
        } else {
            lerp(self.z, m5, self.cash, m7, p0)
        };
        Ok(self.life * v + (1.0 - self.life) * self.cubeless)
    }

    /// `g.g()`: no double, owning the cube.
    fn no_double_owned(&self) -> R {
        let (j, m, n, f) = (&self.j, self.ax, self.ay, self.cube);
        let p0 = self.e.wins;
        let (p, r, q, s) = self.e.rates();
        let m5 = 1.0 - j.win(n, m, f, q, s)?;
        let m7 = j.t(m - f, n)?;
        let m9 = j.win(m, n, f, p, r)?;
        let v = if p0 > self.cash {
            lerp(self.cash, m7, 1.0, m9, p0)
        } else if self.cash <= 0.0 {
            m7
        } else {
            lerp(0.0, m5, self.cash, m7, p0)
        };
        Ok(self.life * v + (1.0 - self.life) * self.cubeless)
    }

    /// `g.h()`: double, take.
    fn double_take(&self) -> R {
        let (j, m, n) = (&self.j, self.ax, self.ay);
        let f2 = self.cube << 1;
        let p0 = self.e.wins;
        let (p, r, q, s) = self.e.rates();
        let m4 = 1.0 - j.win(n, m, f2, q, s)?;
        let m6 = j.t(m, n - f2)?;
        let m8 = j.win(m, n, f2, p, r)?;
        let m12 = stake_pre(j.met, f2, m, n, &self.e)?;
        let m14 = j.live_take_point(&self.switched, m, n, f2)?;
        let v = if p0 > m14 {
            if m14 >= 1.0 {
                m6
            } else {
                lerp(m14, m6, 1.0, m8, p0)
            }
        } else if m14 <= 0.0 {
            m6
        } else {
            lerp(0.0, m4, m14, m6, p0)
        };
        Ok(self.life * v + (1.0 - self.life) * m12)
    }
}

/// `bgblitz.cube.h` (after the Crawford game) after its constructor.
struct PostCrawford<'a, M: Met + ?Sized> {
    j: Points<'a, M>,
    ax: i32,
    ay: i32,
    cube: i32,
    life: f64,
    cubeless: f64,
    wins: f64,
    rates: (f64, f64, f64, f64),
    z: f64,
    cash: f64,
}

impl<'a, M: Met + ?Sized> PostCrawford<'a, M> {
    /// `new h(ax, ay, cube, Equity)`: cube life 0.95 when the longer match
    /// side is an odd number away, else 0.85.
    fn new(met: &'a M, ax: i32, ay: i32, cube: i32, e: &Cubeless) -> Result<Self, MetError> {
        let life = if (ax.max(ay) & 1) > 0 { 0.95 } else { 0.85 };
        let j = Points { met, post: true };
        let cubeless = stake_post(met, cube, ax, ay, e)?;
        let switched = e.switched();
        post(met, ax - cube, ay)?;
        j.dead_take_point(&switched, ax, ay, cube)?;
        j.dead_take_point(e, 1, ax, 1)?;
        let z = j.live_take_point(&switched, ax, ay, cube)?;
        let cash = 1.0 - j.live_take_point(e, 1, ax, 1)?;
        // Fields v and w, unused by JCube; evaluated for their MET errors.
        let (p, r, q, s) = e.rates();
        j.win(ax, 1, 1, p, r)?;
        j.win(1, ax, 1, q, s)?;
        j.t(ax - 1, 1)?;
        j.live_take_point(e, 1, ax, 1)?;
        for k in [2, 4, 1] {
            j.win(ax, 1, k * cube, p, r)?;
            j.win(1, ax, k * cube, q, s)?;
        }
        j.live_take_point(e, 1, ax, 1)?;
        Ok(Self {
            j,
            ax,
            ay,
            cube,
            life,
            cubeless,
            wins: e.wins,
            rates: e.rates(),
            z,
            cash,
        })
    }

    /// `h.c()`: no double.
    fn no_double(&self) -> R {
        let (j, m, n, f) = (&self.j, self.ax, self.ay, self.cube);
        let p0 = self.wins;
        let (p, r, q, s) = self.rates;
        j.win(n, m, f, q, s)?;
        let m5 = j.t(m, n - f)?;
        let m7 = j.t(m - f, n)?;
        let m9 = j.win(m, n, f, p, r)?;
        let v = if p0 > self.cash {
            lerp(self.cash, m7, 1.0, m9, p0)
        } else {
            lerp(self.z, m5, self.cash, m7, p0)
        };
        Ok(self.life * v + (1.0 - self.life) * self.cubeless)
    }
}

/// `new EMG(ax, ay, met, cube).a(me)`: match equity as money-like equity.
fn emg<M: Met + ?Sized>(
    met: &M,
    ax: i32,
    ay: i32,
    cube: i32,
) -> Result<impl Fn(f64) -> f64, MetError> {
    let (b, c) = if ax == 1 || ay == 1 {
        if ax == 1 {
            (1.0, post(met, 1, ay - cube)?)
        } else {
            (post(met, ax - cube, 1)?, 0.0)
        }
    } else {
        (pre(met, ax - cube, ay)?, pre(met, ax, ay - cube)?)
    };
    Ok(move |me: f64| (2.0 * me - b - c) / (b - c))
}

/// Where the match stands with respect to the Crawford rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    PreCrawford,
    Crawford,
    PostCrawford,
}

struct MatchCube<'a, M: Met + ?Sized> {
    params: CubeParams,
    met: &'a M,
}

impl<M: Met + ?Sized> MatchCube<'_, M> {
    /// The private `JCube.a(Equity, ax, cube, v)`: after Crawford, the
    /// trailer `ax` away doubles the 1-away leader.
    fn trailer(&self, e: &Cubeless, ax: i32, cube: i32) -> Result<Raw, MetError> {
        let mut cd = Raw::NEW;
        if cube >= ax {
            return Ok(cd);
        }
        if ax > 1 {
            let gain = stake_post(self.met, cube * 2, ax, 1, e)? - post(self.met, ax - cube, 1)?;
            cd.response = if gain > 0.0 {
                CubeResponse::Pass
            } else {
                CubeResponse::Take
            };
            cd.action = if cube == 1 {
                CubeAction::Double
            } else {
                CubeAction::Redouble
            };
            if cd.response == CubeResponse::Pass {
                let m8 = post(self.met, ax - 1, 1)?;
                let m10 = post(self.met, ax - 2, 1)?;
                let m12 = post(self.met, ax - 3, 1)?;
                let single = e.wins - e.gammon;
                let gammon = e.gammon - e.backgammon;
                if m8 * single + m10 * gammon + m12 * e.backgammon > m8 {
                    cd.action = CubeAction::TooGood;
                }
            }
        }
        Ok(cd)
    }

    /// The private `JCube.a(Equity, ax, ay, cube, GameState)`: the Crawford
    /// game and after it.
    fn crawford(
        &self,
        e: &Cubeless,
        ax: i32,
        ay: i32,
        cube: i32,
        gs: GameState,
    ) -> Result<Raw, MetError> {
        let met = self.met;
        if gs == GameState::Crawford || (ax == 1 && cube >= 2) {
            let mut cd = Raw::NEW;
            cd.cubeful = e.effective();
            cd.cubeless = e.effective();
            if gs == GameState::Crawford {
                cd.double_pass = UNSET;
                cd.no_double = UNSET;
                cd.double_take = UNSET;
            } else {
                cd.double_pass = 1.0;
                cd.no_double = e.effective();
                cd.double_take = stake_post(met, cube * 4, ax, ay, e)?;
            }
            return Ok(cd);
        }
        let h = PostCrawford::new(met, ax, ay, cube, e)?;
        let mut cd = self.trailer(e, ax, cube)?;
        cd.cubeless = e.effective();
        if cube >= 2 || (ax == 1 && ay == 1) {
            cd.cubeful = cd.cubeless;
        } else if ax == 1 {
            let theirs = self.trailer(&e.switched(), ay, cube)?;
            cd.cubeful = if theirs.is_double() && !theirs.is_take() {
                post(met, ax, ay - cube)?
            } else {
                let stake = if theirs.is_double() { 2 } else { 1 };
                stake_post(met, cube * stake, ax, ay, e)?
            };
        } else if !cd.is_double() {
            cd.cubeful = stake_post(met, cube, ax, ay, e)?;
            cd.no_double = h.no_double()?;
            cd.double_take = stake_post(met, cube * 2, ax, ay, e)?;
            cd.double_pass = post(met, ax - cube, 1)?;
        } else if cd.is_take() {
            let take = stake_post(met, cube * 2, ax, ay, e)?;
            cd.cubeful = take;
            cd.no_double = h.no_double()?;
            cd.double_take = take;
            cd.double_pass = post(met, ax - cube, 1)?;
        } else {
            cd.cubeful = post(met, ax - cube, ay)?;
            cd.no_double = h.no_double()?;
            cd.double_take = stake_post(met, cube * 2, ax, ay, e)?;
            cd.double_pass = post(met, ax - cube, 1)?;
        }
        Ok(cd)
    }

    /// The private `JCube.b(...)`: would the opponent, having taken,
    /// redouble at once? (A JCube without this check of its own.)
    fn opponent_redoubles(
        &self,
        race: f64,
        e: &Cubeless,
        ax: i32,
        ay: i32,
        cube: i32,
        gs: GameState,
    ) -> Result<bool, MetError> {
        Ok(self
            .jcube(race, &e.switched(), ay, ax, cube * 2, gs, false)?
            .is_double())
    }

    /// `JCube.a(Board, Equity, ax, ay, cube, GameState)`.
    #[allow(clippy::too_many_arguments)]
    fn jcube(
        &self,
        race: f64,
        e: &Cubeless,
        ax: i32,
        ay: i32,
        cube: i32,
        gs: GameState,
        recurse: bool,
    ) -> Result<Raw, MetError> {
        let met = self.met;
        let life = self.params.cube_life(race, e, true);
        if gs != GameState::PreCrawford {
            return self.crawford(e, ax, ay, cube, gs);
        }
        if cube >= ax {
            // Dead cube.
            let mut cd = Raw::NEW;
            cd.cubeful = e.effective();
            cd.cubeless = e.effective();
            return Ok(cd);
        }
        let c2 = cube << 1;
        let live = life > 0.0 && c2 <= ay;
        let g = PreCrawford::new(met, cube, ax, ay, life, e)?;
        let mut cd = Raw::NEW;
        cd.cubeless = e.match_equity;
        if cube == 1 {
            cd.no_double = g.no_double_centred()?;
            cd.double_take = if ax <= c2 && live {
                stake_pre(met, cube << 2, ax, ay, e)?
            } else {
                g.double_take()?
            };
            cd.double_pass = pre(met, ax - cube, ay)?;
            if cd.double_take > cd.no_double {
                cd.action = CubeAction::Double;
            }
        } else {
            cd.no_double = g.no_double_owned()?;
            cd.double_take = if live
                && (ax <= c2 || (recurse && self.opponent_redoubles(race, e, ax, ay, cube, gs)?))
            {
                stake_pre(met, cube << 2, ax, ay, e)?
            } else {
                g.double_take()?
            };
            cd.double_pass = pre(met, ax - cube, ay)?;
            if cd.double_take > cd.no_double {
                cd.action = CubeAction::Redouble;
            }
        }
        if cd.no_double > cd.double_pass && e.gammon > 5.0e-4 {
            cd.action = CubeAction::TooGood;
        }
        cd.response = if cd.double_pass > cd.double_take {
            CubeResponse::Take
        } else {
            CubeResponse::Pass
        };
        let emg = emg(met, ax, ay, cube)?;
        if (emg(cd.double_take) - emg(cd.no_double)).abs() < 0.06
            || (emg(cd.no_double) - emg(cd.double_pass)).abs() < 0.06
            || (emg(cd.double_pass) - emg(cd.double_take)).abs() < 0.06
        {
            cd.close = true;
        }
        if ay <= cube && cd.action != CubeAction::TooGood {
            cd.action = if cube == 1 {
                CubeAction::Double
            } else {
                CubeAction::Redouble
            };
        }
        cd.cubeful = if cd.is_double() {
            if cd.is_take() {
                cd.double_take
            } else {
                cd.double_pass
            }
        } else {
            cd.no_double
        };
        Ok(cd)
    }
}

// ------------------------------------------------------------- the API

/// The score of a match from the side on roll's view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchScore {
    /// Points the side on roll still needs.
    pub away: i32,
    /// Points its opponent still needs.
    pub away_opp: i32,
    pub state: GameState,
}

impl crate::Evaluator {
    /// The cube model (default: [`CubeParams::ASYMMETRIC`], as in the BGBlitz
    /// app).
    pub fn set_cube_params(&mut self, params: CubeParams) {
        self.cube_params = params;
    }

    /// `JCube.a(Board)`: 1, or less when both sides are bearing off and one
    /// needs fewer than 4 rolls. Without Bebop, 1.
    fn race_factor(&self, board: &Board) -> f64 {
        let Some(bebop) = &self.bebop else {
            return 1.0;
        };
        let white = bebop.expected_rolls(board, 1);
        let black = bebop.expected_rolls(board, -1);
        if black >= 4.0 && white >= 4.0 {
            return 1.0;
        }
        let v = 1.0 / (4.0 - 1.0) * (jmin(black, white) - 1.0);
        jmin(1.0, jmax(0.0, v))
    }

    /// The money cube decision for `on_roll` before its roll, from
    /// `equity`: `on_roll`'s view of the position (an
    /// [`Evaluator::evaluate_ply`](crate::Evaluator::evaluate_ply) result).
    /// The equities are per cube value, from `on_roll`'s view, except that
    /// when the opponent owns the cube BGBlitz reports the opponent's
    /// redouble decision and turns only `cubeless` and `cubeful`.
    pub fn money_cube_decision(
        &self,
        board: &Board,
        on_roll: Side,
        equity: &SearchEquity,
        cube: CubeState,
        jacoby: bool,
    ) -> CubeDecision {
        let e = Cubeless::new(equity, None);
        money_decision(
            &self.cube_params,
            self.race_factor(board),
            &e,
            on_roll,
            cube,
            jacoby,
        )
        .public()
    }

    /// The match cube decision for `on_roll` before its roll. `equity` is
    /// `on_roll`'s view of the position from the match-play search and
    /// `match_equity` its cubeless match winning chance. Every value is from
    /// `on_roll`'s view.
    #[allow(clippy::too_many_arguments)]
    pub fn match_cube_decision(
        &self,
        board: &Board,
        on_roll: Side,
        equity: &SearchEquity,
        match_equity: f64,
        met: &(impl Met + ?Sized),
        score: MatchScore,
        cube: CubeState,
    ) -> Result<CubeDecision, MetError> {
        let e = Cubeless::new(equity, Some(match_equity));
        let race = self.race_factor(board);
        let jcube = MatchCube {
            params: self.cube_params,
            met,
        };
        if cube.accessible_to(on_roll) {
            jcube.jcube(
                race,
                &e,
                score.away,
                score.away_opp,
                cube.value,
                score.state,
                true,
            )
        } else {
            let mut cd = jcube.jcube(
                race,
                &e.switched(),
                score.away_opp,
                score.away,
                cube.value,
                score.state,
                true,
            )?;
            cd.flip_match();
            Ok(cd)
        }
        .map(Raw::public)
    }
}
