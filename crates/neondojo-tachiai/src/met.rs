//! Match equity tables (`bgblitz.cube.v` and its subclasses) and the
//! cubeless match equity of an evaluation (`bgblitz.bot.tachiai.
//! MatchEquityCalculator`, `bgblitz.cube.EMG`), in BGBlitz's order of
//! operations.
//!
//! * [`Met::dynamic`]: `bgblitz.cube.k` ("DynMETable", shown as "Bgblitz"),
//!   BGBlitz's default for analysis and play, computed from a gammon rate
//!   (0.26 by default) by a recursive formula. It reads no file.
//! * [`Met::wrapping`]: `k` around a table read from `system/met/*.met`
//!   (`bgblitz.cube.G`) or one of the tables built into BGBlitz
//!   (`bgblitz.cube.F`): entries with both aways below the wrapped table's
//!   size come from it, all others from `k`'s formula.
//! * [`Met::cubeless`]: `bgblitz.cube.j`, for games without a cube.
//!
//! `pre_crawford(x, y)` is the match winning chance of the side `x` points
//! away against the side `y` away, the Crawford rule still to come;
//! `post_crawford(x, y)` the same after the Crawford game (one side 1 away).
//! `x <= 0` gives 1 and `y <= 0` gives 0.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use crate::board::Side;
use crate::outputs::Equity;

/// A table to wrap: a `.met` file (`G`) or a table built into BGBlitz
/// (`F`).
#[derive(Debug, Clone)]
pub struct MetSource {
    size: usize,
    /// `pre[(x - 1) + (y - 1) * size]` = pre-Crawford(x, y).
    pre: Vec<f64>,
    /// `.met` files only (`F.d()` is false): `post[n - 1]`, the trailer's
    /// chance n away against the 1-away leader.
    post: Option<Vec<f64>>,
    name: String,
}

impl MetSource {
    fn pre_crawford(&self, x: i32, y: i32) -> f64 {
        self.pre[(x - 1) as usize + (y - 1) as usize * self.size]
    }

    /// `G.a(1, y)` as `k`'s constructor calls it: `y == 1` gives
    /// `1 - h[0]`, otherwise `h[y - 1]` (G's inverted convention, which
    /// `k`'s use cancels).
    fn post_for_k(&self, y: i32) -> f64 {
        let h = self.post.as_ref().expect("post-Crawford data");
        if y == 1 {
            1.0 - h[0]
        } else {
            h[(y - 1) as usize]
        }
    }

    /// A table like those built into BGBlitz (`bgblitz.cube.F`): `values`
    /// row by row, `values[(y - 1) + (x - 1) * size]` = pre-Crawford(x, y).
    pub fn from_rows(name: &str, size: usize, values: &[f64]) -> Self {
        assert_eq!(values.len(), size * size, "{size} x {size} values");
        let mut pre = vec![0.0; size * size];
        for x in 0..size {
            for y in 0..size {
                pre[x + y * size] = values[y + x * size];
            }
        }
        Self {
            size,
            pre,
            post: None,
            name: name.to_string(),
        }
    }

    /// Reads a `.met` file as `bgblitz.cube.G(File)` does (ISO-8859-1).
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text: String = bytes.iter().map(|&b| b as char).collect();
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// `G`'s parser: a `Scanner` with delimiter `[\]\[\s=]+` over
    /// `[PostCrawford] Size= Data=...` and `[PreCrawford] Size= 1=... 2=...`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut name = String::new();
        for line in text.lines() {
            let t = line.trim_start();
            if t.len() >= 5 && t[..5].eq_ignore_ascii_case("name=") {
                name = t[5..].to_string();
            }
        }
        let tokens: Vec<&str> = text
            .split(|c: char| c == '[' || c == ']' || c == '=' || c.is_whitespace())
            .filter(|t| !t.is_empty())
            .collect();
        let find = |key: &str, from: usize| {
            tokens[from..]
                .iter()
                .position(|t| t.eq_ignore_ascii_case(key))
                .map(|p| p + from)
        };
        let token = |k: usize| tokens.get(k).copied().ok_or("truncated table");
        let num = |t: &str| t.parse::<f64>().map_err(|e| format!("{t}: {e}"));
        let post_at = find("postcrawford", 0).ok_or("no [PostCrawford]")?;
        let s = find("size", post_at).ok_or("no Size")?;
        let mut size: usize = token(s + 1)?.parse().map_err(|e| format!("size: {e}"))?;
        let d = find("data", s).ok_or("no Data")?;
        if size == 0 {
            return Err("an empty table".into());
        }
        let mut h = vec![0.0; size];
        let mut k = d + 1;
        let mut truncated = false;
        for (i, slot) in h.iter_mut().enumerate() {
            match tokens.get(k).map(|t| num(t)) {
                Some(Ok(v)) => {
                    *slot = v;
                    k += 1;
                }
                _ => {
                    // G shortens the table when the data run out early.
                    if i < size - 1 {
                        size = i;
                        truncated = true;
                    }
                    break;
                }
            }
        }
        let allocated = h.len();
        if !tokens
            .get(k)
            .is_some_and(|t| t.eq_ignore_ascii_case("precrawford"))
        {
            return Err(format!("expected [PreCrawford], found {:?}", tokens.get(k)));
        }
        if !tokens
            .get(k + 1)
            .is_some_and(|t| t.eq_ignore_ascii_case("size"))
        {
            return Err("expected Size".into());
        }
        let n: usize = token(k + 2)?.parse().map_err(|e| format!("size: {e}"))?;
        if !truncated && n != size {
            return Err(format!("sizes differ: {size} / {n}"));
        }
        if n > allocated {
            return Err(format!("{n} pre-Crawford rows for {allocated} points"));
        }
        let mut g = vec![0.0; allocated * allocated];
        k += 3;
        for row in 0..n {
            let label: usize = token(k)?.parse().map_err(|e| format!("row label: {e}"))?;
            if label != row + 1 {
                return Err(format!("row {} labelled {label}", row + 1));
            }
            k += 1;
            for col in 0..n {
                g[size * col + row] = num(token(k)?)?;
                k += 1;
            }
        }
        Ok(Self {
            size,
            pre: g,
            post: Some(h),
            name,
        })
    }

    /// The table's size in points.
    pub fn size(&self) -> usize {
        self.size
    }

    /// The `Name=` line of a `.met` file.
    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone)]
enum Kind {
    /// `bgblitz.cube.k`, maybe around a wrapped table.
    Dynamic(Option<Arc<MetSource>>),
    /// `bgblitz.cube.j`.
    Cubeless,
}

/// A match equity table, built up to its size.
#[derive(Clone)]
pub struct Met {
    kind: Kind,
    rate: f64,
    size: usize,
    /// `pre[(x - 1) + (y - 1) * size]` = pre-Crawford(x, y).
    pre: Vec<f64>,
    /// `k` only: `post[n - 1]`, the trailer's chance n away against the
    /// 1-away leader after the Crawford game.
    post: Vec<f64>,
}

impl fmt::Debug for Met {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.kind {
            Kind::Dynamic(None) => "dynamic".to_string(),
            Kind::Dynamic(Some(source)) => format!("dynamic around {}", source.name),
            Kind::Cubeless => "cubeless".to_string(),
        };
        write!(
            f,
            "Met({kind}, gammon rate {}, {} points)",
            self.rate, self.size
        )
    }
}

impl Met {
    /// BGBlitz's gammon rate (settings `met_gammon_rate=26`).
    pub const DEFAULT_GAMMON_RATE: f64 = 0.26;
    /// The size every BGBlitz table starts with.
    const DEFAULT_SIZE: usize = 25;

    /// `new k(25, rate)`; BGBlitz's default is `dynamic(0.26)`. A rate above
    /// 1 is read as percent; outside [0, 0.36] it becomes 0.26.
    pub fn dynamic(rate: f64) -> Self {
        Self::build(Kind::Dynamic(None), dynamic_rate(rate), Self::DEFAULT_SIZE)
    }

    /// `new k(table, rate)`: as big as the wrapped table.
    pub fn wrapping(table: MetSource, rate: f64) -> Self {
        let size = table.size;
        Self::build(
            Kind::Dynamic(Some(Arc::new(table))),
            dynamic_rate(rate),
            size,
        )
    }

    /// `new j(25, rate)`: outside [0.15, 0.36] the rate becomes 0.26.
    pub fn cubeless(rate: f64) -> Self {
        let mut r = if rate > 1.0 { rate / 100.0 } else { rate };
        if !(0.15..=0.36).contains(&r) {
            r = 0.26;
        }
        Self::build(Kind::Cubeless, r, Self::DEFAULT_SIZE)
    }

    /// The same table with at least `points` points (`v.a(int)`, which
    /// BGBlitz calls with the match length). Entries do not depend on the
    /// size.
    pub fn with_size(self, points: usize) -> Self {
        if points <= self.size {
            return self;
        }
        Self::build(self.kind, self.rate, points)
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn gammon_rate(&self) -> f64 {
        self.rate
    }

    fn build(kind: Kind, rate: f64, size: usize) -> Self {
        let mut met = Self {
            kind,
            rate,
            size,
            pre: vec![0.0; size * size],
            post: vec![0.0; size],
        };
        match met.kind.clone() {
            Kind::Dynamic(source) => met.fill_dynamic(source.as_deref()),
            Kind::Cubeless => met.fill_cubeless(),
        }
        met
    }

    /// `k.a(boolean)`.
    fn fill_dynamic(&mut self, source: Option<&MetSource>) {
        let e = self.rate;
        let b = self.size;
        for i in 0..b {
            match source {
                Some(t) if t.post.is_some() && t.size > i => {
                    self.post[i] = t.post_for_k(i as i32 + 1);
                }
                _ => {
                    let four = if i >= 4 { self.post[i - 4] } else { 1.0 };
                    let two = if i >= 2 { self.post[i - 2] } else { 1.0 };
                    self.post[i] = 0.5 * (e * four + (1.0 - e) * two);
                    if i == 1 {
                        // The free drop at 2 away.
                        self.post[1] -= 0.013;
                    }
                }
            }
        }
        for i in 0..b {
            for j in i..b {
                let v = self.dynamic_entry(source, i as i32 + 1, j as i32 + 1);
                self.pre[i + j * b] = v;
                // On the diagonal this replaces v by 1 - v.
                self.pre[j + i * b] = 1.0 - self.pre[i + j * b];
            }
        }
    }

    /// `k.e(x, y)`.
    fn dynamic_entry(&self, source: Option<&MetSource>, x: i32, y: i32) -> f64 {
        if let Some(t) = source {
            let s = t.size as i32;
            if x < s && y < s {
                return t.pre_crawford(x, y);
            }
        }
        let e = self.rate;
        if x == 1 || y == 1 {
            return 0.5
                * ((1.0 - e) * self.post_crawford(x - 1, y)
                    + e * self.post_crawford(x - 2, y)
                    + ((1.0 - e) * self.post_crawford(x, y - 1)
                        + e * self.post_crawford(x, y - 2)));
        }
        let d3 = self.dynamic_take(x, y, 1);
        let d5 = self.dynamic_take(y, x, 1);
        (d5 * self.pre_crawford(x, y - 1) + d3 * self.pre_crawford(x - 1, y)) / (d3 + d5)
    }

    /// The private, recursive `k.b(x, y, cube)`.
    fn dynamic_take(&self, x: i32, y: i32, c: i32) -> f64 {
        let e = self.rate;
        if c >= y {
            return 1.0 + e;
        }
        let t4 = self.dynamic_take(y, x, 2 * c);
        let t6 = self.pre_crawford(x, y - c);
        let t8 = e * self.pre_crawford(x, y - 4 * c) + (1.0 - e) * self.pre_crawford(x, y - 2 * c);
        let t10 = self.pre_crawford(x - 2 * c, y);
        let t12 = (t10 - t6) / (t6 - t8);
        ((1.0 + e) * t12 - t4) / (1.0 + t12)
    }

    /// `j.a(boolean)`.
    fn fill_cubeless(&mut self) {
        let b = self.size;
        let r2 = (1.0 - self.rate) / 2.0;
        let r4 = self.rate / 2.0;
        let get = |c: &[f64], i: i32, j: i32| {
            if i < 0 {
                1.0
            } else if j < 0 {
                0.0
            } else {
                c[i as usize + j as usize * b]
            }
        };
        for i in 0..b as i32 {
            for j in i..b as i32 {
                let v = r2 * get(&self.pre, i - 1, j)
                    + r4 * get(&self.pre, i - 2, j)
                    + r2 * get(&self.pre, i, j - 1)
                    + r4 * get(&self.pre, i, j - 2);
                let (iu, ju) = (i as usize, j as usize);
                self.pre[iu + ju * b] = v;
                self.pre[ju + iu * b] = 1.0 - v;
            }
        }
    }

    /// `v.b(x, y)`: the match winning chance `x` away against `y` away
    /// before the Crawford game.
    ///
    /// # Panics
    ///
    /// If both are at most 0, or one is above the size (BGBlitz grows the
    /// table instead: see [`Met::with_size`]).
    pub fn pre_crawford(&self, x: i32, y: i32) -> f64 {
        assert!(x > 0 || y > 0, "get x,y both <= 0");
        if x <= 0 {
            return 1.0;
        }
        if y <= 0 {
            return 0.0;
        }
        let b = self.size as i32;
        assert!(x <= b && y <= b, "the table has {b} points, not {x}/{y}");
        self.pre[(x - 1) as usize + (y - 1) as usize * self.size]
    }

    /// `v.a(x, y)`: the same after the Crawford game (one side 1 away).
    /// The cubeless table has no post-Crawford part: `j.a == j.b`.
    ///
    /// # Panics
    ///
    /// If both are at most 0, neither is 1, or one is above the size.
    pub fn post_crawford(&self, x: i32, y: i32) -> f64 {
        if let Kind::Cubeless = self.kind {
            return self.pre_crawford(x, y);
        }
        assert!(x > 0 || y > 0, "getPC x,y both <= 0");
        if x <= 0 {
            return 1.0;
        }
        if y <= 0 {
            return 0.0;
        }
        assert!(x == 1 || y == 1, "getPC x,y both != 1");
        if y == 1 {
            self.post[(x - 1) as usize]
        } else {
            1.0 - self.post[(y - 1) as usize]
        }
    }
}

impl Default for Met {
    /// BGBlitz's default table.
    fn default() -> Self {
        Self::dynamic(Self::DEFAULT_GAMMON_RATE)
    }
}

fn dynamic_rate(rate: f64) -> f64 {
    let r = if rate > 1.0 { rate / 100.0 } else { rate };
    if !(0.0..=0.36).contains(&r) { 0.26 } else { r }
}

/// `bgblitz.cube.EMG`: match winning chances as money-like equity for one
/// side, between losing a single game (-1) and winning one (+1) at the
/// current cube.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emg {
    /// The match winning chance after winning a single game.
    pub win_single: f64,
    /// The match winning chance after losing a single game.
    pub lose_single: f64,
}

impl Emg {
    /// `new EMG(away, opp_away, met, cube)`.
    pub fn new(met: &Met, away: i32, opp_away: i32, cube: i32) -> Self {
        if away == 1 {
            Self {
                win_single: 1.0,
                lose_single: met.post_crawford(1, opp_away - cube),
            }
        } else if opp_away == 1 {
            Self {
                win_single: met.post_crawford(away - cube, 1),
                lose_single: 0.0,
            }
        } else {
            Self {
                win_single: met.pre_crawford(away - cube, opp_away),
                lose_single: met.pre_crawford(away, opp_away - cube),
            }
        }
    }

    /// `EMG.a(mwc)`: `(2 mwc - b - c) / (b - c)`.
    pub fn to_money(&self, mwc: f64) -> f64 {
        (2.0 * mwc - self.win_single - self.lose_single) / (self.win_single - self.lose_single)
    }
}

/// A match score as TachiAI's evaluator and cube code see it.
#[derive(Debug, Clone)]
pub struct MatchContext {
    met: Arc<Met>,
    away_white: i32,
    away_black: i32,
    cube: i32,
    crawford: bool,
}

/// Where the match stands with respect to the Crawford rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    PreCrawford,
    Crawford,
    PostCrawford,
}

impl MatchContext {
    /// White needs `away_white` points, Black `away_black`, with the cube
    /// at `cube`; `crawford` marks the Crawford game (one side 1 away). The
    /// table grows when a side needs more points than it has (BGBlitz:
    /// `v.a(matchLength)`).
    ///
    /// # Panics
    ///
    /// If an away score or the cube is below 1.
    pub fn new(met: Arc<Met>, away_white: i32, away_black: i32, cube: i32, crawford: bool) -> Self {
        assert!(away_white >= 1 && away_black >= 1, "away scores start at 1");
        assert!(cube >= 1, "cube value {cube}");
        let need = away_white.max(away_black) as usize;
        let met = if need > met.size() {
            Arc::new((*met).clone().with_size(need))
        } else {
            met
        };
        Self {
            met,
            away_white,
            away_black,
            cube,
            crawford,
        }
    }

    pub fn met(&self) -> &Met {
        &self.met
    }

    /// The table, shared.
    pub(crate) fn table(&self) -> Arc<Met> {
        self.met.clone()
    }

    pub fn cube(&self) -> i32 {
        self.cube
    }

    /// The away scores of `view` and of its opponent.
    pub fn aways(&self, view: Side) -> (i32, i32) {
        match view {
            Side::White => (self.away_white, self.away_black),
            Side::Black => (self.away_black, self.away_white),
        }
    }

    pub fn game_state(&self) -> GameState {
        if !self.one_away() {
            GameState::PreCrawford
        } else if self.crawford {
            GameState::Crawford
        } else {
            GameState::PostCrawford
        }
    }

    /// `MEC.b`: post-Crawford arithmetic once either side is 1 away, in the
    /// Crawford game too.
    fn one_away(&self) -> bool {
        self.away_white == 1 || self.away_black == 1
    }

    /// The search's `matchFlag`: both sides at most 50 away. Longer
    /// matches prune candidates by money equity.
    pub(crate) fn in_range(&self) -> bool {
        self.away_white <= 50 && self.away_black <= 50
    }

    /// `v.a(cube, d, e, eq)` / `v.b(...)`: cubeless match winning chance of
    /// the side whose probabilities `p` are, `d` away against `e` away.
    fn raw(&self, p: &Equity, d: i32, e: i32) -> f64 {
        let met = &*self.met;
        let c = self.cube;
        let t = |x: i32, y: i32| {
            if self.one_away() {
                met.post_crawford(x, y)
            } else {
                met.pre_crawford(x, y)
            }
        };
        let mut s = t(d - c, e) * (p.win - p.gammon);
        s += t(d - 2 * c, e) * (p.gammon - p.backgammon);
        s += t(d - 3 * c, e) * p.backgammon;
        s += t(d, e - c) * (p.lose - p.gammon_lost);
        s += t(d, e - 2 * c) * (p.gammon_lost - p.backgammon_lost);
        s += t(d, e - 3 * c) * p.backgammon_lost;
        s
    }

    /// `MEC.a(Equity, view)` as `Equity.calcMatchEquity` stores it: the
    /// cubeless match winning chance of `view`, whose probabilities `p`
    /// are, at least 0.
    pub fn match_equity(&self, p: &Equity, view: Side) -> f64 {
        let (d, e) = self.aways(view);
        let me = self.raw(p, d, e);
        // `if (me < 0) me = 0`: NaN and -0.0 pass through.
        if me < 0.0 { 0.0 } else { me }
    }

    /// `MEC.b(Equity, view)`: the same without the floor, or the money
    /// equity past 50 points; what the move search prunes by.
    pub(crate) fn match_equity_unclamped(&self, p: &Equity, view: Side) -> f64 {
        let (d, e) = self.aways(view);
        if d > 50 || e > 50 {
            return p.equity;
        }
        self.raw(p, d, e)
    }

    /// `MEC.a(view)`: the EMG of `view` at this cube.
    pub fn emg(&self, view: Side) -> Emg {
        let (d, e) = self.aways(view);
        Emg::new(&self.met, d, e, self.cube)
    }
}
