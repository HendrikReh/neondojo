//! Reads of imported analyses on the SQLite library.
//!
//! A match imported before the library kept its imported analyses has them
//! catalogued from its stored source when they are first read. PostgreSQL
//! answers 503 until its browse-index worker has catalogued them; a library
//! runs no such worker.

use super::{ImportedAnalysisRecord, ImportedAnalysisSummary};
use crate::{
    api::AppState,
    domain_error::DomainError,
    move_catalog::sqlite::review_blocked,
    sqlite_store::{
        Store,
        codec::{Flag, Id, Json},
    },
    store::matches_sqlite::ensure_imported_catalog,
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

/// Whether the imported analyses of `match_id` are catalogued.
pub(crate) fn loaded(db: &Connection, match_id: Uuid) -> Result<Option<bool>> {
    Ok(db
        .query_row(
            "SELECT imported_analysis_loaded FROM matches WHERE id = ?1",
            [Id(match_id)],
            |row| row.get::<_, Flag>(0).map(|flag| flag.0),
        )
        .optional()?)
}

/// Catalog the imported analyses of `match_id` unless `loaded` says they are.
pub(crate) async fn catalog_unless(
    library: &Store,
    match_id: Uuid,
    loaded: bool,
) -> Result<(), DomainError> {
    if !loaded {
        ensure_imported_catalog(library, match_id).await?;
    }
    Ok(())
}

/// [`load_match_summary`](super::load_match_summary) on a library.
pub(crate) async fn match_summary(
    state: &AppState,
    id: Uuid,
) -> Result<ImportedAnalysisSummary, DomainError> {
    let library = state.library().expect("a library");
    let found = library
        .read(move |db| {
            review_blocked(db, id)?;
            Ok::<_, DomainError>(loaded(db, id)?)
        })
        .await?
        .ok_or_else(DomainError::missing)?;
    catalog_unless(library, id, found).await?;
    library
        .read(move |db| {
            review_blocked(db, id)?;
            let format: String = db
                .query_row(
                    "SELECT format FROM matches WHERE id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            let (count, checker, cube) = db.query_row(
                "SELECT count(*), count(*) FILTER (WHERE kind = 'checker'),
                     count(*) FILTER (WHERE kind = 'cube')
                 FROM imported_analyses WHERE match_uuid = ?1",
                [Id(id)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            // PostgreSQL's `array_agg(DISTINCT …)` sorts by the database's
            // collation; the servers NeonDojo runs on compare bytes.
            let distinct = |field: &str| -> rusqlite::Result<Vec<String>> {
                db.prepare(&format!(
                    "SELECT DISTINCT CAST(data ->> '{field}' AS TEXT) AS value
                     FROM imported_analyses
                     WHERE match_uuid = ?1 AND value IS NOT NULL ORDER BY value"
                ))?
                .query_map([Id(id)], |row| row.get(0))?
                .collect()
            };
            Ok(ImportedAnalysisSummary::of(
                format,
                count,
                checker,
                cube,
                distinct("engine")?,
                distinct("depth")?,
            ))
        })
        .await
}

/// [`load_position_records`](super::load_position_records) on a library.
pub(crate) async fn position_records(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<ImportedAnalysisRecord>, DomainError> {
    let library = state.library().expect("a library");
    let owner = move |db: &Connection| -> Result<Uuid, DomainError> {
        let match_id = db
            .query_row(
                "SELECT match_uuid FROM positions WHERE id = ?1",
                [Id(id)],
                |row| row.get::<_, Id>(0),
            )
            .optional()?
            .ok_or_else(DomainError::missing)?
            .0;
        review_blocked(db, match_id)?;
        Ok(match_id)
    };
    let (match_id, found) = library
        .read(move |db| {
            let match_id = owner(db)?;
            let found = loaded(db, match_id)?.ok_or_else(DomainError::missing)?;
            Ok::<_, DomainError>((match_id, found))
        })
        .await?;
    catalog_unless(library, match_id, found).await?;
    library
        .read(move |db| {
            let match_id = owner(db)?;
            Ok(records(db, match_id, Some(id), None, false)?)
        })
        .await
}

/// [`load_move_records`](super::load_move_records) on a library.
pub(crate) async fn move_records(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<ImportedAnalysisRecord>, DomainError> {
    let library = state.library().expect("a library");
    let source_move = move |db: &Connection| -> Result<(Uuid, i32, i32, bool), DomainError> {
        let (match_id, game_no, move_no, loaded) = db
            .query_row(
                "SELECT mm.match_uuid, mm.game_no, mm.move_no, m.imported_analysis_loaded
                 FROM match_moves mm JOIN matches m ON m.id = mm.match_uuid WHERE mm.id = ?1",
                [Id(id)],
                |row| {
                    Ok((
                        row.get::<_, Id>(0)?.0,
                        row.get(1)?,
                        row.get(2)?,
                        row.get::<_, Flag>(3)?.0,
                    ))
                },
            )
            .optional()?
            .ok_or_else(DomainError::missing)?;
        review_blocked(db, match_id)?;
        Ok((match_id, game_no, move_no, loaded))
    };
    let (match_id, _, _, found) = library.read(source_move).await?;
    catalog_unless(library, match_id, found).await?;
    library
        .read(move |db| {
            let (match_id, game_no, move_no, _) = source_move(db)?;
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
