//! The board as BGBlitz stores it, so that the selection, encoding and
//! post-processing code can be transcribed one to one.
//!
//! BGBlitz keeps 28 signed counts (positive = White, negative = Black):
//! cells 0..23 are Black's points 1..24 (= White's points 24..1), then Black's
//! bar, White's bar, Black's borne-off tray and White's tray. `at(c, p)` reads
//! point `p` in colour `c`'s own numbering (each side moves 24 -> 1), with
//! `p = 25` its own bar and `p = 0` its own tray. Values stay signed: `at` is
//! not "positive = the colour asked for".

/// A player. TachiAI works with `+1` (White) and `-1` (Black) throughout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    White,
    Black,
}

impl Side {
    pub const fn sign(self) -> i32 {
        match self {
            Side::White => 1,
            Side::Black => -1,
        }
    }

    pub const fn opponent(self) -> Side {
        match self {
            Side::White => Side::Black,
            Side::Black => Side::White,
        }
    }
}

/// `Board.color(int)`: the sign of a cell.
pub(crate) const fn color(value: i32) -> i32 {
    (value > 0) as i32 - (value < 0) as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Board {
    cells: [i32; 28],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardError(pub String);

impl std::fmt::Display for BoardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BoardError {}

impl Board {
    /// From NeonDojo's absolute board (`neondojo-rules`): index `p` in 1..=24
    /// is White's point `p`, positive counts are White's, index 0 is Black's
    /// bar and index 25 White's bar. Borne-off counts make up the rest of 15.
    pub fn from_absolute(board: &[i32; 26]) -> Result<Self, BoardError> {
        let white: i32 = board.iter().filter(|&&n| n > 0).sum();
        let black: i32 = -board.iter().filter(|&&n| n < 0).sum::<i32>();
        if white > 15 || black > 15 {
            return Err(BoardError(format!(
                "too many checkers: White {white}, Black {black}"
            )));
        }
        if board[0] > 0 || board[25] < 0 {
            return Err(BoardError("a checker is on the other side's bar".into()));
        }
        let mut cells = [0; 28];
        for p in 1..=24 {
            // White's point p is Black's point 25 - p, stored at cell 24 - p.
            cells[24 - p] = board[p];
        }
        cells[24] = board[0];
        cells[25] = board[25];
        cells[26] = -(15 - black);
        cells[27] = 15 - white;
        Ok(Self { cells })
    }

    /// The absolute board back (see [`Board::from_absolute`]).
    pub fn to_absolute(&self) -> [i32; 26] {
        let mut board = [0; 26];
        for (p, cell) in board.iter_mut().enumerate().take(25).skip(1) {
            *cell = self.cells[24 - p];
        }
        board[0] = self.cells[24];
        board[25] = self.cells[25];
        board
    }

    /// BGBlitz's 28 cells (see the module documentation).
    pub(crate) fn cells(&self) -> &[i32; 28] {
        &self.cells
    }

    pub(crate) const fn from_cells(cells: [i32; 28]) -> Self {
        Self { cells }
    }

    /// `Board.at(color, p)`.
    #[inline]
    pub(crate) fn at(&self, color: i32, p: usize) -> i32 {
        let cell = match (color > 0, p) {
            (false, 1..=24) => p - 1,
            (true, 1..=24) => 24 - p,
            (false, 25) => 24,
            (true, 25) => 25,
            (false, 0) => 26,
            (true, 0) => 27,
            _ => unreachable!("point {p} out of range"),
        };
        self.cells[cell]
    }

    /// `Board.a(color, p)`: `color`'s checkers on `p`, 0 if the other side's.
    #[inline]
    pub(crate) fn count(&self, color: i32, p: usize) -> i32 {
        let value = self.at(color, p);
        if self::color(value) == color {
            value.abs()
        } else {
            0
        }
    }

    /// Checkers `side` has borne off.
    pub fn borne_off(&self, side: Side) -> i32 {
        self.at(side.sign(), 0).abs()
    }

    /// `Board.d()`: one side has borne off all 15 checkers.
    pub fn is_game_over(&self) -> bool {
        self.at(-1, 0) == -15 || self.at(1, 0) == 15
    }

    /// Highest point (25 = bar ... 0 = tray) holding a checker of `color`:
    /// `p = 25; while (color(at(c, p)) != c) p--`.
    pub(crate) fn highest_point(&self, color: i32) -> usize {
        (0..=25)
            .rev()
            .find(|&p| self::color(self.at(color, p)) == color)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> [i32; 26] {
        let mut b = [0; 26];
        for (p, n) in [
            (6, 5),
            (8, 3),
            (13, 5),
            (24, 2),
            (1, -2),
            (12, -5),
            (17, -3),
            (19, -5),
        ] {
            b[p] = n;
        }
        b
    }

    #[test]
    fn reads_both_sides_in_their_own_numbering() {
        let board = Board::from_absolute(&start()).unwrap();
        assert_eq!(board.at(1, 6), 5);
        assert_eq!(board.at(1, 24), 2);
        // Black's 6-point is White's 19-point; values stay signed.
        assert_eq!(board.at(-1, 6), -5);
        assert_eq!(board.count(-1, 6), 5);
        assert_eq!(board.count(1, 19), 0);
        assert_eq!(board.at(-1, 24), -2);
        assert_eq!(board.at(1, 0), 0);
        assert_eq!(board.to_absolute(), start());
    }

    #[test]
    fn bars_and_trays() {
        let mut b = [0; 26];
        b[25] = 2; // White on the bar
        b[3] = 1;
        b[0] = -1; // Black on the bar
        b[20] = -4;
        let board = Board::from_absolute(&b).unwrap();
        assert_eq!(board.at(1, 25), 2);
        assert_eq!(board.at(-1, 25), -1);
        assert_eq!(board.borne_off(Side::White), 12);
        assert_eq!(board.at(-1, 0), -10);
        assert_eq!(board.highest_point(1), 25);
        assert_eq!(board.highest_point(-1), 25);
        assert!(!board.is_game_over());
        assert!(Board::from_absolute(&[0; 26]).unwrap().is_game_over());
    }
}
