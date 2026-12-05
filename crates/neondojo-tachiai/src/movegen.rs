//! BGBlitz's move generator, `bgblitz.B.a(Board, x, d1, d2, List<Move>)`
//! (reached through `Board.a(int, int, int, List)`), transcribed for the
//! order of its plays: the search keeps the first of exactly equal plays,
//! so ties in dead races and bear-offs resolve by this order. The resulting
//! positions are the same as `neondojo-rules`' `checker_paths` (checked on
//! 77,595 rolls), but BGBlitz lists a play once per order of its checker
//! moves.

use std::collections::HashSet;

use crate::board::{Board, color};

/// `Board.c(color, p)`: cell of `color`'s point `p` (25 = bar, 0 = tray).
fn cell(i: i32, p: i32) -> usize {
    match (i > 0, p) {
        (false, 1..=24) => (p - 1) as usize,
        (true, 1..=24) => (24 - p) as usize,
        (false, 25) => 24,
        (true, 25) => 25,
        (false, 0) => 26,
        (true, 0) => 27,
        _ => unreachable!("point {p} out of range"),
    }
}

#[derive(Clone, Copy)]
struct Cells([i32; 28]);

impl Cells {
    fn at(&self, i: i32, p: i32) -> i32 {
        self.0[cell(i, p)]
    }

    /// `Board.move(i, from, to)`: one checker, whatever its colour.
    fn shift(&mut self, i: i32, from: i32, to: i32) {
        let (f, t) = (cell(i, from), cell(i, to));
        if self.0[f] < 0 {
            self.0[f] += 1;
            self.0[t] -= 1;
        } else {
            self.0[f] -= 1;
            self.0[t] += 1;
        }
    }

    /// `Board.a(int, int, int)`: one checker step that hits a blot.
    fn step(&mut self, i: i32, from: i32, to: i32) {
        let v = self.at(i, to);
        if v.abs() == 1 && color(v) != i {
            // The blot's point in its owner's numbering; `to` is 1..=24 here.
            self.shift(-i, 25 - to, 25);
        }
        self.shift(i, from, to);
    }

    /// The private `Board.a(i, p, die, highest)`: may a checker on `p` move
    /// `die` pips, `highest` being the highest occupied point so far.
    fn legal(&self, i: i32, p: i32, die: i32, highest: i32) -> bool {
        if p > die {
            let v = self.at(i, p - die);
            return if i < 0 { v <= 1 } else { v >= -1 };
        }
        if p == die && highest <= 6 {
            return true;
        }
        if p == 0 {
            return false;
        }
        highest == p
    }
}

/// A play: up to four steps `from -> to` in the mover's numbering (25 = bar,
/// 0 = borne off), unused steps `-1`, and the dice in the order played.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Steps {
    pub dice: [i32; 2],
    pub from: [i32; 4],
    pub to: [i32; 4],
}

struct Generator {
    i: i32,
    /// Dice per depth, -1 after the last.
    die: [i32; 5],
    /// Most dice any play used so far, minus one.
    longest: i32,
    boards: [Cells; 5],
    highest: [i32; 5],
    from: [i32; 4],
    to: [i32; 4],
    seen: HashSet<Steps>,
    plays: Vec<Steps>,
}

impl Generator {
    fn record(&mut self, depth: i32) {
        let mut play = Steps {
            dice: [self.die[0], self.die[1]],
            from: [-1; 4],
            to: [-1; 4],
        };
        for t in 0..=depth as usize {
            play.from[t] = self.from[t];
            play.to[t] = self.to[t];
        }
        if self.seen.insert(play) {
            self.plays.push(play);
        }
    }

    /// `B.a(int depth, int start)`.
    fn search(&mut self, depth: usize, start: i32) {
        let i = self.i;
        self.highest[depth] = 0;
        for p in (start + 1..=25).rev() {
            if p > self.highest[depth] && color(self.boards[depth].at(i, p)) == i {
                self.highest[depth] = p;
            }
        }
        for p in (0..=start).rev() {
            if self.boards[depth].at(i, 25) != 0 && p < 25 {
                return;
            }
            if color(self.boards[depth].at(i, p)) != i {
                continue;
            }
            if p > self.highest[depth] {
                self.highest[depth] = p;
            }
            let die = self.die[depth];
            if self.boards[depth].legal(i, p, die, self.highest[depth]) {
                self.from[depth] = p;
                self.to[depth] = (p - die).max(0);
                if self.die[depth + 1] == -1 {
                    self.longest = self.longest.max(depth as i32);
                    self.record(depth as i32);
                } else {
                    self.boards[depth + 1] = self.boards[depth];
                    self.boards[depth + 1].step(i, self.from[depth], self.to[depth]);
                    let next = if self.die[0] == self.die[1] { p } else { 25 };
                    self.search(depth + 1, next);
                    self.boards[depth + 1] = self.boards[depth];
                }
            } else {
                if p == 25 && depth == 0 {
                    return;
                }
                if p == 25 || (depth > 0 && depth as i32 > self.longest) {
                    self.longest = self.longest.max(depth as i32 - 1);
                    self.record(depth as i32 - 1);
                }
            }
        }
    }

    /// `B.b()`: keep the plays that use the most dice; with one die
    /// playable, BGBlitz's version of the higher-die rule.
    fn filter(&mut self) {
        if self.longest >= 1 {
            let c = self.longest as usize;
            self.plays.retain(|m| m.from[c] != -1);
            return;
        }
        let low = self.die[0].min(self.die[1]);
        if self.plays.iter().any(|m| m.from[0] - m.to[0] != low) {
            self.plays.retain(|m| m.from[0] - m.to[0] != low);
        }
    }
}

/// The plays of side `x` (`+1` White, `-1` Black) with dice `d1`, `d2`, in
/// BGBlitz's order (which depends on the order of the dice), with the
/// resulting boards. Empty when no checker can move.
pub(crate) fn plays(board: &Board, x: i32, d1: i32, d2: i32) -> Vec<(Steps, Board)> {
    let start = Cells(*board.cells());
    let doubles = d1 == d2;
    let mut g = Generator {
        i: x,
        die: [
            d1,
            d2,
            if doubles { d1 } else { -1 },
            if doubles { d1 } else { -1 },
            -1,
        ],
        longest: -1,
        boards: [start; 5],
        highest: [0; 5],
        from: [0; 4],
        to: [0; 4],
        seen: HashSet::new(),
        plays: Vec::new(),
    };
    g.search(0, 25);
    if !doubles {
        g.die = [d2, d1, -1, -1, -1];
        g.search(0, 25);
    }
    g.filter();
    g.plays
        .into_iter()
        .map(|play| {
            let mut after = start;
            for t in 0..4 {
                if play.from[t] == -1 {
                    break;
                }
                after.step(x, play.from[t], play.to[t]);
            }
            (play, Board::from_cells(after.0))
        })
        .collect()
}
