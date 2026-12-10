//! Set up a decision independently of a match file. Each saved setup gets its
//! own occurrence so analyses, notes, and study cards remain tied to their setup.

use crate::{
    backgammon::{
        board,
        ids::{self, Field, MatchId},
    },
    domain_error::DomainError,
    model::Position,
    position_bookmarks::sqlite::save_on,
    position_retention::COLLECTION_DATABASE_ID,
    sqlite_store::{
        Store,
        codec::{Board, Flag, Id, Micros},
    },
    store::matches_sqlite::get_position,
};
use rusqlite::params;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionSetup {
    /// Absolute colors: white counts positive, black counts negative.
    pub board: [i32; 26],
    pub player: i32,
    /// [0, 0] means the player has not rolled.
    pub dice: [i32; 2],
    /// 0 for money play.
    pub length: i32,
    pub scores: [i32; 2],
    pub cube_value: i32,
    /// 0 White, 1 Black, 3 centered.
    pub cube_owner: i32,
    pub cube_enabled: bool,
    pub crawford: bool,
    pub jacoby: bool,
}

impl Default for PositionSetup {
    fn default() -> Self {
        Self {
            board: [0; 26],
            player: 0,
            dice: [0; 2],
            length: 0,
            scores: [0; 2],
            cube_value: 1,
            cube_owner: 3,
            cube_enabled: true,
            crawford: false,
            jacoby: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionSetupError {
    Board,
    Player,
    Dice,
    Score,
    Crawford,
    Cube,
}

impl From<PositionSetupError> for DomainError {
    fn from(error: PositionSetupError) -> Self {
        Self::invalid(match error {
            PositionSetupError::Board => "Invalid active checker arrangement",
            PositionSetupError::Player => "Invalid player on roll",
            PositionSetupError::Dice => "Invalid dice",
            PositionSetupError::Score => "Invalid match length or score",
            PositionSetupError::Crawford => "Invalid Crawford score",
            PositionSetupError::Cube => "Invalid cube value or owner",
        })
    }
}

impl PositionSetup {
    pub fn match_id(&self) -> String {
        ids::match_id(
            self.length,
            self.scores,
            self.cube_value,
            self.cube_owner,
            self.crawford,
            self.length == 0 && self.jacoby,
            self.player,
            self.dice,
        )
    }

    pub fn validate(&self) -> Result<(), PositionSetupError> {
        if board::validate_active(&self.board).is_err() {
            return Err(PositionSetupError::Board);
        }
        if !matches!(self.player, 0 | 1) {
            return Err(PositionSetupError::Player);
        }
        if self.dice != [0, 0] && !self.dice.iter().all(|d| (1..=6).contains(d)) {
            return Err(PositionSetupError::Dice);
        }
        let max_score = self.length.saturating_sub(1).max(0);
        if !(0..=32767).contains(&self.length)
            || !self.scores.iter().all(|s| (0..=max_score).contains(s))
        {
            return Err(PositionSetupError::Score);
        }
        if self.crawford
            && (self.length < 2 || self.scores.iter().filter(|&&s| s == max_score).count() != 1)
        {
            return Err(PositionSetupError::Crawford);
        }
        if !board::is_valid_cube_value(self.cube_value)
            || !matches!(self.cube_owner, 0 | 1 | 3)
            || (self.cube_value == 1 && self.cube_owner != 3)
            || ((!self.cube_enabled || self.crawford) && self.cube_value != 1)
        {
            return Err(PositionSetupError::Cube);
        }
        Ok(())
    }
}

pub(crate) async fn load(library: &Store, id: Uuid) -> Result<PositionSetup, DomainError> {
    library
        .read(move |db| {
            let position = get_position(db, id)?.ok_or_else(DomainError::missing)?;
            let context = MatchId::decode(&position.gnubg_match_id)
                .ok_or_else(|| DomainError::invalid("Invalid GNUbg Match ID"))?;
            let cube_enabled = db.query_row(
                "SELECT g.cube_enabled FROM positions p LEFT JOIN match_games g
               ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
             WHERE p.id = ?1",
                [Id(id)],
                |row| row.get::<_, Option<Flag>>(0),
            )?;
            let owner = context.get(Field::CUBE_OWNER);
            Ok(PositionSetup {
                board: position
                    .board
                    .try_into()
                    .map_err(|_| DomainError::invalid("Invalid board"))?,
                player: position.player,
                dice: [context.get(Field::DIE_0), context.get(Field::DIE_1)],
                length: context.get(Field::LENGTH),
                scores: [context.get(Field::SCORE_0), context.get(Field::SCORE_1)],
                cube_value: 1 << context.get(Field::CUBE_LOG2),
                cube_owner: if owner < 2 { owner } else { 3 },
                cube_enabled: cube_enabled.is_none_or(|enabled| enabled.0),
                crawford: context.get(Field::CRAWFORD) != 0,
                jacoby: context.get(Field::NO_JACOBY) == 0,
            })
        })
        .await
}

pub(crate) async fn save(
    library: &Store,
    name: String,
    setup: PositionSetup,
) -> Result<Position, DomainError> {
    setup.validate()?;
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 240 {
        return Err(DomainError::invalid(
            "A position name must contain 1 to 240 characters",
        ));
    }
    let board = Board::from_points(&setup.board).map_err(DomainError::invalid)?;
    let position_id = ids::position_id(&setup.board, setup.player);
    let match_id = setup.match_id();
    let mut dice = setup.dice;
    dice.sort_unstable_by(|a, b| b.cmp(a));

    library.write(move |tx| {
        let host_id = Uuid::new_v4();
        let id = Uuid::new_v4();
        let match_no: i64 = tx.query_row(
            "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no' RETURNING value",
            [], |row| row.get(0),
        )?;
        // A self-reference distinguishes an authored position from a retained source match.
        tx.execute(
            "INSERT INTO matches (
                 id, filename, format, sha256, white, black, match_length, position_count,
                 created_at, database_id, display_name, collection_only, source_match_id,
                 source_match_no, source_database_id, source_database_name, match_no, original, sgf
             ) VALUES (
                 ?1, ?2, 'sgf', ?3, 'White', 'Black', ?4, 1,
                 ?5, ?6, ?2, 1, ?1, ?7, ?6, 'Position editor', ?7, x'', ''
             )",
            params![Id(host_id), name, format!("manual:{host_id}"), setup.length,
                Micros(tx.now()), Id(COLLECTION_DATABASE_ID), match_no],
        )?;
        tx.execute(
            "INSERT INTO match_games
                 (id, match_uuid, game_no, position_count, white_score, black_score, crawford, cube_enabled)
             VALUES (?1, ?2, 1, 1, ?3, ?4, ?5, ?6)",
            params![Id(Uuid::new_v4()), Id(host_id), setup.scores[0], setup.scores[1],
                Flag(setup.crawford), Flag(setup.cube_enabled)],
        )?;
        tx.execute(
            "INSERT INTO positions (
                 id, match_uuid, ordinal, game_no, ply, player, die1, die2, board,
                 position_id, gnubg_match_id, notation
             ) VALUES (?1, ?2, 0, 1, 1, ?3, ?4, ?5, ?6, ?7, ?8, '')",
            params![Id(id), Id(host_id), setup.player, dice[0], dice[1], board, position_id, match_id],
        )?;
        save_on(tx, id)?;
        get_position(tx, id)?.ok_or_else(DomainError::missing)
    }).await
}
