//! What TachiAI does with the five network outputs at 1-ply
//! (`i.a(Board,int,int,Equity,MatchEquityCalculator)` and
//! `i.a(Board,int,int,double[])`), in BGBlitz's order of operations.
//!
//! Output order, from the side on roll's view: P(win backgammon),
//! P(win gammon), P(win), P(lose gammon), P(lose backgammon). Gammons
//! include backgammons.

use crate::board::Board;

/// Probabilities and cubeless equity for one side, as BGBlitz's `Equity`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Equity {
    pub win: f64,
    pub gammon: f64,
    pub backgammon: f64,
    pub lose: f64,
    pub gammon_lost: f64,
    pub backgammon_lost: f64,
    /// `win + gammon + backgammon - lose - gammon_lost - backgammon_lost`.
    pub equity: f64,
}

/// `i.a(Board,int,int,double[])`: corrections applied only to the race net.
pub(crate) fn race_adjust(board: &Board, x: i32, y: i32, out: &mut [f64; 5]) {
    let off_y = board.at(y, 0).abs();
    if out[2] < 0.05 {
        let shift = (if off_y == 0 { -5.0e-4 } else { 0.0 }) + off_y as f64 * 1.0e-6;
        if x == y {
            out[2] += shift;
        } else {
            out[2] -= shift;
        }
    }
    if out[1] > 0.98 || out[3] > 0.98 {
        if out[1] > 0.98 {
            let sum: i32 = (19..=24).map(|p| board.at(x, p)).sum();
            out[1] -= sum.abs() as f64 * 5.0e-4;
        }
        if out[3] > 0.98 {
            let sum: i32 = (1..=6).map(|p| board.at(x, p)).sum();
            out[3] -= sum.abs() as f64 * 5.0e-4;
        }
    }
}

/// Outputs for a finished game, from `x`'s view (no network runs).
pub(crate) fn game_over_outputs(board: &Board, x: i32) -> [f64; 5] {
    let o = -x;
    let mut out = [0.0; 5];
    if board.count(x, 0) == 15 {
        out[2] = 1.0;
        out[1] = if board.count(o, 0) == 0 { 1.0 } else { 0.0 };
        out[0] = if board.highest_point(o) < 19 {
            0.0
        } else {
            1.0
        };
    } else {
        out[3] = if board.count(x, 0) == 0 { 1.0 } else { 0.0 };
        out[4] = if board.highest_point(x) < 19 {
            0.0
        } else {
            1.0
        };
    }
    out
}

/// Clamps P(win) to [0, 1] and orders the gammon outputs under it.
pub(crate) fn clamp(out: &mut [f64; 5]) {
    // Like BGBlitz's two comparisons, `clamp` lets NaN through unchanged.
    out[2] = out[2].clamp(0.0, 1.0);
    let lose = 1.0 - out[2];
    if out[2] < out[1] {
        out[1] = out[2];
    }
    if out[1] < out[0] {
        out[0] = out[1];
    }
    if lose < out[3] {
        out[3] = lose;
    }
    if out[3] < out[4] {
        out[4] = out[3];
    }
}

/// The `Equity` for side `y` from clamped outputs of side `x`, with the
/// gammons and backgammons that the board rules out set to zero. `contact`
/// is false for the race net and for finished games.
pub(crate) fn equity(board: &Board, x: i32, y: i32, out: &[f64; 5], contact: bool) -> Equity {
    let lose = 1.0 - out[2];
    let mut e = if x == y {
        Equity {
            win: out[2],
            lose,
            gammon: out[1],
            gammon_lost: out[3],
            backgammon: out[0],
            backgammon_lost: out[4],
            equity: 0.0,
        }
    } else {
        Equity {
            win: lose,
            lose: out[2],
            gammon: out[3],
            gammon_lost: out[1],
            backgammon: out[4],
            backgammon_lost: out[0],
            equity: 0.0,
        }
    };
    let o = -y;
    if board.at(o, 0) != 0 {
        e.gammon = 0.0;
        e.backgammon = 0.0;
    }
    if board.at(y, 0) != 0 {
        e.gammon_lost = 0.0;
        e.backgammon_lost = 0.0;
    }
    if !contact {
        if board.highest_point(o) < 19 {
            e.backgammon = 0.0;
        }
        if board.highest_point(y) < 19 {
            e.backgammon_lost = 0.0;
        }
    }
    e.equity = e.win + e.gammon + e.backgammon - e.lose - e.gammon_lost - e.backgammon_lost;
    e
}
