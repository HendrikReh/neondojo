//! Benchmark reads on the SQLite library: the machine identity and the
//! completed runs an analysis estimate can use. Benchmarks do not run on a
//! library yet, so a library has only the runs its transfer carried over.

use super::BenchmarkRun;
use crate::sqlite_store::codec::{Id, Json, Micros};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

/// The columns [`run`] reads from a `benchmark_runs` row.
const RUN: &str = "engine_snapshot, id, status, created_at, started_at, finished_at, machine,
    engine_id, engine_name, engine_version, engine_path, plies, reference, protocol,
    play_reference, startup_elapsed_ms, total_elapsed_ms, average_move_ms, average_turn_ms,
    completed_games, analyzed_moves, completed_turns, error";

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
