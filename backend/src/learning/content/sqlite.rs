//! Card content of saved positions on the SQLite library.
//!
//! [`saved_position_cards`](super::saved_position_cards) reads the same
//! analysis per occurrence: the match's effective selection, its catalog
//! entry, the latest move analysis of a native job or the primary imported
//! record. PostgreSQL looks these up in lateral joins; here materialized CTEs
//! choose each match's analysis once.

use super::{
    CardContent, CardRow, ImportedDecisionRow, cards_of_rows,
    match_cards::{DecisionRow, MatchSource},
};
use crate::{
    analysis_catalog::{SelectedAnalysis, sqlite::resolve_selection},
    api::{ApiError, ApiResult},
    domain_error::DomainError,
    import::MatchFormat,
    model::{Job, Position},
    play::ACTIVE_COMPETITION_SQLITE,
    sqlite_store::{
        Store,
        codec::{Board, Flag, Id, Ids, Json},
    },
};
use anyhow::Context;
use rusqlite::{OptionalExtension, Row, params};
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
    position_cards(library, ids, None, true).await
}

/// [`position_cards`](super::position_cards) on the library: the card
/// content of the occurrences among `ids` from analysis `requested`, or from
/// each match's effective selection, limited to saved positions when
/// `saved_only`. A requested analysis is one the match's catalog holds.
pub(super) async fn position_cards(
    library: &Store,
    ids: &[Uuid],
    requested: Option<String>,
    saved_only: bool,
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
                 selections AS MATERIALIZED (SELECT x.match_id, coalesce(?2,
                         (SELECT e.analysis_id FROM effective_analysis_selections e
                             WHERE e.match_id = x.match_id)) AS analysis_id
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
                 WHERE (NOT ?3 OR EXISTS (SELECT 1 FROM saved_positions s
                         WHERE s.position_uuid = p.id))
                     AND NOT EXISTS (SELECT 1 FROM play_sessions live
                         WHERE live.library_match_id = m.id AND {ACTIVE_COMPETITION_SQLITE})",
                crate::move_catalog::sqlite::columns("e")
            );
            let rows = db
                .prepare(&sql)?
                .query_map(params![Ids(&ids), requested, Flag(saved_only)], row)?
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

fn format(text: &str) -> anyhow::Result<MatchFormat> {
    MatchFormat::from_extension(text).context("Unknown stored match format")
}

/// [`get_job`](crate::store::get_job) on the library.
pub(super) async fn job(library: &Store, id: Uuid) -> ApiResult<Option<Job>> {
    Ok(library
        .read(move |db| crate::jobs::sqlite::get_job(db, id))
        .await?)
}

/// [`get_position`](crate::store::get_position) on the library.
pub(super) async fn position(library: &Store, id: Uuid) -> ApiResult<Option<Position>> {
    Ok(library
        .read(move |db| crate::store::matches_sqlite::get_position(db, id))
        .await?)
}

/// [`resolve_selection`](crate::analysis_catalog::resolve_selection) on the
/// library: the imported catalog is loaded first, and a missing match is
/// missing.
pub(super) async fn selection(
    library: &Store,
    match_id: Uuid,
    requested: Option<String>,
) -> ApiResult<Option<SelectedAnalysis>> {
    if !crate::store::matches_sqlite::ensure_imported_catalog(library, match_id).await? {
        return Err(ApiError::missing());
    }
    Ok(library
        .read(move |db| resolve_selection(db, match_id, requested.as_deref()))
        .await?)
}

/// [`imported_decision_cards`](super::imported_decision_cards)' rows on the
/// library. The primary view ranks without a window, so the requested ids
/// filter it directly.
pub(super) async fn imported_decision_rows(
    library: &Store,
    match_id: Uuid,
    game_no: Option<i32>,
    player: Option<i32>,
    ids: Option<Vec<Uuid>>,
) -> ApiResult<Vec<ImportedDecisionRow>> {
    crate::store::matches_sqlite::ensure_source_catalogs(library, match_id).await?;
    library
        .read(move |db| {
            let sql = format!(
                "SELECT g.cube_enabled, ia.id, ia.data, p.ply, m.white, m.black, m.format, {}
                 FROM primary_imported_analyses ia JOIN matches m ON m.id = ia.match_uuid
                 LEFT JOIN match_moves e ON e.match_uuid = ia.match_uuid
                     AND e.game_no = ia.game_no AND e.move_no = ia.source_move_no
                     AND e.position_uuid IS ia.position_uuid
                 LEFT JOIN positions p ON p.id = e.position_uuid
                 JOIN match_games g ON g.match_uuid = ia.match_uuid AND g.game_no = ia.game_no
                 WHERE ia.match_uuid = ?1
                     AND (?4 IS NULL OR ia.id IN (SELECT unhex(value) FROM json_each(?4)))
                     AND NOT m.collection_only AND (g.cube_enabled OR ia.kind = 'checker')
                     AND ia.kind IN ('checker', 'cube') AND (?2 IS NULL OR ia.game_no = ?2)
                     AND (?3 IS NULL OR e.player = ?3)
                 ORDER BY ia.game_no, ia.source_move_no, ia.source_ordinal LIMIT 200001",
                crate::move_catalog::sqlite::columns("e")
            );
            let rows = db
                .prepare(&sql)?
                .query_map(
                    params![Id(match_id), game_no, player, ids.as_deref().map(Ids)],
                    |row| {
                        Ok((
                            ImportedDecisionRow {
                                cube_enabled: row.get::<_, Option<Flag>>(0)?.map(|flag| flag.0),
                                id: row.get::<_, Id>(1)?.into(),
                                data: row.get::<_, Json<Value>>(2)?.0,
                                checker_ply: row.get(3)?,
                                white: row.get(4)?,
                                black: row.get(5)?,
                                format: MatchFormat::Sgf,
                                event: crate::move_catalog::sqlite::stored_move(row, 7)?,
                            },
                            row.get::<_, String>(6)?,
                        ))
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.into_iter()
                .map(|(mut row, text)| {
                    row.format = format(&text)?;
                    Ok(row)
                })
                .collect()
        })
        .await
}

/// [`MatchCardSource::load`](super::MatchCardSource::load)'s match on the
/// library: none when it was removed or is only in a collection.
pub(super) async fn match_source(
    library: &Store,
    match_id: Uuid,
    job_id: Uuid,
) -> ApiResult<Option<MatchSource>> {
    library
        .read(move |db| {
            let Some((sgf, white, black, engine)) = db
                .query_row(
                    "SELECT m.sgf, m.white, m.black,
                         coalesce((SELECT c.engine FROM analysis_catalog_match_jobs c
                                 WHERE c.match_id = m.id AND c.job_id = ?2),
                             (SELECT c.engine FROM analysis_catalog_position_jobs c
                                 WHERE c.match_id = m.id AND c.job_id = ?2))
                     FROM matches m WHERE m.id = ?1 AND NOT m.collection_only",
                    params![Id(match_id), Id(job_id)],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()?
            else {
                return Ok(None);
            };
            let catalog_games = db
                .prepare("SELECT game_no FROM match_games WHERE match_uuid = ?1")?
                .query_map([Id(match_id)], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Some(MatchSource {
                sgf,
                white,
                black,
                catalog_games,
                engine,
            }))
        })
        .await
}

/// [`MatchCardSource::cards`](super::MatchCardSource::cards)' decisions on
/// the library.
pub(super) async fn decision_rows(
    library: &Store,
    job_id: Uuid,
    game_no: Option<i32>,
) -> ApiResult<Vec<DecisionRow>> {
    library
        .read(move |db| {
            Ok(db
                .prepare(
                    "SELECT ma.position_uuid, ma.game_no, ma.data FROM move_analyses ma
                     JOIN match_analysis_games c ON c.job_id = ma.job_id AND c.game_no = ma.game_no
                     WHERE ma.job_id = ?1 AND (?2 IS NULL OR ma.game_no = ?2)
                     ORDER BY ma.game_no, ma.decision_no LIMIT 200001",
                )?
                .query_map(params![Id(job_id), game_no], |row| {
                    Ok(DecisionRow {
                        position_uuid: row.get::<_, Option<Id>>(0)?.map(Uuid::from),
                        game_no: row.get(1)?,
                        data: row.get::<_, Json<Value>>(2)?.0,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// The match and game of each imported analysis among `ids`.
pub(super) async fn imported_owners(
    library: &Store,
    ids: Vec<Uuid>,
) -> ApiResult<Vec<(Uuid, Uuid, i32)>> {
    library
        .read(move |db| {
            Ok(db
                .prepare(
                    "SELECT id, match_uuid, game_no FROM imported_analyses
                     WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
                )?
                .query_map([Ids(&ids)], |row| {
                    Ok((
                        row.get::<_, Id>(0)?.into(),
                        row.get::<_, Id>(1)?.into(),
                        row.get(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}
