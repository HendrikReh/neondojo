//! [`pending`](super::pending) and [`refresh`](super::refresh) on the
//! SQLite library.

use super::REVISION;
use crate::{
    import::MatchFormat,
    imported_analysis::ImportedAnalysisData,
    move_catalog::StoredMove,
    recurring_mistakes::imported_projection,
    sqlite_store::codec::{Flag, Id, Json},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::Value;
use uuid::Uuid;

/// The primary checker records of a saved position `position`, a bound
/// `?2` or `p.id` for every saved position, that have no projection of
/// revision `?1` for their match's source revision. `+` keeps SQLite on the
/// position index; the match's unique index would read all its records.
pub(crate) fn sources(position: &str) -> String {
    format!(
        "SELECT ia.id, ia.data, m.format, m.source_revision, g.cube_enabled, p.ply, {}
        FROM saved_positions saved CROSS JOIN positions p ON p.id = saved.position_uuid
        JOIN matches m ON m.id = p.match_uuid
        JOIN primary_imported_analyses ia ON ia.position_uuid = {position}
            AND +ia.match_uuid = m.id AND ia.kind = 'checker'
        LEFT JOIN imported_analysis_projections cached ON cached.imported_analysis_id = ia.id
            AND cached.revision = ?1 AND cached.source_revision = m.source_revision
        LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
        LEFT JOIN match_moves e ON e.match_uuid = m.id AND e.game_no = ia.game_no
            AND e.move_no = ia.source_move_no AND e.position_uuid = p.id
        WHERE saved.position_uuid = {position} AND m.moves_cataloged
            AND m.imported_analysis_loaded AND cached.imported_analysis_id IS NULL
        ORDER BY ia.id",
        crate::move_catalog::sqlite::columns("e")
    )
}

/// Whether a saved position, in collection `database` if given, belongs to
/// a match without its move and analysis catalogs or has a primary checker
/// record without a current projection.
pub(crate) fn pending(db: &Connection, database: Option<Uuid>) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM saved_positions saved
             CROSS JOIN positions p ON p.id = saved.position_uuid JOIN matches m ON m.id = p.match_uuid
             WHERE (?2 IS NULL OR coalesce(m.source_database_id, m.database_id) = ?2)
                 AND (NOT m.moves_cataloged OR NOT m.imported_analysis_loaded
                     OR EXISTS (SELECT 1 FROM primary_imported_analyses ia
                         WHERE ia.position_uuid = p.id AND +ia.match_uuid = m.id
                             AND ia.kind = 'checker'
                             AND NOT EXISTS (SELECT 1 FROM imported_analysis_projections cached
                                 WHERE cached.imported_analysis_id = ia.id
                                     AND cached.revision = ?1
                                     AND cached.source_revision = m.source_revision))))",
        params![REVISION, database.map(Id)],
        |row| row.get(0),
    )?)
}

/// The matches of saved positions that lack their move or analysis catalogs.
pub(crate) fn legacy_sources(db: &Connection) -> Result<Vec<Uuid>> {
    Ok(db
        .prepare(
            "SELECT DISTINCT m.id FROM saved_positions saved
             CROSS JOIN positions p ON p.id = saved.position_uuid JOIN matches m ON m.id = p.match_uuid
             WHERE NOT m.moves_cataloged OR NOT m.imported_analysis_loaded ORDER BY m.id",
        )?
        .query_map([], |row| row.get::<_, Id>(0).map(Uuid::from))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Project the imported checker analyses of the saved position `position`,
/// or of every saved position when `None`, that lack a current projection,
/// as PostgreSQL's refresh does. Returns whether any row was written.
pub(crate) fn refresh(db: &Connection, position: Option<Uuid>) -> Result<bool> {
    struct Source {
        id: Uuid,
        data: Value,
        format: String,
        source_revision: i64,
        cube_enabled: Option<bool>,
        checker_ply: i32,
        event: Option<StoredMove>,
    }
    let mut bound = vec![rusqlite::types::Value::from(REVISION)];
    let sql = match position {
        Some(position) => {
            bound.push(crate::sqlite_store::sql::uuid(position));
            sources("?2")
        }
        None => sources("p.id"),
    };
    let sources: Vec<Source> = db
        .prepare(&sql)?
        .query_map(rusqlite::params_from_iter(bound), |row| {
            Ok(Source {
                id: row.get::<_, Id>(0)?.0,
                data: row.get::<_, Json<Value>>(1)?.0,
                format: row.get(2)?,
                source_revision: row.get(3)?,
                cube_enabled: row.get::<_, Option<Flag>>(4)?.map(|flag| flag.0),
                checker_ply: row.get(5)?,
                event: crate::move_catalog::sqlite::stored_move(row, 6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if sources.is_empty() {
        return Ok(false);
    }
    let mut insert = db.prepare_cached(
        "INSERT INTO imported_analysis_projections
             (imported_analysis_id, revision, source_revision, projection)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (imported_analysis_id) DO UPDATE SET revision = excluded.revision,
             source_revision = excluded.source_revision, projection = excluded.projection
         WHERE imported_analysis_projections.source_revision <= excluded.source_revision",
    )?;
    for source in sources {
        let format =
            MatchFormat::from_extension(&source.format).context("Unknown stored match format")?;
        let projection = source.event.and_then(|event| {
            let record = serde_json::from_value::<ImportedAnalysisData>(source.data).ok()?;
            let played = imported_projection::source_move(&event, Some(source.checker_ply))?;
            let projected = imported_projection::project(
                &record,
                &played,
                event.match_uuid,
                event.position_uuid,
                format,
                source.cube_enabled,
            )?;
            Some(serde_json::json!({
                "decision": projected.decision,
                "depth": projected.depth,
                "plies": projected.depth_plies,
            }))
        });
        insert.execute(params![
            Id(source.id),
            REVISION,
            source.source_revision,
            projection.map(Json),
        ])?;
    }
    Ok(true)
}
