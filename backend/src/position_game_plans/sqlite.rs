//! [`refresh`](super::refresh) of one saved position on the SQLite library.

use super::label;
use crate::{
    game_plan,
    sqlite_store::codec::{Board, Id},
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// Classify the saved position `position` under the current classifier
/// unless it already is. Returns whether a row was written.
pub(crate) fn refresh(db: &Connection, position: Uuid) -> Result<bool> {
    let row: Option<(Board, i32)> = db
        .query_row(
            "SELECT p.board, p.player FROM saved_positions s
             JOIN positions p ON p.id = s.position_uuid
             WHERE s.position_uuid = ?2 AND NOT EXISTS (SELECT 1 FROM position_game_plans c
                 WHERE c.position_uuid = p.id AND c.classifier = ?1)",
            params![game_plan::CLASSIFIER, Id(position)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((board, player)) = row else {
        return Ok(false);
    };
    let plan = game_plan::classify_for_player(&board.points(), player).map(label);
    db.execute(
        "INSERT INTO position_game_plans (position_uuid, classifier, game_plan)
         VALUES (?1, ?2, ?3) ON CONFLICT (position_uuid, classifier) DO NOTHING",
        params![Id(position), game_plan::CLASSIFIER, plan],
    )?;
    Ok(true)
}
