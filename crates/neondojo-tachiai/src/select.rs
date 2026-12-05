//! Network selection: `Board.l(x)`, the position classifier TachiAI 6 uses
//! (`TachiAI6_nf.a_()` installs it as the evaluator's selector). The first
//! matching class wins: race, backgame, containment, crashed, prime vs. prime,
//! everything else (contact).

use crate::board::{Board, color};
use crate::net::NetKind;

/// `Board.j`: a point mirrored to the other side's numbering (bar and tray stay).
const fn mirror(p: usize) -> usize {
    if p >= 1 && p <= 24 { 25 - p } else { p }
}

/// `Board.l`: pip margin a backgame needs, by the 5-bit anchor mask (points 24..20).
const BACKGAME_THRESHOLD: [i32; 32] = [
    9999, 9999, 9999, 50, 9999, 45, 40, 50, 9999, 40, 38, 50, 36, 45, 40, 50, 9999, 36, 28, 50, 22,
    45, 40, 50, -9, 40, 38, 50, 36, 45, 40, 50,
];

/// `aK.e`: quality of a 6-point window mask, the tie-break between windows
/// with the same number of made points.
const PRIME_QUALITY: [i32; 64] = [
    0, 1, 1, 2, 1, 1, 2, 3, 1, 1, 1, 2, 2, 2, 3, 4, 1, 1, 1, 2, 1, 1, 2, 3, 2, 2, 2, 2, 3, 3, 4, 5,
    1, 1, 1, 2, 1, 1, 2, 3, 1, 1, 1, 2, 2, 2, 3, 4, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 4, 4, 5, 6,
];

/// `bgblitz.aK`: one side's best 6-point prime window.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Prime {
    /// First point of the window (after shifting to its first made point).
    pub start: i32,
    /// Made points in the window.
    pub made: i32,
    /// Window mask.
    pub mask: u32,
    /// The other side's checkers trapped behind the prime, bar included.
    pub trapped: i32,
}

impl Board {
    /// `Board.hasContact()`.
    pub(crate) fn has_contact(&self) -> bool {
        let mut max_black = 1;
        let mut min_white = 24;
        // The second test can never fail (Black's tray holds <= 0); kept as written.
        if self.at(1, 25) != 0 && self.at(-1, 0) != 15 {
            return true;
        }
        for p in 1..=25 {
            let v = self.at(-1, p);
            if v != 0 {
                if color(v) == -1 {
                    max_black = max_black.max(p);
                } else {
                    min_white = min_white.min(p);
                }
                if max_black > min_white {
                    return true;
                }
            }
        }
        false
    }

    /// `Board.j()`: (White pips, Black pips), bars counted as 25.
    pub(crate) fn pips(&self) -> (i32, i32) {
        let mut white = 0;
        let mut black = 0;
        for p in 1..=24 {
            let v = self.at(-1, p);
            if v < 0 {
                black -= v * p as i32;
            }
            let v = self.at(1, p);
            if v > 0 {
                white += v * p as i32;
            }
        }
        let v = self.at(-1, 25);
        if v < 0 {
            black -= v * 25;
        }
        let v = self.at(1, 25);
        if v > 0 {
            white += v * 25;
        }
        (white, black)
    }

    /// `Board.m()`: the backgame test.
    fn is_backgame(&self, white_pips: i32, black_pips: i32) -> bool {
        let mut last_black = 0;
        let mut last_white = 0;
        for p in 1..=25 {
            if self.count(-1, p) > 0 {
                last_black = mirror(p);
            }
            if self.count(1, p) > 0 {
                last_white = mirror(p);
            }
        }
        let (mut anchors_black, mut anchors_white, mut mask_black, mut mask_white) = (0, 0, 0, 0);
        for p in (20..=24).rev() {
            let v = self.at(-1, p);
            if v.abs() >= 2 && color(v) == -1 && p > last_white {
                anchors_black += 1;
                mask_black |= 1 << (24 - p);
            }
            let v = self.at(1, p);
            if v.abs() >= 2 && color(v) == 1 && p > last_black {
                anchors_white += 1;
                mask_white |= 1 << (24 - p);
            }
        }
        if anchors_black < 2 && anchors_white < 2 {
            return false;
        }
        let mut home_black = 0;
        let mut home_white = 0;
        for p in 1..=6 {
            if color(self.at(-1, p)) == -1 {
                home_black += 1;
            }
            if color(self.at(1, p)) == 1 {
                home_white += 1;
            }
        }
        let black = anchors_black >= 2
            && anchors_black > anchors_white
            && black_pips - white_pips
                > BACKGAME_THRESHOLD[mask_black] + (anchors_white << 5) - (home_black << 1);
        let white = anchors_white >= 2
            && anchors_white > anchors_black
            && white_pips - black_pips
                > BACKGAME_THRESHOLD[mask_white] + (anchors_black << 5) - (home_white << 1);
        black || white
    }

    /// `Board.i()`: each side's best prime window, `[Black, White]`.
    pub(crate) fn primes(&self) -> [Prime; 2] {
        let mut bits = [0u32; 2]; // [Black, White]
        let mut bit = 1;
        for p in 1..=18 {
            if self.count(-1, p) >= 2 {
                bits[0] |= bit;
            }
            if self.count(1, p) >= 2 {
                bits[1] |= bit;
            }
            bit <<= 1;
        }
        let mut primes = [Prime::default(); 2];
        let mut best = [-1; 2];
        for p in 6..=18 {
            for side in 0..2 {
                let mask = bits[side] & 63;
                let made = mask.count_ones() as i32;
                if made > best[side]
                    || (made == best[side]
                        && PRIME_QUALITY[mask as usize] > PRIME_QUALITY[primes[side].mask as usize])
                {
                    primes[side].start = p - 5;
                    primes[side].mask = mask;
                    primes[side].made = made;
                    best[side] = made;
                }
            }
            bits[0] >>= 1;
            bits[1] >>= 1;
        }
        for (side, prime) in primes.iter_mut().enumerate() {
            // aK.a(): move the window to its first made point.
            if prime.mask != 0 {
                while prime.mask & 1 == 0 {
                    prime.mask >>= 1;
                    prime.start += 1;
                }
            }
            // The other colour's checkers behind the prime, its bar included.
            let other = if side == 0 { 1 } else { -1 };
            let mut trapped = 0;
            let mut p = 25;
            while p > 25 - prime.start {
                let v = self.at(other, p as usize);
                if color(v) == other {
                    trapped += v.abs();
                }
                p -= 1;
            }
            prime.trapped = trapped;
        }
        primes
    }

    /// `Board.a(aK[])`: the containment test.
    fn is_containment(&self, primes: &[Prime; 2], white_pips: i32, black_pips: i32) -> bool {
        let (mut white_out, mut black_out) = (0, 0);
        for p in (13..=25).rev() {
            let v = self.at(-1, p);
            if color(v) == -1 {
                black_out += v;
            }
            let v = self.at(1, p);
            if color(v) == 1 {
                white_out += v;
            }
        }
        let (mut white_home, mut black_home) = (0, 0);
        // Points 6..1 and the tray.
        for p in (0..=6).rev() {
            let v = self.at(-1, p);
            if color(v) == -1 {
                black_home += v;
            }
            let v = self.at(1, p);
            if color(v) == 1 {
                white_home += v;
            }
        }
        let (white_out, white_home) = (white_out.abs(), white_home.abs());
        let (black_out, black_home) = (black_out.abs(), black_home.abs());
        if (1..=2).contains(&white_out)
            && white_home == 15 - white_out
            && black_pips - white_pips > 25
        {
            return primes[0].trapped < 1 || primes[0].made <= 4;
        }
        if (1..=2).contains(&black_out)
            && black_home == 15 - black_out
            && white_pips - black_pips > 25
        {
            return primes[1].trapped < 1 || primes[1].made <= 4;
        }
        false
    }

    /// `Board.e(int,int)`: is a side with `n` checkers in play crashed?
    fn crashed(&self, color: i32, n: i32) -> bool {
        let on_one = self.count(color, 1);
        let on_two = self.count(color, 2);
        if n <= 6 {
            return true;
        }
        if on_one > 1 {
            if n - on_one <= 6 {
                return true;
            }
            return on_two > 1 && n + 1 - on_one - on_two <= 6;
        }
        n + 1 - on_two <= 6
    }

    /// `Board.f(int)`: bit 1 = `color` crashed, bit 2 = its opponent crashed,
    /// 0 without contact. White's bar is outside the scan and not counted
    /// (Black's is); BGBlitz behaves that way and so must the port.
    fn crash_flags(&self, color: i32) -> u32 {
        let (mut max_black, mut min_white) = (1, 24);
        let (mut sum_black, mut sum_white) = (0, 0);
        for p in 1..=25 {
            let v = self.at(-1, p);
            if v != 0 {
                if self::color(v) == -1 {
                    sum_black += v;
                    max_black = max_black.max(p);
                } else {
                    sum_white += v;
                    min_white = min_white.min(p);
                }
            }
        }
        if self.at(1, 25) > 0 {
            min_white = 0;
        }
        if max_black < min_white {
            return 0;
        }
        let in_play = |c: i32| if c == -1 { sum_black.abs() } else { sum_white };
        let mut flags = 0;
        if self.crashed(color, in_play(color)) {
            flags |= 1;
        }
        if self.crashed(-color, in_play(-color)) {
            flags |= 2;
        }
        flags
    }

    /// `Board.l(x)`: the network TachiAI 6 evaluates the position with, for
    /// the side on roll `x`.
    pub(crate) fn select_net(&self, x: i32) -> NetKind {
        if !self.has_contact() {
            return NetKind::Race;
        }
        let (white_pips, black_pips) = self.pips();
        if self.is_backgame(white_pips, black_pips) {
            return NetKind::Backgame;
        }
        let primes = self.primes();
        if self.is_containment(&primes, white_pips, black_pips) {
            return NetKind::Containment;
        }
        if self.crash_flags(x) & 2 != 0 {
            return NetKind::Crashed;
        }
        if primes[0].trapped >= 1
            && primes[1].trapped >= 1
            && primes[0].made >= 4
            && primes[1].made >= 4
        {
            return NetKind::PrimeVsPrime;
        }
        NetKind::Contact
    }
}
