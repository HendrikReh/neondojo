// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 4.1.0 `cpp/include/bgbot/types.h` and `cpp/src/board.cpp`.
// Original work Copyright (C) 2026 Mark Higgins.

//! Board representation from the perspective of the player on roll.
//!
//! Index 0 holds the opponent's checkers on the bar (>= 0), indices 1–24 the
//! points (positive = player on roll, negative = opponent) and index 25 the
//! player's checkers on the bar (>= 0). The player moves from 24 towards 1.

/// A position seen by the player on roll.
pub type Board = [i32; 26];

/// The opening position.
pub const STARTING_BOARD: Board = [
    0, -2, 0, 0, 0, 0, 5, 0, 3, 0, 0, 0, -5, 5, 0, 0, 0, -3, 0, -5, 0, 0, 0, 0, 2, 0,
];

/// Game outcome from the player's perspective: positive wins, negative losses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum GameResult {
    NotOver = 0,
    WinSingle = 1,
    WinGammon = 2,
    WinBackgammon = 3,
    LossSingle = -1,
    LossGammon = -2,
    LossBackgammon = -3,
}

/// The same position from the opponent's perspective.
pub fn flip(b: &Board) -> Board {
    let mut f = [0; 26];
    f[0] = b[25];
    f[25] = b[0];
    for i in 1..=24 {
        f[i] = -b[25 - i];
    }
    f
}

/// Whether one side has borne off all checkers, and by how much.
pub fn check_game_over(b: &Board) -> GameResult {
    let mut sum1 = b[25];
    let mut sum2 = b[0];
    for &n in &b[1..=24] {
        if n > 0 {
            sum1 += n;
        }
        if n < 0 {
            sum2 -= n;
        }
    }
    if sum1 == 0 && sum2 > 0 {
        if sum2 < 15 {
            return GameResult::WinSingle;
        }
        let mut home = b[0];
        for &n in &b[1..=6] {
            if n < 0 {
                home -= n;
            }
        }
        return if home > 0 {
            GameResult::WinBackgammon
        } else {
            GameResult::WinGammon
        };
    }
    if sum2 == 0 && sum1 > 0 {
        if sum1 < 15 {
            return GameResult::LossSingle;
        }
        let mut home = b[25];
        for &n in &b[19..=24] {
            if n > 0 {
                home += n;
            }
        }
        return if home > 0 {
            GameResult::LossBackgammon
        } else {
            GameResult::LossGammon
        };
    }
    GameResult::NotOver
}

/// No contact: every player checker has passed every opponent checker.
pub fn is_race(b: &Board) -> bool {
    if b[0] > 0 || b[25] > 0 {
        return false;
    }
    let max1 = (1..=24).rev().find(|&i| b[i] > 0).unwrap_or(0);
    let min2 = (1..=24).find(|&i| b[i] < 0).unwrap_or(25);
    max1 <= min2
}

/// Checkers the player still has on the board, including the bar.
pub fn player_checkers_on_board(b: &Board) -> i32 {
    b[25] + b[1..=24].iter().filter(|&&n| n > 0).sum::<i32>()
}

/// Checkers the player has borne off.
pub fn player_borne_off(b: &Board) -> i32 {
    15 - player_checkers_on_board(b)
}

/// Checkers the opponent has borne off.
pub fn opponent_borne_off(b: &Board) -> i32 {
    let on_board = b[0] - b[1..=24].iter().filter(|&&n| n < 0).sum::<i32>();
    15 - on_board
}

/// Pip counts as `(player, opponent)`.
pub fn pip_counts(b: &Board) -> (i32, i32) {
    let mut pip1 = 25 * b[25];
    let mut pip2 = 25 * b[0];
    for i in 1..=24 {
        let n = b[i];
        if n > 0 {
            pip1 += i as i32 * n;
        }
        if n < 0 {
            pip2 -= (25 - i as i32) * n;
        }
    }
    (pip1, pip2)
}

/// Structural validity: 15 checkers per side at most and non-negative bars.
pub fn validate_board(b: &Board) -> Result<(), crate::EngineError> {
    if b[0] < 0 || b[25] < 0 {
        return Err(crate::EngineError::InvalidBoard(
            "negative bar count".into(),
        ));
    }
    let on1 = player_checkers_on_board(b);
    let on2 = 15 - opponent_borne_off(b);
    if on1 > 15 || on2 > 15 {
        return Err(crate::EngineError::InvalidBoard(
            "more than 15 checkers per side".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_position_is_symmetric() {
        assert_eq!(flip(&STARTING_BOARD), STARTING_BOARD);
        assert_eq!(pip_counts(&STARTING_BOARD), (167, 167));
        assert!(!is_race(&STARTING_BOARD));
        assert_eq!(check_game_over(&STARTING_BOARD), GameResult::NotOver);
    }

    #[test]
    fn terminal_results() {
        let mut b = [0; 26];
        b[1] = -15;
        assert_eq!(check_game_over(&b), GameResult::WinBackgammon);
        b[1] = 0;
        b[7] = -15;
        assert_eq!(check_game_over(&b), GameResult::WinGammon);
        b[7] = -14;
        assert_eq!(check_game_over(&b), GameResult::WinSingle);
        let flipped = flip(&b);
        assert_eq!(check_game_over(&flipped), GameResult::LossSingle);
    }
}
