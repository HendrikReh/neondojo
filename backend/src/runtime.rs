//! Start and stop a NeonDojo runtime (headless core or HTTP server) without
//! installing process-wide handlers.

use crate::{
    api, database_pool, engine::Engine, facade::BackendFacade, match_assessment::AssessmentProvider,
};
use anyhow::{Context, Result};
use sqlx::postgres::PgConnectOptions;
use std::{future::Future, net::SocketAddr, path::PathBuf, pin::Pin};
use tokio::{
    net::TcpListener,
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;

/// Where a core runtime keeps the library.
pub enum Storage {
    /// The PostgreSQL database every area still runs on.
    Postgres(Box<PgConnectOptions>),
    /// A SQLite library file. Only the areas already ported work on it.
    Library(PathBuf),
    /// A library selected through the file picker. Never initialize a replacement.
    ExistingLibrary(PathBuf),
}

/// Configuration for the transport-agnostic NeonDojo core runtime (storage,
/// migrations, backfills, engines, and background workers).
pub struct CoreConfig {
    pub storage: Storage,
    pub gnubg_binary: String,
    /// Explicit host-local provider loaded from the desktop credential store.
    pub desktop_provider: Option<AssessmentProvider>,
    /// Ordered dotenv sources (highest priority first) for desktop assessment settings.
    pub assessment_dotenv_paths: Vec<PathBuf>,
    /// Optional AnkiConnect API key resolved from env or dotenv.
    pub anki_connect_key: Option<String>,
    /// Optional Python interpreter path for rendering imported Anki packages.
    pub anki_python: Option<PathBuf>,
    max_connections: u32,
    check_sqlite_version: bool,
}

impl CoreConfig {
    pub fn new(database: PgConnectOptions) -> Self {
        Self::on(Storage::Postgres(Box::new(database)))
    }

    /// A runtime on the SQLite library at `path`. The file is created when it
    /// does not exist and belongs to this process until shutdown.
    pub fn on_library(path: PathBuf) -> Self {
        Self::on(Storage::Library(path))
    }

    pub fn on_existing_library(path: PathBuf) -> Self {
        Self::on(Storage::ExistingLibrary(path))
    }

    /// Exercise library behavior in tests linked to Cargo's older bundled SQLite.
    #[doc(hidden)]
    pub fn allow_test_sqlite(mut self) -> Self {
        self.check_sqlite_version = false;
        self
    }

    fn on(storage: Storage) -> Self {
        Self {
            storage,
            check_sqlite_version: true,
            gnubg_binary: "gnubg".into(),
            desktop_provider: None,
            assessment_dotenv_paths: Vec::new(),
            anki_connect_key: None,
            anki_python: None,
            max_connections: database_pool::DEFAULT_MAX_CONNECTIONS,
        }
    }

    pub fn with_max_connections(mut self, configured: &str) -> Result<Self> {
        self.max_connections = database_pool::max_connections(Some(configured))?;
        Ok(self)
    }
}

/// Owns the initialized [`api::AppState`] and all five background workers
/// without binding an HTTP socket. Dropping it requests shutdown; call
/// [`Self::shutdown`] to drain workers, engine sidecars, and the store cleanly.
/// A SQLite library stays locked for other processes until that has finished.
pub struct CoreRuntime {
    state: api::AppState,
    stop: CancellationToken,
    task: JoinHandle<Result<()>>,
}

impl CoreRuntime {
    pub fn start(
        config: CoreConfig,
    ) -> Pin<Box<dyn Future<Output = Result<Self>> + Send + 'static>> {
        Box::pin(async move {
            let state = init_state(config).await?;
            let stop = state.shutdown.clone();
            let workers = spawn_workers(&state, &stop);
            let task = tokio::spawn(supervise_core(state.clone(), workers));
            Ok(Self { state, stop, task })
        })
    }

    pub fn state(&self) -> &api::AppState {
        &self.state
    }

    pub fn facade(&self) -> BackendFacade {
        BackendFacade::new(self.state.clone())
    }

    pub fn shutdown_token(&self) -> CancellationToken {
        self.stop.clone()
    }

    pub async fn shutdown(mut self) -> Result<()> {
        self.stop.cancel();
        (&mut self.task).await?
    }
}

impl Drop for CoreRuntime {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

pub struct RuntimeConfig {
    pub database: PgConnectOptions,
    pub bind: String,
    pub gnubg_binary: String,
    max_connections: u32,
}

impl RuntimeConfig {
    pub fn new(database: PgConnectOptions) -> Self {
        Self {
            database,
            bind: "127.0.0.1:8787".into(),
            gnubg_binary: "gnubg".into(),
            max_connections: database_pool::DEFAULT_MAX_CONNECTIONS,
        }
    }

    pub fn with_max_connections(mut self, configured: &str) -> Result<Self> {
        self.max_connections = database_pool::max_connections(Some(configured))?;
        Ok(self)
    }

    fn into_core_and_http(self) -> (CoreConfig, String) {
        let core = CoreConfig {
            storage: Storage::Postgres(Box::new(self.database)),
            check_sqlite_version: true,
            gnubg_binary: self.gnubg_binary,
            desktop_provider: None,
            assessment_dotenv_paths: Vec::new(),
            anki_connect_key: None,
            anki_python: None,
            max_connections: self.max_connections,
        };
        (core, self.bind)
    }
}

/// Owns the listener and workers. Dropping it requests shutdown. Use
/// [Self::shutdown] to also wait for active requests and workers to drain.
pub struct RunningServer {
    address: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<Result<()>>,
}

impl RunningServer {
    pub fn local_addr(&self) -> SocketAddr {
        self.address
    }

    pub async fn shutdown(self) -> Result<()> {
        self.stop.cancel();
        self.run_until(std::future::pending::<()>()).await
    }

    /// Wait for the runtime to exit or for the caller to request shutdown.
    pub async fn run_until(mut self, signal: impl Future<Output = ()>) -> Result<()> {
        tokio::select! {
            result = &mut self.task => result?,
            () = signal => {
                self.stop.cancel();
                (&mut self.task).await?
            }
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// The storage a runtime starts on, opened and brought up to date.
enum Opened {
    Postgres(sqlx::PgPool),
    Library(crate::library::Library),
}

async fn open_storage(
    storage: Storage,
    max_connections: u32,
    check_sqlite_version: bool,
) -> Result<Opened> {
    let existing_only = matches!(storage, Storage::ExistingLibrary(_));
    match storage {
        Storage::Postgres(database) => {
            let pool = database_pool::options()
                .max_connections(max_connections)
                .acquire_timeout(database_pool::ACQUIRE_TIMEOUT)
                .connect_with(*database)
                .await?;
            crate::schema_migrations::run(&pool).await?;
            crate::benchmarks::recover_interrupted(&pool).await?;
            crate::jobs::recover_expired(&pool).await?;
            Ok(Opened::Postgres(pool))
        }
        // Recovery of interrupted work moves here with the areas that own it.
        Storage::Library(path) | Storage::ExistingLibrary(path) => {
            if check_sqlite_version {
                crate::sqlite_store::ensure_supported_sqlite()?;
            }
            let library = if existing_only {
                crate::library::Library::open_existing(path).await?
            } else {
                crate::library::Library::open(path).await?
            };
            // This process owns the library and its worker has not started,
            // so every running job was interrupted: resume it now instead of
            // after its lease.
            crate::jobs::sqlite::recover_interrupted(library.store()).await?;
            crate::benchmarks::sqlite::recover_interrupted(library.store()).await?;
            crate::engine_matches::recover_interrupted(library.store()).await?;
            Ok(Opened::Library(library))
        }
    }
}

async fn init_state(config: CoreConfig) -> Result<api::AppState> {
    let storage = open_storage(
        config.storage,
        config.max_connections,
        config.check_sqlite_version,
    )
    .await?;
    let engine = Engine::new(config.gnubg_binary);
    match engine.version().await {
        Ok(version) => tracing::info!(%version, "Local engine ready"),
        Err(error) => {
            tracing::warn!(%error, "GNUbg unavailable; analysis jobs will fail until configured")
        }
    }
    let mut dotenv_layers = Vec::with_capacity(config.assessment_dotenv_paths.len());
    for path in config.assessment_dotenv_paths {
        match tokio::fs::read(&path).await {
            Ok(bytes) => dotenv_layers.push(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "Could not read assessment dotenv file"
                );
            }
        }
    }
    let provider = AssessmentProvider::from_env_layers(&dotenv_layers);
    let anki_python = config.anki_python.map(PathBuf::into_os_string);
    let state = match storage {
        Opened::Postgres(pool) => api::AppState::new_with_config(
            pool,
            engine,
            provider,
            config.anki_connect_key,
            anki_python,
        ),
        Opened::Library(library) => {
            let state = api::AppState::on_library(
                library.clone(),
                engine,
                provider,
                config.anki_connect_key,
                anki_python,
            )
            .await;
            match state {
                Ok(state) => state,
                Err(error) => {
                    // Without a state nothing else releases the library. The
                    // caller needs the reason the start failed, not the close.
                    if let Err(close) = library.close().await {
                        tracing::error!(error = ?close, "Closing the library after a failed start");
                    }
                    return Err(error);
                }
            }
        }
    };
    state.set_desktop_assessment_provider(config.desktop_provider);
    Ok(state)
}

fn spawn_workers(state: &api::AppState, stop: &CancellationToken) -> JoinSet<()> {
    let mut workers = JoinSet::new();
    // The analysis job, AI assessment and automatic Anki sync workers run on
    // both stores. Every other worker reads its queue from PostgreSQL and
    // starts on a library once its area has moved there. A library needs no
    // browse-index worker: its reads build review hit sets, catalogs and the
    // recurring-mistake index.
    workers.spawn(crate::jobs::worker(state.clone(), stop.clone()));
    workers.spawn(crate::match_assessment::worker(state.clone()));
    workers.spawn(crate::learning::anki_sync_worker(state.clone()));
    if state.library().is_some() {
        return workers;
    }
    workers.spawn(crate::browse_indexes::worker(state.clone()));
    workers.spawn(crate::engine_matches::worker(state.clone()));
    workers
}

async fn drain_runtime(
    state: &api::AppState,
    mut workers: JoinSet<()>,
    mut result: Result<()>,
) -> Result<()> {
    state.shutdown.cancel();
    while let Some(worker) = workers.join_next().await {
        result = result.and(worker.context("NeonDojo worker failed"));
    }
    state.background_tasks.close();
    state.background_tasks.wait().await;
    crate::engines::shutdown_workers().await;
    state.pool.close().await;
    result.and(state.close_library().await.context("Close the library"))
}

async fn supervise_core(state: api::AppState, mut workers: JoinSet<()>) -> Result<()> {
    let stop = state.shutdown.clone();
    let result = if workers.is_empty() {
        stop.cancelled().await;
        Ok(())
    } else {
        tokio::select! {
            () = stop.cancelled() => Ok(()),
            worker = workers.join_next() => match worker {
                Some(Err(error)) => Err(error).context("NeonDojo worker failed"),
                _ if stop.is_cancelled() => Ok(()),
                _ => Err(anyhow::anyhow!("NeonDojo worker exited before shutdown")),
            },
        }
    };
    drain_runtime(&state, workers, result).await
}

pub async fn start(config: RuntimeConfig) -> Result<RunningServer> {
    let (core_config, bind) = config.into_core_and_http();
    let listener = TcpListener::bind(&bind)
        .await
        .with_context(|| format!("Bind NeonDojo to {bind}"))?;
    let address = listener.local_addr()?;
    let state = init_state(core_config).await?;
    let stop = state.shutdown.clone();
    let task = tokio::spawn(serve(listener, state));
    Ok(RunningServer {
        address,
        stop,
        task,
    })
}

async fn serve(listener: TcpListener, state: api::AppState) -> Result<()> {
    let stop = state.shutdown.clone();
    let mut workers = spawn_workers(&state, &stop);
    let app = api::router(state.clone());
    let server = axum::serve(listener, app).with_graceful_shutdown(stop.clone().cancelled_owned());
    let mut server = std::pin::pin!(std::future::IntoFuture::into_future(server));
    let result = tokio::select! {
        result = &mut server => result.context("Serve NeonDojo"),
        worker = workers.join_next() => {
            let result = match worker {
                Some(Err(error)) => Err(error).context("NeonDojo worker failed"),
                _ if stop.is_cancelled() => Ok(()),
                _ => Err(anyhow::anyhow!("NeonDojo worker exited before shutdown")),
            };
            stop.cancel();
            result.and(server.await.context("Serve NeonDojo"))
        }
    };
    drain_runtime(&state, workers, result).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[sqlx::test(migrations = false)]
    async fn core_runtime_starts_and_stops_twice_without_http(pool: sqlx::PgPool) {
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            let mut config = CoreConfig::new((*pool.connect_options()).clone());
            config.gnubg_binary = dir.path().join("missing-gnubg").display().to_string();
            let runtime = CoreRuntime::start(config).await.unwrap();
            let health = runtime.facade().health().await.unwrap();
            assert!(health.database);
            assert!(health.gnubg.is_none());

            tokio::time::timeout(std::time::Duration::from_secs(5), runtime.shutdown())
                .await
                .expect("all background workers should stop")
                .unwrap();
        }
    }

    #[tokio::test]
    async fn core_runtime_starts_and_stops_twice_on_a_library() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library.sqlite3");
        let config = || {
            let mut config = CoreConfig::on_library(library.clone()).allow_test_sqlite();
            config.gnubg_binary = dir.path().join("missing-gnubg").display().to_string();
            config
        };
        for _ in 0..2 {
            let runtime = CoreRuntime::start(config()).await.unwrap();
            let facade = runtime.facade();
            let health = facade.health().await.unwrap();
            assert!(health.database);
            assert!(health.gnubg.is_none());
            // The settings area runs on the library.
            let settings = facade.get_settings().await.unwrap();
            assert_eq!(settings.gnubg_path, config().gnubg_binary);
            // So do the analysis jobs, with their worker.
            let job = facade.get_job(uuid::Uuid::nil()).await.unwrap_err();
            assert_eq!(job.kind, crate::domain_error::ErrorKind::NotFound);
            // So do the benchmarks.
            let history = facade.list_benchmarks().await.unwrap();
            assert!(history.runs.is_empty() && !history.active);
            // So do the engine duels.
            let duels = facade.list_engine_matches(None).await.unwrap();
            assert!(duels.runs.is_empty() && duels.next_cursor.is_none());
            // Every facade area has moved there. The PostgreSQL store stays
            // closed until cutover, and a call that still reached it would
            // say so.
            let unported: crate::domain_error::DomainError = anyhow::Error::from(
                sqlx::query("select 1")
                    .execute(&runtime.state.pool)
                    .await
                    .unwrap_err(),
            )
            .into();
            assert_eq!(
                unported.kind,
                crate::domain_error::ErrorKind::ServiceUnavailable
            );
            assert_eq!(unported.body.error, api::STORE_CLOSED);

            // While it runs, the library belongs to this runtime.
            let second = CoreRuntime::start(config()).await.err().unwrap();
            assert!(second.to_string().contains("already open"), "{second:#}");

            tokio::time::timeout(std::time::Duration::from_secs(5), runtime.shutdown())
                .await
                .expect("the library should close")
                .unwrap();
            let closed = facade.get_settings().await.unwrap_err();
            assert_eq!(closed.kind, crate::domain_error::ErrorKind::Internal);
        }
    }

    /// The worker of a runtime on a library claims a submitted rollout and
    /// runs it to the end with NeonGammon (native).
    #[tokio::test]
    async fn a_library_worker_runs_a_rollout() {
        use crate::position_rollouts::{CreateRolloutRequest, RolloutSubject};
        // The rollout runs on the process-wide NeonGammon worker.
        let workers = crate::engines::hold_workers().await;
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library.sqlite3");
        let mut config = CoreConfig::on_library(library.clone()).allow_test_sqlite();
        config.gnubg_binary = dir.path().join("missing-gnubg").display().to_string();
        let runtime = CoreRuntime::start(config).await.unwrap();
        let facade = runtime.facade();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/analysis-game1.sgf");
        let imported = facade.import_match_path(&source, None).await.unwrap();
        // The pre-roll cube decision before the third checker play.
        let move_id: uuid::Uuid = rusqlite::Connection::open(&library)
            .unwrap()
            .query_row(
                "SELECT id FROM match_moves WHERE match_uuid = ?1 AND kind = 'checker'
                 ORDER BY game_no, move_no LIMIT 1 OFFSET 2",
                [crate::sqlite_store::codec::Id(imported.r#match.id)],
                |row| row.get::<_, crate::sqlite_store::codec::Id>(0),
            )
            .unwrap()
            .0;
        let job = facade
            .create_rollout(CreateRolloutRequest {
                position_id: None,
                move_id: Some(move_id),
                subject: RolloutSubject::Cube,
                boards: Vec::new(),
                decision_plies: None,
                trials: 36,
                truncation_plies: Some(2),
                seed: 7,
                engine: None,
                cubeful: None,
            })
            .await
            .unwrap();
        let finished = tokio::time::timeout(std::time::Duration::from_secs(120), async {
            loop {
                let job = facade.get_job(job.id).await.unwrap();
                if !matches!(job.status.as_str(), "queued" | "running") {
                    return job;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the worker should finish the rollout");
        assert_eq!(finished.status, "completed", "{:?}", finished.error);
        assert_eq!(finished.progress, 100);
        let lines = finished.result.unwrap()["lines"].as_array().unwrap().len();
        assert!(
            lines >= 3,
            "a cube rollout has its decision lines, found {lines}"
        );
        runtime.shutdown().await.unwrap();
        workers.release().await;
    }

    /// The worker of a runtime on a library runs a submitted benchmark with
    /// NeonGammon (native). A benchmark keeps its priority over analysis
    /// jobs: with a run and a job queued when the runtime starts, the job
    /// starts only once the run has finished.
    #[tokio::test]
    async fn a_library_worker_runs_a_benchmark_before_analysis_jobs() {
        use crate::sqlite_store::codec::{Id, Micros};
        // The benchmark runs on the process-wide NeonGammon worker.
        let workers = crate::engines::hold_workers().await;
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library.sqlite3");
        let config = || {
            let mut config = CoreConfig::on_library(library.clone()).allow_test_sqlite();
            config.gnubg_binary = dir.path().join("missing-gnubg").display().to_string();
            config
        };
        let finished = async |facade: &BackendFacade, id: uuid::Uuid| {
            tokio::time::timeout(std::time::Duration::from_secs(300), async {
                loop {
                    let history = facade.list_benchmarks().await.unwrap();
                    let run = history.runs.into_iter().find(|run| run.id == id).unwrap();
                    if !matches!(run.status.as_str(), "queued" | "running") {
                        return run;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            })
            .await
            .expect("the worker should finish the benchmark")
        };

        let runtime = CoreRuntime::start(config()).await.unwrap();
        let facade = runtime.facade();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/analysis-game1.sgf");
        facade.import_match_path(&source, None).await.unwrap();
        let queued = facade
            .start_benchmark(crate::benchmarks::BenchmarkRequest {
                engine_id: "neongammon".into(),
                plies: vec![1],
            })
            .await
            .unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].status, "queued");
        let run = finished(&facade, queued[0].id).await;
        assert_eq!(run.status, "completed", "{:?}", run.error);
        assert_eq!((run.completed_games, run.analyzed_moves), (10, 460));
        let total = run.total_elapsed_ms.unwrap();
        assert!((run.average_move_ms.unwrap() - total / 460.0).abs() < 1e-9);
        assert!(!facade.benchmark_status().await.unwrap().active);
        runtime.shutdown().await.unwrap();

        // Queue another run of the same installation and a NeonGammon
        // position analysis while no worker runs.
        let snapshot = run.engine_snapshot.clone().unwrap().engine;
        let (again, measured) = (uuid::Uuid::new_v4(), run.id);
        let opened = crate::library::Library::open(library.clone())
            .await
            .unwrap();
        opened
            .store()
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "UPDATE counters SET value = value + 1
                     WHERE name = 'benchmark_runs.queue_no'",
                    [],
                )?;
                tx.execute(
                    "INSERT INTO benchmark_runs (id, queue_no, created_at, machine, engine_id,
                         engine_name, engine_version, engine_path, plies, reference, protocol,
                         reference_sgf, engine_snapshot)
                     SELECT ?1, (SELECT value FROM counters WHERE name = 'benchmark_runs.queue_no'),
                         ?3, machine, engine_id, engine_name, engine_version, engine_path, plies,
                         reference, protocol, reference_sgf, engine_snapshot
                     FROM benchmark_runs WHERE id = ?2",
                    rusqlite::params![Id(again), Id(measured), Micros(tx.now())],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let position: uuid::Uuid = opened
            .store()
            .read(|db| -> anyhow::Result<_> {
                Ok(db
                    .query_row(
                        "SELECT id FROM positions ORDER BY ordinal LIMIT 1 OFFSET 2",
                        [],
                        |row| row.get::<_, Id>(0),
                    )?
                    .0)
            })
            .await
            .unwrap();
        let job = crate::jobs::sqlite::create_position_job(
            opened.store(),
            position,
            "analysis",
            1,
            snapshot,
        )
        .await
        .unwrap();
        opened.close().await.unwrap();

        let runtime = CoreRuntime::start(config()).await.unwrap();
        let facade = runtime.facade();
        let run = finished(&facade, again).await;
        assert_eq!(run.status, "completed", "{:?}", run.error);
        let analysed = tokio::time::timeout(std::time::Duration::from_secs(120), async {
            loop {
                let job = facade.get_job(job.id).await.unwrap();
                if !matches!(job.status.as_str(), "queued" | "running") {
                    return job;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the worker should run the analysis after the benchmark");
        assert_eq!(analysed.status, "completed", "{:?}", analysed.error);
        let db = rusqlite::Connection::open(&library).unwrap();
        let started: Micros = db
            .query_row(
                "SELECT created_at FROM job_events WHERE job_id = ?1 AND event = 'running'",
                [Id(job.id)],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            started.0 >= run.finished_at.unwrap(),
            "the analysis started at {} before the benchmark finished at {:?}",
            started.0,
            run.finished_at
        );
        runtime.shutdown().await.unwrap();
        workers.release().await;
    }

    /// Jobs left running by a process that ended without releasing them are
    /// recovered when the library opens again, before their lease runs out.
    /// The worker may claim a requeued job at once, so the test reads the
    /// requeued one from the event its recovery wrote.
    #[tokio::test]
    async fn a_library_recovers_interrupted_jobs_when_it_opens() {
        use crate::sqlite_store::codec::{Id, Micros};
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library.sqlite3");
        let config = || {
            let mut config = CoreConfig::on_library(library.clone()).allow_test_sqlite();
            config.gnubg_binary = dir.path().join("missing-gnubg").display().to_string();
            config
        };
        let runtime = CoreRuntime::start(config()).await.unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/analysis-game1.sgf");
        let imported = runtime
            .facade()
            .import_match_path(&source, None)
            .await
            .unwrap();
        runtime.shutdown().await.unwrap();

        // Two rollouts whose leases hold for another day: one on its first
        // attempt, one on its third. Active rollouts need distinct engines.
        let (retried, exhausted) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let now = chrono::Utc::now();
        let db = rusqlite::Connection::open(&library).unwrap();
        (crate::library::SCHEMA.functions)(&db).unwrap();
        let snapshot =
            serde_json::to_string(&crate::settings::EngineSnapshot::gnubg("gnubg")).unwrap();
        for (id, engine, attempts) in [(retried, "retried", 1), (exhausted, "exhausted", 3)] {
            db.execute(
                "INSERT INTO jobs (id, match_uuid, kind, plies, status, progress, attempts,
                     lease_token, lease_until, source_revision, engine_config, engine_snapshot,
                     created_at, updated_at)
                 VALUES (?1, ?2, 'rollout', 1, 'running', 40, ?3, ?4, ?5, 0, ?6, ?7, ?8, ?8)",
                rusqlite::params![
                    Id(id),
                    Id(imported.r#match.id),
                    attempts,
                    Id(uuid::Uuid::new_v4()),
                    Micros(now + chrono::Duration::days(1)),
                    engine,
                    &snapshot,
                    Micros(now),
                ],
            )
            .unwrap();
        }
        // A benchmark measuring with a lease that holds for another day.
        let measuring = uuid::Uuid::new_v4();
        db.execute(
            "INSERT INTO benchmark_runs (id, queue_no, status, created_at, started_at,
                 worker_token, lease_until, machine, engine_id, engine_name, engine_version,
                 engine_path, plies, reference, protocol, reference_sgf, completed_games,
                 analyzed_moves)
             VALUES (?1, 1, 'running', ?2, ?2, ?3, ?4, ?5, 'gnubg', 'GNUbg', 'test',
                 'unused', 1, ?6, ?7, '', 4, 180)",
            rusqlite::params![
                Id(measuring),
                Micros(now),
                Id(uuid::Uuid::new_v4()),
                Micros(now + chrono::Duration::days(1)),
                serde_json::json!({
                    "id": uuid::Uuid::new_v4(), "name": "Test machine", "os": "macos",
                    "architecture": "aarch64",
                })
                .to_string(),
                crate::sqlite_store::codec::Json(crate::benchmarks::reference()),
                crate::sqlite_store::codec::Json(crate::benchmarks::reference().protocol),
            ],
        )
        .unwrap();
        drop(db);

        let runtime = CoreRuntime::start(config()).await.unwrap();
        let facade = runtime.facade();
        let db = rusqlite::Connection::open(&library).unwrap();
        // A rollout without saved lines restarts its progress, as on PostgreSQL.
        let (event, data): (String, String) = db
            .query_row(
                "SELECT event, data FROM job_events WHERE job_id = ?1 ORDER BY id LIMIT 1",
                [Id(retried)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let data: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!(
            (event.as_str(), &data["status"], &data["progress"]),
            (
                "queued",
                &serde_json::json!("queued"),
                &serde_json::json!(0)
            )
        );
        let job = facade.get_job(exhausted).await.unwrap();
        assert_eq!(job.status, "failed");
        assert_eq!(
            job.error.as_deref(),
            Some("Worker lease expired after 3 attempts")
        );
        let leases: i64 = db
            .query_row(
                "SELECT count(*) FROM jobs
                 WHERE id = ?1 AND (lease_token IS NOT NULL OR lease_until IS NOT NULL)",
                [Id(exhausted)],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(leases, 0);
        // A timing run cannot resume partial times: it fails at once.
        let history = facade.list_benchmarks().await.unwrap();
        assert!(!history.active);
        let run = &history.runs[0];
        assert_eq!((run.id, run.status.as_str()), (measuring, "failed"));
        assert_eq!(
            run.error.as_deref(),
            Some("Benchmark interrupted by backend restart; start a new measurement")
        );
        assert!(run.finished_at.is_some() && run.total_elapsed_ms.is_none());
        let leases: i64 = db
            .query_row(
                "SELECT count(*) FROM benchmark_runs
                 WHERE worker_token IS NOT NULL OR lease_until IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(leases, 0);
        runtime.shutdown().await.unwrap();
    }

    #[sqlx::test(migrations = false)]
    async fn starts_and_stops_twice_against_the_same_store(pool: sqlx::PgPool) {
        let dir = tempfile::tempdir().unwrap();
        let mut bind = "127.0.0.1:0".to_owned();
        for _ in 0..2 {
            let mut config = RuntimeConfig::new((*pool.connect_options()).clone());
            config.bind = bind;
            config.gnubg_binary = dir.path().join("missing-gnubg").display().to_string();
            let server = start(config).await.unwrap();
            let address = server.local_addr();
            let mut connection = tokio::net::TcpStream::connect(address).await.unwrap();
            connection
                .write_all(
                    format!(
                        "GET /api/health HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            let mut response = String::new();
            connection.read_to_string(&mut response).await.unwrap();
            // GNUbg is missing, so health reports a degraded but reachable server.
            assert!(response.starts_with("HTTP/1.1 "), "{response}");
            assert!(response.contains(r#""database":true"#), "{response}");

            tokio::time::timeout(std::time::Duration::from_secs(5), server.shutdown())
                .await
                .expect("all background workers should stop")
                .unwrap();
            assert!(tokio::net::TcpStream::connect(address).await.is_err());
            bind = address.to_string();
        }
    }
}
