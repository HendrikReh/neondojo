//! Card content of saved positions on the SQLite library.
//!
//! [`saved_position_cards`](super::saved_position_cards) reads the same
//! analysis per occurrence: the match's effective selection, its catalog
//! entry, the latest move analysis of a native job or the primary imported
//! record. PostgreSQL looks these up in lateral joins; here materialized CTEs
//! choose each match's analysis once.

use super::{CardContent, CardRow, cards_of_rows};
use crate::{
    domain_error::DomainError,
    import::MatchFormat,
    model::Position,
    play::ACTIVE_COMPETITION_SQLITE,
    sqlite_store::{
        Store,
        codec::{Board, Flag, Id, Ids, Json},
    },
};
use anyhow::Context;
use rusqlite::Row;
use serde_json::Value;
use std::collections::HashMap;
use uuid::Uuid;

fn row(row: &Row<'_>) -> rusqlite::Result<(CardRow, String)> {
    let id = |at| row.get::<_, Id>(at).map(Uuid::from);
    let json = |at| {
        row.get::<_, Option<Json<Value>>>(at)
            .map(|value| value.map(|value| value.0))
    };
    Ok((
        CardRow {
            position: Position {
                cube_enabled: row.get::<_, Option<Flag>>(12)?.map(|flag| flag.0),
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
            white: row.get(13)?,
            black: row.get(14)?,
            format: MatchFormat::Sgf,
            analysis_id: row.get(16)?,
            engine: row.get(17)?,
            job_id: row.get::<_, Option<Id>>(18)?.map(Uuid::from),
            job_kind: row.get(19)?,
            plies: row.get(20)?,
            result: json(21)?,
            decision: json(22)?,
            imported_id: row.get::<_, Option<Id>>(23)?.map(Uuid::from),
            imported: json(24)?,
            event: crate::move_catalog::sqlite::stored_move(row, 25)?,
        },
        row.get(15)?,
    ))
}

/// The card content of the saved positions among `ids`, `None` for one
/// without a usable analysis; positions that are not saved, or belong to a
/// running competition, are left out. Matches without move and analysis
/// catalogs are catalogued first.
pub(crate) async fn saved_position_cards(
    library: &Store,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Option<CardContent>>, DomainError> {
    let ids = ids.to_vec();
    let legacy: Vec<Uuid> = {
        let ids = ids.clone();
        library
            .read(move |db| {
                Ok::<_, DomainError>(
                    db.prepare(
                        "SELECT DISTINCT m.id FROM positions p JOIN matches m ON m.id = p.match_uuid
                         WHERE p.id IN (SELECT unhex(value) FROM json_each(?1))
                             AND (NOT m.moves_cataloged OR NOT m.imported_analysis_loaded)
                         ORDER BY m.id",
                    )?
                    .query_map([Ids(&ids)], |row| row.get::<_, Id>(0).map(Uuid::from))?
                    .collect::<rusqlite::Result<_>>()?,
                )
            })
            .await?
    };
    for match_id in legacy {
        crate::store::matches_sqlite::ensure_source_catalogs(library, match_id).await?;
    }
    let rows = library
        .read(move |db| {
            let sql = format!(
                "WITH shown AS MATERIALIZED (SELECT unhex(value) AS id FROM json_each(?1)),
                 selections AS MATERIALIZED (SELECT x.match_id, (SELECT e.analysis_id
                         FROM effective_analysis_selections e WHERE e.match_id = x.match_id)
                         AS analysis_id
                     FROM (SELECT DISTINCT p.match_uuid AS match_id FROM shown i
                         CROSS JOIN positions p ON p.id = i.id) x),
                 catalog AS MATERIALIZED (SELECT s.match_id, s.analysis_id,
                         coalesce((SELECT c.engine FROM analysis_catalog_match_jobs c
                                 WHERE c.match_id = s.match_id AND c.analysis_id = s.analysis_id),
                             (SELECT c.engine FROM analysis_catalog_position_jobs c
                                 WHERE c.match_id = s.match_id AND c.analysis_id = s.analysis_id),
                             (SELECT c.engine FROM analysis_catalog_imported c
                                 WHERE c.match_id = s.match_id AND c.analysis_id = s.analysis_id))
                             AS engine,
                         CASE WHEN s.analysis_id LIKE 'job:%'
                             THEN unhex(replace(substr(s.analysis_id, 5), '-', '')) END AS job_id,
                         CASE WHEN s.analysis_id LIKE 'imported:%' THEN 'imported'
                             ELSE 'native' END AS source
                     FROM selections s WHERE s.analysis_id IS NOT NULL)
                 SELECT p.id, p.match_uuid, p.ordinal, p.game_no, p.ply, p.player, p.die1,
                     p.die2, p.board, p.position_id, p.gnubg_match_id, p.notation,
                     g.cube_enabled, m.white, m.black, m.format, c.analysis_id, c.engine, j.id,
                     j.kind, j.plies, j.result,
                     (SELECT ma.data FROM move_analyses ma WHERE ma.job_id = j.id
                         AND ma.position_uuid = p.id AND ma.game_no = p.game_no
                         AND ma.kind = 'checker' ORDER BY ma.id DESC LIMIT 1),
                     ia.id, ia.data, {}
                 FROM shown i CROSS JOIN positions p ON p.id = i.id
                 JOIN matches m ON m.id = p.match_uuid
                 LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
                 LEFT JOIN catalog c ON c.match_id = m.id
                 LEFT JOIN jobs j ON j.id = c.job_id
                     AND (j.kind = 'match' AND (j.game_no IS NULL OR j.game_no = p.game_no)
                         OR j.kind = 'analysis' AND j.position_uuid = p.id)
                 LEFT JOIN imported_analyses ia ON c.source = 'imported'
                     AND ia.id = (SELECT pia.id FROM primary_imported_analyses pia
                         WHERE +pia.match_uuid = m.id AND pia.position_uuid = p.id
                             AND pia.kind = 'checker' ORDER BY pia.source_ordinal LIMIT 1)
                 LEFT JOIN match_moves e ON e.match_uuid = m.id AND e.game_no = p.game_no
                     AND e.move_no = ia.source_move_no AND e.position_uuid = p.id
                 WHERE EXISTS (SELECT 1 FROM saved_positions s WHERE s.position_uuid = p.id)
                     AND NOT EXISTS (SELECT 1 FROM play_sessions live
                         WHERE live.library_match_id = m.id AND {ACTIVE_COMPETITION_SQLITE})",
                crate::move_catalog::sqlite::columns("e")
            );
            let rows = db
                .prepare(&sql)?
                .query_map([Ids(&ids)], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter()
                .map(|(mut row, format)| {
                    row.format = MatchFormat::from_extension(&format)
                        .context("Unknown stored match format")?;
                    Ok(row)
                })
                .collect::<Result<Vec<_>, DomainError>>()
        })
        .await?;
    Ok(cards_of_rows(rows.into_iter()))
}
