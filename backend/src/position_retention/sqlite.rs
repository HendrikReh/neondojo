//! [`preserve`](super::preserve) on the SQLite library.
//!
//! The same moves as on PostgreSQL, in the same order, inside the caller's
//! write. The library has one writer, so the row locks PostgreSQL takes
//! against concurrent annotation saves and deletions are not needed. The
//! rows PostgreSQL's triggers derive are written by [`derived`].

use super::COLLECTION_DATABASE_ID;
use crate::{
    import::MatchFormat,
    library::derived,
    sqlite_store::codec::{Flag, Id, Ids},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// Rollout rules are read from a stored source file up to this size.
const MAX_RULES_SOURCE: i64 = 32 * 1024 * 1024;

/// Move the saved positions of `source` to a new saved-position host, with
/// the games, moves, notes, imported analyses, rollouts and native decisions
/// that belong to them, before the caller deletes `source`. The caller has
/// checked that `source` has no queued or running job.
pub(crate) fn preserve(db: &Connection, source: Uuid) -> Result<()> {
    let positions: Vec<Uuid> = db
        .prepare(
            "SELECT p.id FROM positions p JOIN saved_positions s ON s.position_uuid = p.id
             WHERE p.match_uuid = ?1 ORDER BY p.id",
        )?
        .query_map([Id(source)], |row| row.get::<_, Id>(0).map(Uuid::from))?
        .collect::<rusqlite::Result<_>>()?;
    if positions.is_empty() {
        return Ok(());
    }
    // Early imports may still have no game catalog. Recover their rules before
    // the deletion removes the only copy of the SGF.
    let uncataloged: Option<String> = db
        .query_row(
            "SELECT sgf FROM matches WHERE id = ?1 AND sgf <> ''
               AND NOT EXISTS (SELECT 1 FROM match_games WHERE match_uuid = ?1)",
            [Id(source)],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(sgf) = uncataloged {
        let games = crate::import::parse_sgf(&sgf)?.games;
        crate::store::matches_sqlite::insert_games(db, source, &games)?;
    }
    let rules = rollout_rules(db, source)?;
    let host = Uuid::new_v4();
    let match_no: i64 = db.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no' RETURNING value",
        [],
        |row| row.get(0),
    )?;
    let (place, tournament): (Option<String>, Option<String>) = db.query_row(
        "SELECT place, tournament FROM matches WHERE id = ?1",
        [Id(source)],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // PostgreSQL's `set_match_player_platform` fills the platform the copy
    // leaves out.
    let platform = derived::player_platform(place.as_deref(), tournament.as_deref());
    db.execute(
        "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
             position_count, original, sgf, created_at, database_id, display_name, played_on,
             tournament, round, place, result_state, white_score, black_score, metadata_version,
             moves_cataloged, games_cataloged, source_metadata_loaded, imported_analysis_loaded,
             collection_only, source_match_id, source_match_no, source_database_id,
             source_database_name, play_mode, play_assisted, play_human_side, source_revision,
             import_warnings, beaver_enabled, max_cube_value, match_no, player_source_platform)
         SELECT ?2, m.filename, m.format, ?3, m.white, m.black, m.match_length, ?4, x'', '',
             m.created_at, ?5, m.display_name, m.played_on, m.tournament, m.round, m.place,
             m.result_state, m.white_score, m.black_score, m.metadata_version, 1, 1, 1, 1, 1,
             m.id, m.match_no, m.database_id, d.name, m.play_mode, m.play_assisted,
             m.play_human_side, m.source_revision, m.import_warnings, ?6, ?7, ?8, ?9
         FROM matches m JOIN databases d ON d.id = m.database_id WHERE m.id = ?1",
        params![
            Id(source),
            Id(host),
            format!("saved:{host}"),
            positions.len() as i64,
            Id(COLLECTION_DATABASE_ID),
            rules.0.map(Flag),
            rules.1,
            match_no,
            platform,
        ],
    )?;
    // Saved-position context has no player catalog; this keeps it empty as
    // `catalog_match_players` does.
    derived::catalog_match_players(db, host)?;

    // Clone just the games needed by the retained occurrences. Legacy rows with
    // no game catalog still have their exact score/cube context in GNU IDs.
    let games: Vec<(i64, i64, i64, i64, i64, Option<i64>)> = db
        .prepare(
            "SELECT p.game_no, count(*),
                 coalesce(max(g.white_score), max(p.source_white_score), 0),
                 coalesce(max(g.black_score), max(p.source_black_score), 0),
                 coalesce(max(g.crawford), max(p.source_crawford), 0),
                 min(g.cube_enabled)
             FROM positions p
             LEFT JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
             WHERE p.id IN (SELECT unhex(value) FROM json_each(?1))
             GROUP BY p.game_no ORDER BY p.game_no",
        )?
        .query_map([Ids(&positions)], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (game_no, count, white, black, crawford, cube_enabled) in games {
        db.execute(
            "INSERT INTO match_games (id, match_uuid, game_no, position_count, white_score,
                 black_score, crawford, cube_enabled)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                Id(Uuid::new_v4()),
                Id(host),
                game_no,
                count,
                white,
                black,
                crawford,
                cube_enabled
            ],
        )?;
    }
    db.execute(
        "UPDATE annotations SET game_uuid = (SELECT new.id FROM match_games old
             JOIN match_games new ON new.match_uuid = ?2 AND new.game_no = old.game_no
             WHERE old.id = annotations.game_uuid)
         WHERE game_uuid IN (SELECT old.id FROM match_games old
             JOIN match_games new ON new.match_uuid = ?2 AND new.game_no = old.game_no
             WHERE old.match_uuid = ?1)",
        params![Id(source), Id(host)],
    )?;
    db.execute(
        "UPDATE annotations SET match_uuid = ?2 WHERE match_uuid = ?1",
        params![Id(source), Id(host)],
    )?;
    // Stable move IDs keep move annotations; unrelated source events cascade.
    let retained_moves: Vec<Uuid> = db
        .prepare(
            "UPDATE match_moves SET match_uuid = ?2
             WHERE match_uuid = ?1 AND position_uuid IN (SELECT unhex(value) FROM json_each(?3))
             RETURNING id",
        )?
        .query_map(params![Id(source), Id(host), Ids(&positions)], |row| {
            row.get::<_, Id>(0).map(Uuid::from)
        })?
        .collect::<rusqlite::Result<_>>()?;
    let moved_analyses = db.execute(
        "UPDATE imported_analyses SET match_uuid = ?2
         WHERE match_uuid = ?1 AND position_uuid IN (SELECT unhex(value) FROM json_each(?3))",
        params![Id(source), Id(host), Ids(&positions)],
    )?;
    if moved_analyses > 0 {
        derived::mark_imported_analysis_rows(db, &[source, host])?;
        derived::drop_review_hits(db, &[source, host])?;
    }

    let retained_occurrences: Vec<String> = positions
        .iter()
        .chain(retained_moves.iter())
        .map(Uuid::to_string)
        .collect();
    db.execute(
        "UPDATE jobs
         SET match_uuid = ?2,
             result = CASE WHEN json_type(result) = 'object'
                 THEN json_set(result, '$.match_uuid', ?3) ELSE result END
         WHERE match_uuid = ?1 AND kind = 'rollout' AND status = 'completed'
           AND CAST(result ->> 'occurrence_id' AS TEXT) IN (SELECT value FROM json_each(?4))",
        params![
            Id(source),
            Id(host),
            host.to_string(),
            serde_json::to_string(&retained_occurrences)?,
        ],
    )?;

    let jobs: Vec<Uuid> = db
        .prepare(
            "SELECT j.id FROM jobs j WHERE j.match_uuid = ?1 AND EXISTS (
                 SELECT 1 FROM move_analyses ma WHERE ma.job_id = j.id
                   AND ma.position_uuid IN (SELECT unhex(value) FROM json_each(?2)))
             ORDER BY j.id",
        )?
        .query_map(params![Id(source), Ids(&positions)], |row| {
            row.get::<_, Id>(0).map(Uuid::from)
        })?
        .collect::<rusqlite::Result<_>>()?;
    db.execute(
        "UPDATE jobs SET match_uuid = ?2,
             result = CASE WHEN json_type(result) = 'object'
                 THEN json_set(result, '$.performance_rating', json('null')) ELSE result END
         WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
        params![Ids(&jobs), Id(host)],
    )?;
    let mut revised: Vec<Uuid> = db
        .prepare(
            "DELETE FROM move_analyses
             WHERE job_id IN (SELECT unhex(value) FROM json_each(?1))
               AND (position_uuid IS NULL
                    OR position_uuid NOT IN (SELECT unhex(value) FROM json_each(?2)))
             RETURNING job_id",
        )?
        .query_map(params![Ids(&jobs), Ids(&positions)], |row| {
            row.get::<_, Id>(0).map(Uuid::from)
        })?
        .collect::<rusqlite::Result<_>>()?;
    // Relevant checkpoints retain their original engine/depth/statistics as
    // historical provenance. They cannot be used as a new full-match result.
    revised.extend(
        db.prepare(
            "DELETE FROM match_analysis_games
             WHERE job_id IN (SELECT unhex(value) FROM json_each(?1))
               AND NOT EXISTS (SELECT 1 FROM move_analyses ma
                   WHERE ma.job_id = match_analysis_games.job_id
                     AND ma.game_no = match_analysis_games.game_no)
             RETURNING job_id",
        )?
        .query_map([Ids(&jobs)], |row| row.get::<_, Id>(0).map(Uuid::from))?
        .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    derived::mark_native_analysis_rows(db, &revised)?;
    db.execute(
        "UPDATE positions SET match_uuid = ?2 WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
        params![Ids(&positions), Id(host)],
    )?;
    derived::store_played_record_fingerprints(db, &[source, host])?;
    // Keep the exact persisted selection when its result survived retention.
    // A no-longer-applicable selection remains explicit rather than switching source.
    db.execute(
        "INSERT INTO analysis_selections (match_id, analysis_id, updated_at, source_revision)
         SELECT ?2, CASE WHEN analysis_id = 'imported:' || ?3 THEN 'imported:' || ?4
                ELSE analysis_id END, updated_at, source_revision
         FROM analysis_selections WHERE match_id = ?1",
        params![Id(source), Id(host), source.to_string(), host.to_string()],
    )?;
    Ok(())
}

/// The rollout rules of `source`, read from its stored file when the match
/// does not record them.
fn rollout_rules(db: &Connection, source: Uuid) -> Result<(Option<bool>, Option<i32>)> {
    let (format, beaver_enabled, max_cube_value): (String, Option<Flag>, Option<i32>) = db
        .query_row(
            "SELECT format, beaver_enabled, max_cube_value FROM matches WHERE id = ?1",
            [Id(source)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    let (beaver_enabled, max_cube_value) = (beaver_enabled.map(|flag| flag.0), max_cube_value);
    if beaver_enabled.is_some() && max_cube_value.is_some() {
        return Ok((beaver_enabled, max_cube_value));
    }
    let format = MatchFormat::from_extension(&format).context("Unknown stored match format")?;
    let original: Option<Vec<u8>> = db
        .query_row(
            "SELECT original FROM matches
             WHERE id = ?1 AND length(original) > 0 AND length(original) <= ?2",
            params![Id(source), MAX_RULES_SOURCE],
            |row| row.get(0),
        )
        .optional()?;
    let (derived_beaver, derived_max_cube) = match original {
        Some(bytes) => format.extract_rollout_rules(&bytes).unwrap_or((None, None)),
        None => match format {
            MatchFormat::Sgf | MatchFormat::Bgf => (Some(false), Some(32768)),
            MatchFormat::Mat => (None, Some(32768)),
            MatchFormat::Xg | MatchFormat::Ogxm => (None, None),
        },
    };
    Ok((
        beaver_enabled.or(derived_beaver),
        max_cube_value.or(derived_max_cube),
    ))
}
