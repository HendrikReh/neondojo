use super::{
    Competitor, CreateSeries, DuelFormat, ENGINE_DUELS_DATABASE_ID, MAX_BLOCK_GAMES, Series,
    SeriesConfig, SeriesDetails, SeriesEngines, SeriesPage, dice, runner, sqlite, summarize,
};
#[cfg(any(test, feature = "postgres-reference"))]
use super::{
    DiceMode, GameOutcomes, LiveProgress, MatchResult, MoneyStatistics, SeriesStatistics,
    SideCostSummary, checkpoint, progress,
};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
use crate::domain_error::DomainError;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path, Query};
use crate::{
    api::{ApiError, ApiResult, AppState},
    engine::{Engine, resolve_binary_async},
    engines::EngineId,
    model::MatchSummary,
    settings::{self, EngineSnapshot},
    store,
};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{
    Router,
    extract::State,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
#[cfg(any(test, feature = "postgres-reference"))]
use serde::Deserialize;
use sha2::Digest;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::PgPool;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::OpenApi;
use uuid::Uuid;

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
struct HistoryQuery {
    before: Option<Uuid>,
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
struct ResultPage {
    #[serde(default)]
    offset: i32,
}

const PAGE_SIZE: usize = 50;
#[cfg(any(test, feature = "postgres-reference"))]
const SERIES_QUERY: &str = "SELECT r.*, CASE WHEN r.status IN ('cancelled','failed') THEN (
    SELECT game_number FROM engine_match_game_checkpoints
    WHERE run_id=r.id AND unit_index=r.completed_matches ORDER BY game_number DESC LIMIT 1
    ) END AS saved_games_in_unit FROM engine_match_runs r";

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/engine-matches", get(list).post(create))
        .route("/api/engine-matches/{id}", get(details).delete(remove))
        .route("/api/engine-matches/{id}/cancel", post(cancel))
        .route("/api/engine-matches/{id}/resume", post(resume))
        .route("/api/engine-matches/{id}/matches/{index}/sgf", get(sgf))
        .route(
            "/api/engine-matches/{id}/matches/{index}/library",
            post(library_match),
        )
}

pub(crate) async fn list_series(
    state: &AppState,
    before: Option<Uuid>,
) -> Result<SeriesPage, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            Ok(sqlite::list(library, before, PAGE_SIZE).await?)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut runs: Vec<Series> = sqlx::query_as(&format!(
                "{SERIES_QUERY}
         WHERE $1::uuid IS NULL OR (r.created_at,r.id) <
             (SELECT created_at,id FROM engine_match_runs WHERE id=$1)
         ORDER BY r.created_at DESC,r.id DESC LIMIT $2",
            ))
            .bind(before)
            .bind(PAGE_SIZE as i64 + 1)
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)?;
            let next_cursor = if runs.len() > PAGE_SIZE {
                runs.truncate(PAGE_SIZE);
                runs.last().map(|run| run.id)
            } else {
                None
            };
            Ok(SeriesPage { runs, next_cursor })
        }
    }
}

pub(crate) async fn create_series(
    state: &AppState,
    request: CreateSeries,
) -> Result<Series, DomainError> {
    if !(1..=1000).contains(&request.count) {
        return Err(DomainError::invalid("Count must be 1–1000"));
    }
    let valid_format = match request.format {
        DuelFormat::Match => {
            (1..=25).contains(&request.match_length) && request.block_games.is_none()
        }
        DuelFormat::MoneyCubeless => {
            request.match_length == 0
                && request
                    .block_games
                    .is_some_and(|games| (1..=MAX_BLOCK_GAMES).contains(&games))
        }
    };
    if !valid_format {
        return Err(DomainError::invalid(
            "Matches need a length of 1–25 and no block size; cubeless money blocks need 1–1000 games and no match length",
        ));
    }
    let cubeless = request.format == DuelFormat::MoneyCubeless;
    for side in [&request.a, &request.b] {
        if !EngineId::parse(&side.engine_id)
            .is_some_and(|engine| engine.depths("duel").contains(&side.plies))
        {
            return Err(DomainError::invalid(
                "Unsupported playing engine or strength",
            ));
        }
    }
    let settings = settings::load(state).await?;
    let path = resolve_binary_async(&settings.gnubg_path)
        .await
        .map_err(|e| DomainError::invalid(e.to_string()))?;
    let gnubg_threads = settings::clamp_background_gnubg_threads(settings.gnubg_threads)
        .await
        .filter(|&threads| threads != 1);
    let version = Engine::new(path.clone())
        .with_threads(gnubg_threads)
        .check_installation()
        .await
        .map_err(|error| {
            DomainError::invalid(format!("GNUbg installation check failed: {error:#}"))
        })?;
    crate::play::probe_native(
        &Engine::new(path.clone())
            .with_threads(gnubg_threads)
            .with_expected_version(Some(version.clone())),
    )
    .await
    .map_err(|error| {
        DomainError::invalid(format!("GNUbg play installation check failed: {error:#}"))
    })?;
    let neongammon_threads =
        settings::clamp_background_neongammon_threads(settings.neongammon_analysis_threads()).await;
    let snapshot = |side: &Competitor| {
        let path = path.clone();
        let version = version.clone();
        let id = side.engine_id.clone();
        let plies = side.plies;
        async move {
            // The rules engine side reuses the installation checked above;
            // other engines (IDs checked against their duel depths) verify theirs.
            if EngineId::parse(&id).is_some_and(EngineId::is_rules_engine) {
                Ok::<_, DomainError>(EngineSnapshot {
                    engine_id: id,
                    gnubg_path: path,
                    engine_version: Some(version),
                    gnubg_threads,
                    gnubg_move_filter: None,
                    neongammon: None,
                    tachiai: None,
                    puretd: None,
                })
            } else {
                let name = EngineId::parse(&id).map_or("Engine", EngineId::display_name);
                let mut snapshot =
                    settings::snapshot_for(state, &id, &path, None, neongammon_threads, plies)
                        .await
                        .map_err(|error| {
                            DomainError::invalid(format!(
                                "{name} installation check failed: {error:#}"
                            ))
                        })?;
                if cubeless {
                    if let Some(tachiai) = snapshot.tachiai.as_mut() {
                        // TachiAI's checker plays are cubeless already; the
                        // flag keeps its cube out of the series.
                        tachiai.cubeless = true;
                    } else if let Some(puretd) = snapshot.puretd.as_mut() {
                        puretd.cubeless = true;
                    } else {
                        snapshot =
                            settings::cubeless_neongammon(snapshot)
                                .await
                                .map_err(|error| {
                                    DomainError::invalid(format!(
                                        "NeonGammon cubeless check failed: {error:#}"
                                    ))
                                })?;
                    }
                }
                Ok(snapshot)
            }
        }
    };
    let a = snapshot(&request.a).await?;
    let b = if request.a.engine_id == request.b.engine_id && request.a.plies == request.b.plies {
        a.clone()
    } else {
        snapshot(&request.b).await?
    };
    let engines = SeriesEngines {
        rules_version: version,
        a,
        b,
    };
    let configuration = SeriesConfig {
        a: request.a,
        b: request.b,
        format: request.format,
        match_length: request.match_length,
        block_games: request.block_games,
        count: request.count,
        mode: request.mode,
        seed: request.seed.unwrap_or_else(Uuid::new_v4),
    };
    let total_matches = configuration.count * configuration.mode.matches_per_unit();
    let series: Series = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::insert(library, configuration, engines, dice::VERSION, total_matches).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
crate::api::StorageRef::Postgres(pool) => sqlx::query_as("INSERT INTO engine_match_runs(id,configuration,engines,dice_version,total_matches) VALUES($1,$2,$3,$4,$5) RETURNING *")
            .bind(Uuid::new_v4())
            .bind(sqlx::types::Json(&configuration))
            .bind(sqlx::types::Json(&engines))
            .bind(dice::VERSION)
            .bind(total_matches)
            .fetch_one(pool).await.map_err(anyhow::Error::from)?,
    };
    state.duel_wake.notify_one();
    state.notify_engine_match_update(series.id);
    Ok(series)
}

pub(crate) async fn series_details(
    state: &AppState,
    id: Uuid,
    offset: i32,
) -> Result<SeriesDetails, DomainError> {
    if !(0..=2000).contains(&offset) {
        return Err(DomainError::invalid("Invalid result offset"));
    }
    let offset_usize = offset as usize;
    let (series, live_progress, mut results) = match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::details(library, id).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let series = load(pool, id).await?;
            let live_progress = progress::load(pool, &series)
                .await
                .map_err(anyhow::Error::from)?;
            // Read only committed results up to this version of the progress counter.
            let results: Vec<MatchResult> = sqlx::query_as("SELECT match_index,seed,score_a,score_b,games,cpu_us_a,wall_us_a,moves_a,cpu_us_b,wall_us_b,moves_b,outcomes FROM engine_match_results WHERE run_id=$1 AND match_index<$2 ORDER BY match_index")
                .bind(id).bind(series.completed_matches).fetch_all(pool).await.map_err(anyhow::Error::from)?;
            (series, live_progress, results)
        }
    };
    let statistics = summarize(
        series.configuration.format,
        series.configuration.mode,
        &results,
    );
    let next_offset =
        (offset_usize.saturating_add(PAGE_SIZE) < results.len()).then(|| offset + PAGE_SIZE as i32);
    let previous_offset = (offset_usize > 0).then(|| (offset - PAGE_SIZE as i32).max(0));
    let matches = results
        .drain(offset_usize.min(results.len())..)
        .take(PAGE_SIZE)
        .collect();
    Ok(SeriesDetails {
        series,
        live_progress,
        statistics,
        matches,
        next_offset,
        previous_offset,
    })
}

pub(crate) async fn cancel_series(state: &AppState, id: Uuid) -> Result<Series, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let series = sqlite::cancel(library, id).await?;
            state.notify_engine_match_update(series.id);
            Ok(series)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            sqlx::query("UPDATE engine_match_runs SET status='cancelled',lease_token=NULL,lease_until=NULL WHERE id=$1 AND status IN ('queued','running')")
        .bind(id).execute(pool).await.map_err(anyhow::Error::from)?;
            let series = load(pool, id).await?;
            state.notify_engine_match_update(series.id);
            Ok(series)
        }
    }
}

pub(crate) async fn resume_series(state: &AppState, id: Uuid) -> Result<Series, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let series = sqlite::resume(library, id).await?;
            state.duel_wake.notify_one();
            state.notify_engine_match_update(series.id);
            Ok(series)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let series: Option<Series> = sqlx::query_as(
                "UPDATE engine_match_runs SET
             status='queued',error=NULL,attempts=0,lease_token=NULL,lease_until=NULL
         WHERE id=$1 AND status='cancelled' AND completed_matches<total_matches RETURNING *",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(anyhow::Error::from)?;
            let Some(series) = series else {
                load(pool, id).await?;
                return Err(DomainError::conflict(
                    "Only cancelled engine duels with unfinished matches or blocks can be resumed",
                ));
            };
            state.duel_wake.notify_one();
            state.notify_engine_match_update(series.id);
            Ok(series)
        }
    }
}

pub(crate) async fn delete_series(state: &AppState, id: Uuid) -> Result<(), DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let archived_match = delete_on_library(library, id).await?;
            if let Some(match_id) = archived_match {
                state.wake_browse_match(match_id);
            }
            state.notify_engine_match_update(id);
            Ok(())
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            // Lock the series before reading its latest checkpoint so a concurrent
            // resume cannot add more games or archive the same unit during removal.
            let series: Series =
                sqlx::query_as("SELECT * FROM engine_match_runs WHERE id=$1 FOR UPDATE")
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(anyhow::Error::from)?
                    .ok_or_else(DomainError::missing)?;
            if matches!(series.status.as_str(), "queued" | "running") {
                return Err(DomainError::conflict(
                    "Cancel the engine duel before deleting it",
                ));
            }
            let mut archived_match = None;
            if let Some(saved) = checkpoint::load(&mut *tx, id, series.completed_matches).await? {
                let archive = runner::prepare_archive(
                    &series,
                    series.completed_matches,
                    &saved.into_sgf().await?,
                )
                .await?;
                let imported = store::insert_match_import(
                    &mut tx,
                    ENGINE_DUELS_DATABASE_ID,
                    archive.prepare().await?,
                )
                .await?;
                archived_match = Some(imported.r#match.id);
            }
            sqlx::query("DELETE FROM engine_match_runs WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            if let Some(match_id) = archived_match {
                state.wake_browse_match(match_id);
            }
            state.notify_engine_match_update(id);
            Ok(())
        }
    }
}

/// [`delete_series`] on a library: read the stopped series and its saved
/// games, prepare their archive outside the write, and delete the series in
/// one write if it is still where it was read.
async fn delete_on_library(
    library: &crate::sqlite_store::Store,
    id: Uuid,
) -> Result<Option<Uuid>, DomainError> {
    loop {
        let (series, saved) = sqlite::stopped(library, id).await?;
        let read = sqlite::Read {
            id,
            completed_matches: series.completed_matches,
            last_game: saved
                .as_ref()
                .map(|saved| saved.state.progress.completed_games),
        };
        let archive = match saved {
            Some(saved) => {
                let archive = runner::prepare_archive(
                    &series,
                    series.completed_matches,
                    &saved.into_sgf().await?,
                )
                .await?;
                Some(archive.prepare().await?.into())
            }
            None => None,
        };
        if let Some(archived) = sqlite::remove(library, read, archive).await? {
            return Ok(archived);
        }
    }
}

pub(crate) async fn series_sgf(
    state: &AppState,
    id: Uuid,
    index: i32,
) -> Result<String, DomainError> {
    Ok(stored_sgf(state, id, index).await?)
}

pub(crate) async fn series_library_match(
    state: &AppState,
    id: Uuid,
    index: i32,
) -> Result<MatchSummary, DomainError> {
    let source = stored_sgf(state, id, index).await?;
    let entry = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let hash = format!("{:x}", sha2::Sha256::digest(source.as_bytes()));
            sqlite::match_by_source(library, hash, ENGINE_DUELS_DATABASE_ID).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            store::library_match_by_source(pool, source.as_bytes(), ENGINE_DUELS_DATABASE_ID)
                .await?
        }
    };
    if let Some(entry) = entry {
        return Ok(entry);
    }
    let parse_source = source.clone();
    let imported = tokio::task::spawn_blocking(move || crate::import::parse_sgf(&parse_source))
        .await
        .map_err(anyhow::Error::from)??;
    let restored = store::import_source(
        state,
        &runner::archive_filename(id, index),
        "sgf",
        source.as_bytes(),
        &source,
        &imported,
        Vec::new(),
        ENGINE_DUELS_DATABASE_ID,
    )
    .await?;
    Ok(restored.r#match)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/engine-matches", operation_id="list_engine_matches", params(("before"=Option<Uuid>, Query)), responses((status=200, body=SeriesPage),(status=422, body=ErrorBody)), tag="Engine matches")]
async fn list(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Json<SeriesPage>> {
    Ok(Json(list_series(&state, query.before).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/engine-matches", operation_id="create_engine_match", request_body=CreateSeries, responses((status=201, body=Series),(status=422, body=ErrorBody)), tag="Engine matches")]
async fn create(
    State(state): State<AppState>,
    Json(request): Json<CreateSeries>,
) -> ApiResult<(StatusCode, Json<Series>)> {
    Ok((
        StatusCode::CREATED,
        Json(create_series(&state, request).await?),
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/engine-matches/{id}", params(("id"=Uuid, Path), ("offset"=Option<i32>, Query)), responses((status=200, body=SeriesDetails),(status=404, body=ErrorBody),(status=422, body=ErrorBody)), tag="Engine matches")]
async fn details(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(page): Query<ResultPage>,
) -> ApiResult<Json<SeriesDetails>> {
    Ok(Json(series_details(&state, id, page.offset).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn load(pool: &PgPool, id: Uuid) -> ApiResult<Series> {
    sqlx::query_as(&format!("{SERIES_QUERY} WHERE r.id=$1"))
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(ApiError::missing)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/engine-matches/{id}/cancel", operation_id="cancel_engine_match", params(("id"=Uuid, Path)), responses((status=200, body=Series),(status=404, body=ErrorBody)), tag="Engine matches")]
async fn cancel(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<Json<Series>> {
    Ok(Json(cancel_series(&state, id).await?))
}

/// Queue a cancelled series from its last committed match or money block.
#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/engine-matches/{id}/resume", params(("id"=Uuid, Path)), responses((status=200, body=Series),(status=404, body=ErrorBody),(status=409, body=ErrorBody)), tag="Engine matches")]
async fn resume(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<Json<Series>> {
    Ok(Json(resume_series(&state, id).await?))
}

/// Remove a stopped series. Played games stay in the match database.
#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(delete, path="/api/engine-matches/{id}", operation_id="delete_engine_match", params(("id"=Uuid, Path)), responses((status=204),(status=404, body=ErrorBody),(status=409, body=ErrorBody)), tag="Engine matches")]
async fn remove(State(state): State<AppState>, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    delete_series(&state, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn stored_sgf(state: &AppState, id: Uuid, index: i32) -> ApiResult<String> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::stored_sgf(library, id, index).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => sqlx::query_scalar(
            "SELECT sgf FROM engine_match_results WHERE run_id=$1 AND match_index=$2",
        )
        .bind(id)
        .bind(index)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)?,
    }
    .ok_or_else(ApiError::missing)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/engine-matches/{id}/matches/{index}/sgf", params(("id"=Uuid, Path),("index"=i32, Path)), responses((status=200, body=String),(status=404, body=ErrorBody)), tag="Engine matches")]
async fn sgf(
    State(state): State<AppState>,
    Path((id, index)): Path<(Uuid, i32)>,
) -> ApiResult<impl IntoResponse> {
    let source = series_sgf(&state, id, index).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-go-sgf".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"engine-match-{id}-{index}.sgf\""),
            ),
        ],
        source,
    ))
}

/// Library entry of one played match or money block, for opening it in Analysis.
///
/// Finds the archived entry by its exact source, also after it was moved to another
/// database. An entry deleted from the library is restored under Engine Duels.
#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/engine-matches/{id}/matches/{index}/library", params(("id"=Uuid, Path),("index"=i32, Path)), responses((status=200, body=MatchSummary),(status=404, body=ErrorBody)), tag="Engine matches")]
async fn library_match(
    State(state): State<AppState>,
    Path((id, index)): Path<(Uuid, i32)>,
) -> ApiResult<Json<MatchSummary>> {
    Ok(Json(series_library_match(&state, id, index).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(list, create, details, cancel, resume, remove, sgf, library_match),
    components(schemas(
        CreateSeries,
        Competitor,
        DiceMode,
        DuelFormat,
        SeriesConfig,
        SeriesEngines,
        Series,
        LiveProgress,
        MatchResult,
        MoneyStatistics,
        GameOutcomes,
        SideCostSummary,
        SeriesStatistics,
        SeriesDetails,
        SeriesPage
    ))
)]
pub(crate) struct EngineMatchDoc;
