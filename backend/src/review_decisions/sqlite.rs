//! The batch review of one analysis on the SQLite library: the decisions
//! statistics and move assessments read. It projects, grades and filters the
//! rows with the same code as PostgreSQL. Numbered review pages and their hit
//! sets stay on PostgreSQL until the review slice.

use super::{
    ALL_REVIEW_MAX, Cursor, ReviewDecision, ReviewDecisionPage, ReviewQuery, ReviewScope, Row,
    SCAN_LIMIT, ScanSpec, SelectedScope, all_review_query, decode_review_cursor, finish_scan,
    requested_analysis, review_bounds, scan_batch, scope_key, single_position_review,
};
use crate::{
    analysis_catalog::sqlite::resolve_selection,
    api::{ApiError, ApiResult},
    import::MatchFormat,
    move_catalog::sqlite::{columns as move_columns, review_blocked, stored_move},
    sqlite_store::{
        Store,
        codec::{Id, Json},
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
    let page = read_review(db, id, &query, limit, offset)?;
    if page.total.is_some_and(|total| total > ALL_REVIEW_MAX) {
        return Err(ApiError::invalid(
            "Analysis exceeds supported decision count",
        ));
    }
    Ok(page.items)
}

/// `read_review` without hit sets: a batch read always scans.
fn read_review(
    db: &Connection,
    id: Uuid,
    query: &ReviewQuery,
    limit: i64,
    offset: Option<i64>,
) -> ApiResult<ReviewDecisionPage> {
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
        return Ok(single_position_review(
            found,
            query,
            job,
            resolved.game,
            resolved.thresholds,
            offset,
        ));
    }
    scan(db, id, query, &resolved, cursor, limit, offset)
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

/// PostgreSQL's `REVIEW_SQL`, without the hit sets' id filter. The event and
/// position travel as columns instead of `to_jsonb` and become the same JSON
/// in [`review_row`]; the lateral next checker play is a correlated subquery.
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
    let mut statement = db.prepare(&review_sql())?;
    let job_id = resolved.job.as_ref().map(|j| Id(j.id));
    let spec = ScanSpec::of(id, query, resolved, limit, offset);
    let mut items = Vec::new();
    let mut matched = 0;
    loop {
        let rows = statement
            .query_map(
                params![
                    Id(id),
                    job_id,
                    resolved.game,
                    query.player,
                    query.kind,
                    cursor.as_ref().map(|c| c.game),
                    cursor.as_ref().map(|c| c.decision),
                    cursor.as_ref().map(|c| c.kind == "checker"),
                    cursor.as_ref().map(|c| c.id.clone()),
                    SCAN_LIMIT + 1,
                    resolved.imported,
                ],
                review_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let (batch, continuation, count) = scan_batch(rows, &spec, matched);
        items.extend(batch);
        matched += count;
        if offset.is_none() || continuation.is_none() {
            return finish_scan(items, continuation, offset, matched);
        }
        cursor = continuation;
    }
}
