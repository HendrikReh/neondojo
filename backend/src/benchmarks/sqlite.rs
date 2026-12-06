//! Benchmarks on the SQLite library: the history, submission, cancellation
//! and deletion of runs, the worker's claim, lease and records, and the
//! completed runs an analysis estimate can use.
//!
//! The same states and leases as on PostgreSQL. The library has one writer,
//! so a submission and a claim need neither the claim's advisory lock nor
//! `FOR UPDATE SKIP LOCKED`, and finishing a run needs no row lock first:
//! each is one write. `benchmark_runs.queue_no` draws from the `counters`
//! table inside that write.
//!
//! A worker's writes are fenced by its token and the `running` status, not
//! by the lease's expiry ([`HELD`]). On PostgreSQL an expired lease means
//! another backend may have taken the run. A library has one owner, which
//! its file lock guarantees, and that process starts no other benchmark
//! while one measures. So only the worker's own cancellation, release or a
//! claim after its task ended takes a run away, and each changes the status.
//! A renewal that waited behind a long write therefore still holds the run.
//! The lease is still written: a claim fails a run whose task died without
//! finishing once its lease expires.

use super::{
    BenchmarkHistory, BenchmarkReference, BenchmarkRun, Machine, REFERENCE_SGF,
    play_latency::PlayBenchmarkReference,
};
use crate::{
    domain_error::DomainError,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
    },
    worker_lease::LEASE,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

/// Why a run that was running when its worker stopped failed.
pub(crate) const INTERRUPTED: &str =
    "Benchmark interrupted by backend restart; start a new measurement";
/// Why a run whose worker stopped renewing its lease failed.
pub(crate) const LEASE_EXPIRED: &str = "Benchmark worker lease expired; start a new measurement";
/// Why a submission waits for the run before it.
pub(super) const ALREADY_RUNNING: &str = "A benchmark is already running; wait for it to finish";
/// Why a queued or running run cannot be deleted.
pub(super) const CANCEL_FIRST: &str = "Cancel the benchmark before deleting it";

/// The columns [`run`] reads from a `benchmark_runs` row.
const RUN: &str = "engine_snapshot, id, status, created_at, started_at, finished_at, machine,
    engine_id, engine_name, engine_version, engine_path, plies, reference, protocol,
    play_reference, startup_elapsed_ms, total_elapsed_ms, average_move_ms, average_turn_ms,
    completed_games, analyzed_moves, completed_turns, error";

/// The fence of a worker's writes: `?1` the run, `?2` its token. Not the
/// lease's expiry: see the module documentation.
const HELD: &str = "WHERE id = ?1 AND worker_token = ?2 AND status = 'running'";

/// A benchmark run read with [`RUN`].
fn run(row: &Row<'_>) -> rusqlite::Result<BenchmarkRun> {
    Ok(BenchmarkRun {
        engine_snapshot: row.get::<_, Option<Json<_>>>(0)?.map(|value| value.0),
        id: row.get::<_, Id>(1)?.0,
        status: row.get(2)?,
        created_at: row.get::<_, Micros>(3)?.0,
        started_at: row.get::<_, Option<Micros>>(4)?.map(|at| at.0),
        finished_at: row.get::<_, Option<Micros>>(5)?.map(|at| at.0),
        machine: row.get::<_, Json<_>>(6)?.0,
        engine_id: row.get(7)?,
        engine_name: row.get(8)?,
        engine_version: row.get(9)?,
        engine_path: row.get(10)?,
        plies: row.get(11)?,
        reference: row.get::<_, Option<Json<_>>>(12)?.map(|value| value.0),
        protocol: row.get::<_, Option<Json<_>>>(13)?.map(|value| value.0),
        play_reference: row.get::<_, Option<Json<_>>>(14)?.map(|value| value.0),
        startup_elapsed_ms: row.get(15)?,
        total_elapsed_ms: row.get(16)?,
        average_move_ms: row.get(17)?,
        average_turn_ms: row.get(18)?,
        completed_games: row.get(19)?,
        analyzed_moves: row.get(20)?,
        completed_turns: row.get(21)?,
        error: row.get(22)?,
    })
}

/// A run by id.
fn get(db: &Connection, id: Uuid) -> rusqlite::Result<Option<BenchmarkRun>> {
    db.query_row(
        &format!("SELECT {RUN} FROM benchmark_runs WHERE id = ?1"),
        [Id(id)],
        run,
    )
    .optional()
}

/// The installation's benchmark machine id, if one was recorded.
pub(crate) fn machine_id(db: &Connection) -> Result<Option<Uuid>> {
    Ok(db
        .query_row(
            "SELECT id FROM benchmark_machine WHERE singleton = 1",
            [],
            |row| row.get::<_, Id>(0),
        )
        .optional()?
        .map(Uuid::from))
}

/// The installation's benchmark machine id, recorded on first use.
pub(super) async fn ensure_machine(library: &Store) -> Result<Uuid> {
    library
        .write(|tx| {
            tx.execute(
                "INSERT INTO benchmark_machine (singleton, id) VALUES (1, ?1)
                 ON CONFLICT DO NOTHING",
                [Id(Uuid::new_v4())],
            )?;
            machine_id(tx)?.context("The benchmark machine")
        })
        .await
}

/// The completed analysis benchmarks of an engine installation, depth,
/// machine and reference, newest first, as
/// [`matching_benchmark`](super::estimate::matching_benchmark) reads them.
pub(crate) fn completed_runs(
    db: &Connection,
    engine_id: &str,
    path: &str,
    version: &str,
    plies: i32,
    machine: Uuid,
    reference_sha256: &str,
) -> Result<Vec<BenchmarkRun>> {
    Ok(db
        .prepare(&format!(
            "SELECT {RUN} FROM benchmark_runs
             WHERE status = 'completed' AND play_reference IS NULL AND engine_id = ?1
                 AND engine_path = ?2 AND engine_version = ?3 AND plies = ?4
                 AND machine ->> 'id' = ?5 AND reference ->> 'sha256' = ?6
             ORDER BY finished_at DESC, created_at DESC, queue_no DESC"
        ))?
        .query_map(
            params![
                engine_id,
                path,
                version,
                plies,
                machine.to_string(),
                reference_sha256
            ],
            run,
        )?
        .collect::<rusqlite::Result<_>>()?)
}

/// Whether a run is queued or holds a live lease: a new submission waits.
pub(super) fn has_active(db: &Connection, now: Micros) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM benchmark_runs
             WHERE status = 'queued' OR (status = 'running' AND lease_until > ?1))",
        [now],
        |row| row.get(0),
    )
}

/// Whether a run holds a live lease, and with it the engines.
pub(super) fn has_live_run(db: &Connection, now: Micros) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM benchmark_runs
             WHERE status = 'running' AND lease_until > ?1)",
        [now],
        |row| row.get(0),
    )?)
}

/// Whether the worker has a run to start, or an expired one to fail.
pub(super) fn needs_worker(db: &Connection, now: Micros) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM benchmark_runs WHERE status = 'queued'
             OR (status = 'running' AND (lease_until IS NULL OR lease_until <= ?1)))",
        [now],
        |row| row.get(0),
    )?)
}

/// The engine path, version and snapshot of the run that holds a live lease.
pub(super) fn running_engine(
    db: &Connection,
    now: Micros,
) -> Result<Option<(String, String, Option<serde_json::Value>)>> {
    Ok(db
        .query_row(
            "SELECT engine_path, engine_version, engine_snapshot FROM benchmark_runs
             WHERE status = 'running' AND lease_until > ?1 LIMIT 1",
            [now],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get::<_, Option<Json<serde_json::Value>>>(2)?
                        .map(|value| value.0),
                ))
            },
        )
        .optional()?)
}

/// The newest 1,000 runs, and whether one is queued or running.
pub(super) fn history(db: &Connection, now: Micros) -> Result<BenchmarkHistory> {
    let runs = db
        .prepare(&format!(
            "SELECT {RUN} FROM benchmark_runs
             ORDER BY created_at DESC, queue_no DESC LIMIT 1000"
        ))?
        .query_map([], run)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(BenchmarkHistory {
        runs,
        active: has_active(db, now)?,
    })
}

/// A run to queue, prepared and verified outside the write.
pub(super) struct NewRun {
    pub(super) plies: i32,
    pub(super) reference: Option<BenchmarkReference>,
    pub(super) play_reference: Option<PlayBenchmarkReference>,
    pub(super) version: String,
    pub(super) path: String,
    pub(super) snapshot: serde_json::Value,
}

/// Queue `runs` of one engine in request order, unless a run is queued or
/// holds a live lease.
pub(super) async fn enqueue(
    library: &Store,
    engine_id: String,
    engine_name: String,
    machine: Machine,
    runs: Vec<NewRun>,
) -> Result<Vec<BenchmarkRun>, DomainError> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            if has_active(tx, now)? {
                return Err(DomainError::conflict(ALREADY_RUNNING));
            }
            let mut queued = Vec::with_capacity(runs.len());
            for new in runs {
                let id = Uuid::new_v4();
                let queue_no: i64 = tx.query_row(
                    "UPDATE counters SET value = value + 1
                     WHERE name = 'benchmark_runs.queue_no' RETURNING value",
                    [],
                    |row| row.get(0),
                )?;
                tx.execute(
                    "INSERT INTO benchmark_runs (id, queue_no, created_at, machine, engine_id,
                         engine_name, engine_version, engine_path, plies, reference, protocol,
                         reference_sgf, play_reference, engine_snapshot)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    params![
                        Id(id),
                        queue_no,
                        now,
                        Json(&machine),
                        engine_id,
                        engine_name,
                        new.version,
                        new.path,
                        new.plies,
                        new.reference.as_ref().map(Json),
                        new.reference
                            .as_ref()
                            .map(|reference| Json(&reference.protocol)),
                        new.reference.as_ref().map(|_| REFERENCE_SGF),
                        new.play_reference.as_ref().map(Json),
                        Json(&new.snapshot),
                    ],
                )?;
                queued.push(get(tx, id)?.context("The queued benchmark")?);
            }
            Ok(queued)
        })
        .await
}

/// Cancel a queued or running run; a finished one stays as it is. `None`
/// for an unknown id. A running run keeps its worker's token: the worker
/// sees the status and stops.
pub(crate) async fn cancel(library: &Store, id: Uuid) -> Result<Option<BenchmarkRun>> {
    library
        .write(move |tx| {
            Ok(tx
                .query_row(
                    &format!(
                        "UPDATE benchmark_runs SET
                             status = CASE WHEN status IN ('queued', 'running')
                                 THEN 'cancelled' ELSE status END,
                             finished_at = CASE WHEN status IN ('queued', 'running')
                                 THEN ?2 ELSE finished_at END
                         WHERE id = ?1 RETURNING {RUN}"
                    ),
                    params![Id(id), Micros(tx.now())],
                    run,
                )
                .optional()?)
        })
        .await
}

/// Delete a finished run. Timings that used it keep their copied average:
/// the foreign key sets their `benchmark_id` to NULL.
pub(super) async fn remove(library: &Store, id: Uuid) -> Result<(), DomainError> {
    library
        .write(move |tx| {
            let deleted = tx.execute(
                "DELETE FROM benchmark_runs
                 WHERE id = ?1 AND status NOT IN ('queued', 'running')",
                [Id(id)],
            )?;
            if deleted > 0 {
                return Ok(());
            }
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM benchmark_runs WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            Err(if exists {
                DomainError::conflict(CANCEL_FIRST)
            } else {
                DomainError::missing()
            })
        })
        .await
}

/// Fail every run left running when the library was last open, before this
/// process starts its worker: a timing run cannot resume partial times.
///
/// PostgreSQL's [`recover_interrupted`](super::recover_interrupted) waits
/// for a lease to expire, because another process may still hold it. A
/// library has one owner, which its file lock guarantees, so a lease found
/// at open belongs to a process that is gone.
pub(crate) async fn recover_interrupted(library: &Store) -> Result<usize> {
    library
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE benchmark_runs SET status = 'failed', finished_at = ?2, error = ?1,
                     worker_token = NULL, lease_until = NULL
                 WHERE status = 'running'",
                params![INTERRUPTED, Micros(tx.now())],
            )?)
        })
        .await
}

/// [`release`](super::release) on a library: fail the run a stopping worker
/// claimed with `token`.
pub(crate) async fn release(library: &Store, token: Uuid) -> Result<Option<Uuid>> {
    library
        .write(move |tx| {
            Ok(tx
                .query_row(
                    "UPDATE benchmark_runs SET status = 'failed', finished_at = ?3, error = ?2,
                         worker_token = NULL, lease_until = NULL
                     WHERE worker_token = ?1 AND status = 'running' RETURNING id",
                    params![Id(token), INTERRUPTED, Micros(tx.now())],
                    |row| row.get::<_, Id>(0),
                )
                .optional()?
                .map(Uuid::from))
        })
        .await
}

/// Fail the runs whose worker lease expired, then claim the oldest queued
/// run with `token` unless one is still running.
pub(crate) async fn claim(library: &Store, token: Uuid) -> Result<Option<BenchmarkRun>> {
    library
        .write(move |tx| {
            let now = tx.now();
            tx.execute(
                "UPDATE benchmark_runs SET status = 'failed', finished_at = ?2, error = ?1,
                     worker_token = NULL, lease_until = NULL
                 WHERE status = 'running' AND (lease_until IS NULL OR lease_until <= ?2)",
                params![LEASE_EXPIRED, Micros(now)],
            )?;
            let lease_until = now + chrono::Duration::from_std(LEASE)?;
            Ok(tx
                .query_row(
                    &format!(
                        "UPDATE benchmark_runs SET status = 'running', worker_token = ?1,
                             lease_until = ?2
                         WHERE id = (SELECT id FROM benchmark_runs WHERE status = 'queued'
                             AND NOT EXISTS(SELECT 1 FROM benchmark_runs WHERE status = 'running')
                             ORDER BY created_at, queue_no LIMIT 1)
                         RETURNING {RUN}"
                    ),
                    params![Id(token), Micros(lease_until)],
                    run,
                )
                .optional()?)
        })
        .await
}

/// What a worker records on the run it holds.
pub(crate) enum Progress {
    /// The cold start of a persistent engine worker, outside the timer.
    Startup(f64),
    /// The measurement started.
    Started,
    /// Analysis games and the checker moves they analyzed.
    Games { games: i32, moves: i32 },
    /// Timed play turns.
    Turns(i32),
}

/// Record `progress` on the run `token` holds. Whether it was still held.
pub(crate) async fn record(
    library: &Store,
    id: Uuid,
    token: Uuid,
    progress: Progress,
) -> Result<bool> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let (id, token) = (Id(id), Id(token));
            let updated = match progress {
                Progress::Startup(elapsed) => tx.execute(
                    &format!("UPDATE benchmark_runs SET startup_elapsed_ms = ?3 {HELD}"),
                    params![id, token, elapsed],
                )?,
                Progress::Started => tx.execute(
                    &format!("UPDATE benchmark_runs SET started_at = ?3 {HELD}"),
                    params![id, token, now],
                )?,
                Progress::Games { games, moves } => tx.execute(
                    &format!(
                        "UPDATE benchmark_runs SET completed_games = ?3, analyzed_moves = ?4 {HELD}"
                    ),
                    params![id, token, games, moves],
                )?,
                Progress::Turns(turns) => tx.execute(
                    &format!("UPDATE benchmark_runs SET completed_turns = ?3 {HELD}"),
                    params![id, token, turns],
                )?,
            };
            Ok(updated == 1)
        })
        .await
}

/// Publish how a run ended: a worker that lost the run publishes nothing.
pub(crate) async fn finish(
    library: &Store,
    id: Uuid,
    token: Uuid,
    result: std::result::Result<f64, String>,
) -> Result<()> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let (id, token) = (Id(id), Id(token));
            match result {
                Ok(elapsed) => tx.execute(
                    &format!(
                        "UPDATE benchmark_runs SET status = 'completed', finished_at = ?3,
                             total_elapsed_ms = ?4,
                             average_move_ms = CASE WHEN play_reference IS NULL
                                 THEN ?4 / analyzed_moves END,
                             average_turn_ms = CASE WHEN play_reference IS NOT NULL
                                 THEN ?4 / completed_turns END,
                             worker_token = NULL, lease_until = NULL
                         {HELD}"
                    ),
                    params![id, token, now, elapsed],
                )?,
                Err(error) => tx.execute(
                    &format!(
                        "UPDATE benchmark_runs SET status = 'failed', finished_at = ?3,
                             error = ?4, worker_token = NULL, lease_until = NULL
                         {HELD}"
                    ),
                    params![id, token, now, error],
                )?,
            };
            Ok(())
        })
        .await
}

/// Extend the lease of the run `token` holds, even one that expired while
/// the renewal waited for the writer. Whether it was still held.
pub(crate) async fn renew(library: &Store, id: Uuid, token: Uuid) -> Result<bool> {
    library
        .write(move |tx| {
            let lease_until = tx.now() + chrono::Duration::from_std(LEASE)?;
            Ok(tx.execute(
                &format!("UPDATE benchmark_runs SET lease_until = ?3 {HELD}"),
                params![Id(id), Id(token), Micros(lease_until)],
            )? == 1)
        })
        .await
}

/// Whether `token` still holds the run.
pub(crate) fn holds(db: &Connection, id: Uuid, token: Uuid) -> Result<bool> {
    Ok(db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM benchmark_runs {HELD})"),
        params![Id(id), Id(token)],
        |row| row.get(0),
    )?)
}

/// The reference match a run saved.
pub(super) fn reference_sgf(db: &Connection, id: Uuid) -> Result<Option<String>> {
    Ok(db.query_row(
        "SELECT reference_sgf FROM benchmark_runs WHERE id = ?1",
        [Id(id)],
        |row| row.get(0),
    )?)
}

/// The engine snapshot a run saved.
pub(super) fn saved_snapshot(db: &Connection, id: Uuid) -> Result<Option<serde_json::Value>> {
    Ok(db
        .query_row(
            "SELECT engine_snapshot FROM benchmark_runs WHERE id = ?1",
            [Id(id)],
            |row| row.get::<_, Option<Json<serde_json::Value>>>(0),
        )?
        .map(|value| value.0))
}
