//! Reads of the move catalog on the SQLite library.
//!
//! A match imported before the library kept move catalogs is catalogued from
//! its stored source when its decisions are read. PostgreSQL answers 503
//! until its browse-index worker has catalogued it; a library runs no such
//! worker.

use super::{GameDecisions, StoredMove};
use crate::{
    api::AppState,
    domain_error::DomainError,
    sqlite_store::codec::{Board, Flag, Id},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

/// The columns [`stored_move`] reads, of a `match_moves` row named `alias`.
pub(crate) fn columns(alias: &str) -> String {
    [
        "id",
        "match_uuid",
        "game_no",
        "move_no",
        "kind",
        "player",
        "notation",
        "position_uuid",
        "board",
        "die1",
        "die2",
        "position_id",
        "gnubg_match_id",
    ]
    .map(|column| format!("{alias}.{column}"))
    .join(", ")
}

/// The source move whose [`columns`] start at column `at`, or `None` when
/// they are null, as a left join without a match leaves them.
pub(crate) fn stored_move(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<StoredMove>> {
    let Some(id) = row.get::<_, Option<Id>>(at)? else {
        return Ok(None);
    };
    Ok(Some(StoredMove {
        id: id.0,
        match_uuid: row.get::<_, Id>(at + 1)?.0,
        game_no: row.get(at + 2)?,
        move_no: row.get(at + 3)?,
        kind: row.get(at + 4)?,
        player: row.get(at + 5)?,
        notation: row.get(at + 6)?,
        position_uuid: row.get::<_, Option<Id>>(at + 7)?.map(Uuid::from),
        board: row.get::<_, Board>(at + 8)?.points(),
        dice: vec![row.get(at + 9)?, row.get(at + 10)?],
        position_id: row.get(at + 11)?,
        gnubg_match_id: row.get(at + 12)?,
    }))
}

fn required_move(row: &Row<'_>) -> rusqlite::Result<StoredMove> {
    stored_move(row, 0).map(|found| found.expect("a match_moves row"))
}

/// Refuse to review a match of an unfinished competition.
pub(crate) fn review_blocked(db: &Connection, match_id: Uuid) -> Result<(), DomainError> {
    if crate::play::review_blocked(db, match_id)? {
        return Err(DomainError::invalid(
            "Complete the competition match before requesting analysis",
        ));
    }
    Ok(())
}

/// [`load_game_decisions`](super::load_game_decisions) on a library.
pub(crate) async fn game_decisions(
    state: &AppState,
    match_id: Uuid,
    game_no: i32,
) -> Result<GameDecisions, DomainError> {
    let library = state.library().expect("a library");
    let cataloged = library
        .read(move |db| {
            review_blocked(db, match_id)?;
            Ok::<_, DomainError>(
                db.query_row(
                    "SELECT moves_cataloged FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get::<_, Flag>(0).map(|flag| flag.0),
                )
                .optional()?,
            )
        })
        .await?
        .ok_or_else(DomainError::missing)?;
    if !cataloged {
        crate::store::matches_sqlite::ensure_source_catalogs(library, match_id).await?;
    }
    library
        .read(move |db| {
            review_blocked(db, match_id)?;
            let game_id = db
                .query_row(
                    "SELECT id FROM match_games WHERE match_uuid = ?1 AND game_no = ?2",
                    params![Id(match_id), game_no],
                    |row| row.get::<_, Id>(0),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?
                .0;
            let items = db
                .prepare(&format!(
                    "SELECT {} FROM match_moves e WHERE e.match_uuid = ?1 AND e.game_no = ?2
                     ORDER BY e.move_no",
                    columns("e")
                ))?
                .query_map(params![Id(match_id), game_no], required_move)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(GameDecisions {
                game_id,
                game_no,
                items,
            })
        })
        .await
}

/// [`load_move`](super::load_move) on a library.
pub(crate) async fn load_move(state: &AppState, id: Uuid) -> Result<StoredMove, DomainError> {
    let library = state.library().expect("a library");
    library
        .read(move |db| {
            let found = db
                .query_row(
                    &format!("SELECT {} FROM match_moves e WHERE e.id = ?1", columns("e")),
                    [Id(id)],
                    required_move,
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            review_blocked(db, found.match_uuid)?;
            Ok(found)
        })
        .await
}
