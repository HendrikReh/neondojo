//! The saved-position browser on the SQLite library.
//!
//! Same filters, sorts, pages and cursors as the PostgreSQL browse in the
//! parent module, which also assembles the hits and cursors. Differences
//! that follow from the store:
//!
//! - Text sorts compare by code point; PostgreSQL uses its database
//!   collation. The Dice and Score sorts compare one number that orders like
//!   PostgreSQL's two-element array, and the Tags sort compares the sorted
//!   tags joined by `char(1)`, which orders like PostgreSQL's tag array.
//! - PostgreSQL chooses each row's analysis in lateral joins. Here a
//!   materialized CTE chooses each match's analysis once and then each
//!   row's move analysis or imported projection, for every saved row when
//!   the sort or a filter reads it and for the page rows otherwise.
//! - The game plans and imported projections the browse reads are filled in
//!   before it reads, matches without move and analysis catalogs catalogued
//!   first. PostgreSQL answers 503 until its browse-index worker has done
//!   that; a library runs no such worker.

use super::*;
use crate::{
    configuration::ErrorThresholds,
    domain_error::DomainError,
    play::ACTIVE_COMPETITION_SQLITE,
    sqlite_store::{
        Store,
        codec::{Board, Flag, Id, Ids, Json, Micros},
        sql::{Sql, uuid},
    },
};
use rusqlite::{Connection, Row};

/// The saved rows the browse shows: none of a running competition.
fn saved_visible() -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM play_sessions live
             WHERE live.library_match_id = m.id AND {ACTIVE_COMPETITION_SQLITE})"
    )
}

const SQLITE_NAME: &str = "nd_lower(coalesce(nullif(m.display_name, ''), m.filename))";

/// [`NATIVE_SOLUTION`] for the move analysis `chosen`.
const NATIVE_SOLUTION_SQLITE: &str = "trim(coalesce(CAST(chosen.data->>'best' AS TEXT), '')) <> ''
    AND ((chosen.data->>'evaluation_status' = 'forced' AND chosen.equity_loss = 0
            AND json_type(chosen.data, '$.equity_loss') IN ('integer', 'real')
            AND chosen.data->>'equity_loss' = 0)
        OR (chosen.data->>'evaluation_status' = 'evaluated'
            AND json_type(chosen.data, '$.played_equity') IN ('integer', 'real')
            AND json_type(chosen.data, '$.best_equity') IN ('integer', 'real')))";

/// CTEs that add each saved row's chosen analysis to the position ids of the
/// query `input`, as the CTE `name` with the columns `id`, `job_id`,
/// `imported_id`, `engine`, `plies`, `depth`, `equity_loss` and
/// `card_ready`: [`push_native_analysis`], [`LOSS`] and [`READY`] on a
/// library.
fn analysis_ctes(name: &str, input: &str) -> String {
    let revision = crate::imported_analysis::projections::REVISION;
    format!(
        "{name}_rows AS MATERIALIZED ({input}),
         {name}_selections AS MATERIALIZED (SELECT x.match_id, (SELECT e.analysis_id
                 FROM effective_analysis_selections e WHERE e.match_id = x.match_id) AS analysis_id
             FROM (SELECT DISTINCT p.match_uuid AS match_id FROM {name}_rows i
                 CROSS JOIN positions p ON p.id = i.id) x),
         {name}_chosen AS MATERIALIZED (SELECT i.id, s.analysis_id, sj.id AS job_id,
                 sj.kind AS job_kind, sj.position_uuid AS job_position, sj.plies, sj.result,
                 (SELECT ma.id FROM move_analyses ma WHERE ma.job_id = sj.id
                     AND ma.position_uuid = p.id AND ma.kind = 'checker'
                     AND ma.game_no = p.game_no AND sj.kind = 'match'
                     AND (sj.game_no IS NULL OR sj.game_no = p.game_no)
                     ORDER BY ma.id DESC LIMIT 1) AS move_analysis_id,
                 (SELECT ia.id FROM primary_imported_analyses ia
                     JOIN imported_analysis_projections c ON c.imported_analysis_id = ia.id
                     WHERE s.analysis_id LIKE 'imported:%' AND +ia.match_uuid = m.id
                         AND ia.position_uuid = p.id AND ia.kind = 'checker'
                         AND c.source_revision = m.source_revision AND c.revision = {revision}
                     ORDER BY ia.source_ordinal LIMIT 1) AS imported_id
             FROM {name}_rows i CROSS JOIN positions p ON p.id = i.id
             JOIN matches m ON m.id = p.match_uuid
             LEFT JOIN {name}_selections s ON s.match_id = p.match_uuid
             LEFT JOIN jobs sj ON sj.id = CASE WHEN s.analysis_id LIKE 'job:%'
                 THEN unhex(replace(substr(s.analysis_id, 5), '-', '')) END),
         {name} AS MATERIALIZED (SELECT x.id,
                 CASE WHEN chosen.id IS NOT NULL THEN x.job_id END AS job_id,
                 cached.imported_analysis_id AS imported_id,
                 coalesce(CASE WHEN chosen.id IS NOT NULL THEN
                         coalesce(nullif(CAST(x.result->>'engine' AS TEXT), ''),
                             (SELECT c.engine FROM analysis_catalog_match_jobs c
                                 WHERE c.match_id = p.match_uuid AND c.analysis_id = x.analysis_id),
                             (SELECT c.engine FROM analysis_catalog_position_jobs c
                                 WHERE c.match_id = p.match_uuid AND c.analysis_id = x.analysis_id))
                     END,
                     CASE WHEN cached.imported_analysis_id IS NOT NULL THEN
                         concat_ws(' ', CAST(ia.data->>'engine' AS TEXT),
                             CAST(ia.data->>'engine_version' AS TEXT)) END) AS engine,
                 coalesce(CASE WHEN chosen.id IS NOT NULL THEN x.plies END,
                     CAST(cached.projection->>'plies' AS INTEGER)) AS plies,
                 CAST(cached.projection->>'depth' AS TEXT) AS depth,
                 coalesce(chosen.equity_loss,
                     CAST(cached.projection->>'$.decision.equity_loss' AS REAL)) AS equity_loss,
                 coalesce(CASE WHEN x.job_kind = 'analysis' AND x.job_position = x.id THEN
                         json_array_length(x.result, '$.candidates') > 0
                         AND trim(coalesce(CAST(x.result->>'$.candidates[0].notation' AS TEXT),
                             '')) <> ''
                     ELSE chosen.id IS NOT NULL OR cached.projection IS NOT NULL END, 0)
                     AS card_ready
             FROM {name}_chosen x JOIN positions p ON p.id = x.id
             LEFT JOIN move_analyses chosen ON chosen.id = x.move_analysis_id
                 AND {NATIVE_SOLUTION_SQLITE}
             LEFT JOIN imported_analysis_projections cached
                 ON cached.imported_analysis_id = x.imported_id
             LEFT JOIN imported_analyses ia ON ia.id = cached.imported_analysis_id)"
    )
}

/// [`table_sort_expression`] on a library, for a row `p` of match `m` in
/// collection `d` with game `g` and analysis `x`.
fn sort_expression(sort: PositionBrowserSort) -> String {
    match sort {
        PositionBrowserSort::Match => SQLITE_NAME.into(),
        PositionBrowserSort::Loss => "x.equity_loss".into(),
        PositionBrowserSort::MatchId => "coalesce(m.source_match_no, m.match_no)".into(),
        PositionBrowserSort::Database => {
            "nd_lower(coalesce(m.source_database_name, d.name))".into()
        }
        PositionBrowserSort::Game => "p.game_no".into(),
        PositionBrowserSort::Ply => "p.ply".into(),
        PositionBrowserSort::Player => {
            "nd_lower(nullif(trim(CASE WHEN p.player = 0 THEN m.white ELSE m.black END), ''))"
                .into()
        }
        PositionBrowserSort::Opponent => {
            "nd_lower(nullif(trim(CASE WHEN p.player = 0 THEN m.black ELSE m.white END), ''))"
                .into()
        }
        // Orders like PostgreSQL's ARRAY[least, greatest] of dice 0–6.
        PositionBrowserSort::Dice => "min(p.die1, p.die2) * 10 + max(p.die1, p.die2)".into(),
        // Orders like PostgreSQL's ARRAY[white, black] of scores 0–32767.
        PositionBrowserSort::Score => "CASE WHEN p.source_white_score IS NOT NULL
                AND p.source_black_score IS NOT NULL
                THEN p.source_white_score * 65536 + p.source_black_score END"
            .into(),
        PositionBrowserSort::Cube => "p.source_cube_value".into(),
        PositionBrowserSort::PlayedMove => "nd_lower(nullif(trim(p.notation), ''))".into(),
        PositionBrowserSort::Decks => format!(
            "(SELECT group_concat(nd_lower(dk.name), char(10)
                     ORDER BY nd_lower(dk.name), dk.name, dk.id)
                 FROM learning_cards c JOIN deck_cards dc ON dc.card_id = c.id
                 JOIN decks dk ON dk.id = dc.deck_id WHERE c.signature = {CHECKER_SIGNATURE})"
        ),
        // Tags contain no control characters, so `char(1)` sorts before
        // every tag character and the joined text orders like the array.
        PositionBrowserSort::Tags => format!(
            "(SELECT group_concat(tag, char(1) ORDER BY tag) FROM (SELECT DISTINCT t.value AS tag
                 FROM annotations a, json_each(a.tags) t WHERE {NOTE_SCOPE}))"
        ),
        PositionBrowserSort::Comment => format!(
            "(SELECT group_concat(nd_lower(a.comment), char(10) ORDER BY a.target_kind, a.id)
                 FROM annotations a WHERE {NOTE_SCOPE} AND trim(a.comment) <> '')"
        ),
    }
}

fn text_filter(sql: &mut Sql, column: &str, text: &Option<String>) {
    if let Some(text) = text {
        let pattern = sql.bind(literal_pattern(text));
        sql.push(&format!(
            " AND nd_lower({column}) LIKE {pattern} ESCAPE '\\'"
        ));
    }
}

/// The CTE `filtered` of [`push_browse_query`] on a library: the sort keys
/// of every saved row the filters keep, preceded by the analysis CTE
/// `ranking` when the sort or a filter reads it.
fn filtered(filters: &PositionFilterDefinition) -> Sql {
    let ranks_analysis = filters.sort == PositionBrowserSort::Loss
        || filters.analysis_state.is_some()
        || filters.min_loss.is_some()
        || filters.max_loss.is_some();
    let mut sql = Sql::default();
    sql.push("WITH ");
    if ranks_analysis {
        sql.push(&analysis_ctes(
            "ranking",
            "SELECT position_uuid AS id FROM saved_positions",
        ));
        sql.push(", ");
    }
    sql.push(&format!(
        "filtered AS (SELECT {} AS sort_value, {SQLITE_NAME} AS sort_name,
             m.id AS sort_match_id, p.ordinal AS sort_ordinal, p.id AS sort_id
         FROM saved_positions saved CROSS JOIN positions p ON p.id = saved.position_uuid
         JOIN matches m ON m.id = p.match_uuid JOIN databases d ON d.id = m.database_id
         LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no",
        sort_expression(filters.sort)
    ));
    if ranks_analysis {
        sql.push(" LEFT JOIN ranking x ON x.id = p.id");
    }
    sql.push(&format!(" WHERE {}", saved_visible()));
    if let Some(plan) = filters.game_plan {
        let classifier = sql.bind(crate::game_plan::CLASSIFIER.to_owned());
        let label = sql.bind(crate::position_game_plans::label(plan).to_owned());
        sql.push(&format!(
            " AND EXISTS (SELECT 1 FROM position_game_plans plans
                 WHERE plans.position_uuid = p.id AND plans.classifier = {classifier}
                     AND plans.game_plan = {label})"
        ));
    }
    if let Some(id) = filters.database_id {
        let id = sql.bind(uuid(id));
        sql.push(&format!(
            " AND coalesce(m.source_database_id, m.database_id) = {id}"
        ));
    }
    text_filter(
        &mut sql,
        "CASE WHEN p.player = 0 THEN m.white ELSE m.black END",
        &filters.player,
    );
    text_filter(
        &mut sql,
        "coalesce(nullif(m.display_name, ''), m.filename)",
        &filters.match_name,
    );
    text_filter(&mut sql, "m.tournament", &filters.tournament);
    text_filter(&mut sql, "m.round", &filters.round);
    if let Some(id) = &filters.position_id {
        let id = sql.bind(id.clone());
        sql.push(&format!(" AND p.position_id = {id}"));
    }
    for (column, value, operator) in [
        ("m.match_length", filters.match_points_min, ">="),
        ("m.match_length", filters.match_points_max, "<="),
        ("p.source_white_score", filters.white_score, "="),
        ("p.source_black_score", filters.black_score, "="),
        ("p.source_cube_value", filters.cube_value, "="),
    ] {
        if let Some(value) = value {
            let value = sql.bind(value);
            sql.push(&format!(" AND {column} {operator} {value}"));
        }
    }
    if let Some(value) = filters.crawford {
        let value = sql.bind(value);
        sql.push(&format!(" AND p.source_crawford = {value}"));
    }
    match (filters.die1, filters.die2) {
        (Some(a), Some(b)) => {
            let (a, b) = (sql.bind(a), sql.bind(b));
            sql.push(&format!(
                " AND min(p.die1, p.die2) = {a} AND max(p.die1, p.die2) = {b}"
            ));
        }
        (Some(a), None) | (None, Some(a)) => {
            let a = sql.bind(a);
            sql.push(&format!(" AND (p.die1 = {a} OR p.die2 = {a})"));
        }
        _ => {}
    }
    if filters.tag.is_some() || filters.comment.is_some() {
        sql.push(&format!(
            " AND EXISTS (SELECT 1 FROM annotations a WHERE {NOTE_SCOPE}"
        ));
        if let Some(tag) = &filters.tag {
            let tag = sql.bind(tag.clone());
            sql.push(&format!(
                " AND EXISTS (SELECT 1 FROM json_each(a.tags) t WHERE t.value = {tag})"
            ));
        }
        if let Some(comment) = &filters.comment {
            let pattern = sql.bind(literal_pattern(comment));
            sql.push(&format!(
                " AND nd_lower(a.comment) LIKE {pattern} ESCAPE '\\'"
            ));
        }
        sql.push(")");
    }
    if let Some(q) = &filters.q {
        let pattern = sql.bind(literal_pattern(q));
        sql.push(&format!(
            " AND (nd_lower(m.white || ' ' || m.black || ' ' || m.filename || ' '
                     || m.display_name || ' ' || coalesce(m.tournament, '') || ' '
                     || coalesce(m.round, '') || ' ' || p.position_id)
                     LIKE {pattern} ESCAPE '\\'
                 OR EXISTS (SELECT 1 FROM annotations a WHERE {NOTE_SCOPE}
                     AND a.search_text LIKE {pattern} ESCAPE '\\'))"
        ));
    }
    if let Some(state) = filters.analysis_state {
        sql.push(match state {
            PositionAnalysisState::Ready => " AND x.card_ready",
            PositionAnalysisState::Missing => " AND NOT x.card_ready",
        });
    }
    if let Some(loss) = filters.min_loss {
        let loss = sql.bind(loss);
        sql.push(&format!(" AND x.equity_loss >= {loss}"));
    }
    if let Some(loss) = filters.max_loss {
        let loss = sql.bind(loss);
        sql.push(&format!(" AND x.equity_loss <= {loss}"));
    }
    sql.push(")");
    sql
}

fn order(alias: &str, direction: &str) -> String {
    format!(
        " ORDER BY {alias}.sort_value {direction} NULLS LAST, {alias}.sort_name,
             {alias}.sort_match_id, {alias}.sort_ordinal, {alias}.sort_id"
    )
}

/// The ids of the page rows in order, at most `limit + 1`, and the total of
/// a numbered page.
fn ranked(
    db: &Connection,
    filters: &PositionFilterDefinition,
    plan: &BrowsePlan,
    limit: i64,
    offset: Option<i64>,
) -> Result<(Vec<Uuid>, Option<i64>), DomainError> {
    let mut sql = filtered(filters);
    let total = match offset {
        Some(_) => Some(db.query_row(
            &format!("{} SELECT count(*) FROM filtered", sql.text),
            rusqlite::params_from_iter(&sql.params),
            |row| row.get::<_, i64>(0),
        )?),
        None => None,
    };
    if let Some(anchor) = plan.anchor {
        let anchor = sql.bind(uuid(anchor));
        let exists: bool = db.query_row(
            &format!(
                "{} SELECT EXISTS (SELECT 1 FROM filtered WHERE sort_id = {anchor})",
                sql.text
            ),
            rusqlite::params_from_iter(&sql.params),
            |row| row.get(0),
        )?;
        if !exists {
            return Err(super::anchor_missing());
        }
        let after = if plan.direction == "ASC" { ">" } else { "<" };
        sql.push(&format!(
            ", anchor AS (SELECT * FROM filtered WHERE sort_id = {anchor})
             SELECT f.sort_id FROM filtered f, anchor a
             WHERE (f.sort_value IS NULL AND a.sort_value IS NOT NULL)
                 OR (f.sort_value IS NOT NULL AND a.sort_value IS NOT NULL
                     AND f.sort_value {after} a.sort_value)
                 OR (f.sort_value IS a.sort_value
                     AND (f.sort_name, f.sort_match_id, f.sort_ordinal, f.sort_id)
                         > (a.sort_name, a.sort_match_id, a.sort_ordinal, a.sort_id))"
        ));
    } else {
        sql.push(" SELECT f.sort_id FROM filtered f");
    }
    sql.push(&order("f", plan.direction));
    let limit = sql.bind(limit + 1);
    let offset = sql.bind(offset.unwrap_or(0));
    sql.push(&format!(" LIMIT {limit} OFFSET {offset}"));
    let ids = db
        .prepare(&sql.text)?
        .query_map(rusqlite::params_from_iter(&sql.params), |row| {
            row.get::<_, Id>(0).map(Uuid::from)
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((ids, total))
}

/// The columns [`page_row`] reads, of a position `p` of match `m` in
/// collection `d` with analysis `x`.
const PAGE_COLUMNS: &str = "p.id, p.match_uuid, p.ordinal, p.game_no, p.ply, p.player,
    p.die1, p.die2, p.board, p.position_id, p.gnubg_match_id, p.notation,
    p.source_white_score, p.source_black_score, p.source_crawford, p.source_cube_value,
    p.source_cube_owner, m.id, NOT m.collection_only, m.filename, m.format, m.white, m.black,
    m.match_length, m.position_count, m.created_at, coalesce(m.source_match_no, m.match_no),
    coalesce(m.source_database_id, m.database_id), coalesce(m.source_database_name, d.name),
    coalesce(nullif(m.display_name, ''), m.filename), m.tournament, m.round, x.job_id,
    x.imported_id, x.engine, x.plies, x.depth, x.equity_loss, x.card_ready";

fn page_row(row: &Row<'_>) -> rusqlite::Result<PageRow> {
    let id = |at| row.get::<_, Id>(at).map(Uuid::from);
    let source_available = row.get::<_, Flag>(18)?.0;
    Ok(PageRow {
        position: Position {
            cube_enabled: None,
            id: id(0)?,
            match_uuid: id(1)?,
            ordinal: row.get(2)?,
            game_no: row.get(3)?,
            ply: row.get(4)?,
            player: row.get(5)?,
            dice: vec![row.get(6)?, row.get(7)?],
            board: row.get::<_, Board>(8)?.points(),
            position_id: row.get(9)?,
            gnubg_match_id: row.get(10)?,
            notation: row.get(11)?,
        },
        white_score: row.get(12)?,
        black_score: row.get(13)?,
        crawford: row.get::<_, Option<Flag>>(14)?.map(|flag| flag.0),
        cube_value: row.get(15)?,
        cube_owner: row.get(16)?,
        match_info: MatchSummary {
            id: id(17)?,
            source_available,
            filename: row.get(19)?,
            format: row.get(20)?,
            white: row.get(21)?,
            black: row.get(22)?,
            match_length: row.get(23)?,
            position_count: row.get(24)?,
            created_at: row.get::<_, Micros>(25)?.0,
        },
        source_available,
        match_no: row.get(26)?,
        database_id: id(27)?,
        database_name: row.get(28)?,
        display_name: row.get(29)?,
        tournament: row.get(30)?,
        round: row.get(31)?,
        job_id: row.get::<_, Option<Id>>(32)?.map(Uuid::from),
        imported_id: row.get::<_, Option<Id>>(33)?.map(Uuid::from),
        engine: row.get(34)?,
        plies: row.get(35)?,
        depth: row.get(36)?,
        equity_loss: row.get(37)?,
        card_ready: row.get::<_, Flag>(38)?.0,
        sort_name: row.get(39)?,
    })
}

/// The page rows of `ids`, in that order.
fn page_rows(db: &Connection, ids: &[Uuid]) -> Result<Vec<PageRow>, DomainError> {
    let analysis = analysis_ctes("shown", "SELECT unhex(value) AS id FROM json_each(?1)");
    Ok(db
        .prepare(&format!(
            "WITH {analysis} SELECT {PAGE_COLUMNS}, {SQLITE_NAME}
             FROM json_each(?1) page JOIN positions p ON p.id = unhex(page.value)
             JOIN matches m ON m.id = p.match_uuid JOIN databases d ON d.id = m.database_id
             JOIN shown x ON x.id = p.id
             ORDER BY page.key"
        ))?
        .query_map([Ids(ids)], page_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// [`load_notes`] on a library.
fn load_notes(db: &Connection, items: &mut [PositionBrowserHit]) -> Result<(), DomainError> {
    let ids: Vec<Uuid> = items.iter().map(|hit| hit.position.id).collect();
    let mut notes = HashMap::<Uuid, Vec<PositionBrowserNote>>::new();
    let mut statement = db.prepare(&format!(
        "SELECT p.id, a.target_kind, a.tags, substr(a.comment, 1, 280) FROM positions p
         LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
         JOIN annotations a ON {NOTE_SCOPE}
         WHERE p.id IN (SELECT unhex(value) FROM json_each(?1))
         ORDER BY p.id, a.target_kind, a.id"
    ))?;
    let rows = statement.query_map([Ids(&ids)], |row| {
        Ok((
            row.get::<_, Id>(0)?.0,
            PositionBrowserNote {
                scope: row.get(1)?,
                tags: row.get::<_, Json<Vec<String>>>(2)?.0,
                comment_excerpt: row.get(3)?,
            },
        ))
    })?;
    for row in rows {
        let (id, note) = row?;
        notes.entry(id).or_default().push(note);
    }
    for hit in items.iter_mut() {
        hit.notes = notes.remove(&hit.position.id).unwrap_or_default();
    }
    collect_tags(items);
    Ok(())
}

/// [`load_deck_memberships`] on a library.
fn load_deck_memberships(
    db: &Connection,
    items: &mut [PositionBrowserHit],
) -> Result<(), DomainError> {
    let ids: Vec<Uuid> = items.iter().map(|hit| hit.position.id).collect();
    let mut memberships = HashMap::<Uuid, Vec<PositionDeckMembership>>::new();
    let mut statement = db.prepare(&format!(
        "SELECT p.id, dk.id, dk.name FROM positions p
         LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
         JOIN learning_cards c ON c.signature = {CHECKER_SIGNATURE}
         JOIN deck_cards dc ON dc.card_id = c.id JOIN decks dk ON dk.id = dc.deck_id
         WHERE p.id IN (SELECT unhex(value) FROM json_each(?1))
         ORDER BY nd_lower(dk.name), dk.name, dk.id"
    ))?;
    let rows = statement.query_map([Ids(&ids)], |row| {
        Ok((
            row.get::<_, Id>(0)?.0,
            PositionDeckMembership {
                id: row.get::<_, Id>(1)?.0,
                name: row.get(2)?,
            },
        ))
    })?;
    for row in rows {
        let (position, membership) = row?;
        memberships.entry(position).or_default().push(membership);
    }
    for hit in items {
        hit.decks = memberships.remove(&hit.position.id).unwrap_or_default();
    }
    Ok(())
}

/// Fill in what the browse reads that the writes before it left out: the
/// move and analysis catalogs of saved positions' matches, then their game
/// plans and imported projections. A source that cannot be catalogued is
/// logged and skipped, as PostgreSQL's worker does.
async fn catch_up(library: &Store) -> Result<(), DomainError> {
    let legacy = library
        .read(crate::imported_analysis::projections::sqlite::legacy_sources)
        .await?;
    for id in legacy {
        if let Err(error) = crate::store::matches_sqlite::ensure_source_catalogs(library, id).await
        {
            tracing::warn!(%id, %error, "Failed to catalog a saved position source");
        }
    }
    library
        .write(|tx| {
            crate::position_game_plans::sqlite::refresh(tx, None)?;
            crate::imported_analysis::projections::sqlite::refresh(tx, None)?;
            Ok::<_, DomainError>(())
        })
        .await
}

/// [`search_saved_positions`] on a library, with validated `filters`.
pub(super) async fn search(
    library: &Store,
    filters: PositionFilterDefinition,
    after: Option<String>,
    limit: i64,
    offset: Option<i64>,
) -> Result<PositionBrowserPage, DomainError> {
    let database = filters.database_id;
    let game_plan = filters.game_plan.is_some();
    let pending = library
        .read(move |db| {
            crate::position_browser::sqlite::require_database(db, database)?;
            Ok::<_, DomainError>(
                (game_plan && crate::position_game_plans::sqlite::pending(db, database)?)
                    || crate::imported_analysis::projections::sqlite::pending(db, database)?,
            )
        })
        .await?;
    let plan = BrowsePlan::new(&filters, after)?;
    if pending {
        catch_up(library).await?;
    }
    library
        .read(move |db| {
            let (ids, total) = ranked(db, &filters, &plan, limit, offset)?;
            let rows = page_rows(db, &ids)?;
            let thresholds: ErrorThresholds = crate::configuration::sqlite::error_thresholds(db)?;
            let (mut items, next_cursor) = plan.page(rows, limit, &thresholds)?;
            load_notes(db, &mut items)?;
            load_deck_memberships(db, &mut items)?;
            Ok(PositionBrowserPage {
                items,
                next_cursor,
                total,
            })
        })
        .await
}

#[cfg(test)]
pub(crate) fn explain(filters: &PositionFilterDefinition) -> (String, Vec<rusqlite::types::Value>) {
    let mut sql = filtered(filters);
    sql.push(" SELECT f.sort_id FROM filtered f");
    sql.push(&order("f", browse_direction(filters)));
    sql.push(" LIMIT 26");
    (sql.text, sql.params)
}
