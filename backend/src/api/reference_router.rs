//! Historical HTTP contract exercised by the PostgreSQL reference tests.
use super::*;
use axum::{
    Router,
    extract::{DefaultBodyLimit, Request},
    middleware::{self, Next},
    routing::{any, get, post},
};
use tower_http::trace::TraceLayer;

pub fn router(state: AppState) -> Router {
    Router::new()
        .merge(crate::settings::routes())
        .merge(crate::configuration::routes())
        .merge(crate::profiles::routes())
        .merge(crate::benchmarks::routes())
        .merge(crate::engine_matches::routes())
        .merge(crate::play::routes())
        .merge(crate::study::routes())
        .merge(crate::match_assessment::routes())
        .merge(crate::recurring_mistakes::routes())
        .merge(crate::opening_book::routes())
        .merge(crate::imported_analysis::routes())
        .merge(crate::analysis_catalog::routes())
        .merge(crate::databases::routes())
        .merge(crate::duplicate_matches::routes())
        .merge(crate::player_directory::routes())
        .merge(crate::move_catalog::routes())
        .merge(crate::position_rollouts::routes())
        .merge(crate::annotations::routes())
        .merge(crate::learning::routes())
        .merge(crate::analysis_statistics::routes())
        .merge(crate::position_browser::routes())
        .merge(crate::similar_positions::routes())
        .merge(crate::position_bookmarks::routes())
        .merge(crate::move_assessments::routes())
        .merge(crate::review_decisions::routes())
        .merge(crate::game_plan::routes())
        .merge(crate::cube_context::routes())
        .merge(crate::move_explanation::routes())
        .route("/api/health", get(health))
        .route("/api/version", get(version))
        .route("/api/imports", post(matches::upload))
        .route("/api/matches", get(matches::matches))
        .route("/api/matches/{id}", get(matches::get_match))
        .route("/api/matches/{id}/games", get(matches::match_games))
        .route(
            "/api/matches/{id}/import-warnings",
            get(matches::match_import_warnings),
        )
        .route("/api/matches/{id}/dice", get(matches::dice))
        .route("/api/matches/{id}/source", get(matches::source))
        .route(
            "/api/matches/{id}/analysis",
            get(analysis::latest_match_analysis).post(analysis::create_match_analysis),
        )
        .route(
            "/api/matches/{id}/analysis/jobs",
            get(analysis::match_analysis_jobs),
        )
        .route("/api/positions", get(matches::positions))
        .route("/api/positions/{id}", get(matches::get_position))
        .route("/api/jobs", post(jobs::create_job))
        .route("/api/jobs/status", post(jobs::job_status_batch))
        .route("/api/jobs/{id}", get(jobs::job))
        .route("/api/jobs/{id}/cancel", post(jobs::cancel_job))
        .merge(crate::analysis_timing::routes())
        .route("/api/jobs/{id}/events", get(jobs::events))
        .route("/api/jobs/{id}/moves", get(analysis::move_analyses))
        .route("/api/openapi.json", get(openapi::openapi))
        .route(
            "/api/database-backup/target-counts",
            get(crate::database_backup::target_counts),
        )
        // Unknown API paths answer with the structured JSON 404.
        .route("/api", any(not_found))
        .route("/api/", any(not_found))
        .route("/api/{*path}", any(not_found))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            database_access,
        ))
        .merge(crate::database_backup::routes().method_not_allowed_fallback(method_not_allowed))
        .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
        // Trace and guard every route, including database backups.
        .layer(middleware::from_fn(crate::local_origin::guard))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn not_found() -> ApiError {
    ApiError::missing()
}

async fn method_not_allowed() -> ApiError {
    ApiError(StatusCode::METHOD_NOT_ALLOWED, "Method not allowed".into())
}

async fn database_access(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> ApiResult<Response> {
    let _access = state.backup.requests.try_read().map_err(|_| {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "Database restoration is in progress".into(),
        )
    })?;
    Ok(next.run(request).await)
}
