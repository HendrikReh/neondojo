//! Reads of imported analyses on the SQLite library.

use super::ImportedAnalysisRecord;
use crate::{
    api::AppState,
    domain_error::DomainError,
    move_catalog::sqlite::review_blocked,
    sqlite_store::codec::{Id, Json},
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

/// The imported analyses of the match `match_id` in source order: of one
/// position, of one source move `(game_no, move_no)`, or all. `primary`
/// reads only each decision's primary record.
pub(crate) fn records(
    db: &Connection,
    match_id: Uuid,
    position: Option<Uuid>,
    source_move: Option<(i32, i32)>,
    primary: bool,
) -> Result<Vec<ImportedAnalysisRecord>> {
    let table = if primary {
        "primary_imported_analyses"
    } else {
        "imported_analyses"
    };
    let rows = db
        .prepare(&format!(
            "SELECT a.id, a.match_uuid, a.position_uuid, m.format, length(m.original) > 0,
                 a.data, nd_analysis_has_values(a.data)
             FROM {table} a JOIN matches m ON m.id = a.match_uuid
             WHERE a.match_uuid = ?1 AND (?2 IS NULL OR a.position_uuid = ?2)
                 AND (?3 IS NULL OR (a.game_no = ?3 AND a.source_move_no = ?4))
             ORDER BY a.source_ordinal"
        ))?
        .query_map(
            params![
                Id(match_id),
                position.map(Id),
                source_move.map(|m| m.0),
                source_move.map(|m| m.1)
            ],
            |row| {
                Ok((
                    row.get::<_, Id>(0)?.0,
                    row.get::<_, Id>(1)?.0,
                    row.get::<_, Option<Id>>(2)?.map(Uuid::from),
                    row.get::<_, String>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, Json<Value>>(5)?.0,
                    row.get::<_, bool>(6)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(
            |(id, match_uuid, position, format, original, data, evaluated)| {
                ImportedAnalysisRecord::read(
                    id, match_uuid, position, format, original, data, evaluated,
                )
            },
        )
        .collect()
}

/// [`load_move_records`](super::load_move_records) on a library.
pub(crate) async fn move_records(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<ImportedAnalysisRecord>, DomainError> {
    let library = state.library();
    library
        .read(move |db| {
            let (match_id, game_no, move_no) = db
                .query_row(
                    "SELECT mm.match_uuid, mm.game_no, mm.move_no
                     FROM match_moves mm WHERE mm.id = ?1",
                    [Id(id)],
                    |row| Ok((row.get::<_, Id>(0)?.0, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            review_blocked(db, match_id)?;
            Ok(records(
                db,
                match_id,
                None,
                Some((game_no, move_no)),
                false,
            )?)
        })
        .await
}
