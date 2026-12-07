use super::{
    BenchmarkRun, REFERENCE_CHECKER_COUNTS, REFERENCE_SGF,
    sqlite::{self, Progress},
};
use crate::{
    api::AppState,
    engine::{Engine, benchmark_exclusive},
    
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::time::Instant;
use uuid::Uuid;

use crate::worker_lease::{self, Owner};



pub async fn run_one(state: &AppState) -> Result<bool> {
    run_with_token(state, Uuid::new_v4()).await
}

/// [`release`] on the store `state` runs on.
pub(crate) async fn release_in(state: &AppState, token: Uuid) -> Result<Option<Uuid>> {
    sqlite::release(state.library(), token).await
}

/// [`run_one`] with a claim token the caller keeps for [`release`].
pub(crate) async fn run_with_token(state: &AppState, token: Uuid) -> Result<bool> {
    let store = state.library();
    let claimed_at = Instant::now();
    let run = sqlite::claim(store, token).await?;
    let Some(run) = run else {
        return Ok(false);
    };
    state.notify_benchmark_update(run.id);
    // Keep the measurement state on the heap as it passes through the engine gate.
    let measurement = Box::pin(measure(state, &run, token));
    let watch = async {
        {
                worker_lease::watch_library(Owner::Benchmark, store, run.id, token, claimed_at)
                    .await
            }
    };
    let result = tokio::select! {
        result = benchmark_exclusive(measurement) => result,
        watched = watch => match watched {
            Ok(()) => {
                state.notify_benchmark_update(run.id);
                return Ok(true);
            }
            Err(error) => Err(error),
        },
    };
    {let library = store; 
            sqlite::finish(library, run.id, token, result.map_err(|e| format!("{e:#}"))).await?
        }
    state.notify_benchmark_update(run.id);
    Ok(true)
}



/// Record `progress` on the run the worker holds; whether it still held it.
async fn record(store: &'_ crate::sqlite_store::Store, id: Uuid, token: Uuid, progress: Progress) -> Result<bool> {
    return sqlite::record(store, id, token, progress).await
}

pub(super) async fn mark_started(store: &'_ crate::sqlite_store::Store, id: Uuid, token: Uuid) -> Result<()> {
    let started = record(store, id, token, Progress::Started).await?;
    ensure!(started, "Benchmark cancelled");
    Ok(())
}

/// The turns a play measurement timed, fenced by the lease.
pub(super) async fn record_turns(
    store: &'_ crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    turns: i32,
) -> Result<()> {
    let updated = record(store, id, token, Progress::Turns(turns)).await?;
    ensure!(updated, "Benchmark cancelled");
    Ok(())
}

async fn measure(state: &AppState, run: &BenchmarkRun, token: Uuid) -> Result<f64> {
    let store = state.library();
    if run.play_reference.is_some() {
        return super::play_latency::measure(state, run, token).await;
    }
    let reference = run
        .reference
        .as_ref()
        .context("Missing analysis reference")?;
    let protocol = run.protocol.as_ref().context("Missing analysis protocol")?;
    let source = {
            let id = run.id;
            store
                .read(move |db| sqlite::reference_sgf(db, id))
                .await?
        }
    .context("Missing analysis reference")?;
    let checksum = reference.sha256.clone();
    let source = tokio::task::spawn_blocking(move || {
        ensure!(
            format!("{:x}", Sha256::digest(source.as_bytes())) == checksum,
            "Reference checksum mismatch"
        );
        ensure!(
            source == REFERENCE_SGF,
            "Unsupported benchmark protocol or reference version"
        );
        anyhow::Ok(source)
    })
    .await
    .context("Benchmark reference validation worker failed")??;
    let workload = super::reference_for(
        &run.engine_id,
        run.plies,
        crate::engine::GnubgMoveFilter::for_analysis(&run.engine_id, run.plies),
    );
    ensure!(
        protocol.id == workload.protocol.id,
        "Unsupported benchmark protocol or reference version"
    );
    ensure!(
        reference.total_moves == workload.total_moves
            && reference.total_games == workload.total_games,
        "Incomplete reference workload"
    );
    let engine = saved_engine(store, run).await?;
    let startup = prepare(store, run, token, &engine).await?;
    let guard_engine = engine.clone();
    guard_engine
        .version()
        .await
        .context("Benchmark engine changed or is unavailable")?;
    mark_started(store, run.id, token).await?;
    let preparing = Instant::now();
    let evaluator = crate::engines::replay::MatchEvaluator::prepare(&engine, source).await?;
    let mut elapsed_ms = startup;
    if matches!(
        evaluator,
        crate::engines::replay::MatchEvaluator::NeonGammon(..)
    ) {
        elapsed_ms += preparing.elapsed().as_secs_f64() * 1000.0;
    }
    let mut moves = 0;
    for (game_no, expected) in (1..=reference.total_games).zip(REFERENCE_CHECKER_COUNTS) {
        guard_engine
            .version()
            .await
            .context("Benchmark engine changed before game")?;
        let start = Instant::now();
        let game = evaluator
            .analyze_game(
                game_no,
                run.plies,
                protocol
                    .game_timeout_seconds
                    .map(|seconds| Duration::from_secs(seconds as u64)),
            )
            .await
            .with_context(|| {
                let limit = protocol
                    .game_timeout_seconds
                    .map(|seconds| format!("{seconds} second timeout per game"))
                    .unwrap_or_else(|| "no time limit".into());
                format!(
                    "Benchmark game {game_no}/{} failed ({limit})",
                    reference.total_games
                )
            })?;
        elapsed_ms += start.elapsed().as_secs_f64() * 1000.0;
        guard_engine
            .version()
            .await
            .context("Benchmark engine changed during game")?;
        ensure!(
            game.engine == run.engine_version,
            "Engine version changed during benchmark"
        );
        let count = game
            .decisions
            .iter()
            .filter(|d| d.kind == "checker")
            .count();
        ensure!(
            count == expected as usize,
            "Incomplete checker coverage in game {game_no}: {count}/{expected}"
        );
        moves += count as i32;
        let changed = record(
            store,
            run.id,
            token,
            Progress::Games {
                games: game_no,
                moves,
            },
        )
        .await?;
        ensure!(changed, "Benchmark cancelled");
        state.notify_benchmark_update(run.id);
    }
    ensure!(
        moves == reference.total_moves && elapsed_ms > 0.0 && elapsed_ms.is_finite(),
        "Incomplete benchmark or invalid elapsed time"
    );
    guard_engine
        .version()
        .await
        .context("Engine changed at benchmark completion")?;
    Ok(elapsed_ms)
}

pub(super) async fn saved_snapshot(
    store: &'_ crate::sqlite_store::Store,
    id: Uuid,
) -> Result<Option<serde_json::Value>> {
    store.read(move |db| sqlite::saved_snapshot(db, id)).await
}
pub(super) async fn saved_engine(
    store: &'_ crate::sqlite_store::Store,
    run: &BenchmarkRun,
) -> Result<crate::engines::AnalysisEngine> {
    if let Some(value) = saved_snapshot(store, run.id).await? {
        let snapshot: crate::settings::EngineSnapshot =
            serde_json::from_value(value["engine"].clone())?;
        ensure!(
            snapshot.engine_id == run.engine_id,
            "Benchmark engine identity mismatch"
        );
        snapshot.engine()
    } else {
        // Only GNUbg runs predate saved engine snapshots.
        ensure!(
            crate::engines::EngineId::parse(&run.engine_id)
                == Some(crate::engines::EngineId::Gnubg),
            "Missing benchmark engine snapshot"
        );
        Ok(Engine::new(run.engine_path.clone())
            .with_expected_version(Some(run.engine_version.clone()))
            .into())
    }
}

pub(super) async fn prepare(
    store: &'_ crate::sqlite_store::Store,
    run: &BenchmarkRun,
    token: Uuid,
    engine: &crate::engines::AnalysisEngine,
) -> Result<f64> {
    let start = Instant::now();
    if engine.restart_persistent_worker().await? {
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        let updated = record(store, run.id, token, Progress::Startup(elapsed)).await?;
        ensure!(updated, "Benchmark cancelled during initialization");
        return Ok(elapsed);
    }
    Ok(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;

    async fn running(pool: &PgPool, lifetime: Duration) -> (Uuid, Uuid) {
        let id = Uuid::new_v4();
        let token = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO benchmark_runs (id,worker_token,status,lease_until,machine,engine_id,
                engine_name,engine_version,engine_path,plies,reference,protocol,reference_sgf,
                completed_games,analyzed_moves)
             VALUES ($1,$2,'running',now()+make_interval(secs=>$3),'{}','gnubg',
                'GNUbg','test','unused',1,'{}','{}','',10,460)",
        )
        .bind(id)
        .bind(token)
        .bind(lifetime.as_secs_f64())
        .execute(pool)
        .await
        .unwrap();
        (id, token)
    }

    async fn single_connection(pool: &PgPool, acquire_timeout: Duration) -> PgPool {
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(acquire_timeout)
            .test_before_acquire(false)
            .connect_with((*pool.connect_options()).clone())
            .await
            .unwrap()
    }



    async fn assert_still_running(pool: &PgPool, id: Uuid) {
        let untouched: bool = sqlx::query_scalar(
            "SELECT status='running' AND finished_at IS NULL AND error IS NULL
                    AND total_elapsed_ms IS NULL AND average_move_ms IS NULL AND average_turn_ms IS NULL
             FROM benchmark_runs WHERE id=$1",
        )
        .bind(id).fetch_one(pool).await.unwrap();
        assert!(untouched, "a stale worker finalized its benchmark");
    }

    async fn status_and_error(pool: &PgPool, id: Uuid) -> (String, Option<String>) {
        sqlx::query_as("SELECT status,error FROM benchmark_runs WHERE id=$1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }




    /// On a library, the watch keeps a run whose lease ran out while another
    /// write held the writer: its renewal waits its turn and renews the
    /// lease. It returns once the run is cancelled.
    #[tokio::test]
    async fn a_library_watch_outlasts_a_busy_writer_and_stops_on_cancellation() {
        use crate::sqlite_store::codec::{Id, Json, Micros};
        let folder = tempfile::tempdir().unwrap();
        let library = crate::library::Library::open(folder.path().join("library.sqlite3"))
            .await
            .unwrap();
        let store = library.store().clone();
        let id = Uuid::new_v4();
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "INSERT INTO benchmark_runs (id, queue_no, created_at, machine, engine_id,
                         engine_name, engine_version, engine_path, plies, reference, protocol,
                         reference_sgf)
                     VALUES (?1, 1, 0, ?4, 'gnubg', 'GNU Backgammon', 'test', 'unused', 1,
                         ?2, ?3, '')",
                    rusqlite::params![
                        Id(id),
                        Json(super::super::reference()),
                        Json(super::super::reference().protocol),
                        serde_json::json!({"id": Uuid::nil(), "name": "Test", "os": "macos",
                            "architecture": "aarch64"})
                        .to_string(),
                    ],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let token = Uuid::new_v4();
        assert_eq!(sqlite::claim(&store, token).await.unwrap().unwrap().id, id);
        let lease = || {
            store.read(move |db| -> anyhow::Result<i64> {
                Ok(db.query_row(
                    "SELECT lease_until FROM benchmark_runs WHERE id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )?)
            })
        };
        // Another write holds the writer for 2 s, and the lease runs out
        // meanwhile. The watch last renewed longer ago than a lease lasts.
        let busy = store.clone();
        let stall = tokio::spawn(async move {
            busy.write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "UPDATE benchmark_runs SET lease_until = ?2 WHERE id = ?1",
                    rusqlite::params![Id(id), Micros(tx.now() - chrono::Duration::seconds(1))],
                )?;
                std::thread::sleep(Duration::from_secs(2));
                Ok(())
            })
            .await
        });
        let watch = worker_lease::watch_library(
            Owner::Benchmark,
            &store,
            id,
            token,
            Instant::now() - 2 * LEASE,
        );
        tokio::pin!(watch);
        tokio::select! {
            result = &mut watch => panic!("the watch gave up the run while the writer was busy: {result:?}"),
            () = tokio::time::sleep(Duration::from_secs(4)) => {}
        }
        stall.await.unwrap().unwrap();
        assert!(
            lease().await.unwrap() > chrono::Utc::now().timestamp_micros(),
            "the renewal after the busy writer renewed the lease"
        );
        sqlite::cancel(&store, id).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), watch)
            .await
            .expect("a cancelled run ends the watch")
            .unwrap();
        library.close().await.unwrap();
    }
}
