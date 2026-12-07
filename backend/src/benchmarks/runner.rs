#[cfg(any(test, feature = "postgres-reference"))]
use super::sqlite::INTERRUPTED;
use super::{
    BenchmarkRun, REFERENCE_CHECKER_COUNTS, REFERENCE_SGF,
    sqlite::{self, Progress},
};
use crate::{
    api::AppState,
    engine::{Engine, benchmark_exclusive},
    jobs::JobStore,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::Instant;
use uuid::Uuid;

#[cfg(any(test, feature = "postgres-reference"))]
use crate::worker_lease::LEASE;
use crate::worker_lease::{self, Owner};

#[cfg(any(test, feature = "postgres-reference"))]
/// A timing run is indivisible: a crashed process must never resume partial
/// times. Several backends can share one database, so fail only runs whose
/// lease has already expired; a live lease belongs to another process. A run
/// this process left behind with a live lease fails once that lease expires.
pub async fn recover_interrupted(pool: &PgPool) -> Result<()> {
    sqlx::query("UPDATE benchmark_runs SET status='failed',finished_at=now(),error=$1,worker_token=NULL,lease_until=NULL WHERE status='running' AND (lease_until IS NULL OR lease_until<=now())")
        .bind(INTERRUPTED)
        .execute(pool).await?;
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Fail the run a stopping worker claimed with `token`, so a restart need not
/// wait out its lease. Runs that finished or moved to another worker stay.
pub(crate) async fn release(pool: &PgPool, token: Uuid) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("UPDATE benchmark_runs SET status='failed',finished_at=now(),error=$2,worker_token=NULL,lease_until=NULL WHERE worker_token=$1 AND status='running' RETURNING id")
        .bind(token)
        .bind(INTERRUPTED)
        .fetch_optional(pool).await?)
}

pub async fn run_one(state: &AppState) -> Result<bool> {
    run_with_token(state, Uuid::new_v4()).await
}

/// [`release`] on the store `state` runs on.
pub(crate) async fn release_in(state: &AppState, token: Uuid) -> Result<Option<Uuid>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::release(library, token).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => release(pool, token).await,
    }
}

/// [`run_one`] with a claim token the caller keeps for [`release`].
pub(crate) async fn run_with_token(state: &AppState, token: Uuid) -> Result<bool> {
    let store = JobStore::of(state);
    let claimed_at = Instant::now();
    let run = match store {
        JobStore::Library(library) => sqlite::claim(library, token).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => match claim(pool, token).await? {
            Some(run) => run,
            None => return Ok(false),
        },
    };
    let Some(run) = run else {
        return Ok(false);
    };
    state.notify_benchmark_update(run.id);
    // Keep the measurement state on the heap as it passes through the engine gate.
    let measurement = Box::pin(measure(state, &run, token));
    let watch = async {
        match store {
            JobStore::Library(library) => {
                worker_lease::watch_library(Owner::Benchmark, library, run.id, token, claimed_at)
                    .await
            }
            #[cfg(any(test, feature = "postgres-reference"))]
            JobStore::Postgres(pool) => {
                worker_lease::watch(Owner::Benchmark, pool, run.id, token, claimed_at).await
            }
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
    match store {
        JobStore::Library(library) => {
            sqlite::finish(library, run.id, token, result.map_err(|e| format!("{e:#}"))).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => finish(pool, run.id, token, result).await?,
    }
    state.notify_benchmark_update(run.id);
    Ok(true)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// The claim on PostgreSQL: `None` when another worker holds the claim
/// lock, `Some(None)` when there is no run to start.
async fn claim(pool: &PgPool, token: Uuid) -> Result<Option<Option<BenchmarkRun>>> {
    let mut tx = pool.begin().await?;
    // The transaction lock also makes concurrent workers observe the unique
    // running row before claiming another run. It is never held during analysis.
    let owns: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(crate::advisory_locks::BENCHMARK_CLAIM)
        .fetch_one(&mut *tx)
        .await?;
    if !owns {
        return Ok(None);
    }
    sqlx::query("UPDATE benchmark_runs SET status='failed',finished_at=now(),error='Benchmark worker lease expired; start a new measurement',worker_token=NULL,lease_until=NULL WHERE status='running' AND (lease_until IS NULL OR lease_until<=now())")
        .execute(&mut *tx).await?;
    let run: Option<BenchmarkRun> = sqlx::query_as("UPDATE benchmark_runs SET status='running',worker_token=$1,lease_until=statement_timestamp()+make_interval(secs=>$2) WHERE id=(SELECT id FROM benchmark_runs WHERE status='queued' AND NOT EXISTS(SELECT 1 FROM benchmark_runs WHERE status='running') ORDER BY created_at,queue_no FOR UPDATE SKIP LOCKED LIMIT 1) RETURNING *")
        .bind(token).bind(LEASE.as_secs_f64()).fetch_optional(&mut *tx).await?;
    tx.commit().await?;
    Ok(Some(run))
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn finish(pool: &PgPool, id: Uuid, token: Uuid, result: Result<f64>) -> Result<()> {
    // Serialize with cancellation and wait out any row lock before checking
    // the database clock. A delayed worker must never publish a stale result.
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT id FROM benchmark_runs WHERE id=$1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    match result {
        Ok(elapsed) => {
            sqlx::query("UPDATE benchmark_runs SET status='completed',finished_at=clock_timestamp(),total_elapsed_ms=$3,average_move_ms=CASE WHEN play_reference IS NULL THEN $3/analyzed_moves END,average_turn_ms=CASE WHEN play_reference IS NOT NULL THEN $3/completed_turns END,worker_token=NULL,lease_until=NULL WHERE id=$1 AND worker_token=$2 AND status='running' AND lease_until>clock_timestamp()")
                .bind(id).bind(token).bind(elapsed).execute(&mut *tx).await?;
        }
        Err(error) => {
            sqlx::query("UPDATE benchmark_runs SET status='failed',finished_at=clock_timestamp(),error=$3,worker_token=NULL,lease_until=NULL WHERE id=$1 AND worker_token=$2 AND status='running' AND lease_until>clock_timestamp()")
                .bind(id).bind(token).bind(format!("{error:#}")).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Record `progress` on the run the worker holds; whether it still held it.
async fn record(store: JobStore<'_>, id: Uuid, token: Uuid, progress: Progress) -> Result<bool> {
    match store {
        JobStore::Library(library) => return sqlite::record(library, id, token, progress).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => {
            const HELD: &str =
                "WHERE id=$1 AND worker_token=$2 AND status='running' AND lease_until>now()";
            let updated = match progress {
                Progress::Startup(elapsed) => {
                    sqlx::query(&format!(
                        "UPDATE benchmark_runs SET startup_elapsed_ms=$3 {HELD}"
                    ))
                    .bind(id)
                    .bind(token)
                    .bind(elapsed)
                    .execute(pool)
                    .await?
                }
                Progress::Started => {
                    sqlx::query(&format!(
                        "UPDATE benchmark_runs SET started_at=now() {HELD}"
                    ))
                    .bind(id)
                    .bind(token)
                    .execute(pool)
                    .await?
                }
                Progress::Games { games, moves } => {
                    sqlx::query(&format!(
                        "UPDATE benchmark_runs SET completed_games=$3,analyzed_moves=$4 {HELD}"
                    ))
                    .bind(id)
                    .bind(token)
                    .bind(games)
                    .bind(moves)
                    .execute(pool)
                    .await?
                }
                Progress::Turns(turns) => {
                    sqlx::query(&format!(
                        "UPDATE benchmark_runs SET completed_turns=$3 {HELD}"
                    ))
                    .bind(id)
                    .bind(token)
                    .bind(turns)
                    .execute(pool)
                    .await?
                }
            };
            Ok(updated.rows_affected() == 1)
        }
    }
}

pub(super) async fn mark_started(store: JobStore<'_>, id: Uuid, token: Uuid) -> Result<()> {
    let started = record(store, id, token, Progress::Started).await?;
    ensure!(started, "Benchmark cancelled");
    Ok(())
}

/// The turns a play measurement timed, fenced by the lease.
pub(super) async fn record_turns(
    store: JobStore<'_>,
    id: Uuid,
    token: Uuid,
    turns: i32,
) -> Result<()> {
    let updated = record(store, id, token, Progress::Turns(turns)).await?;
    ensure!(updated, "Benchmark cancelled");
    Ok(())
}

async fn measure(state: &AppState, run: &BenchmarkRun, token: Uuid) -> Result<f64> {
    let store = JobStore::of(state);
    if run.play_reference.is_some() {
        return super::play_latency::measure(state, run, token).await;
    }
    let reference = run
        .reference
        .as_ref()
        .context("Missing analysis reference")?;
    let protocol = run.protocol.as_ref().context("Missing analysis protocol")?;
    let source = match store {
        JobStore::Library(library) => {
            let id = run.id;
            library
                .read(move |db| sqlite::reference_sgf(db, id))
                .await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => {
            sqlx::query_scalar("SELECT reference_sgf FROM benchmark_runs WHERE id=$1")
                .bind(run.id)
                .fetch_one(pool)
                .await?
        }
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
    store: JobStore<'_>,
    id: Uuid,
) -> Result<Option<serde_json::Value>> {
    match store {
        JobStore::Library(library) => library.read(move |db| sqlite::saved_snapshot(db, id)).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => Ok(sqlx::query_scalar(
            "SELECT engine_snapshot FROM benchmark_runs WHERE id=$1",
        )
        .bind(id)
        .fetch_one(pool)
        .await?),
    }
}
pub(super) async fn saved_engine(
    store: JobStore<'_>,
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
    store: JobStore<'_>,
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

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn watch_retries_pool_timeouts_then_renews_and_stops_on_token_loss(pool: PgPool) {
        let worker = single_connection(&pool, Duration::from_millis(200)).await;
        let held = worker.acquire().await.unwrap();
        let (id, token) = running(&pool, LEASE).await;
        let watch = worker_lease::watch(Owner::Benchmark, &worker, id, token, Instant::now());
        tokio::pin!(watch);
        let original: chrono::DateTime<chrono::Utc> =
            sqlx::query_scalar("SELECT lease_until FROM benchmark_runs WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        let scenario = async {
            // The first 500 ms poll exhausts the worker pool's 200 ms timeout.
            tokio::time::sleep(Duration::from_millis(900)).await;
            drop(held);
            loop {
                let renewed: bool =
                    sqlx::query_scalar("SELECT lease_until>$2 FROM benchmark_runs WHERE id=$1")
                        .bind(id)
                        .bind(original)
                        .fetch_one(&pool)
                        .await
                        .unwrap();
                if renewed {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            result = &mut watch => panic!("watch stopped before a successful renewal: {result:?}"),
            result = tokio::time::timeout(Duration::from_secs(5), scenario) => result.unwrap(),
        }
        sqlx::query("UPDATE benchmark_runs SET worker_token=$2 WHERE id=$1")
            .bind(id)
            .bind(Uuid::new_v4())
            .execute(&pool)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), watch)
            .await
            .unwrap()
            .unwrap();

        // Even if measurement finishes before the watcher notices reassignment,
        // neither success nor failure belongs to the old worker.
        finish(&pool, id, token, Ok(100.0)).await.unwrap();
        finish(&pool, id, token, Err(anyhow::anyhow!("stale failure")))
            .await
            .unwrap();
        assert_still_running(&pool, id).await;
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn watch_stops_at_expiry_even_while_waiting_for_a_connection(pool: PgPool) {
        let worker = single_connection(&pool, Duration::from_secs(10)).await;
        let held = worker.acquire().await.unwrap();
        let remaining = Duration::from_millis(800);
        let (id, token) = running(&pool, remaining).await;
        let renewed = Instant::now() - (LEASE - remaining);
        tokio::time::timeout(
            Duration::from_secs(3),
            worker_lease::watch(Owner::Benchmark, &worker, id, token, renewed),
        )
        .await
        .expect("waiting for a connection must not outlive the lease")
        .unwrap();
        assert!(renewed.elapsed() >= LEASE);
        drop(held);
        finish(&pool, id, token, Ok(100.0)).await.unwrap();
        finish(&pool, id, token, Err(anyhow::anyhow!("stale failure")))
            .await
            .unwrap();
        assert_still_running(&pool, id).await;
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

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn startup_recovery_leaves_another_backends_live_run_alone(pool: PgPool) {
        // Only one run can be running at a time; age the same row step by step.
        let (id, _) = running(&pool, LEASE).await;
        recover_interrupted(&pool).await.unwrap();
        assert_still_running(&pool, id).await;

        for lease in ["now()", "NULL"] {
            sqlx::query(&format!(
                "UPDATE benchmark_runs SET status='running',finished_at=NULL,error=NULL,lease_until={lease} WHERE id=$1"
            ))
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
            recover_interrupted(&pool).await.unwrap();
            assert_eq!(
                status_and_error(&pool, id).await,
                ("failed".into(), Some(INTERRUPTED.into())),
                "lease_until={lease}"
            );
        }
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn release_fails_only_the_stopping_workers_run(pool: PgPool) {
        let (id, token) = running(&pool, LEASE).await;
        assert_eq!(release(&pool, Uuid::new_v4()).await.unwrap(), None);
        assert_still_running(&pool, id).await;

        assert_eq!(release(&pool, token).await.unwrap(), Some(id));
        assert_eq!(
            status_and_error(&pool, id).await,
            ("failed".into(), Some(INTERRUPTED.into()))
        );
        assert_eq!(release(&pool, token).await.unwrap(), None);
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn renewal_and_finalization_behind_a_row_lock_recheck_expiry(pool: PgPool) {
        let (id, token) = running(&pool, Duration::from_secs(1)).await;
        let mut blocker = pool.begin().await.unwrap();
        sqlx::query("SELECT id FROM benchmark_runs WHERE id=$1 FOR UPDATE")
            .bind(id)
            .execute(&mut *blocker)
            .await
            .unwrap();
        // Both statements reach PostgreSQL with a live lease but wait on the
        // same row until after the database deadline.
        let (finished, watched, ()) = tokio::join!(
            finish(&pool, id, token, Ok(100.0)),
            tokio::time::timeout(
                Duration::from_secs(4),
                worker_lease::watch(
                    Owner::Benchmark,
                    &pool,
                    id,
                    token,
                    Instant::now() - Duration::from_secs(1)
                ),
            ),
            async {
                tokio::time::sleep(Duration::from_millis(1100)).await;
                blocker.commit().await.unwrap();
            },
        );
        finished.unwrap();
        watched.expect("renewal revived an expired lease").unwrap();
        assert_still_running(&pool, id).await;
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
