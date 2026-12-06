//! Engine duels on the main-app SQLite library: series, their results,
//! live progress and game checkpoints, and the worker's claim, lease fences
//! and unit commits.
//!
//! The same states and orders as on PostgreSQL. The library has one
//! writer, so PostgreSQL's claim lock, `FOR UPDATE` row locks and
//! `SKIP LOCKED` have no counterpart: every fenced write checks its fence
//! inside its own write.
//!
//! A worker's writes are fenced by its lease token, the `running` status
//! and the unit it plays, not by the lease's expiry ([`HELD`]). A library
//! has one owner, and its worker plays one series at a time, so a write
//! that waited behind a long write past the lease still belongs to it: see
//! [`worker_lease::renew_library`](crate::worker_lease::renew_library). A
//! claim still requeues a series whose lease expired, which is what a
//! series whose task died leaves.

use super::{
    ENGINE_DUELS_DATABASE_ID, LiveProgress, MatchResult, Series, SeriesConfig, SeriesEngines,
    SeriesPage,
    checkpoint::{Checkpoint, Restore},
    runner::UnitResult,
};
use crate::{
    domain_error::DomainError,
    model::MatchSummary,
    play::engine_match::SavedGame,
    sqlite_store::{
        Store, WriteTx,
        codec::{Id, Json, Micros},
    },
    store::matches_sqlite::{self, OwnedImport},
    worker_lease::LEASE,
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

/// A series with the saved games of its unfinished unit once it stopped,
/// as PostgreSQL's `SERIES_QUERY` reads it.
const SERIES: &str = "SELECT r.id, r.configuration, r.engines, r.dice_version, r.status,
    r.total_matches, r.completed_matches,
    CASE WHEN r.status IN ('cancelled', 'failed') THEN (
        SELECT game_number FROM engine_match_game_checkpoints
        WHERE run_id = r.id AND unit_index = r.completed_matches
        ORDER BY game_number DESC LIMIT 1
    ) END,
    r.error, r.created_at
    FROM engine_match_runs r";

/// The fence of a worker's writes: `?1` the series, `?2` its lease token and
/// `?3` the unit it plays. Not the lease's expiry: see the module
/// documentation.
const HELD: &str = "id = ?1 AND lease_token = ?2 AND status = 'running'
    AND completed_matches = ?3";

fn series(row: &Row<'_>) -> rusqlite::Result<Series> {
    Ok(Series {
        id: row.get::<_, Id>(0)?.0,
        configuration: row.get::<_, Json<SeriesConfig>>(1)?.0,
        engines: row.get::<_, Json<SeriesEngines>>(2)?.0,
        dice_version: row.get(3)?,
        status: row.get(4)?,
        total_matches: row.get(5)?,
        completed_matches: row.get(6)?,
        saved_games_in_unit: row.get(7)?,
        error: row.get(8)?,
        created_at: row.get::<_, Micros>(9)?.0,
    })
}

fn get(db: &Connection, id: Uuid) -> rusqlite::Result<Option<Series>> {
    db.query_row(&format!("{SERIES} WHERE r.id = ?1"), [Id(id)], series)
        .optional()
}

fn found(db: &Connection, id: Uuid) -> Result<Series, DomainError> {
    get(db, id)?.ok_or_else(DomainError::missing)
}

/// [`list_series`](super::list_series) on a library.
pub(super) async fn list(library: &Store, before: Option<Uuid>, page: usize) -> Result<SeriesPage> {
    library
        .read(move |db| {
            let mut runs = db
                .prepare(&format!(
                    "{SERIES}
                     WHERE ?1 IS NULL OR (r.created_at, r.id) <
                         (SELECT created_at, id FROM engine_match_runs WHERE id = ?1)
                     ORDER BY r.created_at DESC, r.id DESC LIMIT ?2"
                ))?
                .query_map(params![before.map(Id), page as i64 + 1], series)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let next_cursor = if runs.len() > page {
                runs.truncate(page);
                runs.last().map(|run| run.id)
            } else {
                None
            };
            Ok(SeriesPage { runs, next_cursor })
        })
        .await
}

/// Queue a new series.
pub(super) async fn insert(
    library: &Store,
    configuration: SeriesConfig,
    engines: SeriesEngines,
    dice_version: &'static str,
    total_matches: i32,
) -> Result<Series> {
    library
        .write(move |tx| {
            let id = Uuid::new_v4();
            tx.execute(
                "INSERT INTO engine_match_runs
                     (id, configuration, engines, dice_version, total_matches, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Id(id),
                    Json(&configuration),
                    Json(&engines),
                    dice_version,
                    total_matches,
                    Micros(tx.now()),
                ],
            )?;
            Ok(get(tx, id)?.expect("the series just inserted"))
        })
        .await
}

/// A series, its live progress and its committed results, read together.
pub(super) async fn details(
    library: &Store,
    id: Uuid,
) -> Result<(Series, Option<LiveProgress>, Vec<MatchResult>), DomainError> {
    library
        .read(move |db| {
            let series = found(db, id)?;
            let progress = if series.status == "running" {
                db.query_row(
                    "SELECT p.unit_number, p.game_number, p.completed_games, p.score_a,
                         p.score_b, p.estimated_remaining_seconds
                     FROM engine_match_progress p JOIN engine_match_runs r ON r.id = p.run_id
                     WHERE r.id = ?1 AND r.status = 'running' AND r.lease_until > ?2
                         AND p.lease_token = r.lease_token
                         AND p.unit_number = r.completed_matches + 1",
                    params![Id(id), Micros(chrono::Utc::now())],
                    |row| {
                        Ok(LiveProgress {
                            unit_number: row.get(0)?,
                            game_number: row.get(1)?,
                            completed_games: row.get(2)?,
                            score_a: row.get(3)?,
                            score_b: row.get(4)?,
                            estimated_remaining_seconds: row.get(5)?,
                        })
                    },
                )
                .optional()?
            } else {
                None
            };
            let results = db
                .prepare(
                    "SELECT match_index, seed, score_a, score_b, games, cpu_us_a, wall_us_a,
                         moves_a, cpu_us_b, wall_us_b, moves_b, outcomes
                     FROM engine_match_results WHERE run_id = ?1 AND match_index < ?2
                     ORDER BY match_index",
                )?
                .query_map(params![Id(id), series.completed_matches], |row| {
                    Ok(MatchResult::stored(
                        row.get(0)?,
                        row.get::<_, Id>(1)?.0,
                        [row.get(2)?, row.get(3)?],
                        row.get(4)?,
                        [
                            (row.get(5)?, row.get(6)?, row.get(7)?),
                            (row.get(8)?, row.get(9)?, row.get(10)?),
                        ],
                        row.get::<_, Option<Json<Vec<i32>>>>(11)?
                            .map(|outcomes| outcomes.0),
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((series, progress, results))
        })
        .await
}

/// Stop a queued or running series; the series as it now is.
pub(super) async fn cancel(library: &Store, id: Uuid) -> Result<Series, DomainError> {
    library
        .write(move |tx| {
            tx.execute(
                "UPDATE engine_match_runs SET status = 'cancelled', lease_token = NULL,
                     lease_until = NULL
                 WHERE id = ?1 AND status IN ('queued', 'running')",
                [Id(id)],
            )?;
            found(tx, id)
        })
        .await
}

/// Queue a cancelled series with unfinished units again.
pub(super) async fn resume(library: &Store, id: Uuid) -> Result<Series, DomainError> {
    library
        .write(move |tx| {
            let updated = tx.execute(
                "UPDATE engine_match_runs SET status = 'queued', error = NULL, attempts = 0,
                     lease_token = NULL, lease_until = NULL
                 WHERE id = ?1 AND status = 'cancelled' AND completed_matches < total_matches",
                [Id(id)],
            )?;
            let series = found(tx, id)?;
            if updated == 0 {
                return Err(DomainError::conflict(
                    "Only cancelled engine duels with unfinished matches or blocks can be resumed",
                ));
            }
            Ok(series)
        })
        .await
}

/// A stopped series and the saved games of its unfinished unit, which its
/// deletion archives.
pub(super) async fn stopped(
    library: &Store,
    id: Uuid,
) -> Result<(Series, Option<SavedGame>), DomainError> {
    library
        .read(move |db| {
            let series = found(db, id)?;
            if matches!(series.status.as_str(), "queued" | "running") {
                return Err(DomainError::conflict(
                    "Cancel the engine duel before deleting it",
                ));
            }
            let saved = load_checkpoint(db, id, series.completed_matches)?;
            Ok((series, saved))
        })
        .await
}

/// Where [`stopped`] read a series: its committed units and the last game
/// its unfinished unit saved.
pub(super) struct Read {
    pub id: Uuid,
    pub completed_matches: i32,
    pub last_game: Option<i32>,
}

/// Delete a stopped series, archiving `archive` into Engine Duels, if it
/// still stands where [`stopped`] read it. `None` if it was resumed and
/// played on in between.
pub(super) async fn remove(
    library: &Store,
    read: Read,
    archive: Option<OwnedImport>,
) -> Result<Option<Option<Uuid>>, DomainError> {
    library
        .write(move |tx| {
            let current = found(tx, read.id)?;
            if matches!(current.status.as_str(), "queued" | "running") {
                return Err(DomainError::conflict(
                    "Cancel the engine duel before deleting it",
                ));
            }
            let last_game: Option<i32> = tx.query_row(
                "SELECT max(game_number) FROM engine_match_game_checkpoints
                 WHERE run_id = ?1 AND unit_index = ?2",
                params![Id(read.id), current.completed_matches],
                |row| row.get(0),
            )?;
            if (current.completed_matches, last_game) != (read.completed_matches, read.last_game) {
                return Ok(None);
            }
            let archived = match archive {
                Some(archive) => Some(
                    matches_sqlite::write_import(tx, ENGINE_DUELS_DATABASE_ID, archive)?
                        .r#match
                        .id,
                ),
                None => None,
            };
            tx.execute("DELETE FROM engine_match_runs WHERE id = ?1", [Id(read.id)])?;
            Ok(Some(archived))
        })
        .await
}

/// The SGF stored for unit `index` of the series `id`.
pub(super) async fn stored_sgf(library: &Store, id: Uuid, index: i32) -> Result<Option<String>> {
    library
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT sgf FROM engine_match_results WHERE run_id = ?1 AND match_index = ?2",
                    params![Id(id), index],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await
}

/// [`library_match_by_source`](crate::store::library_match_by_source) on a
/// library.
pub(super) async fn match_by_source(
    library: &Store,
    hash: String,
    preferred: Uuid,
) -> Result<Option<MatchSummary>> {
    library
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT m.id, NOT m.collection_only, m.filename, m.format, m.white, m.black,
                         m.match_length, m.position_count, m.created_at
                     FROM databases d
                     JOIN matches m ON m.database_id = d.id AND m.sha256 = ?1
                     WHERE NOT d.collection_only AND NOT m.collection_only AND d.id <> ?3
                     ORDER BY d.id = ?2 DESC, m.created_at, m.id LIMIT 1",
                    params![
                        hash,
                        Id(preferred),
                        Id(crate::play::PAUSED_MATCHES_DATABASE_ID)
                    ],
                    matches_sqlite::summary,
                )
                .optional()?)
        })
        .await
}

/// Requeue the series a process left running, or fail those that used their
/// three attempts, as PostgreSQL's claim does once their lease expired. A
/// library has one owner, which its file lock guarantees, so a series found
/// running when it opens was interrupted.
pub(crate) async fn recover_interrupted(library: &Store) -> Result<usize> {
    library
        .write(|tx| Ok(requeue(tx, "status = 'running'", [])?))
        .await
}

fn requeue(
    tx: &WriteTx<'_>,
    which: &str,
    values: impl rusqlite::Params,
) -> rusqlite::Result<usize> {
    tx.execute(
        &format!(
            "UPDATE engine_match_runs SET
                 status = CASE WHEN attempts >= 3 THEN 'failed' ELSE 'queued' END,
                 error = CASE WHEN attempts >= 3
                     THEN 'Worker lease expired after three attempts' ELSE NULL END,
                 lease_token = NULL, lease_until = NULL
             WHERE {which}"
        ),
        values,
    )
}

/// Requeue or fail the series whose lease expired, then claim the oldest
/// queued series while none runs.
pub(super) async fn claim(
    library: &Store,
    token: Uuid,
) -> Result<Option<(Series, tokio::time::Instant)>> {
    let claimed_at = tokio::time::Instant::now();
    let lease = chrono::Duration::from_std(LEASE)?;
    let series = library
        .write(move |tx| -> Result<Option<Series>> {
            let now = tx.now();
            requeue(
                tx,
                "status = 'running' AND lease_until <= ?1",
                [Micros(now)],
            )?;
            let claimed: Option<Id> = tx
                .query_row(
                    "UPDATE engine_match_runs SET status = 'running', lease_token = ?1,
                         lease_until = ?2, attempts = attempts + 1
                     WHERE id = (
                         SELECT id FROM engine_match_runs
                         WHERE status = 'queued'
                             AND NOT EXISTS (SELECT 1 FROM engine_match_runs
                                 WHERE status = 'running')
                         ORDER BY created_at, id LIMIT 1
                     )
                     RETURNING id",
                    params![Id(token), Micros(now + lease)],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(match claimed {
                Some(Id(id)) => get(tx, id)?,
                None => None,
            })
        })
        .await?;
    Ok(series.map(|series| (series, claimed_at)))
}

/// Fail the series the lease `token` holds with `message`; whether it held it.
pub(super) async fn fail(library: &Store, id: Uuid, token: Uuid, message: String) -> Result<bool> {
    library
        .write(move |tx| {
            Ok(tx.execute(
                "UPDATE engine_match_runs SET status = 'failed', error = ?3, lease_token = NULL,
                     lease_until = NULL
                 WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                params![Id(id), Id(token), message],
            )? == 1)
        })
        .await
}

/// The GNUbg path the settings name, if they were saved.
pub(super) fn saved_gnubg_path(db: &Connection) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT gnubg_path FROM app_settings WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

/// The latest saved game of unit `index`.
pub(super) fn load_checkpoint(db: &Connection, id: Uuid, index: i32) -> Result<Option<SavedGame>> {
    let mut statement = db.prepare(
        "SELECT game_number, sgf_prefix_bytes, sgf_suffix, state
         FROM engine_match_game_checkpoints
         WHERE run_id = ?1 AND unit_index = ?2 ORDER BY game_number",
    )?;
    let mut rows = statement.query(params![Id(id), index])?;
    let mut restore = Restore::default();
    while let Some(row) = rows.next()? {
        restore.push((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))?;
    }
    Ok(restore.finish())
}

/// Save a game of unit `index` for the lease `token`; whether it held it.
pub(super) async fn save_checkpoint(
    library: &Store,
    id: Uuid,
    token: Uuid,
    index: i32,
    checkpoint: Checkpoint,
) -> Result<bool> {
    library
        .write(move |tx| {
            Ok(tx.execute(
                &format!(
                    "INSERT INTO engine_match_game_checkpoints
                         (run_id, unit_index, game_number, sgf_prefix_bytes, sgf_suffix, state)
                     SELECT id, ?3, ?4, ?5, ?6, ?7 FROM engine_match_runs WHERE {HELD}"
                ),
                params![
                    Id(id),
                    Id(token),
                    index,
                    checkpoint.game,
                    checkpoint.prefix,
                    checkpoint.suffix,
                    checkpoint.payload,
                ],
            )? == 1)
        })
        .await
}

/// Show `progress` for the unit the lease `token` plays; whether it held it.
pub(super) async fn store_progress(
    library: &Store,
    id: Uuid,
    token: Uuid,
    progress: LiveProgress,
) -> Result<bool> {
    library
        .write(move |tx| {
            Ok(tx.execute(
                &format!(
                    "INSERT INTO engine_match_progress
                         (run_id, lease_token, unit_number, game_number, completed_games,
                          score_a, score_b, estimated_remaining_seconds)
                     SELECT id, ?2, ?3 + 1, ?4, ?5, ?6, ?7, ?8 FROM engine_match_runs
                     WHERE {HELD}
                     ON CONFLICT (run_id) DO UPDATE SET
                         lease_token = excluded.lease_token,
                         unit_number = excluded.unit_number,
                         game_number = excluded.game_number,
                         completed_games = excluded.completed_games,
                         score_a = excluded.score_a, score_b = excluded.score_b,
                         estimated_remaining_seconds = excluded.estimated_remaining_seconds"
                ),
                params![
                    Id(id),
                    Id(token),
                    progress.unit_number - 1,
                    progress.game_number,
                    progress.completed_games,
                    progress.score_a,
                    progress.score_b,
                    progress.estimated_remaining_seconds,
                ],
            )? > 0)
        })
        .await
}

/// Publish unit `index`, which the lease `token` played: advance the series,
/// archive its match into Engine Duels, store its result and drop its live
/// state. Whether the lease still held.
pub(super) async fn commit_unit(
    library: &Store,
    id: Uuid,
    token: Uuid,
    index: i32,
    archive: OwnedImport,
    sgf: String,
    result: UnitResult,
) -> Result<bool> {
    library
        .write(move |tx| {
            let updated = tx.execute(
                &format!(
                    "UPDATE engine_match_runs SET completed_matches = ?3 + 1, attempts = 1,
                         status = CASE WHEN ?3 + 1 = total_matches
                             THEN 'completed' ELSE 'running' END,
                         lease_token = CASE WHEN ?3 + 1 = total_matches
                             THEN NULL ELSE lease_token END,
                         lease_until = CASE WHEN ?3 + 1 = total_matches
                             THEN NULL ELSE lease_until END
                     WHERE {HELD}"
                ),
                params![Id(id), Id(token), index],
            )?;
            if updated != 1 {
                return Ok(false);
            }
            matches_sqlite::write_import(tx, ENGINE_DUELS_DATABASE_ID, archive)?;
            let [cost_a, cost_b] = result.costs;
            tx.execute(
                "INSERT INTO engine_match_results (run_id, match_index, seed, score_a, score_b,
                     games, sgf, cpu_us_a, wall_us_a, moves_a, cpu_us_b, wall_us_b, moves_b,
                     outcomes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    Id(id),
                    index,
                    Id(result.seed),
                    result.scores[0],
                    result.scores[1],
                    result.games,
                    sgf,
                    cost_a.map(|cost| cost.0),
                    cost_a.map(|cost| cost.1),
                    cost_a.map(|cost| cost.2),
                    cost_b.map(|cost| cost.0),
                    cost_b.map(|cost| cost.1),
                    cost_b.map(|cost| cost.2),
                    result.outcomes.map(Json),
                ],
            )?;
            tx.execute(
                "DELETE FROM engine_match_progress WHERE run_id = ?1",
                [Id(id)],
            )?;
            tx.execute(
                "DELETE FROM engine_match_game_checkpoints WHERE run_id = ?1 AND unit_index = ?2",
                params![Id(id), index],
            )?;
            Ok(true)
        })
        .await
}
