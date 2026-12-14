//! Similar positions and the similar-practice history on the SQLite library.
//!
//! The ranking reads the pip bands through `positions_similar_pips_idx`, whose
//! expressions [`scan`] repeats exactly, and keeps the nearest occurrences
//! with the same code as PostgreSQL.

use super::{
    CheckerProfile, Filter, INITIAL_PIP_BAND, MAX_PIPS, SimilarHit, SimilarPositions,
    SimilarPracticeSummary, SimilarQuery, history::SAVED_DIFFERENTLY, keep, next_band, pips,
    profile,
};
use crate::{
    domain_error::DomainError,
    play::ACTIVE_COMPETITION_SQLITE,
    sqlite_store::{
        Store,
        codec::{Board, Flag, Id, Micros},
    },
    store::matches_sqlite::{POSITION, position},
};
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use std::collections::BinaryHeap;
use uuid::Uuid;

/// [`find_similar`](super::find_similar) on a library, in one read.
pub(super) async fn find_similar(
    library: &Store,
    id: Uuid,
    query: SimilarQuery,
) -> Result<SimilarPositions, DomainError> {
    rank(library, Origin::Stored(id), query).await
}

pub(super) enum Origin {
    Stored(Uuid),
    Setup(crate::position_editor::PositionSetup),
}

/// Seek through matching occurrences without loading every opening position.
pub(crate) async fn occurrences(
    library: &Store,
    pid: String,
    mid: Option<String>,
    after: Option<Uuid>,
) -> Result<super::Occurrences, DomainError> {
    if !crate::engine::valid_id(&pid, 14)
        || mid
            .as_ref()
            .is_some_and(|id| crate::backgammon::ids::MatchId::decode(id).is_none())
    {
        return Err(DomainError::invalid("Invalid GNUbg ID"));
    }
    library
        .read(move |db| {
            let query = format!(
                "SELECT {POSITION}, coalesce(nullif(m.display_name,''),m.filename)
                 FROM positions p JOIN matches m ON m.id=p.match_uuid
                 WHERE p.position_id=?1 AND p.id>coalesce(?2,x'')
                 AND (?3 IS NULL OR p.gnubg_match_id=?3)
                 AND NOT EXISTS (SELECT 1 FROM play_sessions live
                     WHERE live.library_match_id=m.id AND {ACTIVE_COMPETITION_SQLITE})
                 ORDER BY p.id LIMIT 21"
            );
            let mut statement = db.prepare_cached(&query)?;
            let mut items = statement
                .query_map(params![pid, after.map(Id), mid], |row| {
                    Ok((position(row, 0)?, row.get::<_, String>(12)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let next = if items.len() > 20 {
                items.pop();
                items.last().map(|(pos, _)| pos.id)
            } else {
                None
            };
            Ok(super::Occurrences { items, next })
        })
        .await
}

pub(super) async fn rank(
    library: &Store,
    target: Origin,
    query: SimilarQuery,
) -> Result<SimilarPositions, DomainError> {
    library
        .read(move |db| {
            let (origin, filter) = match target {
                Origin::Stored(id) => {
                    let target: Option<(Board, i32, Id, Option<String>, Flag)> = db
                        .query_row(
                            &format!(
                                "SELECT p.board, p.player, coalesce(m.source_match_id, m.id),
                             CASE WHEN NOT m.collection_only THEN m.sha256 END,
                             EXISTS (SELECT 1 FROM play_sessions live
                                 WHERE live.library_match_id = m.id
                                     AND {ACTIVE_COMPETITION_SQLITE})
                         FROM positions p JOIN matches m ON m.id = p.match_uuid
                         WHERE p.id = ?1"
                            ),
                            [Id(id)],
                            |row| {
                                Ok((
                                    row.get(0)?,
                                    row.get(1)?,
                                    row.get(2)?,
                                    row.get(3)?,
                                    row.get(4)?,
                                ))
                            },
                        )
                        .optional()?;
                    let (board, player, source_match, source_hash, review_blocked) =
                        target.ok_or_else(DomainError::missing)?;
                    if review_blocked.0 {
                        return Err(DomainError::invalid(
                            "Complete the competition match before requesting analysis",
                        ));
                    }
                    let origin = profile(&points(&board), player).ok_or_else(|| {
                        DomainError::invalid("Target position has an invalid checker arrangement")
                    })?;
                    let filter = Filter {
                        external: None,
                        target: id,
                        include_current_match: query.include_current_match,
                        source_match: source_match.0,
                        source_hash,
                        same_dice: query.same_dice,
                        same_score: query.same_score,
                        same_cube: query.same_cube,
                    };
                    (origin, filter)
                }
                Origin::Setup(setup) => {
                    let origin = profile(&setup.board, setup.player)
                        .ok_or_else(|| DomainError::invalid("Invalid checker arrangement"))?;
                    (
                        origin,
                        Filter {
                            external: Some(setup),
                            target: Uuid::nil(),
                            source_match: Uuid::nil(),
                            source_hash: None,
                            include_current_match: true,
                            same_dice: query.same_dice,
                            same_score: query.same_score,
                            same_cube: query.same_cube,
                        },
                    )
                }
            };
            let closest = nearest(db, &filter, &origin)?;
            let ranked: Vec<(String, i32)> = closest
                .into_sorted_vec()
                .into_iter()
                .map(|(distance, id)| (id.simple().to_string(), distance))
                .collect();
            let ranked = serde_json::to_string(&ranked).map_err(anyhow::Error::from)?;
            let items = db
                .prepare_cached(&ranked_sql())?
                .query_map([ranked], |row| {
                    Ok(SimilarHit {
                        position: position(row, 0)?,
                        distance: row.get(12)?,
                        match_name: row.get(13)?,
                        white: row.get(14)?,
                        black: row.get(15)?,
                        equity_loss: row.get(16)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(SimilarPositions { items })
        })
        .await
}

// Keep the at-most-50 ranked rows on the outside of both loops. Otherwise
// SQLite can scan the entire positions_match_id index to satisfy DISTINCT.
fn ranked_sql() -> String {
    format!(
        "WITH ranked AS MATERIALIZED (
             SELECT CAST(r.key AS INTEGER) AS ordinal,
                 unhex(json_extract(r.value, '$[0]')) AS id,
                 json_extract(r.value, '$[1]') AS distance
             FROM json_each(?1) r
         ), displayed AS MATERIALIZED (
             -- One catalog lookup per match, not per position.
             SELECT hit.match_uuid,
                 (SELECT s.job_id FROM effective_analysis_selections s
                  WHERE s.match_id = hit.match_uuid AND s.source = 'native') AS job_id
             FROM (SELECT DISTINCT matched.match_uuid FROM ranked
                   CROSS JOIN positions matched ON matched.id = ranked.id) hit
         )
         SELECT {POSITION}, ranked.distance,
             coalesce(nullif(m.display_name, ''), m.filename), m.white, m.black,
             (SELECT a.equity_loss FROM displayed d
              JOIN move_analyses a ON a.job_id = d.job_id
              WHERE d.match_uuid = p.match_uuid AND a.position_uuid = p.id
                  AND a.kind = 'checker'
              LIMIT 1)
         FROM ranked
         CROSS JOIN positions p ON p.id = ranked.id JOIN matches m ON m.id = p.match_uuid
         ORDER BY ranked.ordinal"
    )
}

fn points(board: &Board) -> [i32; 26] {
    board.0.map(i32::from)
}

enum Candidates {
    Exact,
    Band(i32, i32, i32),
    All,
}

fn nearest(
    db: &Connection,
    filter: &Filter,
    origin: &CheckerProfile,
) -> Result<BinaryHeap<(i32, Uuid)>, DomainError> {
    // The Position ID is already normalized to the mover. A full page of
    // distance-zero hits in UUID order is final, even for a frequent opening.
    // Check the actual board as well before taking the shortcut.
    let exact = scan(db, filter, origin, Candidates::Exact)?;
    if exact.len() == super::RESULT_LIMIT
        && exact.peek().is_some_and(|(distance, _)| *distance == 0)
    {
        return Ok(exact);
    }
    let (own, opposing) = pips(origin);
    let mut band = INITIAL_PIP_BAND;
    loop {
        let complete = band >= MAX_PIPS;
        let closest = scan(
            db,
            filter,
            origin,
            if complete {
                Candidates::All
            } else {
                Candidates::Band(band, own, opposing)
            },
        )?;
        if complete {
            return Ok(closest);
        }
        match next_band(&closest, band) {
            Some(next) => band = next,
            None => return Ok(closest),
        }
    }
}

fn scan(
    db: &Connection,
    filter: &Filter,
    origin: &CheckerProfile,
    candidates: Candidates,
) -> Result<BinaryHeap<(i32, Uuid)>, DomainError> {
    let mut sql = candidate_sql(
        matches!(candidates, Candidates::Band(..)),
        filter.external.is_some(),
    );
    let (target, source_match) = (Id(filter.target), Id(filter.source_match));
    let mut values: Vec<&dyn ToSql> = vec![
        &target,
        &filter.include_current_match,
        &source_match,
        &filter.source_hash,
        &filter.same_dice,
        &filter.same_score,
        &filter.same_cube,
    ];
    if let Candidates::Band(width, own, opposing) = &candidates {
        values.extend([width as &dyn ToSql, own, opposing]);
    }
    let owner;
    if let Some(setup) = &filter.external {
        owner = if setup.cube_owner == 3 {
            -1
        } else {
            setup.cube_owner
        };
        values.extend([
            &setup.player as &dyn ToSql,
            &setup.dice[0],
            &setup.dice[1],
            &setup.length,
            &setup.scores[0],
            &setup.scores[1],
            &setup.crawford,
            &setup.cube_value,
            &owner,
        ]);
    }
    let pid;
    if matches!(candidates, Candidates::Exact) {
        if let Some(setup) = &filter.external {
            pid = crate::backgammon::ids::position_id(&setup.board, setup.player);
            values.push(&pid);
            sql.push_str(" AND p.position_id = ?");
        } else {
            sql.push_str(" AND p.position_id = origin.position_id");
        }
        sql.push_str(&format!(" ORDER BY p.id LIMIT {}", super::RESULT_LIMIT));
    }
    let mut statement = db.prepare_cached(&sql)?;
    let mut rows = statement.query(values.as_slice())?;
    let mut closest = BinaryHeap::with_capacity(super::RESULT_LIMIT + 1);
    while let Some(row) = rows.next()? {
        let (id, board, player): (Id, Board, i32) = (row.get(0)?, row.get(1)?, row.get(2)?);
        if let Some(candidate) = profile(&points(&board), player) {
            keep(&mut closest, origin, &candidate, id.0);
        }
    }
    Ok(closest)
}

/// The candidates of [`scan`], within a pip band when `banded`.
fn candidate_sql(banded: bool, external: bool) -> String {
    // Bind a single transient origin in the same mover-relative predicates as a stored one.
    let origin = if external {
        let start = if banded { 11 } else { 8 };
        let [player, d1, d2, len, s0, s1, crawford, cube, owner] =
            std::array::from_fn(|i| start + i);
        format!(
            "CROSS JOIN (SELECT ?{player} player, ?{d1} die1, ?{d2} die2,
          ?{s0} source_white_score, ?{s1} source_black_score, ?{crawford} source_crawford,
          ?{cube} source_cube_value, ?{owner} source_cube_owner) origin
          CROSS JOIN (SELECT ?{len} match_length) origin_match"
        )
    } else {
        "JOIN positions origin ON origin.id = ?1
         JOIN matches origin_match ON origin_match.id = origin.match_uuid"
            .to_owned()
    };
    // The expressions match the index definition exactly, so the band is read
    // from the index without evaluating the pip function per row.
    let band_condition = if banded {
        "AND nd_checker_pips(p.board, p.player) BETWEEN ?9 - ?8 AND ?9 + ?8
         AND nd_checker_pips(p.board, (1 - p.player)) BETWEEN ?10 - ?8 AND ?10 + ?8"
    } else {
        ""
    };
    format!(
        "SELECT p.id, p.board, p.player
         FROM positions p JOIN matches m ON m.id = p.match_uuid
         {origin}
         WHERE p.id <> ?1 {band_condition}
           AND (?2 OR (coalesce(m.source_match_id, m.id) <> ?3
                       AND (?4 IS NULL OR m.sha256 <> ?4)))
           AND (NOT ?5 OR (
                min(p.die1, p.die2) = min(origin.die1, origin.die2)
                AND max(p.die1, p.die2) = max(origin.die1, origin.die2)
           ))
           AND (NOT ?6 OR (
                m.match_length = origin_match.match_length AND (
                    m.match_length = 0 OR (
                        p.source_crawford = origin.source_crawford
                        AND (p.source_white_score, p.source_black_score) = (
                            CASE WHEN p.player = origin.player THEN origin.source_white_score
                                 ELSE origin.source_black_score END,
                            CASE WHEN p.player = origin.player THEN origin.source_black_score
                                 ELSE origin.source_white_score END
                        )
                    )
                )
           ))
           AND (NOT ?7 OR (
                p.source_cube_value = origin.source_cube_value
                AND p.source_cube_owner = CASE
                    WHEN p.player = origin.player OR origin.source_cube_owner = -1
                        THEN origin.source_cube_owner
                    ELSE 1 - origin.source_cube_owner
                END
           ))
           AND NOT EXISTS (SELECT 1 FROM play_sessions live
               WHERE live.library_match_id = m.id AND {ACTIVE_COMPETITION_SQLITE})"
    )
}

const SUMMARY: &str = "id, completed_at, total_positions, scored_moves, missed_moves,
    total_equity_loss, is_retry";

fn summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<SimilarPracticeSummary> {
    Ok(SimilarPracticeSummary {
        id: row.get::<_, Id>(0)?.0,
        completed_at: row.get::<_, Micros>(1)?.0,
        total_positions: row.get(2)?,
        scored_moves: row.get(3)?,
        missed_moves: row.get(4)?,
        total_equity_loss: row.get(5)?,
        average_equity_loss: 0.0,
        is_retry: row.get::<_, Flag>(6)?.0,
    })
}

/// Save a completed round once: a retry with the same summary reads it back,
/// and one with another summary is a conflict.
pub(super) async fn save_summary(
    library: &Store,
    round: SimilarPracticeSummary,
) -> Result<SimilarPracticeSummary, DomainError> {
    library
        .write(move |tx| {
            tx.execute(
                "INSERT INTO similar_practice_summaries (id, completed_at, total_positions,
                     scored_moves, missed_moves, total_equity_loss, is_retry)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (id) DO NOTHING",
                params![
                    Id(round.id),
                    Micros(round.completed_at),
                    round.total_positions,
                    round.scored_moves,
                    round.missed_moves,
                    round.total_equity_loss,
                    round.is_retry
                ],
            )?;
            let saved = tx.query_row(
                &format!("SELECT {SUMMARY} FROM similar_practice_summaries WHERE id = ?1"),
                [Id(round.id)],
                summary,
            )?;
            if !saved.same_round(&round) {
                return Err(DomainError::conflict(SAVED_DIFFERENTLY));
            }
            Ok(saved)
        })
        .await
}

/// Up to `limit` saved rounds, newest first, after the round `before`.
pub(super) async fn summaries(
    library: &Store,
    before: Option<Uuid>,
    limit: usize,
) -> Result<Vec<SimilarPracticeSummary>, DomainError> {
    library
        .read(move |db| {
            Ok(db
                .prepare(&format!(
                    "SELECT {SUMMARY} FROM similar_practice_summaries
                     WHERE ?1 IS NULL OR (completed_at, id) < (
                         SELECT completed_at, id FROM similar_practice_summaries WHERE id = ?1)
                     ORDER BY completed_at DESC, id DESC LIMIT ?2"
                ))?
                .query_map(params![before.map(Id), limit as i64], summary)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

#[cfg(test)]
mod tests;
