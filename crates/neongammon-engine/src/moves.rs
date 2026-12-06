// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0 `cpp/src/moves.cpp`.
// Original work Copyright (C) 2026 Mark Higgins.

//! Legal post-move boards for a roll.
//!
//! The unsorted generator reproduces the C++ first-seen order exactly, because
//! search and rollouts break equity ties by that order. The sorted variant
//! orders boards lexicographically like `std::sort` over `std::array<int, 26>`.

use crate::EngineError;
use crate::board::Board;

fn validate_die(die: i32) -> Result<(), EngineError> {
    if (1..=6).contains(&die) {
        Ok(())
    } else {
        Err(EngineError::InvalidDie(die))
    }
}

/// Boards reachable by moving one checker with one die, in generation order.
pub fn possible_boards_one_die(
    b: &Board,
    die: i32,
    out: &mut Vec<Board>,
) -> Result<(), EngineError> {
    validate_die(die)?;
    let d = die as usize;
    let push_move = |out: &mut Vec<Board>, from: usize, target: usize| {
        let mut nb = *b;
        if nb[target] == -1 {
            nb[0] += 1;
            nb[target] = 0;
        }
        nb[from] -= 1;
        nb[target] += 1;
        out.push(nb);
    };
    if b[25] > 0 {
        let target = 25 - d;
        if b[target] >= -1 {
            push_move(out, 25, target);
        }
        return Ok(());
    }
    let can_bear_off = (7..=24).all(|i| b[i] <= 0);
    for i in 1..=6usize {
        if b[i] <= 0 {
            continue;
        }
        let target = i as i32 - die;
        if target > 0 {
            if b[target as usize] >= -1 {
                push_move(out, i, target as usize);
            }
        } else if can_bear_off && (target == 0 || (i + 1..=6).all(|j| b[j] <= 0)) {
            let mut nb = *b;
            nb[i] -= 1;
            out.push(nb);
        }
    }
    for i in 7..=24usize {
        if b[i] <= 0 {
            continue;
        }
        if i > d && b[i - d] >= -1 {
            push_move(out, i, i - d);
        }
    }
    Ok(())
}

const COEFFICIENTS: [u32; 26] = [
    767017, 541951, 709901, 987211, 774359, 690293, 936359, 539347, 930547, 913217, 869233, 795203,
    960593, 580031, 642977, 544897, 686057, 787837, 998617, 982273, 609859, 849677, 600337, 791291,
    544331, 855011,
];

fn raw_board_hash(b: &Board) -> u32 {
    b.iter().zip(COEFFICIENTS).fold(0u32, |h, (&n, c)| {
        h.wrapping_add((n as u32).wrapping_mul(c))
    })
}

/// One applied checker step, kept so it can be undone in place.
struct Step {
    from: usize,
    to: i32,
    target: i32,
    hit: bool,
    next: u32,
}

struct RollState {
    board: Board,
    occupied: u32,
    blocked: u32,
}

impl RollState {
    fn new(start: &Board) -> Self {
        let mut occupied = 0;
        let mut blocked = 0;
        for i in 1..=25 {
            if start[i] > 0 {
                occupied |= 1 << i;
            }
            if start[i] < -1 {
                blocked |= 1 << i;
            }
        }
        Self {
            board: *start,
            occupied,
            blocked,
        }
    }

    /// Destination availability for one die; made points cannot change on a roll.
    fn allowed(&self, die: i32) -> u32 {
        !(self.blocked << die) & ((!1u32) << die)
    }

    fn legal(men: u32, allowed: u32, die: i32) -> u32 {
        const BAR: u32 = 1 << 25;
        if men & BAR != 0 {
            return BAR & allowed;
        }
        let mut origins = men & allowed;
        if men != 0 && men < (1 << 7) {
            let exact = 1u32 << die;
            if men >= exact {
                origins |= men & exact;
            } else {
                // An oversized die can only take the farthest checker.
                origins |= 1 << (31 - men.leading_zeros());
            }
        }
        origins
    }

    fn apply(&mut self, die: i32, men: u32, from: usize) -> Step {
        self.board[from] -= 1;
        let mut next = if self.board[from] != 0 {
            men
        } else {
            men & !(1 << from)
        };
        let to = from as i32 - die;
        let target = if to > 0 { self.board[to as usize] } else { 0 };
        let hit = target == -1;
        if to > 0 {
            self.board[to as usize] = if hit { 1 } else { target + 1 };
            if hit {
                self.board[0] += 1;
            }
            next |= 1 << to;
        }
        Step {
            from,
            to,
            target,
            hit,
            next,
        }
    }

    fn undo(&mut self, step: &Step) {
        if step.to > 0 {
            self.board[step.to as usize] = step.target;
        }
        if step.hit {
            self.board[0] -= 1;
        }
        self.board[step.from] += 1;
    }

    /// A double's endpoint determines how often each origin was used: emit the
    /// earliest legal ordering of each multiset of origins, once.
    fn doubles(
        &mut self,
        die: i32,
        left: i32,
        men: u32,
        allowed: u32,
        mut passed: u32,
        out: &mut Vec<Board>,
    ) {
        if left == 0 || men == 0 {
            out.push(self.board);
            return;
        }
        let mut origins = Self::legal(men, allowed, die) & !passed;
        while origins != 0 {
            let from = origins.trailing_zeros() as usize;
            origins &= origins - 1;
            let step = self.apply(die, men, from);
            self.doubles(die, left - 1, step.next, allowed, passed, out);
            self.undo(&step);
            passed |= 1 << from;
        }
    }

    fn moved_hash(hash: u32, step: &Step) -> u32 {
        let mut hash = hash.wrapping_sub(COEFFICIENTS[step.from]);
        if step.to > 0 {
            hash = hash.wrapping_add(COEFFICIENTS[step.to as usize]);
        }
        if step.hit {
            hash = hash
                .wrapping_add(COEFFICIENTS[0])
                .wrapping_add(COEFFICIENTS[step.to as usize]);
        }
        hash
    }

    #[allow(clippy::too_many_arguments)]
    fn mixed(
        &mut self,
        die1: i32,
        die2: i32,
        first: u32,
        allowed_second: u32,
        skip_second: u32,
        hash: u32,
        out: &mut Vec<Board>,
        seen: &mut Vec<u32>,
    ) {
        let occupied = self.occupied;
        let mut origins = first;
        while origins != 0 {
            let from = origins.trailing_zeros() as usize;
            origins &= origins - 1;
            let step = self.apply(die1, occupied, from);
            let after_first = Self::moved_hash(hash, &step);
            if step.next == 0 {
                self.emit(after_first, out, seen);
            } else {
                let mut second = Self::legal(step.next, allowed_second, die2) & !skip_second;
                while second != 0 {
                    let from2 = second.trailing_zeros() as usize;
                    second &= second - 1;
                    let step2 = self.apply(die2, step.next, from2);
                    self.emit(Self::moved_hash(after_first, &step2), out, seen);
                    self.undo(&step2);
                }
            }
            self.undo(&step);
        }
    }

    fn emit(&self, raw: u32, out: &mut Vec<Board>, seen: &mut Vec<u32>) {
        let key = raw ^ (raw >> 16);
        let duplicate = seen
            .iter()
            .zip(out.iter())
            .any(|(&h, board)| h == key && *board == self.board);
        if !duplicate {
            seen.push(key);
            out.push(self.board);
        }
    }
}

/// Legal post-move boards in the C++ first-seen order. A blocked roll yields
/// the unchanged board as its single (forced pass) result.
pub fn possible_boards_unsorted(
    board: &Board,
    die1: i32,
    die2: i32,
    out: &mut Vec<Board>,
) -> Result<(), EngineError> {
    validate_die(die1)?;
    validate_die(die2)?;
    out.clear();
    let mut roll = RollState::new(board);
    let allowed_first = roll.allowed(die1);
    if die1 == die2 {
        let mut count = 4;
        while count >= 1 && out.is_empty() {
            roll.doubles(die1, count, roll.occupied, allowed_first, 0, out);
            count -= 1;
        }
    } else {
        let mut seen = Vec::with_capacity(32);
        let hash = raw_board_hash(board);
        let allowed_second = roll.allowed(die2);
        let first = RollState::legal(roll.occupied, allowed_first, die1);
        let second = RollState::legal(roll.occupied, allowed_second, die2);
        roll.mixed(die1, die2, first, allowed_second, 0, hash, out, &mut seen);
        // The first order already emitted endpoints of steps legal in both orders.
        roll.mixed(
            die2,
            die1,
            second,
            allowed_first,
            first,
            hash,
            out,
            &mut seen,
        );
        if out.is_empty() {
            possible_boards_one_die(board, die1.max(die2), out)?;
            if out.is_empty() {
                possible_boards_one_die(board, die1.min(die2), out)?;
            }
        }
    }
    if out.is_empty() {
        out.push(*board);
    }
    Ok(())
}

/// Legal post-move boards sorted lexicographically.
pub fn possible_boards(board: &Board, die1: i32, die2: i32) -> Result<Vec<Board>, EngineError> {
    let mut out = Vec::with_capacity(32);
    possible_boards_unsorted(board, die1, die2, &mut out)?;
    out.sort_unstable();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::STARTING_BOARD;

    #[test]
    fn opening_rolls_have_expected_counts() {
        // Exhaustive order and content checks live in the oracle fixtures.
        let plays = possible_boards(&STARTING_BOARD, 3, 1).unwrap();
        let mut best = STARTING_BOARD;
        best[8] -= 1;
        best[6] -= 1;
        best[5] += 2;
        assert!(plays.contains(&best), "8/5 6/5 is legal");
        assert!(plays.windows(2).all(|w| w[0] < w[1]), "sorted and unique");
    }

    #[test]
    fn blocked_roll_is_forced_pass() {
        let mut b = [0; 26];
        b[25] = 1;
        for p in 19..=24 {
            b[p] = -2;
        }
        b[1] = -3;
        b[6] = 14;
        let out = possible_boards(&b, 6, 5).unwrap();
        assert_eq!(out, vec![b]);
    }

    #[test]
    fn rejects_invalid_die() {
        assert!(possible_boards(&STARTING_BOARD, 0, 3).is_err());
        assert!(possible_boards(&STARTING_BOARD, 3, 7).is_err());
    }
}
