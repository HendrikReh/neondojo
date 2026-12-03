//! [`refresh`](super::refresh) of one saved position on the SQLite library.

use super::REVISION;
use crate::{
    import::MatchFormat,
    imported_analysis::ImportedAnalysisData,
    move_catalog::StoredMove,
    recurring_mistakes::imported_projection,
    sqlite_store::codec::{Board, Flag, Id, Json},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, Row, params};
use serde_json::Value;
use uuid::Uuid;

/// The primary checker records of saved position `?2` that have no
/// projection of revision `?1` for their match's source revision. The
/// position is bound as a constant, so SQLite filters the window of
/// `primary_imported_analyses` to it before ranking.
pub(crate) const SOURCES: &str =
    "SELECT ia.id, ia.data, m.format, m.source_revision, g.cube_enabled, p.ply,
        e.id, e.match_uuid, e.game_no, e.move_no, e.kind, e.player, e.notation,
        e.position_uuid, e.board, e.die1, e.die2, e.position_id, e.gnubg_match_id
    FROM saved_positions saved JOIN positions p ON p.id = saved.position_uuid
    JOIN matches m ON m.id = p.match_uuid
    JOIN primary_imported_analyses ia ON ia.position_uuid = ?2 AND ia.match_uuid = m.id
        AND ia.kind = 'checker'
    LEFT JOIN imported_analysis_projections cached ON cached.imported_analysis_id = ia.id
        AND cached.revision = ?1 AND cached.source_revision = m.source_revision
    LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
    LEFT JOIN match_moves e ON e.match_uuid = m.id AND e.game_no = ia.game_no
        AND e.move_no = ia.source_move_no AND e.position_uuid = p.id
    WHERE saved.position_uuid = ?2 AND m.moves_cataloged AND m.imported_analysis_loaded
        AND cached.imported_analysis_id IS NULL
    ORDER BY ia.id";

/// The source move of a `match_moves` row read from column `at` on, or
/// `None` without one.
fn stored_move(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<StoredMove>> {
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

/// Project the imported checker analyses of saved position `position` that
/// lack a current projection, as PostgreSQL's refresh of one position does.
/// Returns whether any row was written.
pub(crate) fn refresh(db: &Connection, position: Uuid) -> Result<bool> {
    struct Source {
        id: Uuid,
        data: Value,
        format: String,
        source_revision: i64,
        cube_enabled: Option<bool>,
        checker_ply: i32,
        event: Option<StoredMove>,
    }
    let sources: Vec<Source> = db
        .prepare(SOURCES)?
        .query_map(params![REVISION, Id(position)], |row| {
            Ok(Source {
                id: row.get::<_, Id>(0)?.0,
                data: row.get::<_, Json<Value>>(1)?.0,
                format: row.get(2)?,
                source_revision: row.get(3)?,
                cube_enabled: row.get::<_, Option<Flag>>(4)?.map(|flag| flag.0),
                checker_ply: row.get(5)?,
                event: stored_move(row, 6)?,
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
