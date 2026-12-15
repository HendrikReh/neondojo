//! Live game transitions. The caller supplies dice and records actions.
//! The position plus match ID is a complete checkpoint between decisions.
use super::{
    apply_checker_turn, board,
    ids::{self, Field, MatchId},
    initial_board,
};
use anyhow::{Context, Result, ensure};

#[derive(Clone)]
pub struct Game {
    pub board: [i32; 26],
    pub length: i32,
    pub scores: [i32; 2],
    pub crawford: bool,
    pub cubeless: bool,
    pub dice: [i32; 2],
    pub offered: bool,
    on_roll: i32,
    cube: i32,
    owner: i32,
    finished: i32,
}

#[derive(Clone, Copy)]
pub struct Award {
    pub winner: i32,
    pub points: i32,
}

/// Only the first game that starts with either side one point away is Crawford.
pub fn is_crawford(length: i32, scores: [i32; 2], already_played: bool) -> bool {
    length > 1 && !already_played && scores.contains(&(length - 1))
}

impl Game {
    pub fn open(
        length: i32,
        scores: [i32; 2],
        crawford_used: bool,
        cubeless: bool,
        opening: [i32; 2],
    ) -> Result<Self> {
        ensure!(
            length >= 0
                && scores
                    .iter()
                    .all(|&s| s >= 0 && (length == 0 || s < length)),
            "Invalid opening score"
        );
        ensure!(opening[0] != opening[1], "Opening dice must differ");
        let mut game = Self {
            board: initial_board(),
            length,
            scores,
            cubeless,
            crawford: is_crawford(length, scores, crawford_used),
            dice: [0, 0],
            offered: false,
            on_roll: i32::from(opening[1] > opening[0]),
            cube: 1,
            owner: -1,
            finished: 0,
        };
        game.roll(opening)?;
        Ok(game)
    }

    pub fn restore(id: &str, cubeless: bool) -> Result<Self> {
        let (position, context) = id.split_once(':').context("Missing game checkpoint")?;
        let board = ids::decode_board(position, context)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid board"))?;
        board::validate_active(&board)?;
        let mid = MatchId::decode(context).context("Invalid match ID")?;
        let game = Self {
            board,
            length: mid.get(Field::LENGTH),
            scores: [mid.get(Field::SCORE_0), mid.get(Field::SCORE_1)],
            crawford: mid.get(Field::CRAWFORD) != 0,
            cubeless,
            dice: [mid.get(Field::DIE_0), mid.get(Field::DIE_1)],
            offered: mid.get(Field::DOUBLED) != 0,
            on_roll: mid.get(Field::ON_ROLL),
            cube: 1 << mid.get(Field::CUBE_LOG2),
            owner: match mid.get(Field::CUBE_OWNER) {
                3 => -1,
                n => n,
            },
            finished: 0,
        };
        ensure!(
            game.owner <= 1
                && (game.dice == [0, 0]
                    || (!game.offered && game.dice.iter().all(|d| (1..=6).contains(d))))
                && game.id() == id,
            "Invalid live match checkpoint"
        );
        Ok(game)
    }

    pub fn player(&self) -> i32 {
        if self.offered {
            1 - self.on_roll
        } else {
            self.on_roll
        }
    }

    pub fn jacoby(&self) -> bool {
        self.length == 0 && !self.cubeless
    }

    fn match_id(&self) -> MatchId {
        let mut mid = MatchId::new(
            self.length,
            self.scores,
            self.cube,
            self.owner,
            self.crawford,
            self.jacoby(),
            self.on_roll,
            self.dice,
        );
        if self.offered {
            mid.set(Field::DOUBLED, 1);
            mid.set(Field::TURN, self.player());
        }
        if self.finished != 0 {
            mid.set(Field::GAME_STATE, self.finished);
        }
        mid
    }

    pub fn id(&self) -> String {
        format!(
            "{}:{}",
            ids::position_id(&self.board, self.on_roll),
            self.match_id().encode()
        )
    }

    pub fn can_double(&self) -> bool {
        self.finished == 0
            && !self.cubeless
            && !self.offered
            && self.dice == [0, 0]
            && self.match_id().can_double(self.on_roll)
    }

    pub fn offer(&mut self) -> Result<()> {
        ensure!(self.can_double(), "Double unavailable");
        self.offered = true;
        Ok(())
    }

    pub fn take(&mut self) -> Result<()> {
        ensure!(
            self.offered && self.cube < board::MAX_CUBE_VALUE,
            "No valid double to take"
        );
        self.owner = self.player();
        self.cube *= 2;
        self.offered = false;
        Ok(())
    }

    pub fn drop_cube(&mut self) -> Result<Award> {
        ensure!(self.offered, "No double to drop");
        self.finish(self.on_roll, 1, 4)
    }

    pub fn resign(&mut self, level: i32) -> Result<Award> {
        ensure!(
            self.finished == 0 && !self.offered && (1..=3).contains(&level),
            "Invalid resignation"
        );
        let level = if self.jacoby() && self.owner < 0 {
            1
        } else {
            level
        };
        self.finish(1 - self.on_roll, level, 3)
    }

    pub fn roll(&mut self, [a, b]: [i32; 2]) -> Result<()> {
        ensure!(
            self.finished == 0
                && !self.offered
                && self.dice == [0, 0]
                && (1..=6).contains(&a)
                && (1..=6).contains(&b),
            "Invalid roll"
        );
        self.dice = [a.max(b), a.min(b)];
        Ok(())
    }

    pub fn play(&mut self, steps: &[(usize, usize)]) -> Result<Option<Award>> {
        ensure!(
            self.finished == 0 && !self.offered,
            "Checker play unavailable"
        );
        self.board = apply_checker_turn(&self.board, self.on_roll, self.dice, steps)?;
        self.dice = [0, 0];
        if let Some(level) =
            terminal_multiplier(&self.board, self.on_roll, self.jacoby() && self.owner < 0)
        {
            return self.finish(self.on_roll, level, 2).map(Some);
        }
        self.on_roll = 1 - self.on_roll;
        Ok(None)
    }

    fn finish(&mut self, winner: i32, level: i32, state: i32) -> Result<Award> {
        let points = self.cube * level;
        let score = &mut self.scores[winner as usize];
        *score = score.checked_add(points).context("Score overflow")?;
        self.offered = false;
        self.dice = [0, 0];
        self.finished = state;
        Ok(Award { winner, points })
    }
}

/// Single (1), gammon (2), or backgammon (3) multiplier for a terminal board
/// where `winner` (0 = White, 1 = Black) has borne off all checkers while the
/// opponent still has checkers remaining.
pub fn terminal_multiplier(board: &[i32; 26], winner: i32, jacoby_suppressed: bool) -> Option<i32> {
    if !matches!(winner, 0 | 1) {
        return None;
    }
    let white: i32 = board.iter().map(|n| (*n).max(0)).sum();
    let black: i32 = board.iter().map(|n| (-*n).max(0)).sum();
    let loser_count = match (winner, white, black) {
        (0, 0, n) if n > 0 => n,
        (1, n, 0) if n > 0 => n,
        _ => return None,
    };
    if jacoby_suppressed || loser_count < 15 {
        return Some(1);
    }
    let in_home_or_bar = if winner == 0 {
        board[0] < 0 || board[1..=6].iter().any(|n| *n < 0)
    } else {
        board[25] > 0 || board[19..=24].iter().any(|n| *n > 0)
    };
    Some(if in_home_or_bar { 3 } else { 2 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cube_response_and_crawford() {
        let mut game = Game::open(5, [2, 3], false, false, [3, 1]).unwrap();
        assert!(!game.can_double());
        game.play(&[(8, 5), (6, 5)]).unwrap();
        game.offer().unwrap();
        assert_eq!(game.player(), 0);
        let id = game.id();
        let mut taken = Game::restore(&id, false).unwrap();
        taken.take().unwrap();
        assert_eq!(taken.player(), 1);
        assert_eq!(taken.owner, 0);
        assert!(!taken.can_double());
        assert_eq!(taken.resign(1).unwrap().points, 2);
        let result = game.drop_cube().unwrap();
        assert_eq!((result.winner, result.points), (1, 1));
        assert_eq!(game.scores, [2, 4]);
        for used in [false, true] {
            let mut next = Game::open(5, game.scores, used, false, [1, 5]).unwrap();
            next.play(&[(13, 8), (24, 23)]).unwrap();
            assert_eq!(next.can_double(), used);
        }
    }

    #[test]
    fn blocked_roll_bearoff_and_jacoby() {
        let mut game = Game::open(0, [0, 0], false, false, [1, 6]).unwrap();
        game.board = [0; 26];
        game.board[0] = -15;
        game.board[1] = 2;
        game.board[6] = 2;
        assert!(game.play(&[]).unwrap().is_none());
        assert_eq!(game.player(), 0);
        game.board[1] = 1;
        game.board[6] = 0;
        game.roll([4, 3]).unwrap();
        assert_eq!(game.play(&[(1, 0)]).unwrap().unwrap().points, 1);
        let mut game = Game::open(0, [0, 0], false, true, [6, 2]).unwrap();
        game.board = [0; 26];
        game.board[0] = -15;
        game.board[1] = 1;
        assert_eq!(game.play(&[(1, 0)]).unwrap().unwrap().points, 3);
    }
}
