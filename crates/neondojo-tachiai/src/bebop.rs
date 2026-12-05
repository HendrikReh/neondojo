//! Bebop, BGBlitz's one-sided bearoff database (`bgblitz.bebop.c`, `h`, `j`).
//!
//! TachiAI asks Bebop instead of the race net when both sides have all their
//! checkers home or borne off. `bebop.dat` holds, for each of the 54,263
//! one-sided positions of 1 to 15 checkers on points 1..6, the probability
//! of bearing off in exactly 1, 2, ... 12 rolls. The winning chance comes
//! from convolving the two sides' distributions in `f32`, as BGBlitz does.
//! Bebop reports no gammons except when one side has borne off none.
//!
//! The file is read from the local BGBlitz install, never shipped.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::board::Board;
use crate::outputs::Equity;

/// One-sided positions of 1..=15 checkers on 6 points: C(21, 6) - 1.
pub const POSITIONS: usize = 54_263;

/// `bgblitz.bebop.j.h`: index offsets. Removing the checkers one at a time,
/// lowest point first, adds `INDEX[checkers left][that point]` for each.
const INDEX: [[usize; 6]; 15] = [
    [0, 1, 2, 3, 4, 5],
    [6, 11, 15, 18, 20, 21],
    [21, 36, 46, 52, 55, 56],
    [56, 91, 111, 121, 125, 126],
    [126, 196, 231, 246, 251, 252],
    [252, 378, 434, 455, 461, 462],
    [462, 672, 756, 784, 791, 792],
    [792, 1122, 1242, 1278, 1286, 1287],
    [1287, 1782, 1947, 1992, 2001, 2002],
    [2002, 2717, 2937, 2992, 3002, 3003],
    [3003, 4004, 4290, 4356, 4367, 4368],
    [4368, 5733, 6097, 6175, 6187, 6188],
    [6188, 8008, 8463, 8554, 8567, 8568],
    [8568, 10948, 11508, 11613, 11627, 11628],
    [11628, 14688, 15368, 15488, 15503, 15504],
];

#[derive(Debug)]
pub enum BebopError {
    Io(PathBuf, std::io::Error),
    Format(PathBuf, String),
}

impl fmt::Display for BebopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BebopError::Io(path, error) => write!(f, "{}: {error}", path.display()),
            BebopError::Format(path, message) => write!(f, "{}: {message}", path.display()),
        }
    }
}

impl std::error::Error for BebopError {}

/// The bearoff database.
pub struct Bebop {
    /// Distributions per position, `rolls` values each.
    dists: Vec<f32>,
    rolls: usize,
}

impl Bebop {
    /// Reads `system/bebop/bebop.dat` under a BGBlitz install.
    pub fn load(bgblitz_home: &Path) -> Result<Self, BebopError> {
        let path = bgblitz_home.join("system/bebop/bebop.dat");
        let bytes = std::fs::read(&path).map_err(|e| BebopError::Io(path.clone(), e))?;
        Self::parse(&bytes).map_err(|message| BebopError::Format(path, message))
    }

    /// `c.b()`: a Java `writeUTF("JBEBOP")`, then big-endian shorts for the
    /// checker count, a char, the format version (at most 100) and the
    /// distribution length, then the distributions as unsigned shorts / 65536.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let short = |at: usize| -> Result<u16, String> {
            bytes
                .get(at..at + 2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
                .ok_or_else(|| "truncated header".to_string())
        };
        let magic_len = short(0)? as usize;
        if bytes.get(2..2 + magic_len) != Some(b"JBEBOP".as_slice()) {
            return Err("not a Bebop database".into());
        }
        let at = 2 + magic_len;
        let version = short(at + 4)? as i16;
        if version > 100 {
            return Err(format!(
                "database version {version} is newer than supported"
            ));
        }
        let rolls = short(at + 6)? as usize;
        if rolls == 0 {
            return Err("empty distributions".into());
        }
        let data = &bytes[at + 8..];
        let expected = POSITIONS * rolls * 2;
        if data.len() < expected {
            return Err(format!(
                "{} bytes of distributions, expected {expected}",
                data.len()
            ));
        }
        let dists = data[..expected]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_be_bytes(*b) as f32 / 65536.0)
            .collect();
        Ok(Self { dists, rolls })
    }

    fn dist(&self, side: &OneSided) -> &[f32] {
        let i = side.index();
        &self.dists[i * self.rolls..(i + 1) * self.rolls]
    }

    /// `c.a(Board, x, y, Equity, false)`: the cubeless result with `x` on
    /// roll, seen by `y`. `tiebreak` is BGBlitz's static flag `c.C`, which
    /// nudges the winning chance by checkers off and gaps so that otherwise
    /// equal bearoff plays are ranked; the BGBlitz app runs with it on.
    pub(crate) fn evaluate(&self, board: &Board, x: i32, y: i32, tiebreak: bool) -> Equity {
        let o = -x;
        let (mut mine, mut theirs) = (OneSided::default(), OneSided::default());
        let (mut gaps_mine, mut gaps_theirs) = (0, 0);
        let (mut seen_mine, mut seen_theirs) = (false, false);
        for p in (1..=6).rev() {
            let n = board.at(x, p).abs();
            mine.0[p - 1] = n;
            seen_mine |= n > 0;
            if seen_mine && n == 0 {
                gaps_mine += 1;
            }
            let n = board.at(o, p).abs();
            theirs.0[p - 1] = n;
            seen_theirs |= n > 0;
            if seen_theirs && n == 0 {
                gaps_theirs += 1;
            }
        }
        let (count_mine, count_theirs) = (mine.count(), theirs.count());
        let mut gammon = false;
        let mut p;
        if count_mine == 0 {
            p = 1.0;
            gammon = count_theirs == 15;
        } else if count_theirs == 0 {
            p = 0.0;
            gammon = count_mine == 15;
        } else {
            let shift = mine.rolls_estimate() - theirs.rolls_estimate();
            p = (100.0f32 * convolve(self.dist(&mine), self.dist(&theirs), shift)) as f64 / 100.0;
            if p < 0.0 {
                p = 0.0;
            }
            if tiebreak {
                if x == y {
                    p += (15 - count_mine) as f64 * 1.0e-7;
                    p -= gaps_mine as f64 * 2.0e-8;
                } else {
                    p -= (15 - count_theirs) as f64 * 1.0e-7;
                    p += gaps_theirs as f64 * 2.0e-8;
                }
            }
        }
        p = 0.0f64.max(1.0f64.min(p));
        let mut e = Equity {
            win: 0.0,
            gammon: 0.0,
            backgammon: 0.0,
            lose: 0.0,
            gammon_lost: 0.0,
            backgammon_lost: 0.0,
            equity: 0.0,
        };
        if x == y {
            (e.win, e.lose) = (p, 1.0 - p);
            if gammon {
                (e.gammon, e.gammon_lost) = (1.0, 0.0);
            }
        } else {
            (e.win, e.lose) = (1.0 - p, p);
            if gammon {
                (e.gammon, e.gammon_lost) = (0.0, 1.0);
            }
        }
        e.equity = e.win + e.gammon + e.backgammon - e.lose - e.gammon_lost - e.backgammon_lost;
        e
    }
}

impl Bebop {
    /// `c.b(Board, side)`: the expected number of rolls `color` needs to
    /// bear off, 999 unless all its checkers are home or off. `c.c` = `j.a`
    /// sums in `f32`: `(3 + n) / 4` (integer division) plus
    /// P(off in exactly i rolls) * i over the distribution; 0 when all are
    /// off. The cube code shortens the cube life with it.
    pub(crate) fn expected_rolls(&self, board: &Board, color: i32) -> f64 {
        if board.at(color, 25) != 0 || (7..=24).any(|p| board.count(color, p) > 0) {
            return 999.0;
        }
        let mut side = OneSided::default();
        for p in 1..=6 {
            side.0[p - 1] = board.count(color, p);
        }
        if side.count() == 0 {
            return 0.0;
        }
        let mut sum = side.rolls_estimate() as f32;
        for (i, &v) in self.dist(&side).iter().enumerate() {
            sum += v * (i + 1) as f32;
        }
        sum as f64
    }
}

/// Whether TachiAI answers with Bebop (`i.a`, offsets 352..460), given that
/// the race net was selected: every checker of both sides is home or off,
/// and either both sides have borne off or they are fewer than 11 apart.
pub(crate) fn applies(board: &Board) -> bool {
    let home = |c: i32| (1..=6).map(|p| board.count(c, p)).sum::<i32>();
    let (off_black, off_white) = (board.count(-1, 0), board.count(1, 0));
    home(-1) + off_black == 15
        && home(1) + off_white == 15
        && ((off_black > 0 && off_white > 0) || (off_black - off_white).abs() < 11)
}

/// `bgblitz.bebop.j`: checkers on points 1..6.
#[derive(Default)]
struct OneSided([i32; 6]);

impl OneSided {
    fn count(&self) -> i32 {
        self.0.iter().sum()
    }

    /// `j.e()`: `(3 + checkers) / 4`, the shift between the two sides'
    /// distributions.
    fn rolls_estimate(&self) -> i32 {
        (3 + self.count()) / 4
    }

    /// `j.h()`: the database index (at least one checker).
    fn index(&self) -> usize {
        let mut points = self.0;
        let mut left = self.count() as usize;
        let mut index = 0;
        while left > 0 {
            left -= 1;
            let lowest = points.iter().position(|&n| n != 0).expect("a checker");
            points[lowest] -= 1;
            index += INDEX[left][lowest];
        }
        index
    }
}

/// `h.a(h, shift)`: the chance that the side with distribution `a` bears off
/// first, in BGBlitz's `f32` order of operations.
fn convolve(a: &[f32], b: &[f32], shift: i32) -> f32 {
    let len = a.len() as i32;
    // Chance that the side on roll is not off within the table's rolls.
    let mut tail = 1.0f32;
    for &v in a {
        tail -= v;
    }
    let mut sum;
    if shift > 0 {
        sum = 0.0f32;
        for j in shift - 1..len {
            sum += tail * b[j as usize];
        }
    } else {
        sum = tail;
    }
    let mut i = 0;
    while shift + i < 0 {
        sum += a[i as usize];
        i += 1;
    }
    while i < len {
        for j in shift + i..len {
            sum += a[i as usize] * b[j as usize];
        }
        i += 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_every_position_once() {
        let mut seen = vec![false; POSITIONS];
        let mut points = [0i32; 6];
        fn visit(points: &mut [i32; 6], i: usize, left: i32, seen: &mut [bool]) {
            if i == 6 {
                if left < 15 {
                    let index = OneSided(*points).index();
                    assert!(!seen[index], "{points:?} -> {index} twice");
                    seen[index] = true;
                }
                return;
            }
            for n in 0..=left {
                points[i] = n;
                visit(points, i + 1, left - n, seen);
            }
            points[i] = 0;
        }
        // Every split of 1..=15 checkers (the empty position has no index).
        visit(&mut points, 0, 15, &mut seen);
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn rolls_estimate_rounds_up_by_fours() {
        assert_eq!(OneSided([1, 0, 0, 0, 0, 0]).rolls_estimate(), 1);
        assert_eq!(OneSided([4, 0, 0, 0, 0, 0]).rolls_estimate(), 1);
        assert_eq!(OneSided([5, 0, 0, 0, 0, 0]).rolls_estimate(), 2);
        assert_eq!(OneSided([0, 0, 0, 0, 0, 15]).rolls_estimate(), 4);
    }

    #[test]
    fn rejects_other_files() {
        assert!(Bebop::parse(b"\x00\x06JBEBOX").is_err());
        assert!(Bebop::parse(b"\x00\x06JBEBOP\x00\x0f\x00s\x00d\x00\x0c").is_err());
    }
}
