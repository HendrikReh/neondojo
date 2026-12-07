use super::AppState;
#[cfg(any(test, feature = "postgres-reference"))]
use super::matches::GameScope;
use super::matches::{limit, validate_game};
#[cfg(any(test, feature = "postgres-reference"))]
use super::{ApiError, ApiResult, ErrorBody};
use crate::domain_error::DomainError;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path, Query};
use crate::{model::*, store};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{extract::State, http::StatusCode};
use serde::Deserialize;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum MatchAnalysisEngine {
    Gnubg,
    /// NeonGammon: the in-process Rust port of the NeonGammon wheel.
    #[serde(rename = "neongammon")]
    NeonGammonNative,
    Tachiai,
    Puretd,
}

impl MatchAnalysisEngine {
    pub(crate) fn id(&self) -> &'static str {
        crate::engines::EngineId::from(self).id()
    }
}

impl From<&MatchAnalysisEngine> for crate::engines::EngineId {
    fn from(engine: &MatchAnalysisEngine) -> Self {
        match engine {
            MatchAnalysisEngine::Gnubg => Self::Gnubg,
            MatchAnalysisEngine::NeonGammonNative => Self::NeonGammonNative,
            MatchAnalysisEngine::Tachiai => Self::TachiAi,
            MatchAnalysisEngine::Puretd => Self::PureTd,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct MatchAnalysisRequest {
    /// Analyze one source game in its original match context; omitted means the whole match.
    pub game_no: Option<i32>,
    /// Provider for this job; omitted uses the saved analysis engine.
    pub engine_id: Option<MatchAnalysisEngine>,
    /// Verified checker and cube depth of the selected engine. Omitted uses saved analysis depth.
    #[serde(default)]
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(minimum = 1, maximum = 5)
    )]
    pub plies: Option<i32>,
}

pub(crate) async fn submit_match_analysis(
    state: &AppState,
    id: Uuid,
    request: MatchAnalysisRequest,
) -> Result<Job, DomainError> {
    crate::play::require_review_available_in(state, id).await?;
    submit_match_analysis_checked(state, id, request).await
}

async fn submit_match_analysis_checked(
    state: &AppState,
    id: Uuid,
    request: MatchAnalysisRequest,
) -> Result<Job, DomainError> {
    let source = store::get_match_on(state, id)
        .await?
        .ok_or_else(DomainError::missing)?;
    if !source.source_available {
        return Err(DomainError::invalid(
            "The source match was removed; analyze the saved position instead",
        ));
    }
    let engine_id = request.engine_id.as_ref().map(MatchAnalysisEngine::id);
    let (settings, snapshot) =
        crate::settings::snapshot_for_analysis(state, request.plies, engine_id)
            .await
            .map_err(|e| DomainError::invalid(format!("Engine unavailable: {e:#}")))?;
    let plies = request.plies.unwrap_or(settings.analysis_plies);
    if !crate::configuration::engine_depths(&snapshot.engine_id, "analysis").contains(&plies) {
        return Err(DomainError::invalid(
            "Depth is not verified for the selected engine",
        ));
    }
    let games = validate_game(state, id, request.game_no).await?;
    if snapshot
        .provider()
        .is_some_and(crate::engines::EngineId::is_neongammon)
        && source.match_length > 0
    {
        for game in games
            .iter()
            .filter(|game| request.game_no.is_none_or(|n| game.game_no == n))
        {
            crate::engines::ensure_supported_away(
                source.match_length - game.white_score,
                source.match_length - game.black_score,
            )
            .map_err(|e| DomainError::invalid(format!("{e:#}")))?;
        }
    }
    let total = if request.game_no.is_some() {
        1
    } else {
        games.len() as i32
    };
    let job = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            crate::match_jobs::sqlite::create_match_job(
                library,
                id,
                plies,
                total,
                request.game_no,
                snapshot,
            )
            .await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            store::create_match_job_scoped(pool, id, plies, total, request.game_no, &snapshot)
                .await?
        }
    };
    state.notify_job_status(job.id);
    state.wake.notify_one();
    Ok(job)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/matches/{id}/analysis", params(("id"=Uuid, Path)), request_body=MatchAnalysisRequest, responses((status=202, body=Job),(status=404,body=ErrorBody),(status=422,body=ErrorBody)), tag="Match analysis")]
pub(super) async fn create_match_analysis(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    payload: Result<Json<MatchAnalysisRequest>, ApiError>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    crate::play::require_review_available_in(&state, id).await?;
    let Json(request) = payload?;
    Ok((
        StatusCode::ACCEPTED,
        Json(submit_match_analysis_checked(&state, id, request).await?),
    ))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub struct MatchAnalysisQuery {
    /// One-based source game number; omitted means the whole match.
    pub game_no: Option<i32>,
    /// Provider whose status to show; omitted uses the saved analysis engine.
    pub engine_id: Option<MatchAnalysisEngine>,
}

pub(crate) async fn get_latest_match_analysis(
    state: &AppState,
    id: Uuid,
    query: MatchAnalysisQuery,
) -> Result<Option<Job>, DomainError> {
    crate::play::require_review_available_in(state, id).await?;
    get_latest_match_analysis_checked(state, id, query).await
}

async fn get_latest_match_analysis_checked(
    state: &AppState,
    id: Uuid,
    query: MatchAnalysisQuery,
) -> Result<Option<Job>, DomainError> {
    let game_no = query.game_no;
    validate_game(state, id, game_no).await?;
    let engine_id = query.engine_id.as_ref().map(MatchAnalysisEngine::id);
    Ok(match state.storage() {
        crate::api::StorageRef::Library(library) => {
            library
                .read(move |db| {
                    crate::match_jobs::sqlite::latest_match_job(db, id, game_no, engine_id)
                })
                .await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            store::latest_match_job_scoped(pool, id, game_no, engine_id).await?
        }
    })
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/matches/{id}/analysis", params(("id"=Uuid, Path), MatchAnalysisQuery), responses((status=200, body=Option<Job>,description="Latest analysis job for the selected engine and scope, or null if none has been submitted. Includes persisted partial summary during execution."),(status=404,body=ErrorBody),(status=422,body=ErrorBody)), tag="Match analysis")]
pub(super) async fn latest_match_analysis(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    query: Result<Query<MatchAnalysisQuery>, ApiError>,
) -> ApiResult<Json<Option<Job>>> {
    crate::play::require_review_available_in(&state, id).await?;
    let Query(query) = query?;
    Ok(Json(
        get_latest_match_analysis_checked(&state, id, query).await?,
    ))
}

pub(crate) async fn get_match_analysis_jobs(
    state: &AppState,
    id: Uuid,
    game_no: Option<i32>,
) -> Result<Vec<AnalysisComparisonRun>, DomainError> {
    crate::play::require_review_available_in(state, id).await?;
    get_match_analysis_jobs_checked(state, id, game_no).await
}

async fn get_match_analysis_jobs_checked(
    state: &AppState,
    id: Uuid,
    game_no: Option<i32>,
) -> Result<Vec<AnalysisComparisonRun>, DomainError> {
    if game_no.is_some() {
        validate_game(state, id, game_no).await?;
    } else {
        store::get_match_on(state, id)
            .await?
            .ok_or_else(DomainError::missing)?;
    }
    let mut runs = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            library
                .read(move |db| crate::match_jobs::sqlite::comparison_runs(db, id, game_no))
                .await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            store::match_analysis_jobs_for_scope(pool, id, game_no).await?
        }
    };
    if let Some(game_no) = game_no {
        for run in runs
            .iter_mut()
            .filter(|run| run.job.game_no.is_none() && run.game_summary.is_none())
        {
            let statistics = crate::analysis_statistics::load_statistics(state, run.job.id).await?;
            run.game_summary = statistics
                .games
                .into_iter()
                .find(|game| {
                    game.game_no == game_no && game.analyzed && game.error_breakdown.is_some()
                })
                .and_then(|game| game.summary);
        }
    }
    Ok(runs)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/matches/{id}/analysis/jobs", params(("id"=Uuid, Path), ("game_no"=Option<i32>, Query, description="One-based source game number; omitted means the whole match.")), responses((status=200, body=Vec<AnalysisComparisonRun>,description="Current analysis jobs for the selected game or whole match, newest first. For a selected game, includes its checkpoint from completed whole-match analyses. Returns the latest job for each provider, depth, status and source scope."),(status=404,body=ErrorBody),(status=422,body=ErrorBody)), tag="Match analysis")]
pub(super) async fn match_analysis_jobs(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    query: Result<Query<GameScope>, ApiError>,
) -> ApiResult<Json<Vec<AnalysisComparisonRun>>> {
    crate::play::require_review_available_in(&state, id).await?;
    let Query(query) = query?;
    Ok(Json(
        get_match_analysis_jobs_checked(&state, id, query.game_no).await?,
    ))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub struct MoveAnalysisQuery {
    /// Restrict decisions to one source game.
    pub game_no: Option<i32>,
    /// Continue after a move-analysis row ID, keeping the same filters.
    pub after: Option<i64>,
    /// Page size 1–100, defaults to 50.
    pub limit: Option<i64>,
    /// Exclude forced/unavailable decisions and apply the configured Questionable threshold.
    #[serde(default)]
    pub errors_only: bool,
    /// 0 = White, 1 = Black.
    pub player: Option<i32>,
    /// checker or cube; omitted means both.
    pub kind: Option<String>,
    /// Exact error severity; combined with all other filters.
    pub severity: Option<MoveSeverity>,
}

pub(crate) async fn list_move_analyses(
    state: &AppState,
    id: Uuid,
    query: MoveAnalysisQuery,
) -> Result<MoveAnalysisPage, DomainError> {
    let job = super::jobs::job_in(state, id)
        .await?
        .ok_or_else(DomainError::missing)?;
    crate::play::require_job_review_available_in(state, &job).await?;
    if job.kind != "match" {
        return Err(DomainError::invalid("This job is not a match analysis"));
    }
    if query.after.is_some_and(|n| n < 0)
        || query.player.is_some_and(|n| !(0..=1).contains(&n))
        || query
            .kind
            .as_deref()
            .is_some_and(|k| k != "checker" && k != "cube")
    {
        return Err(DomainError::invalid(
            "Invalid analysis cursor, player or kind",
        ));
    }
    if let Some(game_no) = query.game_no {
        if job.game_no.is_some_and(|n| n != game_no) {
            return Err(DomainError::invalid(
                "game_no does not match this job's scope",
            ));
        }
        validate_game(
            state,
            job.match_uuid.ok_or_else(DomainError::missing)?,
            Some(game_no),
        )
        .await?;
    }
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let thresholds = library
                .read(|db| {
                    Ok::<_, anyhow::Error>(crate::configuration::sqlite::error_thresholds(db)?)
                })
                .await?;
            if let Some(after) = query.after.filter(|n| *n > 0) {
                let row = library
                    .read(move |db| crate::match_jobs::sqlite::move_cursor(db, after))
                    .await?;
                check_cursor(id, &query, thresholds, row)?;
            }
            let filter = crate::match_jobs::sqlite::MoveFilter {
                job_id: id,
                after: query.after.unwrap_or(0),
                limit: limit(query.limit)?,
                errors_only: query.errors_only,
                player: query.player,
                kind: query.kind,
                game_no: query.game_no,
                severity: query.severity.map(MoveSeverity::as_str),
                thresholds,
            };
            Ok(library
                .read(move |db| crate::match_jobs::sqlite::move_page(db, &filter))
                .await?)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let thresholds = crate::configuration::store::error_thresholds(pool).await?;
            if let Some(after) = query.after.filter(|n| *n > 0) {
                let row: Option<(Uuid, i32, i32, String, f64, String)> = sqlx::query_as(
            "SELECT job_id,game_no,player,kind,equity_loss,COALESCE(data->>'evaluation_status','') FROM move_analyses WHERE id=$1",
        )
        .bind(after)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)?;
                check_cursor(id, &query, thresholds, row)?;
            }
            Ok(store::move_analyses_with_thresholds(
                pool,
                id,
                query.after.unwrap_or(0),
                limit(query.limit)?,
                query.errors_only,
                query.player,
                query.kind.as_deref(),
                query.game_no,
                query.severity.map(MoveSeverity::as_str),
                thresholds,
            )
            .await?)
        }
    }
}

/// Refuse a cursor that names an unknown decision or one the filters exclude.
fn check_cursor(
    id: Uuid,
    query: &MoveAnalysisQuery,
    thresholds: crate::configuration::ErrorThresholds,
    row: Option<crate::match_jobs::sqlite::CursorRow>,
) -> Result<(), DomainError> {
    let Some((job_id, game_no, player, kind, loss, evaluation_status)) = row else {
        return Err(DomainError::invalid("Unknown cursor"));
    };
    let severity = if matches!(evaluation_status.as_str(), "forced" | "unavailable") {
        MoveSeverity::None
    } else {
        thresholds.classify(loss)
    };
    if job_id != id
        || query.game_no.is_some_and(|n| n != game_no)
        || query.player.is_some_and(|n| n != player)
        || query.kind.as_ref().is_some_and(|k| *k != kind)
        || (query.errors_only && severity == MoveSeverity::None)
        || query.severity.is_some_and(|grade| grade != severity)
    {
        return Err(DomainError::invalid("Cursor does not match the filters"));
    }
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/jobs/{id}/moves", params(("id"=Uuid, Path),MoveAnalysisQuery), responses((status=200,body=MoveAnalysisPage),(status=404,body=ErrorBody),(status=422,body=ErrorBody)), tag="Match analysis")]
pub(super) async fn move_analyses(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<MoveAnalysisQuery>,
) -> ApiResult<Json<MoveAnalysisPage>> {
    Ok(Json(list_move_analyses(&state, id, query).await?))
}
