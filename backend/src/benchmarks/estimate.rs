//! Read-only scope estimates calibrated by complete local native measurements.
use super::{
    BenchmarkRun, Machine, known_protocol_id, machine, reference, reference_for,
    running_engine_version,
};
use crate::domain_error::DomainError;
use crate::json_errors::{Json, Path, Query};
use crate::{
    api::{ApiResult, AppState, ErrorBody},
    engine::{Engine, GnubgMoveFilter, resolve_binary_async},
    engines::EngineId,
    store,
};
use axum::{Router, extract::State, routing::get};
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;

#[derive(Debug, Default, Deserialize, IntoParams)]
pub struct EstimateQuery {
    #[param(minimum = 1, maximum = 5)]
    pub plies: Option<i32>,
    pub game_no: Option<i32>,
    /// Provider for this estimate; omitted uses the saved analysis engine.
    pub engine_id: Option<String>,
}
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EstimateUnavailableReason {
    NoMatchingBenchmark,
    EngineUnavailable,
    NoCheckerMoves,
}
#[derive(Debug, Serialize, ToSchema)]
pub struct EstimateBenchmark {
    pub id: Uuid,
    pub finished_at: DateTime<Utc>,
    pub reference_name: String,
    pub average_move_ms: f64,
    pub protocol_id: String,
}
#[derive(Debug, Serialize, ToSchema)]
pub struct AnalysisTimeEstimate {
    pub match_id: Uuid,
    pub game_no: Option<i32>,
    pub engine_id: String,
    pub engine_version: Option<String>,
    pub plies: i32,
    pub position_count: i64,
    pub estimated_ms: Option<f64>,
    pub unavailable_reason: Option<EstimateUnavailableReason>,
    pub benchmark: Option<EstimateBenchmark>,
}
impl AnalysisTimeEstimate {
    fn unavailable(mut self, reason: EstimateUnavailableReason) -> Self {
        self.unavailable_reason = Some(reason);
        self
    }
}
pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/matches/{id}/analysis/estimate", get(estimate))
}
/// The saved analysis engine, depth, GNU Backgammon path and thread counts.
type SettingsRow = (String, i32, String, Option<i32>, Option<i32>);

/// The reads of an estimate on a library.
mod sqlite {
    use super::SettingsRow;
    use crate::sqlite_store::codec::Id;
    use anyhow::Result;
    use rusqlite::{Connection, OptionalExtension, params};
    use uuid::Uuid;

    pub(super) fn settings(db: &Connection) -> Result<Option<SettingsRow>> {
        Ok(db
            .query_row(
                "SELECT analysis_engine, analysis_plies, gnubg_path, gnubg_threads,
                     neongammon_threads
                 FROM app_settings WHERE singleton = 1",
                [],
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
            .optional()?)
    }

    pub(super) fn games(db: &Connection, match_id: Uuid) -> Result<Vec<i32>> {
        Ok(db
            .prepare("SELECT game_no FROM match_games WHERE match_uuid = ?1")?
            .query_map([Id(match_id)], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub(super) fn source(db: &Connection, match_id: Uuid) -> Result<Option<String>> {
        Ok(db
            .query_row(
                "SELECT sgf FROM matches WHERE id = ?1",
                [Id(match_id)],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub(super) fn positions(db: &Connection, match_id: Uuid, game_no: Option<i32>) -> Result<i64> {
        Ok(db.query_row(
            "SELECT count(*) FROM positions WHERE match_uuid = ?1 AND (?2 IS NULL OR game_no = ?2)",
            params![Id(match_id), game_no],
            |row| row.get(0),
        )?)
    }
}

fn same_hardware(a: &Machine, b: &Machine) -> bool {
    a.id == b.id
        && a.os == b.os
        && a.architecture == b.architecture
        && a.cpu_model == b.cpu_model
        && a.logical_cpus == b.logical_cpus
        && a.memory_bytes == b.memory_bytes
}
fn compatible_estimate(
    run: BenchmarkRun,
    machine: &Machine,
    move_filter: Option<GnubgMoveFilter>,
) -> Option<EstimateBenchmark> {
    let expected = reference_for(&run.engine_id, run.plies, move_filter);
    let saved_reference = run.reference?;
    let mut normalized = run.protocol?;
    let finished_at = run.finished_at?;
    if !known_protocol_id(&run.engine_id, run.plies, move_filter, &normalized.id) {
        return None;
    }
    let protocol_id = std::mem::replace(&mut normalized.id, expected.protocol.id.clone());
    normalized.game_timeout_seconds = expected.protocol.game_timeout_seconds;
    let total = run.total_elapsed_ms?;
    let average = run.average_move_ms?;
    let expected_average = total / f64::from(expected.total_moves);
    let matches = same_hardware(&run.machine, machine)
        && normalized == expected.protocol
        && saved_reference.id == expected.id
        && saved_reference.version == expected.version
        && saved_reference.sha256 == expected.sha256
        && saved_reference.total_games == expected.total_games
        && saved_reference.total_moves == expected.total_moves
        && saved_reference.match_length == expected.match_length
        && run.completed_games == expected.total_games
        && run.analyzed_moves == expected.total_moves
        && total.is_finite()
        && total > 0.0
        && average.is_finite()
        && average > 0.0
        && (average - expected_average).abs() <= expected_average.abs() * 1e-9;
    matches.then_some(EstimateBenchmark {
        id: run.id,
        finished_at,
        reference_name: saved_reference.name,
        average_move_ms: average,
        protocol_id,
    })
}

async fn legacy_game_in_scope(sgf: String, game_no: i32) -> anyhow::Result<bool> {
    let count =
        tokio::task::spawn_blocking(move || crate::match_analysis::game_count(&sgf)).await??;
    Ok((1..=count).contains(&game_no))
}

pub(crate) async fn estimate_match_analysis(
    state: &AppState,
    id: Uuid,
    query: EstimateQuery,
) -> Result<AnalysisTimeEstimate, DomainError> {
    crate::play::require_review_available_in(state, id).await?;
    let source = store::get_match_on(state, id)
        .await?
        .ok_or_else(DomainError::missing)?;
    if !source.source_available {
        return Err(DomainError::invalid(
            "The source match was removed; analyze the saved position instead",
        ));
    }
    // The existing settings loader initializes missing rows. An estimate must
    // stay read-only, including on a fresh installation.
    let saved: Option<SettingsRow> = match state.library() {
        Some(library) => library.read(sqlite::settings).await?,
        None => sqlx::query_as(
            "SELECT analysis_engine,analysis_plies,gnubg_path,gnubg_threads,neongammon_threads FROM app_settings WHERE singleton=true",
        )
        .fetch_optional(&state.pool)
        .await
        .map_err(anyhow::Error::from)?,
    };
    let (default_engine, default_plies, binary, gnubg_threads, neongammon_threads) = saved
        .unwrap_or_else(|| {
            (
                EngineId::Gnubg.id().into(),
                2,
                state.engine.binary().to_owned(),
                None,
                None,
            )
        });
    let engine_id = query.engine_id.unwrap_or(default_engine);
    let plies = query.plies.unwrap_or(default_plies);
    let Some(provider) =
        EngineId::parse(&engine_id).filter(|provider| provider.depths("analysis").contains(&plies))
    else {
        return Err(DomainError::invalid(
            "Depth is not verified for the selected engine",
        ));
    };
    if let Some(game_no) = query.game_no {
        let games: Vec<i32> = match state.library() {
            Some(library) => library.read(move |db| sqlite::games(db, id)).await?,
            None => sqlx::query_scalar("SELECT game_no FROM match_games WHERE match_uuid=$1")
                .bind(id)
                .fetch_all(&state.pool)
                .await
                .map_err(anyhow::Error::from)?,
        };
        let in_scope = if games.is_empty() {
            // Legacy matches may not have a catalog yet. Read their SGF tree
            // count without invoking the metadata-backfilling store helper.
            let sgf: Option<String> = match state.library() {
                Some(library) => library.read(move |db| sqlite::source(db, id)).await?,
                None => sqlx::query_scalar("SELECT sgf FROM matches WHERE id=$1")
                    .bind(id)
                    .fetch_optional(&state.pool)
                    .await
                    .map_err(anyhow::Error::from)?,
            };
            let sgf = sgf.ok_or_else(DomainError::missing)?;
            legacy_game_in_scope(sgf, game_no).await?
        } else {
            games.contains(&game_no)
        };
        if !in_scope {
            return Err(DomainError::invalid("game_no is outside this match"));
        }
    }
    let game_no = query.game_no;
    let count: i64 = match state.library() {
        Some(library) => library.read(move |db| sqlite::positions(db, id, game_no)).await?,
        None => sqlx::query_scalar("SELECT count(*) FROM positions WHERE match_uuid=$1 AND ($2::integer IS NULL OR game_no=$2)")
            .bind(id).bind(query.game_no).fetch_one(&state.pool).await.map_err(anyhow::Error::from)?,
    };
    let mut result = AnalysisTimeEstimate {
        match_id: id,
        game_no: query.game_no,
        engine_id,
        engine_version: None,
        plies,
        position_count: count,
        estimated_ms: None,
        unavailable_reason: None,
        benchmark: None,
    };
    if count == 0 {
        return Ok(result.unavailable(EstimateUnavailableReason::NoCheckerMoves));
    }
    let identity = match provider {
        EngineId::TachiAi => {
            let Some(identity) = crate::engines::TachiSnapshot::installed().await else {
                return Ok(result.unavailable(EstimateUnavailableReason::EngineUnavailable));
            };
            // Benchmarks measure TachiAI with its configured analysis threads;
            // a host budget below them has no matching run.
            if crate::settings::tachiai_threads("analysis").await
                != crate::settings::tachiai_default_threads("analysis")
            {
                result.engine_version = Some(identity.1);
                return Ok(result.unavailable(EstimateUnavailableReason::NoMatchingBenchmark));
            }
            Some(identity)
        }
        EngineId::PureTd => {
            let Some(identity) = crate::engines::PureTdSnapshot::installed().await else {
                return Ok(result.unavailable(EstimateUnavailableReason::EngineUnavailable));
            };
            if crate::settings::puretd_threads("analysis").await
                != crate::settings::puretd_default_threads("analysis")
            {
                result.engine_version = Some(identity.1);
                return Ok(result.unavailable(EstimateUnavailableReason::NoMatchingBenchmark));
            }
            Some(identity)
        }
        EngineId::NeonGammonNative => {
            // The version string of the profile a job would save; the worker
            // loads and checks the assets when the analysis starts.
            crate::engines::native_assets_available()
                .then(|| {
                    crate::engines::NeonGammonEngine::new(
                        crate::engines::NeonGammonSnapshot::native(
                            plies,
                            crate::settings::neongammon_threads(
                                neongammon_threads,
                                crate::settings::neongammon_default_analysis_threads(),
                            ),
                        ),
                    )
                    .ok()
                })
                .flatten()
                .and_then(|engine| {
                    let version = engine.saved_version()?.to_owned();
                    Some((engine.binary().to_owned(), version))
                })
        }
        EngineId::Gnubg => {
            if let Ok(path) = resolve_binary_async(&binary).await {
                // Benchmarks do not run on a library, so none holds the engine there.
                let running = match state.library() {
                    Some(_) => None,
                    None => running_engine_version(&state.pool, &path).await?,
                };
                let version = match running {
                    Some(version) => Some(version),
                    None => tokio::time::timeout(
                        Duration::from_secs(2),
                        Engine::new(path.clone()).version(),
                    )
                    .await
                    .ok()
                    .and_then(Result::ok),
                };
                version
                    .filter(|v| v.starts_with("GNU Backgammon "))
                    .map(|v| (path, v))
            } else {
                None
            }
        }
    };
    let Some((path, version)) = identity else {
        return Ok(result.unavailable(EstimateUnavailableReason::EngineUnavailable));
    };
    result.engine_version = Some(version.clone());
    // Benchmarks measure GNUbg single-threaded.
    if provider.uses_gnubg_threads() && gnubg_threads.unwrap_or(1) != 1 {
        return Ok(result.unavailable(EstimateUnavailableReason::NoMatchingBenchmark));
    }
    let move_filter = GnubgMoveFilter::for_analysis(&result.engine_id, plies);
    if let Some(benchmark) = matching_benchmark(
        crate::jobs::JobStore::of(state),
        &result.engine_id,
        &path,
        &version,
        plies,
        move_filter,
    )
    .await?
    {
        let elapsed = benchmark.average_move_ms * count as f64;
        if elapsed.is_finite() && elapsed > 0.0 {
            result.estimated_ms = Some(elapsed);
            result.benchmark = Some(benchmark);
            return Ok(result);
        }
    }
    Ok(result.unavailable(EstimateUnavailableReason::NoMatchingBenchmark))
}

#[utoipa::path(get,path="/api/matches/{id}/analysis/estimate",params(("id"=Uuid,Path),EstimateQuery),responses((status=200,body=AnalysisTimeEstimate),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Match analysis")]
async fn estimate(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<EstimateQuery>,
) -> ApiResult<Json<AnalysisTimeEstimate>> {
    Ok(Json(estimate_match_analysis(&state, id, query).await?))
}

/// Shared read-only compatibility lookup. Callers supply their saved engine basis.
pub(crate) async fn matching_benchmark<'a>(
    store: impl Into<crate::jobs::JobStore<'a>>,
    engine_id: &str,
    path: &str,
    version: &str,
    plies: i32,
    move_filter: Option<GnubgMoveFilter>,
) -> anyhow::Result<Option<EstimateBenchmark>> {
    let store = store.into();
    let Some(machine) = machine::current_in(store).await? else {
        return Ok(None);
    };
    let expected = reference();
    let pool = match store {
        crate::jobs::JobStore::Library(library) => {
            let (engine_id, path, version, machine_id, sha256) = (
                engine_id.to_owned(),
                path.to_owned(),
                version.to_owned(),
                machine.id,
                expected.sha256.clone(),
            );
            let runs = library
                .read(move |db| {
                    super::sqlite::completed_runs(
                        db, &engine_id, &path, &version, plies, machine_id, &sha256,
                    )
                })
                .await?;
            return Ok(runs
                .into_iter()
                .find_map(|run| compatible_estimate(run, &machine, move_filter)));
        }
        crate::jobs::JobStore::Postgres(pool) => pool,
    };
    let mut rows=sqlx::query_as::<_,BenchmarkRun>("SELECT * FROM benchmark_runs WHERE status='completed' AND play_reference IS NULL AND engine_id=$1 AND engine_path=$2 AND engine_version=$3 AND plies=$4 AND machine->>'id'=$5 AND reference->>'sha256'=$6 ORDER BY finished_at DESC,created_at DESC,queue_no DESC")
        .bind(engine_id).bind(path).bind(version).bind(plies).bind(machine.id.to_string()).bind(expected.sha256).fetch(pool);
    while let Some(run) = rows.try_next().await? {
        if let Some(estimate) = compatible_estimate(run, &machine, move_filter) {
            return Ok(Some(estimate));
        }
    }
    Ok(None)
}

#[derive(OpenApi)]
#[openapi(
    paths(estimate),
    components(schemas(AnalysisTimeEstimate, EstimateBenchmark, EstimateUnavailableReason))
)]
pub struct EstimateDoc;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::{NeonGammonEngine, NeonGammonSnapshot};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[test]
    fn legacy_game_validation_yields_while_sgf_parsing_is_queued() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (release, wait) = tokio::sync::oneshot::channel::<()>();
            let blocker = tokio::task::spawn_blocking(move || wait.blocking_recv());
            let scope = legacy_game_in_scope("(;GM[6])(;GM[6])".into(), 2);
            tokio::pin!(scope);
            assert!(futures_util::poll!(&mut scope).is_pending());
            release.send(()).unwrap();
            blocker.await.unwrap().unwrap();
            assert!(scope.await.unwrap());
            assert!(!legacy_game_in_scope("(;GM[6])".into(), 2).await.unwrap());
        });
    }

    async fn get_estimate(state: &AppState, id: Uuid) -> serde_json::Value {
        let response = crate::api::router(state.clone())
            .oneshot(
                axum::http::Request::get(format!(
                    "/api/matches/{id}/analysis/estimate?engine_id=neongammon&plies=4"
                ))
                .body(axum::body::Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    /// Opening a 4-ply worker runs a real evaluation that outlasts any
    /// interactive timeout, so the estimate names the profile a job would
    /// save without starting one.
    #[sqlx::test(migrations = "./migrations")]
    async fn neongammon_estimate_uses_the_profile_identity_without_starting_a_worker(
        pool: sqlx::PgPool,
    ) {
        let measured = NeonGammonEngine::new(NeonGammonSnapshot::native(
            4,
            crate::settings::neongammon_default_analysis_threads(),
        ))
        .unwrap();
        let reference = reference_for("neongammon", 4, None);
        sqlx::query("INSERT INTO benchmark_runs(id,status,started_at,finished_at,machine,engine_id,engine_name,engine_version,engine_path,plies,reference,protocol,reference_sgf,completed_games,analyzed_moves,total_elapsed_ms,average_move_ms) VALUES($1,'completed',now(),now(),$2,'neongammon','NeonGammon (native)',$3,$4,4,$5,$6,$7,10,460,$8,$9)")
            .bind(Uuid::new_v4())
            .bind(sqlx::types::Json(machine::snapshot(&pool).await.unwrap()))
            .bind(measured.saved_version().unwrap())
            .bind(measured.binary())
            .bind(sqlx::types::Json(&reference))
            .bind(sqlx::types::Json(&reference.protocol))
            .bind(super::super::REFERENCE_SGF)
            .bind(1260.0 * 460.0)
            .bind(1260.0)
            .execute(&pool)
            .await
            .unwrap();
        let source = super::super::REFERENCE_SGF;
        let id = store::import_match(
            &pool,
            "estimate.sgf",
            "sgf",
            source.as_bytes(),
            source,
            &crate::import::parse_sgf(source).unwrap(),
        )
        .await
        .unwrap()
        .r#match
        .id;
        let state = AppState::new(pool.clone(), Engine::new("/unused".into()));

        let estimate = get_estimate(&state, id).await;
        if !crate::engines::native_assets_available() {
            assert_eq!(
                estimate["unavailable_reason"], "engine_unavailable",
                "{estimate}"
            );
            return;
        }
        assert_eq!(
            estimate["unavailable_reason"],
            serde_json::Value::Null,
            "{estimate}"
        );
        assert_eq!(estimate["estimated_ms"], 1260.0 * 460.0, "{estimate}");
        assert_eq!(
            estimate["engine_version"],
            measured.saved_version().unwrap()
        );
    }
}
