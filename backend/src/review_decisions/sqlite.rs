//! Review decisions on the SQLite library: cursor and numbered pages, their
//! hit sets, and the batch review statistics and move assessments read. It
//! projects, grades, filters and pages the rows with the same code as
//! PostgreSQL.
//!
//! PostgreSQL answers a numbered page whose hit set is missing or stale with
//! a scan and leaves the hit set to its browse-index worker. A library runs
//! no such worker: it answers with the same scan and then builds the hit set
//! before it returns.

use super::{
    ALL_REVIEW_MAX, Cursor, HIT_PAGE_LIMIT, HITS_VERSION, Hit, ReviewDecision, ReviewDecisionPage,
    ReviewQuery, ReviewScope, Row, SCAN_LIMIT, ScanSpec, SelectedScope, all_review_query,
    decode_review_cursor, filtered_decision, finish_scan, hit_of, hit_page_ids,
    projection::MatchContext, requested_analysis, review_bounds, scan_batch, scope_key,
    single_position_review,
};
use crate::{
    analysis_catalog::{SelectedAnalysis, sqlite::resolve_selection},
    api::{ApiError, ApiResult},
    import::MatchFormat,
    move_catalog::sqlite::{columns as move_columns, review_blocked, stored_move},
    sqlite_store::{
        Store,
        codec::{Flag, Id, Json},
    },
    store::matches_sqlite::{POSITION, ensure_source_catalogs, position},
};
use anyhow::Context;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use uuid::Uuid;

/// [`require_cataloged_on`](super::require_cataloged_on) on a library: the
/// match exists and is reviewable, and its move and imported-analysis
/// catalogs are catalogued from its stored source when they are missing.
/// PostgreSQL answers 503 until its browse-index worker has catalogued them.
pub(crate) async fn require_cataloged(library: &Store, id: Uuid) -> ApiResult<()> {
    let found = library
        .read(move |db| {
            review_blocked(db, id)?;
            Ok::<_, ApiError>(db.query_row(
                "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1)",
                [Id(id)],
                |row| row.get::<_, bool>(0),
            )?)
        })
        .await?;
    if !found {
        return Err(ApiError::missing());
    }
    ensure_source_catalogs(library, id).await?;
    Ok(())
}

/// [`load_all_review_on`](super::load_all_review_on) inside a library read.
/// The caller has catalogued the match with [`require_cataloged`].
pub(crate) fn all_review(
    db: &Connection,
    id: Uuid,
    analysis_id: &str,
    game_no: Option<i32>,
    kind: Option<String>,
) -> ApiResult<Vec<ReviewDecision>> {
    let query = all_review_query(analysis_id, game_no, kind);
    let (limit, offset) = review_bounds(&query, ALL_REVIEW_MAX)?;
    let (page, _) = read_review(db, id, &query, limit, offset, false)?;
    if page.total.is_some_and(|total| total > ALL_REVIEW_MAX) {
        return Err(ApiError::invalid(
            "Analysis exceeds supported decision count",
        ));
    }
    Ok(page.items)
}

/// [`load_review`](super::load_review) on a library: a page of decisions,
/// numbered from a current hit set or scanned. A numbered page whose hit set
/// is missing or stale is scanned, and the hit set is built before the page
/// is returned.
pub(crate) async fn review(
    library: &Store,
    id: Uuid,
    query: ReviewQuery,
) -> ApiResult<ReviewDecisionPage> {
    let (limit, offset) = review_bounds(&query, 100)?;
    require_cataloged(library, id).await?;
    let (page, stale) = library
        .read(move |db| read_review(db, id, &query, limit, offset, true))
        .await?;
    if let Some(analysis_id) = stale
        && let Err(error) = refresh_hits(library, id, analysis_id.clone()).await
    {
        tracing::warn!(%id, %analysis_id, error = %error.1.error, "Failed to refresh review hit set");
    }
    Ok(page)
}

/// PostgreSQL's `read_review`: the page, and the analysis whose hit set a
/// numbered page found missing or stale when `track_stale`.
fn read_review(
    db: &Connection,
    id: Uuid,
    query: &ReviewQuery,
    limit: i64,
    offset: Option<i64>,
    track_stale: bool,
) -> ApiResult<(ReviewDecisionPage, Option<String>)> {
    let resolved = resolve_review_scope(db, id, query)?;
    let cursor = decode_review_cursor(query.after.as_deref(), &resolved.scope)?;
    if let Some(job) = resolved.job.as_ref().filter(|j| j.kind == "analysis") {
        let found = db
            .query_row(
                &format!(
                    "SELECT {POSITION} FROM positions p WHERE p.id = ?1 AND p.match_uuid = ?2"
                ),
                params![job.position_uuid.map(Id), Id(id)],
                |row| position(row, 0),
            )
            .optional()?;
        let page = single_position_review(
            found,
            query,
            job,
            resolved.game,
            resolved.thresholds,
            offset,
        );
        return Ok((page, None));
    }
    let mut stale = None;
    if let Some(offset) = offset
        && limit <= HIT_PAGE_LIMIT
        && let Some(analysis_id) = resolved.analysis_id.as_deref()
    {
        match hit_page(db, id, query, &resolved, analysis_id, offset, limit)? {
            Some(page) => return Ok((page, None)),
            None if track_stale => stale = Some(analysis_id.to_owned()),
            None => {}
        }
    }
    let page = scan(db, id, query, &resolved, cursor, limit, offset)?;
    Ok((page, stale))
}

/// PostgreSQL's `hits_fingerprint`: the saved data a hit set was built from.
fn hits_fingerprint(
    db: &Connection,
    match_id: Uuid,
    analysis_id: &str,
    job_id: Option<Uuid>,
) -> ApiResult<String> {
    // PostgreSQL's `concat_ws` keeps empty parts; the SQLite the tests link
    // drops them, so the parts are joined here. None of them is NULL.
    let parts: [String; 7] = db.query_row(
        "SELECT CAST(m.source_revision AS TEXT), m.format,
             CASE WHEN m.moves_cataloged THEN 'true' ELSE 'false' END,
             CASE WHEN m.imported_analysis_loaded THEN 'true' ELSE 'false' END,
             coalesce(n.revision, '0:0'),
             coalesce(i.revision, ''),
             coalesce((SELECT group_concat(g.game_no || ':' || CASE g.cube_enabled
                     WHEN 1 THEN 'true' WHEN 0 THEN 'false' ELSE 'null' END,
                     ',' ORDER BY g.game_no)
                 FROM match_games g WHERE g.match_uuid = m.id), '')
         FROM matches m
         LEFT JOIN native_analysis_revisions n ON n.job_id = ?2
         LEFT JOIN imported_analysis_revisions i ON i.match_id = m.id
         WHERE m.id = ?1",
        params![Id(match_id), job_id.map(Id)],
        |row| {
            Ok([
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ])
        },
    )?;
    Ok(std::iter::once(format!("{HITS_VERSION}:{analysis_id}"))
        .chain(parts)
        .collect::<Vec<_>>()
        .join("|"))
}

/// The stored fingerprint of the hit set of `analysis_id`.
fn stored_fingerprint(
    db: &Connection,
    match_id: Uuid,
    analysis_id: &str,
) -> ApiResult<Option<String>> {
    Ok(db
        .query_row(
            "SELECT fingerprint FROM review_hit_sets WHERE match_id = ?1 AND analysis_id = ?2",
            params![Id(match_id), analysis_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// PostgreSQL's `try_load_hit_page` and `HitPage::load`: a numbered page
/// from the current hit set, or None when the set is missing or stale or the
/// page's decisions no longer project as the set recorded.
fn hit_page(
    db: &Connection,
    id: Uuid,
    query: &ReviewQuery,
    resolved: &ReviewScope,
    analysis_id: &str,
    offset: i64,
    limit: i64,
) -> ApiResult<Option<ReviewDecisionPage>> {
    let job_id = resolved.job.as_ref().map(|j| j.id);
    let current = hits_fingerprint(db, id, analysis_id, job_id)?;
    if stored_fingerprint(db, id, analysis_id)?.as_deref() != Some(current.as_str()) {
        return Ok(None);
    }
    let rows = db
        .prepare(
            "SELECT id, evaluated, equity_loss FROM review_hits
             WHERE match_id = ?1 AND analysis_id = ?2
                 AND (?3 IS NULL OR game_no = ?3) AND (?4 IS NULL OR player = ?4)
                 AND (?5 IS NULL OR checker = (?5 = 'checker'))
             ORDER BY game_no, decision_no, checker, id",
        )?
        .query_map(
            params![Id(id), analysis_id, resolved.game, query.player, query.kind],
            |row| Ok((row.get(0)?, row.get::<_, Flag>(1)?.0, row.get(2)?)),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let (page, total) = hit_page_ids(rows, query, resolved.thresholds, offset, limit)?;
    let mut items = Vec::new();
    if !page.is_empty() {
        let rows = review_rows(
            db,
            &Slice {
                id,
                resolved,
                query,
                cursor: None,
                limit: page.len() as i64 + 1,
                ids: Some(&page),
            },
        )?;
        let context = MatchContext {
            id,
            format: resolved.format,
            has_original: resolved.has_original,
        };
        items = rows
            .into_iter()
            .filter_map(|row| {
                filtered_decision(
                    row,
                    context,
                    resolved.job.as_deref(),
                    query.errors_only,
                    query.severity,
                    resolved.thresholds,
                )
            })
            .collect();
        if !items.iter().map(|item| &item.id).eq(page.iter()) {
            return Ok(None);
        }
    }
    Ok(Some(ReviewDecisionPage {
        items,
        next_cursor: None,
        total: Some(total),
    }))
}

/// A projected hit set: its job, fingerprint and hits.
type Built = (Option<Uuid>, String, Vec<Hit>);

/// PostgreSQL's `refresh_hits` and `build_hits`: build the hit set of
/// `analysis_id` when it is missing or stale. The analysis is projected in a
/// read; the write stores it only if the fingerprint is unchanged, so a
/// concurrent change leaves the set to the next numbered page.
pub(crate) async fn refresh_hits(
    library: &Store,
    match_id: Uuid,
    analysis_id: String,
) -> ApiResult<()> {
    let key = analysis_id.clone();
    let built = library
        .read(move |db| -> ApiResult<Option<Built>> {
            let source: Option<(String, bool, bool)> = db
                .query_row(
                    "SELECT format, moves_cataloged, imported_analysis_loaded
                     FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get::<_, Flag>(1)?.0,
                            row.get::<_, Flag>(2)?.0,
                        ))
                    },
                )
                .optional()?;
            let Some((format, true, true)) = source else {
                return Ok(None);
            };
            let format =
                MatchFormat::from_extension(&format).context("Unknown stored match format")?;
            let (job, imported) = match resolve_selection(db, match_id, Some(&key)) {
                Ok(Some(SelectedAnalysis::Job(job))) if job.kind != "analysis" => {
                    (Some(job), false)
                }
                Ok(Some(SelectedAnalysis::Imported { .. })) => (None, true),
                _ => return Ok(None),
            };
            let job_id = job.as_ref().map(|j| j.id);
            let fingerprint = hits_fingerprint(db, match_id, &key, job_id)?;
            if stored_fingerprint(db, match_id, &key)?.as_deref() == Some(fingerprint.as_str()) {
                return Ok(None);
            }
            let rows = all_rows(db, match_id, job_id, imported)?;
            let hits = rows
                .into_iter()
                .filter_map(|row| hit_of(row, match_id, format, job.as_deref()))
                .collect();
            Ok(Some((job_id, fingerprint, hits)))
        })
        .await?;
    let Some((job_id, fingerprint, hits)) = built else {
        return Ok(());
    };
    library
        .write(move |tx| -> ApiResult<()> {
            if hits_fingerprint(tx, match_id, &analysis_id, job_id)? != fingerprint
                || stored_fingerprint(tx, match_id, &analysis_id)?.as_deref()
                    == Some(fingerprint.as_str())
            {
                return Ok(());
            }
            tx.execute(
                "DELETE FROM review_hit_sets WHERE match_id = ?1 AND analysis_id = ?2",
                params![Id(match_id), analysis_id],
            )?;
            tx.execute(
                "INSERT INTO review_hit_sets (match_id, analysis_id, fingerprint, indexed_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    Id(match_id),
                    analysis_id,
                    fingerprint,
                    crate::sqlite_store::codec::Micros(tx.now())
                ],
            )?;
            let mut insert = tx.prepare(
                "INSERT INTO review_hits (match_id, analysis_id, game_no, decision_no, checker, id,
                     player, evaluated, equity_loss)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for hit in &hits {
                insert.execute(params![
                    Id(match_id),
                    analysis_id,
                    hit.game_no,
                    hit.decision_no,
                    hit.checker,
                    hit.id,
                    hit.player,
                    hit.evaluated,
                    hit.equity_loss
                ])?;
            }
            Ok(())
        })
        .await
}

/// Every review row of an analysis, in review order.
fn all_rows(
    db: &Connection,
    match_id: Uuid,
    job_id: Option<Uuid>,
    imported: bool,
) -> ApiResult<Vec<Row>> {
    let mut rows = Vec::new();
    let mut cursor: Option<Cursor> = None;
    loop {
        let batch = db
            .prepare_cached(&review_sql())?
            .query_map(
                params![
                    Id(match_id),
                    job_id.map(Id),
                    None::<i32>,
                    None::<i32>,
                    None::<String>,
                    cursor.as_ref().map(|c| c.game),
                    cursor.as_ref().map(|c| c.decision),
                    cursor.as_ref().map(|c| c.kind == "checker"),
                    cursor.as_ref().map(|c| c.id.clone()),
                    SCAN_LIMIT,
                    imported,
                    None::<String>,
                ],
                review_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let complete = batch.len() < SCAN_LIMIT as usize;
        cursor = batch.last().map(|row| Cursor {
            scope: String::new(),
            game: row.game_no,
            decision: row.decision_no,
            kind: row.kind.clone(),
            id: row.id.clone(),
        });
        rows.extend(batch);
        if complete {
            return Ok(rows);
        }
    }
}

fn resolve_review_scope(db: &Connection, id: Uuid, query: &ReviewQuery) -> ApiResult<ReviewScope> {
    let (format, revision, has_original): (String, i64, bool) = db.query_row(
        "SELECT format, source_revision, length(original) > 0 FROM matches WHERE id = ?1",
        [Id(id)],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let format = MatchFormat::from_extension(&format).context("Unknown stored match format")?;
    let requested = requested_analysis(query)?;
    let selected = resolve_selection(db, id, requested.as_deref())?;
    let SelectedScope {
        analysis_id,
        imported,
        job,
        game,
    } = SelectedScope::of(query, selected)?;
    if let Some(game) = game {
        let exists: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM match_games WHERE match_uuid = ?1 AND game_no = ?2)",
            params![Id(id), game],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(ApiError::missing());
        }
    }
    let checkpoints: i64 = db.query_row(
        "SELECT count(*) FROM match_analysis_games WHERE job_id = ?1",
        [job.as_ref().map(|j| Id(j.id))],
        |row| row.get(0),
    )?;
    let thresholds = crate::configuration::sqlite::error_thresholds(db)?;
    let scope = scope_key(
        id,
        revision,
        &analysis_id,
        game,
        query,
        thresholds,
        checkpoints,
    )?;
    Ok(ReviewScope {
        format,
        has_original,
        analysis_id,
        imported,
        job,
        game,
        thresholds,
        scope,
    })
}

/// The columns of `alias` named `{prefix}0`, `{prefix}1`, … so that the
/// event and the position of a review row keep distinct names.
fn named(columns: &str, prefix: &str) -> String {
    columns
        .split(',')
        .enumerate()
        .map(|(n, column)| format!("{} AS {prefix}{n}", column.trim()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The columns of `count` nulls named as [`named`] names them.
fn nulls(count: usize, prefix: &str) -> String {
    (0..count)
        .map(|n| format!("NULL AS {prefix}{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The names [`named`] gives `count` columns, read from the slice `s`.
fn names(count: usize, prefix: &str) -> String {
    (0..count)
        .map(|n| format!("s.{prefix}{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Columns of a source move and of a position.
const EVENT_COLUMNS: usize = 13;
const POSITION_COLUMNS: usize = 12;
/// Where the event and the position start in a review row.
const EVENT_AT: usize = 12;
const POSITION_AT: usize = EVENT_AT + EVENT_COLUMNS;

/// PostgreSQL's `REVIEW_SQL`. The event and position travel as columns
/// instead of `to_jsonb` and become the same JSON in [`review_row`]; the
/// lateral next checker play is a correlated subquery, and the page's ids
/// arrive as a JSON array.
fn review_sql() -> String {
    let event = named(&move_columns("e"), "e_");
    let native_position = named(POSITION, "p_");
    format!(
        "WITH native_order AS (
           SELECT a.id, a.game_no, a.decision_no, a.kind, a.position_uuid, a.data, a.player,
               a.equity_loss,
               a.decision_no - count(*) FILTER (
                   WHERE a.kind = 'cube' AND a.data ->> 'played' = 'no double')
                 OVER (PARTITION BY a.game_no ORDER BY a.decision_no
                       ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS event_no,
               row_number() OVER (PARTITION BY a.game_no ORDER BY a.decision_no) AS sequence_no
           FROM move_analyses a
           JOIN match_analysis_games c ON c.job_id = a.job_id AND c.game_no = a.game_no
           WHERE a.job_id = ?2 AND (?3 IS NULL OR a.game_no = ?3)
         ), review_rows AS (
           SELECT 'native:' || a.id AS id, a.game_no, a.decision_no, a.kind, a.position_uuid,
               a.data, coalesce(p.ply, ep.ply) AS checker_ply, 1 AS native, a.player,
               a.equity_loss, e.move_no AS source_move_no, {event}, {native_position}
           FROM native_order a
           LEFT JOIN positions p
               ON p.id = a.position_uuid AND p.match_uuid = ?1 AND p.game_no = a.game_no
           LEFT JOIN match_moves e ON a.kind = 'cube' AND a.sequence_no = a.decision_no
               AND e.match_uuid = ?1 AND e.game_no = a.game_no AND e.move_no = a.event_no
           LEFT JOIN positions ep
               ON ep.id = e.position_uuid AND ep.match_uuid = ?1 AND ep.game_no = a.game_no
           UNION ALL
           SELECT 'imported:' || nd_uuid(a.id), a.game_no, a.source_move_no, a.kind,
               a.position_uuid, a.data, p.ply, 0, e.player, NULL, e.move_no, {event},
               {no_position}
           FROM primary_imported_analyses a
           JOIN match_moves e ON e.match_uuid = a.match_uuid AND e.game_no = a.game_no
               AND e.move_no = a.source_move_no
           LEFT JOIN positions p ON p.id = e.position_uuid AND p.match_uuid = e.match_uuid
               AND p.game_no = e.game_no
           WHERE a.match_uuid = ?1 AND a.kind IN ('checker', 'cube')
               AND a.position_uuid IS e.position_uuid AND ?11
         ), slice AS (
           SELECT * FROM review_rows
           WHERE (?3 IS NULL OR game_no = ?3) AND (?4 IS NULL OR player = ?4)
               AND (?5 IS NULL OR kind = ?5)
               AND (?6 IS NULL OR (game_no, decision_no, kind = 'checker', id) > (?6, ?7, ?8, ?9))
               AND (?12 IS NULL OR id IN (SELECT value FROM json_each(?12)))
           ORDER BY game_no, decision_no, kind = 'checker', id LIMIT ?10
         )
         SELECT s.id, s.game_no, s.decision_no, s.kind, s.position_uuid, s.data,
             s.checker_ply, s.native, s.player, s.equity_loss, g.cube_enabled,
             (SELECT np.ply FROM match_moves ne JOIN positions np ON np.id = ne.position_uuid
              WHERE s.kind = 'cube' AND s.checker_ply IS NULL AND ne.match_uuid = ?1
                  AND ne.game_no = s.game_no AND ne.move_no > s.source_move_no
                  AND ne.kind = 'checker'
              ORDER BY ne.move_no LIMIT 1),
             {event_names}, {position_names}
         FROM slice s LEFT JOIN match_games g ON g.match_uuid = ?1 AND g.game_no = s.game_no
         ORDER BY s.game_no, s.decision_no, s.kind = 'checker', s.id",
        no_position = nulls(POSITION_COLUMNS, "p_"),
        event_names = names(EVENT_COLUMNS, "e_"),
        position_names = names(POSITION_COLUMNS, "p_"),
    )
}

/// A row of [`review_sql`] as PostgreSQL's review reads it.
fn review_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let to_json = |value: Result<Value, serde_json::Error>| {
        value.map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))
    };
    let event = stored_move(row, EVENT_AT)?
        .map(|event| to_json(serde_json::to_value(event)))
        .transpose()?;
    let position = if row.get::<_, Option<Id>>(POSITION_AT)?.is_some() {
        Some(to_json(serde_json::to_value(position(row, POSITION_AT)?))?)
    } else {
        None
    };
    Ok(Row {
        id: row.get(0)?,
        game_no: row.get(1)?,
        decision_no: row.get(2)?,
        kind: row.get(3)?,
        position_uuid: row.get::<_, Option<Id>>(4)?.map(Uuid::from),
        data: row.get::<_, Json<Value>>(5)?.0,
        checker_ply: row.get(6)?,
        native: row.get(7)?,
        player: row.get(8)?,
        equity_loss: row.get(9)?,
        cube_enabled: row.get(10)?,
        next_checker_no: row.get(11)?,
        event,
        position,
    })
}

/// The rows of a review slice: the scope and filters of `query` after
/// `cursor`, or only the decisions `ids`.
struct Slice<'a> {
    id: Uuid,
    resolved: &'a ReviewScope,
    query: &'a ReviewQuery,
    cursor: Option<&'a Cursor>,
    limit: i64,
    ids: Option<&'a [String]>,
}

fn review_rows(db: &Connection, slice: &Slice<'_>) -> ApiResult<Vec<Row>> {
    let ids = slice
        .ids
        .map(serde_json::to_string)
        .transpose()
        .map_err(anyhow::Error::from)?;
    let cursor = slice.cursor;
    Ok(db
        .prepare_cached(&review_sql())?
        .query_map(
            params![
                Id(slice.id),
                slice.resolved.job.as_ref().map(|j| Id(j.id)),
                slice.resolved.game,
                slice.query.player,
                slice.query.kind,
                cursor.map(|c| c.game),
                cursor.map(|c| c.decision),
                cursor.map(|c| c.kind == "checker"),
                cursor.map(|c| c.id.clone()),
                slice.limit,
                slice.resolved.imported,
                ids,
            ],
            review_row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// `scan_review_pages` on a library.
fn scan(
    db: &Connection,
    id: Uuid,
    query: &ReviewQuery,
    resolved: &ReviewScope,
    mut cursor: Option<Cursor>,
    limit: i64,
    offset: Option<i64>,
) -> ApiResult<ReviewDecisionPage> {
    let spec = ScanSpec::of(id, query, resolved, limit, offset);
    let mut items = Vec::new();
    let mut matched = 0;
    loop {
        let rows = review_rows(
            db,
            &Slice {
                id,
                resolved,
                query,
                cursor: cursor.as_ref(),
                limit: SCAN_LIMIT + 1,
                ids: None,
            },
        )?;
        let (batch, continuation, count) = scan_batch(rows, &spec, matched);
        items.extend(batch);
        matched += count;
        if offset.is_none() || continuation.is_none() {
            return finish_scan(items, continuation, offset, matched);
        }
        cursor = continuation;
    }
}
