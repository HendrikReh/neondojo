//! Find and refresh game plans for saved positions.

use super::label;
use crate::{
    game_plan,
    sqlite_store::codec::{Board, Id},
};
use anyhow::Result;
use rusqlite::{Connection, params};
use uuid::Uuid;

const MISSING: &str = "FROM saved_positions s
    CROSS JOIN positions p ON p.id = s.position_uuid JOIN matches m ON m.id = p.match_uuid
    WHERE NOT EXISTS (SELECT 1 FROM position_game_plans c
        WHERE c.position_uuid = p.id AND c.classifier = ?1)";

/// Whether a saved position, in collection `database` if given, has no plan
/// under the current classifier.
pub(crate) fn pending(db: &Connection, database: Option<Uuid>) -> Result<bool> {
    Ok(db.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 {MISSING}
                 AND (?2 IS NULL OR coalesce(m.source_database_id, m.database_id) = ?2))"
        ),
        params![game_plan::CLASSIFIER, database.map(Id)],
        |row| row.get(0),
    )?)
}

/// Classify the saved position `position`, or every saved position when
/// `None`, that has no plan under the current classifier. Returns whether a
/// row was written.
pub(crate) fn refresh(db: &Connection, position: Option<Uuid>) -> Result<bool> {
    let id = position.map(Id);
    let (filter, args) = if id.is_some() {
        (
            " AND s.position_uuid = ?2",
            params![game_plan::CLASSIFIER, id],
        )
    } else {
        ("", params![game_plan::CLASSIFIER])
    };
    let rows: Vec<(Id, Board, i32)> = db
        .prepare_cached(&format!("SELECT p.id, p.board, p.player {MISSING}{filter}"))?
        .query_map(args, |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut insert = db.prepare_cached(
        "INSERT INTO position_game_plans (position_uuid, classifier, game_plan)
         VALUES (?1, ?2, ?3) ON CONFLICT (position_uuid, classifier) DO NOTHING",
    )?;
    for (id, board, player) in &rows {
        let plan = game_plan::classify_for_player(&board.points(), *player).map(label);
        insert.execute(params![id, game_plan::CLASSIFIER, plan])?;
    }
    Ok(!rows.is_empty())
}
