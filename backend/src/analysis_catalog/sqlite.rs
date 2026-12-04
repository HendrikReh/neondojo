//! The analysis catalog on the SQLite library: the catalog page, the
//! displayed analysis and its deletion, the selected result of a position,
//! and the position jobs of the analysis view.
//!
//! The library writes here what PostgreSQL derives in triggers:
//!
//! | PostgreSQL trigger | Here |
//! | --- | --- |
//! | `imported_analyses_revision_delete` | [`delete_entry`] gives the match's imported analysis a new revision when it deletes rows |
//! | `move_analyses_revision_delete`, `match_analysis_games_revision_delete` | none: they fire for a deleted job, whose revision row goes with it |
//!
//! A match imported before the library kept its imported analyses has them
//! catalogued from its stored source when they are first read, as the move
//! catalog does. PostgreSQL answers 503 until its browse-index worker has
//! catalogued them; a library runs no such worker.

use super::{
    AnalysisCatalogEntry, AnalysisCatalogPage, AnalysisCatalogQuery, AnalysisSelection,
    AnalysisSelectionUpdate, Cursor, SelectedAnalysis, SelectedPositionAnalysis,
    results::{game_decision, position_job_analysis},
};
use crate::{
    api::{AppState, MatchAnalysisEngine},
    domain_error::DomainError,
    imported_analysis::sqlite::{catalog_unless, loaded, records},
    jobs::sqlite::{JOB, get_job, job},
    library::derived,
    model::{Job, Position},
    move_catalog::sqlite::review_blocked,
    sqlite_store::codec::{Flag, Id, Json, Micros},
    store::matches_sqlite::{POSITION, ensure_imported_catalog, get_position, position},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use uuid::Uuid;

/// The columns of a catalog entry `a` of `analysis_catalog_sources` and its
/// job `j`, which [`entry`] reads: the job's [`JOB`] columns first.
fn entry_columns() -> String {
    let job = JOB
        .split(',')
        .map(|column| format!("j.{}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{job}, a.analysis_id, a.source, a.scope, a.engine,
         CASE WHEN j.id IS NOT NULL THEN j.plies || '-ply' ELSE a.depth END,
         a.game_no, a.position_id, a.created_at, a.status, a.complete, a.checker_count,
         a.cube_count"
    )
}

/// The job columns [`entry_columns`] starts with.
const JOB_COLUMNS: usize = 16;

/// A catalog entry read with [`entry_columns`].
fn entry(row: &Row<'_>) -> rusqlite::Result<AnalysisCatalogEntry> {
    let at = JOB_COLUMNS;
    Ok(AnalysisCatalogEntry {
        job: match row.get::<_, Option<Id>>(1)? {
            Some(_) => Some(job(row)?),
            None => None,
        },
        id: row.get(at)?,
        source: row.get(at + 1)?,
        scope: row.get(at + 2)?,
        engine: row.get(at + 3)?,
        depth: row.get(at + 4)?,
        game_no: row.get(at + 5)?,
        position_id: row.get::<_, Option<Id>>(at + 6)?.map(Uuid::from),
        created_at: row.get::<_, Micros>(at + 7)?.0,
        status: row.get(at + 8)?,
        complete: row.get(at + 9)?,
        checker_count: row.get(at + 10)?,
        cube_count: row.get(at + 11)?,
    })
}

/// [`entry_on`](super::entry_on) on a library.
fn entry_of(
    db: &Connection,
    match_id: Uuid,
    analysis_id: &str,
) -> rusqlite::Result<Option<AnalysisCatalogEntry>> {
    db.query_row(
        &format!(
            "SELECT {} FROM analysis_catalog_sources a LEFT JOIN jobs j ON j.id = a.job_id
             WHERE a.match_id = ?1 AND a.analysis_id = ?2",
            entry_columns()
        ),
        params![Id(match_id), analysis_id],
        entry,
    )
    .optional()
}

/// Whether the imported analyses of `match_id` are catalogued, after the
/// review gate; the match has to exist.
fn match_loaded(db: &Connection, match_id: Uuid) -> Result<bool, DomainError> {
    review_blocked(db, match_id)?;
    loaded(db, match_id)?.ok_or_else(DomainError::missing)
}

/// [`list_catalog`](super::list_catalog) on a library, with the validated
/// page size `limit`.
pub(super) async fn list_catalog(
    state: &AppState,
    id: Uuid,
    query: AnalysisCatalogQuery,
    limit: i64,
) -> Result<AnalysisCatalogPage, DomainError> {
    let library = state.library().expect("a library");
    let found = library.read(move |db| match_loaded(db, id)).await?;
    catalog_unless(library, id, found).await?;
    library
        .read(move |db| {
            review_blocked(db, id)?;
            let revision: i64 = db
                .query_row(
                    "SELECT source_revision FROM matches WHERE id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            if let Some(position) = query.position_id {
                let belongs: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM positions WHERE id = ?1 AND match_uuid = ?2)",
                    params![Id(position), Id(id)],
                    |row| row.get(0),
                )?;
                if !belongs {
                    return Err(DomainError::invalid(
                        "Position does not belong to this match",
                    ));
                }
            }
            let cursor = Cursor::read(&query, id, revision)?;
            let selected_id: Option<String> = db
                .query_row(
                    "SELECT analysis_id FROM analysis_selections WHERE match_id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )
                .optional()?;
            let effective_id: Option<String> = db
                .query_row(
                    "SELECT analysis_id FROM effective_analysis_selections WHERE match_id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )
                .optional()?;
            let selected = match effective_id {
                Some(key) => entry_of(db, id, &key)?,
                None => None,
            };
            let mut items = db
                .prepare(&format!(
                    "SELECT {} FROM analysis_catalog_sources a LEFT JOIN jobs j ON j.id = a.job_id
                     WHERE a.match_id = ?1
                         AND (?2 IS NULL OR a.scope <> 'position' OR a.position_id = ?2)
                         AND (?3 IS NULL OR (a.created_at, a.analysis_id) < (?3, ?4))
                     ORDER BY a.created_at DESC, a.analysis_id DESC LIMIT ?5",
                    entry_columns()
                ))?
                .query_map(
                    params![
                        Id(id),
                        query.position_id.map(Id),
                        cursor.as_ref().map(|c| Micros(c.created_at)),
                        cursor.as_ref().map(|c| c.id.as_str()),
                        limit + 1
                    ],
                    entry,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let next_cursor = Cursor::after(&mut items, limit, &query, id, revision)?;
            Ok(AnalysisCatalogPage {
                match_id: id,
                source_revision: revision,
                items,
                selected,
                selected_id,
                next_cursor,
            })
        })
        .await
}

/// [`delete_analysis_entry`](super::delete_analysis_entry) on a library,
/// with a validated `source_revision`.
pub(super) async fn delete_entry(
    state: &AppState,
    id: Uuid,
    analysis_id: String,
    source_revision: i64,
) -> Result<(), DomainError> {
    let library = state.library().expect("a library");
    library
        .write(move |tx| {
            let revision: i64 = tx
                .query_row(
                    "SELECT source_revision FROM matches WHERE id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            review_blocked(tx, id)?;
            if revision != source_revision {
                return Err(DomainError::conflict("The match source has changed"));
            }
            let job_id = tx
                .query_row(
                    "SELECT job_id FROM analysis_catalog_sources
                     WHERE match_id = ?1 AND analysis_id = ?2",
                    params![Id(id), analysis_id],
                    |row| row.get::<_, Option<Id>>(0),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            if let Some(job_id) = job_id {
                let deleted = tx.execute(
                    "DELETE FROM jobs WHERE id = ?1 AND status IN ('completed', 'failed')",
                    [job_id],
                )?;
                if deleted == 0 {
                    return Err(DomainError::conflict(
                        "The analysis is no longer available for deletion",
                    ));
                }
            } else {
                // The original artifact and its loaded marker remain available for export.
                // Keeping the marker prevents lazy catalog reads from restoring deleted values.
                let deleted = tx.execute(
                    "DELETE FROM imported_analyses WHERE match_uuid = ?1",
                    [Id(id)],
                )?;
                if deleted > 0 {
                    derived::mark_imported_analysis_rows(tx, &[id])?;
                }
            }
            tx.execute(
                "DELETE FROM analysis_selections WHERE match_id = ?1 AND analysis_id = ?2",
                params![Id(id), analysis_id],
            )?;
            Ok(())
        })
        .await?;
    state.wake_browse_match(id);
    Ok(())
}

/// [`select_analysis`](super::select_analysis) on a library.
pub(super) async fn select_analysis(
    state: &AppState,
    id: Uuid,
    request: AnalysisSelectionUpdate,
) -> Result<AnalysisSelection, DomainError> {
    let library = state.library().expect("a library");
    library.read(move |db| review_blocked(db, id)).await?;
    if !ensure_imported_catalog(library, id).await? {
        return Err(DomainError::missing());
    }
    let key = request.analysis_id.clone();
    library
        .write(move |tx| {
            let exists: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
            review_blocked(tx, id)?;
            match key.as_deref() {
                Some(key) => {
                    resolve_selection(tx, id, Some(key))?;
                    tx.execute(
                        "INSERT INTO analysis_selections (match_id, analysis_id, source_revision,
                             updated_at)
                         SELECT id, ?2, source_revision, ?3 FROM matches WHERE id = ?1
                         ON CONFLICT (match_id) DO UPDATE SET analysis_id = excluded.analysis_id,
                             source_revision = excluded.source_revision,
                             updated_at = excluded.updated_at",
                        params![Id(id), key, Micros(tx.now())],
                    )?;
                }
                None => {
                    tx.execute(
                        "DELETE FROM analysis_selections WHERE match_id = ?1",
                        [Id(id)],
                    )?;
                }
            }
            Ok(())
        })
        .await?;
    state.wake_browse_match(id);
    Ok(AnalysisSelection {
        match_id: id,
        analysis_id: request.analysis_id,
    })
}

/// [`resolve_selection_on`](super::resolve_selection_on) on a library: the
/// analysis `requested`, or the match's stored or automatic selection.
pub(crate) fn resolve_selection(
    db: &Connection,
    match_id: Uuid,
    requested: Option<&str>,
) -> Result<Option<SelectedAnalysis>, DomainError> {
    review_blocked(db, match_id)?;
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1)",
        [Id(match_id)],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(DomainError::missing());
    }
    let selected: Option<String> = match requested {
        Some(requested) => Some(requested.to_owned()),
        None => {
            let stored: Option<(String, bool)> = db
                .query_row(
                    "SELECT s.analysis_id, s.source_revision = m.source_revision
                     FROM analysis_selections s JOIN matches m ON m.id = s.match_id
                     WHERE s.match_id = ?1",
                    [Id(match_id)],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            match stored {
                Some((_, false)) => {
                    return Err(DomainError::invalid(
                        "Selected analysis belongs to an older source revision",
                    ));
                }
                Some((key, true)) => Some(key),
                None => None,
            }
        }
    };
    let source = |row: &Row<'_>| -> rusqlite::Result<(String, Option<Uuid>)> {
        Ok((row.get(0)?, row.get::<_, Option<Id>>(1)?.map(Uuid::from)))
    };
    let row = match selected {
        Some(key) => {
            let row = db
                .query_row(
                    "SELECT source, job_id FROM analysis_catalog_sources
                     WHERE match_id = ?1 AND analysis_id = ?2",
                    params![Id(match_id), key],
                    source,
                )
                .optional()?;
            if row.is_none() {
                return Err(DomainError::invalid(
                    "Selected analysis is unavailable or belongs to another source revision or match",
                ));
            }
            row
        }
        None => db
            .query_row(
                "SELECT source, job_id FROM effective_analysis_selections WHERE match_id = ?1",
                [Id(match_id)],
                source,
            )
            .optional()?,
    };
    match row {
        Some((source, None)) if source == "imported" => {
            Ok(Some(SelectedAnalysis::Imported { match_id }))
        }
        Some((_, Some(job_id))) => Ok(Some(SelectedAnalysis::Job(Box::new(
            get_job(db, job_id)?.ok_or_else(DomainError::missing)?,
        )))),
        _ => Ok(None),
    }
}

/// [`load_position_result`](super::load_position_result) on a library.
pub(super) async fn position_result(
    state: &AppState,
    id: Uuid,
    analysis_id: Option<String>,
) -> Result<Option<SelectedPositionAnalysis>, DomainError> {
    let library = state.library().expect("a library");
    let position_with_rule = move |db: &Connection| -> Result<Position, DomainError> {
        let position = db
            .query_row(
                &format!(
                    "SELECT {POSITION}, g.cube_enabled FROM positions p
                     LEFT JOIN match_games g ON g.match_uuid = p.match_uuid
                         AND g.game_no = p.game_no
                     WHERE p.id = ?1"
                ),
                [Id(id)],
                |row| {
                    let mut found = position(row, 0)?;
                    found.cube_enabled = row.get::<_, Option<Flag>>(12)?.map(|flag| flag.0);
                    Ok(found)
                },
            )
            .optional()?
            .ok_or_else(DomainError::missing)?;
        Ok(position)
    };
    let (match_id, found) = library
        .read(move |db| {
            let position = position_with_rule(db)?;
            Ok::<_, DomainError>((position.match_uuid, match_loaded(db, position.match_uuid)?))
        })
        .await?;
    catalog_unless(library, match_id, found).await?;
    library
        .read(move |db| {
            let position = position_with_rule(db)?;
            match_loaded(db, position.match_uuid)?;
            let Some(selected) =
                resolve_selection(db, position.match_uuid, analysis_id.as_deref())?
            else {
                return Ok(None);
            };
            let key = selected.id();
            let Some(entry) = entry_of(db, position.match_uuid, &key)? else {
                return Ok(None);
            };
            let mut response = SelectedPositionAnalysis::of(key, id, entry);
            match selected {
                SelectedAnalysis::Imported { match_id } => {
                    response.records = records(db, match_id, Some(id), None, true)?;
                    if response.records.is_empty() {
                        return Ok(None);
                    }
                }
                SelectedAnalysis::Job(job) if job.kind == "analysis" => {
                    let Some((analysis, unit)) = position_job_analysis(*job, &position) else {
                        return Ok(None);
                    };
                    response.native_checker_equity_kind = unit;
                    response.analysis = Some(analysis);
                }
                SelectedAnalysis::Job(job) => {
                    let row: Option<(Value, f64, Option<bool>)> = db
                        .query_row(
                            "SELECT a.data, a.equity_loss, c.summary ->> 'cube_enabled'
                             FROM move_analyses a
                             JOIN match_analysis_games c
                                 ON c.job_id = a.job_id AND c.game_no = a.game_no
                             WHERE a.job_id = ?1 AND a.position_uuid = ?2 AND a.game_no = ?3
                                 AND a.player = ?4 AND a.kind = 'checker'
                                 AND (?5 IS NULL OR a.game_no = ?5)
                             ORDER BY a.id LIMIT 1",
                            params![
                                Id(job.id),
                                Id(id),
                                position.game_no,
                                position.player,
                                job.game_no
                            ],
                            |row| {
                                Ok((
                                    row.get::<_, Json<Value>>(0)?.0,
                                    row.get(1)?,
                                    row.get::<_, Option<bool>>(2)?,
                                ))
                            },
                        )
                        .optional()?;
                    let Some((decision, unit)) = row
                        .and_then(|(data, loss, rule)| game_decision(&position, data, loss, rule))
                    else {
                        return Ok(None);
                    };
                    response.decision = Some(decision);
                    response.native_checker_equity_kind = unit;
                }
            }
            Ok(Some(response.with_unit()))
        })
        .await
}

/// [`list_position_jobs`](super::list_position_jobs) on a library: the
/// newest analysis and dice job of the position's current source, optionally
/// of one engine.
pub(super) async fn position_jobs(
    state: &AppState,
    id: Uuid,
    engine_id: Option<MatchAnalysisEngine>,
) -> Result<Vec<Job>, DomainError> {
    let library = state.library().expect("a library");
    let engine = engine_id.as_ref().map(|engine| engine.id().to_owned());
    library
        .read(move |db| {
            let position = get_position(db, id)?.ok_or_else(DomainError::missing)?;
            review_blocked(db, position.match_uuid)?;
            Ok(db
                .prepare(&format!(
                    "SELECT {JOB} FROM (
                         SELECT j.*, row_number() OVER (
                             PARTITION BY j.kind ORDER BY j.created_at DESC, j.id DESC) AS n
                         FROM jobs j JOIN positions p ON p.id = j.position_uuid
                         JOIN matches m ON m.id = p.match_uuid
                             AND m.source_revision = j.source_revision
                         WHERE p.id = ?1 AND j.kind IN ('analysis', 'dice')
                             AND (?2 IS NULL
                                  OR coalesce(j.engine_snapshot ->> 'engine_id', 'gnubg') = ?2))
                     WHERE n = 1 ORDER BY kind"
                ))?
                .query_map(params![Id(id), engine], job)?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
}

/// [`remove_position_job`](super::remove_position_job) on a library.
pub(super) async fn remove_position_job(
    state: &AppState,
    id: Uuid,
    job_id: Uuid,
) -> Result<(), DomainError> {
    let library = state.library().expect("a library");
    library
        .write(move |tx| {
            let owner = tx
                .query_row(
                    "SELECT match_uuid FROM positions WHERE id = ?1",
                    [Id(id)],
                    |row| row.get::<_, Id>(0),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?
                .0;
            review_blocked(tx, owner)?;
            let (kind, status): (String, String) = tx
                .query_row(
                    "SELECT kind, status FROM jobs WHERE id = ?1 AND position_uuid = ?2",
                    params![Id(job_id), Id(id)],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            if kind != "dice" {
                return Err(DomainError::invalid(
                    "Only dice equity can be deleted here; delete checker analyses in the analysis catalog",
                ));
            }
            if status != "completed" && status != "failed" {
                return Err(DomainError::conflict(
                    "The dice equity calculation is still queued or running",
                ));
            }
            tx.execute("DELETE FROM jobs WHERE id = ?1", [Id(job_id)])?;
            Ok(())
        })
        .await
}
