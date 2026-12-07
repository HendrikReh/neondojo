use super::*;

#[cfg(any(test, feature = "postgres-reference"))]
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/position-browser", get(search))
        .route(
            "/api/position-browser/analysis-readiness",
            axum::routing::post(analysis_readiness),
        )
        .route(
            "/api/position-filters",
            get(list_filters).post(create_filter),
        )
        .route(
            "/api/position-filters/{id}",
            axum::routing::put(update_filter).delete(delete_filter),
        )
}

pub(super) fn conflict(message: &str) -> ApiError {
    ApiError(StatusCode::CONFLICT, message.into())
}

pub(crate) async fn check_analysis_readiness(
    s: &AppState,
    input: crate::learning::AddPositions,
) -> Result<PositionAnalysisReadiness, crate::domain_error::DomainError> {
    let mut ids = input.validated_ids()?;
    let mut seen = BTreeSet::new();
    ids.retain(|id| seen.insert(*id));
    let resolved = match s.storage() {
        crate::api::StorageRef::Library(library) => {
            crate::learning::saved_position_cards_on_library(library, &ids).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            crate::learning::saved_position_cards(pool, &ids).await?
        }
    };
    let mut result = PositionAnalysisReadiness {
        analysis_required: 0,
        unavailable: 0,
        first_analysis_required: None,
    };
    for id in ids {
        match resolved.get(&id) {
            None => result.unavailable += 1,
            Some(None) => {
                result.analysis_required += 1;
                result.first_analysis_required.get_or_insert(id);
            }
            Some(Some(_)) => {}
        }
    }
    Ok(result)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post,path="/api/position-browser/analysis-readiness",request_body=crate::learning::AddPositions,responses((status=200,body=PositionAnalysisReadiness),(status=422,body=ErrorBody)),tag="Positions")]
pub(super) async fn analysis_readiness(
    State(s): State<AppState>,
    Json(input): Json<crate::learning::AddPositions>,
) -> ApiResult<Json<PositionAnalysisReadiness>> {
    Ok(Json(check_analysis_readiness(&s, input).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(
        search,
        analysis_readiness,
        list_filters,
        create_filter,
        update_filter,
        delete_filter
    ),
    components(schemas(
        PositionFilterDefinition,
        PositionBrowserSort,
        PositionBrowserDirection,
        PositionAnalysisState,
        PositionBrowserPage,
        PositionBrowserHit,
        PositionAnalysisReadiness,
        PositionBrowserNote,
        PositionDeckMembership,
        PositionNativeError,
        SavedPositionFilter,
        CreatePositionFilter,
        UpdatePositionFilter
    ))
)]
pub struct PositionBrowserDoc;
