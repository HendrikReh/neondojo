//! Reads of the move catalog on the SQLite library.

use super::{GameDecisions, StoredMove};
use crate::{
    api::AppState,
    domain_error::DomainError,
    sqlite_store::codec::{Board, Id},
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
    let library = state.library();
    library
        .read(move |db| {
            review_blocked(db, match_id)?;
            let exists: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1)",
                [Id(match_id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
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
    let library = state.library();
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

/// One indexed read per game. Card identity includes Match ID and the
/// no-cube rule. A note or bookmark belongs to an occurrence instead.
pub(crate) async fn history_marks(
    state: &AppState,
    match_id: Uuid,
    game_no: i32,
) -> Result<std::collections::HashMap<Uuid, super::HistoryMarks>, DomainError> {
    const SIGNATURE: &str = crate::learning::card_signature_sql!(
        "p.position_id",
        "p.gnubg_match_id",
        "'checker'",
        "g.cube_enabled IS FALSE"
    );
    state
        .library()
        .read(move |db| {
            review_blocked(db, match_id)?;
            let mut stmt = db.prepare(&format!(
                "SELECT coalesce(p.id, e.id),
                    EXISTS(SELECT 1 FROM annotations a
                        WHERE a.position_uuid = p.id AND (a.comment <> '' OR a.tags <> '[]'))
                    OR EXISTS(SELECT 1 FROM annotations a
                        WHERE a.move_uuid = e.id AND (a.comment <> '' OR a.tags <> '[]')),
                    EXISTS(SELECT 1 FROM saved_positions s WHERE s.position_uuid = p.id),
                    EXISTS(SELECT 1 FROM learning_cards c JOIN deck_cards dc ON dc.card_id = c.id
                        WHERE c.signature = {SIGNATURE}),
                    EXISTS(SELECT 1 FROM jobs j WHERE j.match_uuid = e.match_uuid AND j.kind = 'rollout'
                        AND j.result ->> 'occurrence_id' = nd_uuid(coalesce(p.id, e.id))
                        AND j.status = 'completed')
                 FROM match_moves e
                 LEFT JOIN positions p ON p.id = e.position_uuid
                 JOIN match_games g ON g.match_uuid = e.match_uuid AND g.game_no = e.game_no
                 WHERE e.match_uuid = ?1 AND e.game_no = ?2"
            ))?;
            let rows = stmt
                .query_map(params![Id(match_id), game_no], |row| {
                    Ok((
                        row.get::<_, Id>(0)?.0,
                        super::HistoryMarks {
                            note: row.get(1)?,
                            bookmark: row.get(2)?,
                            card: row.get(3)?,
                            rollout: row.get(4)?,
                        },
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
        .await
}
