//! The network inputs: `bgblitz.bot.tachiai.i.c(boolean)` followed by
//! `TachiAI_nf.c(boolean)`, transcribed so that every input matches BGBlitz
//! bit for bit.
//!
//! Integers accumulate as in the bytecode and become a double only at the
//! end, followed by a single division by the constant BGBlitz uses. Those
//! constants are kept as written (`16.3333`, not 49/3), and so are the
//! quirks the oracle confirmed.
//!
//! Layout, with the side on roll first:
//! * 0..=95 and 108..=203: points 1..24 of the side on roll and of its
//!   opponent, four units each: `n >= 1`, `n >= 2`, `n >= 3`, `(n - 3) / 3`.
//! * 96..=99 and 204..=207: the bar, same units.
//! * 100..=107 and 208..=215: borne-off checkers, one unit per two checkers
//!   (0.5 for an odd last one).
//! * 216.. : hand-made features, 10 for the race net and 47 for the others.

use std::sync::OnceLock;

use crate::board::{Board, color};
use crate::fdlibm;
use crate::java_sin;
use crate::net::NetKind;

/// The 21 rolls (`K[i] <= L[i]`) and their weights out of 36.
const K: [i32; 21] = [
    1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 6,
];
const L: [i32; 21] = [
    1, 2, 3, 4, 5, 6, 2, 3, 4, 5, 6, 3, 4, 5, 6, 4, 5, 6, 5, 6, 6,
];
const M: [i32; 21] = [
    1, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 1, 2, 2, 2, 1, 2, 2, 1, 2, 1,
];

/// `i.N`: the rolls that can travel `d` pips, by distance.
const N: [&[usize]; 25] = [
    &[],
    &[0, 1, 2, 3, 4, 5],
    &[0, 1, 6, 7, 8, 9, 10],
    &[0, 1, 2, 7, 11, 12, 13, 14],
    &[0, 2, 3, 6, 8, 12, 15, 16, 17],
    &[3, 4, 7, 9, 13, 16, 18, 19],
    &[4, 5, 6, 8, 10, 11, 14, 17, 19, 20],
    &[5, 9, 12],
    &[6, 10, 13, 15],
    &[11, 14, 16],
    &[17, 18],
    &[19],
    &[11, 15, 20],
    &[],
    &[],
    &[18],
    &[15],
    &[],
    &[20],
    &[],
    &[18],
    &[],
    &[],
    &[],
    &[20],
];

/// Divisors returned by `TachiAI_nf`'s getters and literals in `i`.
const OUTSIDE_DIV: f64 = 77.0;
const RACE_CROSSOVERS_DIV: f64 = 10.0;
const RACE_OUTSIDE_DIV: f64 = 8.0;
const PIP_DIV: f64 = 16.3333;
const CONTACT_DIV: f64 = 541.0;
const SHOT_DIV: f64 = 293.99999997599997;
const BEAROFF_DIV: f64 = 8.166666666;

/// Number of inputs (without the bias unit) of each network.
pub(crate) const fn input_count(kind: NetKind) -> usize {
    match kind {
        NetKind::Race => 226,
        _ => 263,
    }
}

/// `fbut.math.c`: a 1001-knot piecewise-linear normal CDF on [-5, 5].
pub(crate) struct CdfTable {
    x: [f64; 1001],
    knots: [f64; 1001],
    slope: [f64; 1001],
    intercept: [f64; 1001],
}

const CDF_LOW: f64 = -5.0;
const CDF_HIGH: f64 = 5.0;
const CDF_STEP: f64 = 10.0 / 1000.0;
const CDF_SCALE: f64 = 1.0 / CDF_STEP;

impl CdfTable {
    fn build() -> Self {
        let mut x = [0.0; 1001];
        let mut knots = [0.0; 1001];
        let mut slope = [0.0; 1001];
        let mut intercept = [0.0; 1001];
        x[0] = CDF_LOW;
        knots[0] = normal_cdf(CDF_LOW);
        for i in 1..1001 {
            x[i] = CDF_LOW + i as f64 * CDF_STEP;
            knots[i] = normal_cdf(x[i]);
            slope[i - 1] = (knots[i] - knots[i - 1]) * CDF_SCALE;
            intercept[i - 1] = knots[i - 1] - slope[i - 1] * x[i - 1];
        }
        Self {
            x,
            knots,
            slope,
            intercept,
        }
    }

    pub(crate) fn get() -> &'static Self {
        static TABLE: OnceLock<CdfTable> = OnceLock::new();
        TABLE.get_or_init(Self::build)
    }

    /// `fbut.math.c.a(double)`. At exactly 5.0 the index reaches the last
    /// knot, whose slope and intercept are 0: BGBlitz returns 0 there.
    pub(crate) fn eval(&self, x: f64) -> f64 {
        if x < CDF_LOW {
            return self.knots[0];
        }
        if x > CDF_HIGH {
            return self.knots[1000];
        }
        let i = ((x - CDF_LOW) * CDF_SCALE) as usize;
        x * self.slope[i] + self.intercept[i]
    }

    /// Knots, values, slopes and intercepts, as `fbut.math.c` holds them
    /// in its fields `c`, `d`, `e` and `f`.
    pub(crate) fn arrays(&self) -> [&[f64]; 4] {
        [&self.x, &self.knots, &self.slope, &self.intercept]
    }
}

/// `fbut.math.f.a(double)`: a series approximation of the normal CDF.
fn normal_cdf(x: f64) -> f64 {
    if x < -7.0 {
        return 0.0;
    }
    if x > 7.0 {
        return 1.0;
    }
    let negative = x < 0.0;
    let x = x.abs();
    let mut sum = 0.0;
    let y = 2.0f64.sqrt() / 3.0 * x;
    let mut k: f64 = 0.5;
    for _ in 0..12 {
        sum += fdlibm::exp(-k * k / 9.0) * java_sin::sin(k * y) / k;
        k += 1.0;
    }
    let r = 0.5 - sum / std::f64::consts::PI;
    if negative { r } else { 1.0 - r }
}

/// `bgblitz.cube.v.d(int, int)`: race winning chance from the pip counts.
fn race_win(pips_on_roll: i32, pips_other: i32) -> f64 {
    let x = pips_other as f64;
    let y = (pips_on_roll - 4) as f64;
    let z = (x - y) / (2.0 * (x + y)).sqrt();
    CdfTable::get().eval(z)
}

/// Per-side figures `i.b(boolean)` gathers while it writes the point units.
struct SideStats {
    /// Occupied points ascending (1..=25), with their checker counts.
    pts: [i32; 25],
    cnt: [i32; 25],
    len: usize,
    /// Points 1..6 made with two or more.
    made_home: i32,
    /// Checkers on points 19..=25.
    back: i32,
    pips: i32,
    /// Sum of `(p - 6) * n` over points above 6.
    outside: i32,
    /// Blots on points 1..6.
    home_blots: i32,
    /// Highest occupied point, -1 if none.
    highest: i32,
    /// Lowest point 16..=21 made with two or more, -1 if none (contact only).
    anchor: i32,
}

impl SideStats {
    const fn new() -> Self {
        Self {
            pts: [0; 25],
            cnt: [0; 25],
            len: 0,
            made_home: 0,
            back: 0,
            pips: 0,
            outside: 0,
            home_blots: 0,
            highest: -1,
            anchor: -1,
        }
    }

    fn points(&self) -> impl DoubleEndedIterator<Item = (i32, i32)> + '_ {
        self.pts[..self.len]
            .iter()
            .copied()
            .zip(self.cnt[..self.len].iter().copied())
    }
}

struct Encoder<'a> {
    board: &'a Board,
}

impl Encoder<'_> {
    /// `Board.a(c, p)`.
    fn a(&self, c: i32, p: i32) -> i32 {
        self.board.count(c, p as usize)
    }

    /// `Board.b(c, p)`: `c` may land on point `p` (its own numbering).
    fn open(&self, c: i32, p: i32) -> bool {
        let v = self.board.at(c, p as usize);
        v.abs() <= 1 || color(v) == c
    }

    /// `Board.thorpeCount()`: (White, Black).
    fn thorpe(&self) -> (i32, i32) {
        let b = self.board;
        let (mut pw, mut pb, mut tw, mut tb) = (0, 0, 0, 0);
        for p in 1..=24 {
            let v = b.at(-1, p);
            if v < 0 {
                pb -= v * p as i32;
                tb -= v * 2;
                if p <= 6 {
                    if p == 1 {
                        tb -= v;
                    }
                    tb -= 1;
                }
            }
            let v = b.at(1, p);
            if v > 0 {
                pw += v * p as i32;
                tw += v * 2;
                if p <= 6 {
                    if p == 1 {
                        tw += v;
                    }
                    tw -= 1;
                }
            }
        }
        let v = b.at(-1, 25);
        if v < 0 {
            pb -= v * 25;
        }
        let v = b.at(1, 25);
        if v > 0 {
            pw += v * 25;
        }
        (pw + tw, pb + tb)
    }
}

/// The inputs of network `kind` for the side `on_roll` (`+1` White, `-1`
/// Black), without the trailing bias unit.
pub(crate) fn encode(board: &Board, on_roll: i32, kind: NetKind) -> Vec<f64> {
    let e = Encoder { board };
    let contact = kind != NetKind::Race;
    let (u, v) = (on_roll, -on_roll);
    let mut t = vec![0.0; input_count(kind)];
    let mut su = SideStats::new();
    let mut sv = SideStats::new();

    // i.b(boolean): point and bar units, per-side figures.
    for p in 1..=25 {
        for (c, block) in [(u, 0), (v, 108)] {
            let n = e.a(c, p);
            let base = 4 * (p as usize - 1) + block;
            t[base] = if n >= 1 { 1.0 } else { 0.0 };
            t[base + 1] = if n >= 2 { 1.0 } else { 0.0 };
            t[base + 2] = if n >= 3 { 1.0 } else { 0.0 };
            t[base + 3] = if n >= 4 { (n - 3) as f64 / 3.0 } else { 0.0 };
        }
        for (c, s, flag) in [(u, &mut su, 238), (v, &mut sv, 239)] {
            let n = e.a(c, p);
            if n == 0 {
                continue;
            }
            if n >= 2 && p <= 6 {
                s.made_home += 1;
            } else if p >= 19 {
                s.back += n;
            }
            if contact && n >= 2 && (16..=21).contains(&p) {
                t[flag] = 1.0;
                if s.anchor == -1 {
                    s.anchor = p;
                }
            }
            s.pips += n * p;
            if p > 6 {
                s.outside += (p - 6) * n;
            } else if n == 1 {
                s.home_blots += 1;
            }
            s.highest = p;
            s.pts[s.len] = p;
            s.cnt[s.len] = n;
            s.len += 1;
        }
    }
    for (c, base) in [(u, 100), (v, 208)] {
        let off = e.a(c, 0);
        for i in (0..off).step_by(2) {
            t[base + (i as usize >> 1)] = if off - i == 1 { 0.5 } else { 1.0 };
        }
    }

    // i.ak()
    t[216] = su.outside as f64 / OUTSIDE_DIV;
    t[217] = sv.outside as f64 / OUTSIDE_DIV;
    if su.highest <= 6 {
        t[218] = 1.0;
    }
    if sv.highest <= 6 {
        t[219] = 1.0;
    }

    if contact {
        contact_features(&e, &mut t, u, v, &mut su, &mut sv);
        shots(&e, &mut t, u, v, 232, &su, &sv);
        shots(&e, &mut t, v, u, 235, &sv, &su);
        contact_overlap(&mut t, &su, &sv);
        t[227] = bar_entry(&e, u, v);
        t[228] = bar_entry(&e, v, u);
        primes(&e, &mut t, u, v, &su, &sv);
        // TachiAI_nf.an(), am(), a()
        t[257] = bearoff_misses(&e, u, &su) / BEAROFF_DIV;
        t[258] = bearoff_misses(&e, v, &sv) / BEAROFF_DIV;
        t[259] = spacing(&su);
        t[260] = spacing(&sv);
        t[261] = cover(&e, u, &su, sv.highest);
        t[262] = cover(&e, v, &sv, su.highest);
    } else {
        race_crossovers(&e, &mut t, u, &su, &sv);
        race_gaps(&e, &mut t, u, v, &su, &sv);
    }
    t
}

/// `i.a(boolean)`: anchors, home boards, race and back checkers.
fn contact_features(
    e: &Encoder,
    t: &mut [f64],
    u: i32,
    v: i32,
    su: &mut SideStats,
    sv: &mut SideStats,
) {
    let (mut am, mut an) = (su.anchor, sv.anchor);
    if (am != -1) != (an != -1) {
        if am == -1 {
            am = if su.back > 0 { 25 } else { 13 };
        }
        if an == -1 {
            an = if sv.back > 0 { 25 } else { 13 };
        }
    }
    su.anchor = am;
    sv.anchor = an;
    t[250] = (am - an) as f64 / 2.0;
    let (ae, af) = (su.made_home, sv.made_home);
    t[221] = ae as f64 / 6.0;
    t[222] = 1.0 - (ae * ae) as f64 / 36.0;
    t[223] = ((6 - ae) * (6 - ae)) as f64 / 36.0;
    t[224] = af as f64 / 6.0;
    t[225] = 1.0 - (af * af) as f64 / 36.0;
    t[226] = ((6 - af) * (6 - af)) as f64 / 36.0;
    t[251] = su.home_blots as f64;
    t[252] = sv.home_blots as f64;
    t[229] = (race_win(su.pips, sv.pips) - 0.5) * 2.0;
    t[230] = (sv.pips - su.pips + 4) as f64 / PIP_DIV;
    t[231] = (sv.back - su.back) as f64 / 2.0;
    for (c, side, base) in [(u, &*su, 253), (v, &*sv, 255)] {
        if side.highest <= 6 {
            let mut seen = 0;
            for p in (1..=6).rev() {
                let n = e.a(c, p);
                if n & 1 != 0 {
                    t[base + seen] = 1.0;
                }
                if n != 0 {
                    seen += 1;
                    if seen >= 2 {
                        break;
                    }
                }
            }
        }
    }
}

/// `i.a(int, int, int, h, int, h, int, int)`: how many rolls let `s` hit a
/// blot of `o`, how many hit twice, and the pips gained, into `t[idx..idx+3]`.
fn shots(e: &Encoder, t: &mut [f64], s: i32, o: i32, idx: usize, ss: &SideStats, so: &SideStats) {
    let mut direct = [0i32; 21];
    let mut indirect = [0i32; 21];
    let mut double_hits = [0i32; 21];
    let mut gain = [0i32; 21];
    let mut used = [0i32; 42];
    let bar = e.a(s, 25);
    let made_home = ss.made_home;
    for (q, qn) in so.points() {
        if qn != 1 || q == 25 || (made_home < 3 && q >= 22) {
            continue;
        }
        for (p, pn) in ss.points() {
            if p < 25 - q || (p <= 6 && pn == 2) {
                continue;
            }
            let d = p - (25 - q);
            for &c in N[d as usize] {
                let (d1, d2) = (K[c], L[c]);
                let moves = ((if d1 == d2 { 4 } else { 2 }) - bar).max(0);
                if moves <= 0 {
                    continue;
                }
                if d1 == d || d2 == d {
                    let enters = bar == 0
                        || p == 25
                        || if d1 == d2 {
                            e.a(o, d1) <= 1
                        } else {
                            (d2 == d && e.a(o, d1) <= 1) || (d1 == d && e.a(o, d2) <= 1)
                        };
                    if !enters {
                        continue;
                    }
                    if d1 == d2 {
                        if used[c << 1] >= 4 {
                            continue;
                        }
                        direct[c] += 1;
                        gain[c] += 25 - q;
                        used[c << 1] += 1;
                        continue;
                    }
                    let (u0, u1) = if d1 == d { (0, 1) } else { (1, 0) };
                    if used[(c << 1) + u0] == 0 && (moves == 2 || used[(c << 1) + u1] == 0) {
                        direct[c] += 1;
                        gain[c] += 25 - q;
                        used[(c << 1) + u0] = 1;
                        if moves != 2 {
                            used[(c << 1) + u1] = 1;
                        }
                    }
                    continue;
                }
                if d1 != d2 {
                    if d != d1 + d2 || !(moves >= 2 || (moves == 1 && p == 25)) {
                        continue;
                    }
                    let via1 = e.a(o, 25 - p + d1);
                    let via2 = e.a(o, 25 - p + d2);
                    if via1 <= 1 || via2 <= 1 {
                        if via1 == 1 || via2 == 1 {
                            double_hits[c] += 1;
                            gain[c] += 25 - q - if via1 == 1 { d1 } else { d2 };
                        }
                        indirect[c] += 1;
                        gain[c] += 25 - q;
                    }
                    continue;
                }
                // Doubles hitting with more than one checker move.
                let mut r = d;
                let mut steps = 1;
                let mut hits = 0;
                loop {
                    r -= d1;
                    if r <= 0 {
                        break;
                    }
                    let via = e.a(o, 25 - p + r);
                    if via >= 2 {
                        r = -999;
                        break;
                    }
                    steps += 1;
                    if via == 1 {
                        hits += 1;
                    }
                }
                if r < 0 {
                    continue;
                }
                if bar != 0 && steps > moves && !(moves - steps == -1 && p == 25) {
                    continue;
                }
                indirect[c] += 1;
                gain[c] += 25 - q;
                if hits > 0 {
                    gain[c] += 25 - q - d1 - d2;
                    double_hits[c] += 1;
                }
            }
        }
    }
    let (mut hitting, mut doubled) = (0, 0);
    let mut pips = 0.0;
    for c in 0..21 {
        let w = M[c];
        let (a, b, i) = (direct[c], double_hits[c], indirect[c]);
        if a > 0 || i > 0 {
            hitting += w;
        }
        if b > 0 {
            doubled += w;
        }
        if b == 0 && (a > 1 || (w == 1 && a + i > 1)) {
            doubled += w;
            pips += (gain[c] << 1) as f64 / (a + i) as f64;
        } else if a + i > 0 {
            pips += gain[c] as f64 / (a + i) as f64;
        }
    }
    t[idx] = hitting as f64 / 36.0;
    t[idx + 1] = doubled as f64 / 36.0;
    t[idx + 2] = pips / SHOT_DIV;
}

/// `i.ah()`: how far the two armies overlap.
fn contact_overlap(t: &mut [f64], su: &SideStats, sv: &SideStats) {
    let mut sum = 0;
    for (p, n) in su.points() {
        if p < 25 - sv.highest {
            continue;
        }
        for (q, m) in sv.points() {
            if p >= 25 - q {
                sum += (p - 25 + q) * (n + m);
            }
        }
    }
    t[220] = sum as f64 / CONTACT_DIV;
}

/// `i.a(int, int, int)`: how hard it is for `s` to enter from the bar.
fn bar_entry(e: &Encoder, s: i32, o: i32) -> f64 {
    let n = e.a(s, 25);
    if n == 0 {
        return 0.0;
    }
    let two = n > 1;
    let mut sum = 0;
    for p in 1..=6 {
        if e.a(o, p) > 1 {
            sum += 4 * p;
            for q in p + 1..=6 {
                if e.a(o, q) > 1 {
                    sum += 2 * (p + q);
                } else if two {
                    sum += 2 * p;
                }
            }
        } else if two {
            for q in p + 1..=6 {
                if e.a(o, q) > 1 {
                    sum += 2 * q;
                }
            }
        }
    }
    sum as f64 / SHOT_DIV
}

/// `i.d()`: each side's longest prime and the checkers trapped behind it.
fn primes(e: &Encoder, t: &mut [f64], u: i32, v: i32, su: &SideStats, sv: &SideStats) {
    let (mut cu, mut cv) = (su.made_home, sv.made_home);
    let (mut bu, mut bv) = (cu, cv);
    let (mut pu, mut pv) = (6, 6);
    for i in 7..=21 {
        if e.a(u, i - 6) >= 2 {
            cu -= 1;
        }
        if e.a(u, i) >= 2 {
            cu += 1;
        }
        if e.a(v, i - 6) >= 2 {
            cv -= 1;
        }
        if e.a(v, i) >= 2 {
            cv += 1;
        }
        if cu > bu {
            bu = cu;
            pu = i;
        }
        if cv > bv {
            bv = cv;
            pv = i;
        }
    }
    for k in 3..=bu {
        t[240 + k as usize - 3] = 1.0;
    }
    for k in 3..=bv {
        t[244 + k as usize - 3] = 1.0;
    }
    let trapped = |c: i32, from: i32| -> i32 { (from..=25).map(|p| e.a(c, p).max(0)).sum() };
    t[248] = trapped(v, 25 - pu + 3) as f64 / 2.0;
    t[249] = trapped(u, 25 - pv + 3) as f64 / 2.0;
}

/// `i.ag()`: crossovers and the Thorpe count difference (race net).
fn race_crossovers(e: &Encoder, t: &mut [f64], u: i32, su: &SideStats, sv: &SideStats) {
    let (mut crossovers, mut outside_u, mut outside_v) = (0, 0, 0);
    for (p, n) in su.points() {
        crossovers += (p + 5) / 6 * n;
        if p > 6 {
            outside_u += (p - 1) / 6 * n;
        }
    }
    for (p, n) in sv.points() {
        crossovers -= (p + 5) / 6 * n;
        if p > 6 {
            outside_v += (p - 1) / 6 * n;
        }
    }
    t[220] = crossovers as f64 / RACE_CROSSOVERS_DIV;
    t[221] = outside_u as f64 / RACE_OUTSIDE_DIV;
    t[222] = outside_v as f64 / RACE_OUTSIDE_DIV;
    let (white, black) = e.thorpe();
    let d = if u == 1 { black - white } else { white - black };
    t[223] = (d + 4) as f64 / PIP_DIV;
}

/// `i.af()`: gaps in each home board above its lowest checker (race net).
fn race_gaps(e: &Encoder, t: &mut [f64], u: i32, v: i32, su: &SideStats, sv: &SideStats) {
    for (c, side, idx) in [(u, su, 224), (v, sv, 225)] {
        let mut seen = false;
        let mut gaps = 0;
        for p in 1..=6.min(side.highest) {
            let value = e.board.at(c, p as usize);
            if seen {
                if value == 0 {
                    gaps += 1;
                }
            } else if value != 0 {
                seen = true;
            }
        }
        t[idx] = gaps as f64;
    }
}

/// `TachiAI_nf.b(int, h, int)`: bear-off misses, before the division by
/// `8.166666666`.
fn bearoff_misses(e: &Encoder, c: i32, side: &SideStats) -> f64 {
    let highest = side.highest;
    let mut sum = 293;
    for point in (1..=6).rev() {
        let mut mark = [false; 7];
        let mut skip = false;
        for (x, _) in side.points() {
            let dd = x - point;
            if dd == 0 {
                if highest > 6 {
                    continue;
                }
                skip = true;
                break;
            }
            if dd < 0 {
                if x != highest {
                    continue;
                }
                skip = true;
                break;
            }
            if e.open(c, dd) {
                skip = true;
                break;
            }
            for die in 1..=6 {
                let via = x - die;
                let to = x - die - point;
                if via < 0 || to < 0 {
                    break;
                }
                let lands = if to == 0 {
                    x == highest && e.open(c, via)
                } else {
                    e.open(c, via) && e.open(c, to)
                };
                if lands {
                    mark[die as usize] = true;
                }
            }
        }
        if skip {
            continue;
        }
        sum -= 12 * point;
        sum += 2 * point * mark[1..].iter().filter(|&&m| m).count() as i32;
    }
    sum as f64 / 36.0
}

/// `TachiAI_nf.a(h, int)`: gaps and stacks in a side's distribution.
fn spacing(side: &SideStats) -> f64 {
    let (a, b) = (&side.pts[..side.len], &side.cnt[..side.len]);
    let mut s = 0.0;
    for i in (1..a.len()).rev() {
        let gap = a[i] - a[i - 1];
        if gap > 6 {
            let w = if b[i] == 1 { 3 } else { 2 };
            s += (((gap - 4) * w) << 1) as f64;
        } else if i > 1 && a[i] - a[i - 2] <= 6 {
            s -= if b[i - 1] + b[i - 2] >= 4 { 2.0 } else { 1.5 };
        }
    }
    if s < 0.0 { 0.0 } else { s / 28.0 }
}

/// `TachiAI_nf.a(int, h, int)`: the share of rolls that cover a blot of `c`
/// in its outfield or home board. With no checker on the bar, doubles always
/// count (the bytecode walks the points in between but marks either way).
fn cover(e: &Encoder, c: i32, side: &SideStats, opp_highest: i32) -> f64 {
    let mut any_blot = false;
    let bar = e.a(c, 25);
    let o = -c;
    let mut limit = -1000;
    let low = if opp_highest == 25 {
        0
    } else {
        25 - opp_highest
    };
    for p in (19..=25).rev() {
        if e.a(o, p) > 0 {
            limit = 25 - (p - 6);
        }
    }
    let mut mark = [false; 21];
    let (pts, cnt) = (&side.pts[..side.len], &side.cnt[..side.len]);
    for i in 0..pts.len() {
        let x = pts[i];
        if !(x <= 11 && limit >= x && cnt[i] == 1 && low < x) {
            continue;
        }
        any_blot = true;
        for j in i + 1..pts.len() {
            let y = pts[j];
            if y <= 7 && cnt[j] == 2 {
                continue;
            }
            let dd = y - x;
            for &cb in N[dd as usize] {
                if mark[cb] {
                    continue;
                }
                let (d1, d2) = (K[cb], L[cb]);
                match bar {
                    0 => {
                        mark[cb] = d1 == dd
                            || d2 == dd
                            || d1 == d2
                            || e.a(o, 25 - (y - d1)) <= 1
                            || e.a(o, 25 - (y - d2)) <= 1;
                    }
                    1 => {
                        if d1 == d2 {
                            if e.a(o, d2) > 1 {
                                continue;
                            }
                            let mut ok = true;
                            let mut steps = 1;
                            let mut r = y - d1;
                            while r > x {
                                if e.a(o, 25 - r) > 1 {
                                    ok = false;
                                    break;
                                }
                                let before = steps;
                                steps += 1;
                                if before >= 3 {
                                    ok = false;
                                    break;
                                }
                                r -= d1;
                            }
                            mark[cb] = ok;
                        } else {
                            mark[cb] =
                                (d1 == dd && e.a(o, d2) <= 1) || (d2 == dd && e.a(o, d1) <= 1);
                        }
                    }
                    2 | 3 => {
                        if d1 != d2 || e.a(o, d1) > 1 {
                            continue;
                        }
                        mark[cb] =
                            dd == d1 || (bar == 2 && dd == (d1 << 1) && e.a(o, 25 - (y - d1)) <= 1);
                    }
                    _ => {}
                }
            }
        }
    }
    let mut total = 36;
    if any_blot {
        for (i, &marked) in mark.iter().enumerate() {
            if !marked {
                total -= M[i];
            }
        }
    }
    total as f64 / 36.0
}
