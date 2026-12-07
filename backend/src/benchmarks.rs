//! Reproducible engine timing; independent of the match library. Saved runs
//! are immutable snapshots that the user may delete once they are finished.
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
use crate::api::{ApiError, ApiResult, AppState};
use crate::domain_error::DomainError;
use crate::engine::{GnubgMoveFilter, resolve_binary_async};
use crate::engines::EngineId;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path};
use crate::sqlite_store::codec::Micros;
use anyhow::Context;
use axum::http::StatusCode;
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{
    Router,
    extract::State,
    routing::{delete, get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{FromRow, types::Json as SqlJson};
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

pub mod estimate;
mod machine;
mod play_latency;
mod runner;
pub(crate) mod sqlite;
use play_latency::PlayBenchmarkReference;
#[cfg(any(test, feature = "postgres-reference"))]
pub use runner::recover_interrupted;
pub use runner::run_one;
pub(crate) use runner::{release_in, run_with_token};
pub const REFERENCE_SGF: &str = include_str!("benchmarks/reference.sgf");
// Workload for the immutable wc2014-v1 protocol, verified against the bundled SGF.
const REFERENCE_CHECKER_COUNTS: [i32; 10] = [8, 11, 30, 9, 46, 76, 57, 83, 75, 65];
const REFERENCE_SHA256: &str = "d9d0336c686b0be4d69b4ac548c756bf6e2d41541739c258ba6a6cfdd5641b77";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct Machine {
    pub id: Uuid,
    pub name: String,
    pub os: String,
    pub architecture: String,
    pub cpu_model: Option<String>,
    pub logical_cpus: Option<i32>,
    pub memory_bytes: Option<i64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkProtocol {
    pub id: String,
    pub game_timeout_seconds: Option<i32>,
    pub cubeful: bool,
    pub deterministic: bool,
    pub noise: i32,
    pub luck_analysis: bool,
    pub process_strategy: String,
    pub timing_scope: String,
    pub move_filter: String,
}
fn protocol() -> BenchmarkProtocol {
    BenchmarkProtocol {
        id: "gnubg-match-v4-unlimited".into(),
        game_timeout_seconds: None,
        cubeful: true,
        deterministic: true,
        noise: 0,
        luck_analysis: false,
        process_strategy: "fresh-process-per-game".into(),
        timing_scope: "sum-of-full-game-pipeline-including-cube-startup-load-and-parse".into(),
        move_filter: "gnubg-startup-defaults".into(),
    }
}
fn reference_for(
    engine: &str,
    plies: i32,
    move_filter: Option<GnubgMoveFilter>,
) -> BenchmarkReference {
    let mut reference = reference();
    let value = &mut reference.protocol;
    match EngineId::parse(engine) {
        Some(EngineId::NeonGammonNative) => {
            value.id = format!("neongammon-match-v1-{plies}ply-4threads");
            value.process_strategy =
                "persistent-worker-batched-game-verified-at-both-boundaries".into();
            value.timing_scope = "cold-worker-startup-and-replay-once-plus-verified-games".into();
            value.move_filter = format!("all-cubeful-{plies}ply-candidates-played-board-included");
        }
        Some(EngineId::Gnubg) => {
            if let Some(GnubgMoveFilter::Top14) = move_filter
                && let Ok(native) = crate::engine::gnubg_plies(plies)
            {
                // Protocol ids name GNUbg's native filter level, so saved runs keep
                // their identity: NeonDojo 3-ply is gnubg-match-v4-2ply-top14.
                value.id = format!("gnubg-match-v4-{native}ply-top14");
                value.move_filter = format!("gnubg-{native}ply-top14");
            }
        }
        Some(EngineId::TachiAi) => {
            value.id = format!("tachiai-match-v1-{plies}ply-4threads");
            value.process_strategy = "in-process-evaluator-weights-loaded-before-timing".into();
            value.timing_scope = "sum-of-game-analyses".into();
            value.move_filter =
                "bgblitz-search-filter-plays-kept-at-final-depth-played-board-included".into();
        }
        Some(EngineId::PureTd) => {
            value.id = format!("puretd-match-v1-{plies}ply-4threads");
            value.process_strategy = "in-process-evaluator-weights-loaded-before-timing".into();
            value.timing_scope = "sum-of-game-analyses".into();
            value.move_filter =
                "puretd-analysis-filter-plays-kept-at-final-depth-played-board-included".into();
        }
        // Unsupported engine IDs keep the base protocol, which no run of theirs records.
        None => {}
    }
    reference
}
/// Whether a saved analysis protocol id is the one measured for this engine,
/// depth and move filter. Older GNUbg ids (v1–v3) timed a slower pinned-version
/// check inside every game and stay historical. Runs and estimates share this
/// rule so a newly supported depth never needs a list.
fn known_protocol_id(
    engine: &str,
    plies: i32,
    move_filter: Option<GnubgMoveFilter>,
    id: &str,
) -> bool {
    id == reference_for(engine, plies, move_filter).protocol.id
}
#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayBenchmarkRequest {
    pub engine_id: String,
    pub plies: i32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkReference {
    pub id: String,
    pub version: i32,
    pub name: String,
    pub sha256: String,
    pub match_length: i32,
    pub total_games: i32,
    pub total_moves: i32,
    pub protocol: BenchmarkProtocol,
}
pub fn reference() -> BenchmarkReference {
    BenchmarkReference {
        id: "wc2014-v1".into(),
        version: 1,
        name: "WC2014 – Yazawa / Mayfield".into(),
        sha256: REFERENCE_SHA256.into(),
        match_length: 11,
        total_games: REFERENCE_CHECKER_COUNTS.len() as i32,
        total_moves: REFERENCE_CHECKER_COUNTS.iter().sum(),
        protocol: protocol(),
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkEngines {
    pub engine: crate::settings::EngineSnapshot,
    pub rules_version: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkRun {
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json(nullable)))]
    pub engine_snapshot: Option<BenchmarkEngines>,
    pub id: Uuid,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json))]
    pub machine: Machine,
    pub engine_id: String,
    pub engine_name: String,
    pub engine_version: String,
    pub engine_path: String,
    pub plies: i32,
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json(nullable)))]
    pub reference: Option<BenchmarkReference>,
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json(nullable)))]
    pub protocol: Option<BenchmarkProtocol>,
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json(nullable)))]
    pub play_reference: Option<PlayBenchmarkReference>,
    /// Cold NeonGammon worker initialization, outside the warm pipeline timer.
    pub startup_elapsed_ms: Option<f64>,
    pub total_elapsed_ms: Option<f64>,
    pub average_move_ms: Option<f64>,
    pub average_turn_ms: Option<f64>,
    pub completed_games: i32,
    pub analyzed_moves: i32,
    pub completed_turns: i32,
    pub error: Option<String>,
}
#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkRequest {
    pub engine_id: String,
    pub plies: Vec<i32>,
}
#[derive(Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkStatus {
    pub active: bool,
}
#[derive(Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BenchmarkHistory {
    pub runs: Vec<BenchmarkRun>,
    pub active: bool,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .merge(estimate::routes())
        .route("/api/benchmarks", get(history).post(create))
        .route("/api/benchmarks/play", post(create_play))
        .route("/api/benchmarks/reference", get(get_reference))
        .route("/api/benchmarks/status", get(status))
        .route("/api/benchmarks/{id}", delete(remove))
        .route("/api/benchmarks/{id}/cancel", post(cancel))
}
pub(crate) async fn list_history(state: &AppState) -> Result<BenchmarkHistory, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => Ok(library.read(sqlite::history).await?),
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let runs: Vec<BenchmarkRun> = sqlx::query_as(
                "SELECT * FROM benchmark_runs ORDER BY created_at DESC,queue_no DESC LIMIT 1000",
            )
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)?;
            let active = has_active_run(pool).await?;
            Ok(BenchmarkHistory { runs, active })
        }
    }
}

pub(crate) async fn read_status(state: &AppState) -> Result<BenchmarkStatus, DomainError> {
    let active = has_active_run_in(state).await?;
    Ok(BenchmarkStatus { active })
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/benchmarks/reference", responses((status=200,body=BenchmarkReference)),tag="Benchmark")]
async fn get_reference() -> Json<BenchmarkReference> {
    Json(reference())
}
#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/benchmarks", operation_id="list_benchmarks", responses((status=200,body=BenchmarkHistory)),tag="Benchmark")]
async fn history(State(state): State<AppState>) -> ApiResult<Json<BenchmarkHistory>> {
    Ok(Json(list_history(&state).await?))
}
#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/benchmarks/status",responses((status=200,body=BenchmarkStatus)),tag="Benchmark")]
async fn status(State(state): State<AppState>) -> ApiResult<Json<BenchmarkStatus>> {
    Ok(Json(read_status(&state).await?))
}

/// Whether the worker has a run to start. A lone expired row also needs a
/// worker to record its failure.
pub(crate) async fn needs_worker(state: &AppState) -> anyhow::Result<bool> {
    match state.storage() {
crate::api::StorageRef::Library(library) => {
let now = Micros(Utc::now());
        library.read(move |db| sqlite::needs_worker(db, now)).await
},
#[cfg(any(test, feature = "postgres-reference"))]
crate::api::StorageRef::Postgres(pool) => {
Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM benchmark_runs WHERE status='queued' OR (status='running' AND (lease_until IS NULL OR lease_until<=now())))")
        .fetch_one(pool).await?)
}
}
}

/// The version a running benchmark verified for the engine at `path`, on
/// the store `state` runs on. A benchmark holds the engine, so its
/// version stands in for a probe.
pub(crate) async fn running_engine_version_in(
    state: &AppState,
    path: &str,
) -> anyhow::Result<Option<String>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let run = library.read(sqlite::running_engine).await?;
            running_version(run, path).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => running_engine_version(pool, path).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn running_engine_version(
    pool: &sqlx::PgPool,
    path: &str,
) -> anyhow::Result<Option<String>> {
    let run: Option<(String, String, Option<serde_json::Value>)> = sqlx::query_as(
        "SELECT engine_path,engine_version,engine_snapshot FROM benchmark_runs WHERE status='running' AND lease_until>now() LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    running_version(run, path).await
}

/// The version `run` verified for the engine at `path`: its own engine's,
/// or its GNUbg rules engine's.
async fn running_version(
    run: Option<(String, String, Option<serde_json::Value>)>,
    path: &str,
) -> anyhow::Result<Option<String>> {
    let Some((saved, version, snapshot)) = run else {
        return Ok(None);
    };
    if path == saved {
        return Ok(Some(version));
    }
    let rules = snapshot.as_ref().and_then(|snapshot| {
        Some((
            snapshot["engine"]["gnubg_path"].as_str()?,
            snapshot["rules_version"].as_str()?,
        ))
    });
    if let Some((rules_path, version)) = rules
        && path == rules_path
    {
        return Ok(Some(version.to_owned()));
    }
    let Ok(resolved) = resolve_binary_async(path).await else {
        return Ok(None);
    };
    if resolved == saved {
        return Ok(Some(version));
    }
    if let Some((rules_path, version)) = rules
        && (resolved == rules_path
            || resolve_binary_async(rules_path)
                .await
                .is_ok_and(|rules| rules == resolved))
    {
        return Ok(Some(version.to_owned()));
    }
    Ok(None)
}

pub(crate) async fn start_analysis_benchmarks(
    state: &AppState,
    request: BenchmarkRequest,
) -> Result<Vec<BenchmarkRun>, DomainError> {
    if request.plies.is_empty()
        || request.plies.len() > 5
        || request.plies.iter().any(|p| {
            !crate::configuration::engine_depths(&request.engine_id, "analysis").contains(p)
        })
        || request
            .plies
            .iter()
            .enumerate()
            .any(|(i, p)| request.plies[..i].contains(p))
    {
        return Err(DomainError::invalid(
            "Select an available engine and distinct analysis depths it supports",
        ));
    }
    Ok(enqueue(state, &request.engine_id, Workload::Analysis(request.plies)).await?)
}

pub(crate) async fn start_play_benchmark(
    state: &AppState,
    request: Option<PlayBenchmarkRequest>,
) -> Result<BenchmarkRun, DomainError> {
    let settings = crate::settings::load(state).await?;
    let request = request.unwrap_or(PlayBenchmarkRequest {
        engine_id: settings.play_engine,
        plies: settings.play_plies,
    });
    if !crate::configuration::engine_depths(&request.engine_id, "play").contains(&request.plies) {
        return Err(DomainError::invalid("Unsupported play benchmark profile"));
    }
    let mut runs = enqueue(state, &request.engine_id, Workload::Play(request.plies)).await?;
    let run = runs
        .pop()
        .ok_or_else(|| anyhow::anyhow!("Missing queued play benchmark"))?;
    Ok(run)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/benchmarks", operation_id="create_benchmark", request_body=BenchmarkRequest,responses((status=202,body=Vec<BenchmarkRun>),(status=422,body=ErrorBody),(status=409,body=ErrorBody)),tag="Benchmark")]
async fn create(
    State(state): State<AppState>,
    Json(request): Json<BenchmarkRequest>,
) -> ApiResult<(StatusCode, Json<Vec<BenchmarkRun>>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(start_analysis_benchmarks(&state, request).await?),
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/benchmarks/play", request_body=Option<PlayBenchmarkRequest>, responses((status=202,body=BenchmarkRun),(status=422,body=ErrorBody),(status=409,body=ErrorBody)),tag="Benchmark")]
async fn create_play(
    State(state): State<AppState>,
    payload: Option<Json<PlayBenchmarkRequest>>,
) -> ApiResult<(StatusCode, Json<BenchmarkRun>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(start_play_benchmark(&state, payload.map(|payload| payload.0)).await?),
    ))
}

enum Workload {
    Analysis(Vec<i32>),
    Play(i32),
}

/// Whether a benchmark holds a live lease, and with it the engines.
pub(crate) async fn has_live_run(state: &AppState) -> anyhow::Result<bool> {
    match state.storage() {
crate::api::StorageRef::Library(library) => {
library.read(sqlite::has_live_run).await
},
#[cfg(any(test, feature = "postgres-reference"))]
crate::api::StorageRef::Postgres(pool) => {
Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM benchmark_runs WHERE status='running' AND lease_until>now())",
    )
    .fetch_one(pool)
    .await?)
}
}
}

/// [`has_active_run`] on the store `state` runs on.
async fn has_active_run_in(state: &AppState) -> anyhow::Result<bool> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            library.read(|db| Ok(sqlite::has_active(db)?)).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => has_active_run(pool).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn has_active_run<'e, E: sqlx::PgExecutor<'e>>(executor: E) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM benchmark_runs WHERE status='queued' OR (status='running' AND lease_until>now()))",
    )
    .fetch_one(executor)
    .await?)
}

async fn enqueue(
    state: &AppState,
    engine_id: &str,
    workload: Workload,
) -> ApiResult<Vec<BenchmarkRun>> {
    if has_active_run_in(state).await? {
        return Err(ApiError(
            StatusCode::CONFLICT,
            sqlite::ALREADY_RUNNING.into(),
        ));
    }
    let settings = crate::settings::load(state).await?;
    let (depths, is_play) = match workload {
        Workload::Analysis(plies) => (plies, false),
        Workload::Play(plies) => (vec![plies], true),
    };
    let mut prepared = Vec::new();
    for depth in depths {
        let move_filter = if is_play {
            None
        } else {
            GnubgMoveFilter::for_analysis(engine_id, depth)
        };
        let analysis = (!is_play).then(|| reference_for(engine_id, depth, move_filter));
        let play = if is_play {
            Some(play_latency::reference_for(engine_id, depth)?)
        } else {
            None
        };
        let mut snapshot = crate::settings::snapshot_for(
            state,
            engine_id,
            &settings.gnubg_path,
            None,
            if play.is_some() {
                crate::settings::neongammon_default_play_threads()
            } else {
                crate::settings::neongammon_default_analysis_threads()
            },
            depth,
        )
        .await
        .map_err(|e| ApiError::invalid(format!("Engine unavailable: {e:#}")))?;
        snapshot.gnubg_move_filter = move_filter;
        // The protocols name TachiAI's thread counts, whatever the host budget.
        if let Some(tachiai) = snapshot.tachiai.as_mut() {
            tachiai.threads = crate::settings::tachiai_default_threads(if play.is_some() {
                "play"
            } else {
                "analysis"
            });
        }
        if let Some(puretd) = snapshot.puretd.as_mut() {
            puretd.threads = crate::settings::puretd_default_threads(if play.is_some() {
                "play"
            } else {
                "analysis"
            });
        }
        let engine = snapshot.engine()?;
        let path = engine
            .resolved_binary()
            .await
            .map_err(|e| ApiError::invalid(format!("Engine unavailable: {e:#}")))?;
        // snapshot_for just verified the exact NeonGammon profile. GNUbg's
        // snapshot only reads its version and still needs a real evaluation.
        let version = if engine.id().requires_verified_profile() {
            snapshot
                .engine_version
                .clone()
                .context("Missing verified engine version")?
        } else {
            engine
                .check_installation()
                .await
                .map_err(|e| ApiError::invalid(format!("Engine check failed: {e:#}")))?
        };
        let rules_version = if engine.id().is_rules_engine() {
            Some(version.clone())
        } else if play.is_some() {
            Some(
                crate::engine::Engine::new(settings.gnubg_path.clone())
                    .check_installation()
                    .await
                    .map_err(|e| ApiError::invalid(format!("GNUbg rules unavailable: {e:#}")))?,
            )
        } else {
            crate::engine::Engine::new(settings.gnubg_path.clone())
                .version()
                .await
                .ok()
        };
        let saved_snapshot = serde_json::json!({"engine":snapshot,"rules_version":rules_version});
        prepared.push((depth, analysis, play, version, path, saved_snapshot));
    }
    let engine_name = EngineId::require(engine_id)?.display_name();
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let machine = machine::snapshot_in(library).await?;
            let runs = prepared
                .into_iter()
                .map(
                    |(plies, reference, play_reference, version, path, snapshot)| sqlite::NewRun {
                        plies,
                        reference,
                        play_reference,
                        version,
                        path,
                        snapshot,
                    },
                )
                .collect();
            let runs = sqlite::enqueue(
                library,
                engine_id.to_owned(),
                engine_name.to_owned(),
                machine,
                runs,
            )
            .await?;
            state.wake.notify_one();
            for run in &runs {
                state.notify_benchmark_update(run.id);
            }
            Ok(runs)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let machine = machine::snapshot(pool).await?;
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            crate::advisory_locks::xact_lock(&mut tx, crate::advisory_locks::BENCHMARK_CLAIM)
                .await
                .map_err(anyhow::Error::from)?;
            if has_active_run(&mut *tx).await? {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    sqlite::ALREADY_RUNNING.into(),
                ));
            }
            let mut runs = Vec::new();
            for (plies, analysis, play, version, path, saved_snapshot) in prepared {
                let run: BenchmarkRun = sqlx::query_as("INSERT INTO benchmark_runs(id,machine,engine_id,engine_name,engine_version,engine_path,plies,reference,protocol,reference_sgf,play_reference,engine_snapshot) VALUES($1,$2,$10,$11,$3,$4,$5,$6,$7,$8,$9,$12) RETURNING *")
            .bind(Uuid::new_v4()).bind(SqlJson(&machine)).bind(&version).bind(&path).bind(plies)
            .bind(analysis.as_ref().map(SqlJson)).bind(analysis.as_ref().map(|reference| SqlJson(&reference.protocol)))
            .bind(analysis.as_ref().map(|_| REFERENCE_SGF)).bind(play.as_ref().map(SqlJson))
            .bind(engine_id).bind(engine_name).bind(&saved_snapshot)
            .fetch_one(&mut *tx).await.map_err(anyhow::Error::from)?;
                runs.push(run);
            }
            tx.commit().await.map_err(anyhow::Error::from)?;
            state.wake.notify_one();
            for run in &runs {
                state.notify_benchmark_update(run.id);
            }
            Ok(runs)
        }
    }
}

pub(crate) async fn cancel_benchmark(
    state: &AppState,
    id: Uuid,
) -> Result<BenchmarkRun, DomainError> {
    let run: Option<BenchmarkRun> = match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::cancel(library, id).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
crate::api::StorageRef::Postgres(pool) => sqlx::query_as("UPDATE benchmark_runs SET status=CASE WHEN status IN ('queued','running') THEN 'cancelled' ELSE status END, finished_at=CASE WHEN status IN ('queued','running') THEN now() ELSE finished_at END WHERE id=$1 RETURNING *")
            .bind(id).fetch_optional(pool).await.map_err(anyhow::Error::from)?,
    };
    state.wake.notify_one();
    let run = run.ok_or_else(DomainError::missing)?;
    state.notify_benchmark_update(run.id);
    Ok(run)
}

pub(crate) async fn remove_benchmark(state: &AppState, id: Uuid) -> Result<(), DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::remove(library, id).await?;
            state.notify_benchmark_update(id);
            Ok(())
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let deleted = sqlx::query(
                "DELETE FROM benchmark_runs WHERE id=$1 AND status NOT IN ('queued','running')",
            )
            .bind(id)
            .execute(pool)
            .await
            .map_err(anyhow::Error::from)?
            .rows_affected();
            if deleted > 0 {
                state.notify_benchmark_update(id);
                return Ok(());
            }
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM benchmark_runs WHERE id=$1)")
                    .bind(id)
                    .fetch_one(pool)
                    .await
                    .map_err(anyhow::Error::from)?;
            Err(if exists {
                DomainError::conflict(sqlite::CANCEL_FIRST)
            } else {
                DomainError::missing()
            })
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post,path="/api/benchmarks/{id}/cancel",operation_id="cancel_benchmark",params(("id"=Uuid,Path)),responses((status=200,body=BenchmarkRun),(status=404,body=ErrorBody)),tag="Benchmark")]
async fn cancel(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<BenchmarkRun>> {
    Ok(Json(cancel_benchmark(&state, id).await?))
}
/// Deletes one finished run from the history. Queued and running runs must be
/// cancelled first so the worker never loses the row it is measuring. Analysis
/// timings that used the run keep their copied average (`ON DELETE SET NULL`).
#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(delete,path="/api/benchmarks/{id}",operation_id="delete_benchmark",params(("id"=Uuid,Path)),responses((status=204),(status=404,body=ErrorBody),(status=409,body=ErrorBody)),tag="Benchmark")]
async fn remove(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    remove_benchmark(&state, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(get_reference, history, status, create, create_play, remove, cancel),
    components(schemas(
        Machine,
        BenchmarkProtocol,
        BenchmarkReference,
        BenchmarkRun,
        BenchmarkEngines,
        PlayBenchmarkReference,
        BenchmarkRequest,
        PlayBenchmarkRequest,
        BenchmarkHistory,
        BenchmarkStatus
    ))
)]
pub struct BenchmarkDoc;

/// Record on PostgreSQL a completed analysis benchmark of an engine
/// installation on this machine, as a run would finish it, measuring
/// `average_move_ms` per checker move.
#[cfg(test)]
pub(crate) async fn seed_completed_run(
    pool: &sqlx::PgPool,
    engine_id: &str,
    version: &str,
    path: &str,
    plies: i32,
    average_move_ms: f64,
) {
    let reference = reference_for(engine_id, plies, None);
    sqlx::query("INSERT INTO benchmark_runs(id,status,started_at,finished_at,machine,engine_id,engine_name,engine_version,engine_path,plies,reference,protocol,reference_sgf,completed_games,analyzed_moves,total_elapsed_ms,average_move_ms) VALUES($1,'completed',now(),now(),$2,$3,$3,$4,$5,$6,$7,$8,$9,10,460,$10,$11)")
        .bind(Uuid::new_v4())
        .bind(sqlx::types::Json(machine::snapshot(pool).await.unwrap()))
        .bind(engine_id)
        .bind(version)
        .bind(path)
        .bind(plies)
        .bind(sqlx::types::Json(&reference))
        .bind(sqlx::types::Json(&reference.protocol))
        .bind(REFERENCE_SGF)
        .bind(average_move_ms * f64::from(reference.total_moves))
        .bind(average_move_ms)
        .execute(pool)
        .await
        .unwrap();
}

/// The analysis and play references a run of `engine_id` at `plies`
/// records, for seeds that queue runs without the engines' checks.
#[cfg(test)]
pub(crate) fn seed_references(
    engine_id: &str,
    plies: i32,
) -> (BenchmarkReference, serde_json::Value) {
    let analysis = reference_for(
        engine_id,
        plies,
        GnubgMoveFilter::for_analysis(engine_id, plies),
    );
    let play =
        serde_json::to_value(play_latency::reference_for(engine_id, plies).unwrap()).unwrap();
    (analysis, play)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::PgPool;

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn running_version_recognizes_rules_aliases_and_rejects_unrelated_missing_paths(
        pool: PgPool,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let rules = dir.path().join("rules");
        let alias = dir.path().join("rules-link");
        std::fs::write(&rules, b"").unwrap();
        std::os::unix::fs::symlink(&rules, &alias).unwrap();
        sqlx::query(
            "INSERT INTO benchmark_runs(id,status,lease_until,machine,engine_id,engine_name,
                engine_version,engine_path,plies,reference,protocol,reference_sgf,engine_snapshot)
             VALUES($1,'running',now()+interval '1 hour','{}','neongammon','NeonGammon',
                'saved engine','NeonGammon',1,'{}','{}','',$2)",
        )
        .bind(Uuid::new_v4())
        .bind(serde_json::json!({"engine":{"gnubg_path":rules},"rules_version":"saved rules"}))
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            running_engine_version(&pool, alias.to_str().unwrap())
                .await
                .unwrap()
                .as_deref(),
            Some("saved rules")
        );

        std::fs::remove_file(&rules).unwrap();
        assert_eq!(
            running_engine_version(&pool, "NeonGammon")
                .await
                .unwrap()
                .as_deref(),
            Some("saved engine")
        );
        assert_eq!(
            running_engine_version(&pool, rules.to_str().unwrap())
                .await
                .unwrap()
                .as_deref(),
            Some("saved rules")
        );
        assert_eq!(
            running_engine_version(&pool, alias.to_str().unwrap())
                .await
                .unwrap(),
            None
        );
    }

    #[test]
    fn versioned_workload_matches_the_reference_sgf() {
        use sha2::{Digest, Sha256};
        let replay = crate::import::parse_sgf(REFERENCE_SGF).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(REFERENCE_SGF.as_bytes())),
            REFERENCE_SHA256
        );
        assert_eq!(replay.positions.len(), reference().total_moves as usize);
        assert_eq!(
            replay
                .games
                .iter()
                .map(|game| game.position_count)
                .collect::<Vec<_>>(),
            REFERENCE_CHECKER_COUNTS
        );
    }
    #[test]
    fn every_supported_analysis_depth_has_a_runnable_protocol() {
        for engine in [
            EngineId::Gnubg.id(),
            EngineId::NeonGammonNative.id(),
            EngineId::TachiAi.id(),
            EngineId::PureTd.id(),
        ] {
            let depths = crate::configuration::engine_depths(engine, "analysis");
            assert!(!depths.is_empty(), "{engine} has analysis depths");
            for plies in depths {
                let filter = GnubgMoveFilter::for_analysis(engine, plies);
                let id = reference_for(engine, plies, filter).protocol.id;
                assert!(
                    known_protocol_id(engine, plies, filter, &id),
                    "{engine} {plies}-ply: {id}"
                );
            }
        }
        assert!(known_protocol_id(
            "neongammon",
            4,
            None,
            "neongammon-match-v1-4ply-4threads"
        ));
        assert!(!known_protocol_id(
            "neongammon",
            4,
            None,
            "neongammon-match-v1-3ply-4threads"
        ));
        // The retired Python NeonGammon's protocols are unknown.
        assert!(!known_protocol_id(
            "neongammon",
            4,
            None,
            "bgsage-match-v5-4ply-4threads"
        ));
        assert_eq!(
            play_latency::reference_for("neongammon", 2)
                .unwrap()
                .protocol_id,
            "neongammon-checker-turn-v1-2ply-2threads-gnubg-rules"
        );
        assert!(play_latency::reference_for("bgsage", 2).is_err());
        assert!(known_protocol_id(
            "tachiai",
            3,
            None,
            "tachiai-match-v1-3ply-4threads"
        ));
        assert!(!known_protocol_id(
            "tachiai",
            3,
            None,
            "tachiai-match-v1-2ply-4threads"
        ));
        assert_eq!(
            play_latency::reference_for("tachiai", 4)
                .unwrap()
                .protocol_id,
            "tachiai-checker-turn-v1-4ply-2threads-gnubg-rules"
        );
        assert_eq!(
            play_latency::reference_for("puretd", 3)
                .unwrap()
                .protocol_id,
            "puretd-checker-turn-v1-3ply-2threads-gnubg-rules"
        );
        // v1 play timings include the slower pinned-version check.
        assert_eq!(
            play_latency::reference_for("gnubg", 2).unwrap().protocol_id,
            "gnubg-checker-turn-v2"
        );
        // Earlier GNUbg analysis timings include the slower pinned-version check.
        for legacy in [
            (2, None, "gnubg-match-v1"),
            (2, None, "gnubg-match-v2-unlimited"),
            (3, Some(GnubgMoveFilter::Top14), "gnubg-match-v3-2ply-top14"),
        ] {
            assert!(!known_protocol_id("gnubg", legacy.0, legacy.1, legacy.2));
        }
        assert!(known_protocol_id(
            "gnubg",
            3,
            Some(GnubgMoveFilter::Top14),
            "gnubg-match-v4-2ply-top14"
        ));
    }
}
