//! Explicit collection membership for an exact imported position occurrence.
use crate::api::AppState;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::{ApiError, ApiResult};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::Json;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::Path;
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{Router, extract::State, http::StatusCode, routing::get};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{Postgres, Transaction};
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

mod sqlite;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PositionBookmark {
    /// UUID of the exact imported occurrence, retaining its player and source context.
    pub position_id: Uuid,
    pub saved: bool,
    pub saved_at: Option<DateTime<Utc>>,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/positions/{id}/bookmark",
        get(get_bookmark).put(save_bookmark).delete(remove_bookmark),
    )
}

#[cfg(any(test, feature = "postgres-reference"))]
fn position_id(path: Result<Path<Uuid>, ApiError>) -> ApiResult<Uuid> {
    path.map(|Path(id)| id).map_err(ApiError::into_invalid)
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn lock_position(tx: &mut Transaction<'_, Postgres>, id: Uuid) -> ApiResult<()> {
    // Library deletion locks the owning match before cascading to positions.
    // Take the same order, including reads, to give a coherent existence check.
    let owner = crate::position_retention::lock_owner(tx, id).await?;
    owner.ok_or_else(ApiError::missing)?;
    let position: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM positions WHERE id=$1 FOR KEY SHARE")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(anyhow::Error::from)?;
    position.ok_or_else(ApiError::missing)?;
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn load_bookmark(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> ApiResult<PositionBookmark> {
    let saved_at =
        sqlx::query_scalar("SELECT saved_at FROM saved_positions WHERE position_uuid=$1")
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(anyhow::Error::from)?;
    Ok(PositionBookmark {
        position_id: id,
        saved: saved_at.is_some(),
        saved_at,
    })
}

pub(crate) async fn read_bookmark(
    state: &AppState,
    id: Uuid,
) -> Result<PositionBookmark, crate::domain_error::DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::read(library, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            lock_position(&mut tx, id).await?;
            let bookmark = load_bookmark(&mut tx, id).await?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(bookmark)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/positions/{id}/bookmark", params(("id"=Uuid, Path)), responses((status=200, body=PositionBookmark),(status=404, body=ErrorBody),(status=422, body=ErrorBody)), tag="Positions")]
async fn get_bookmark(
    State(state): State<AppState>,
    path: Result<Path<Uuid>, ApiError>,
) -> ApiResult<Json<PositionBookmark>> {
    let id = position_id(path)?;
    Ok(Json(read_bookmark(&state, id).await?))
}

pub(crate) async fn create_bookmark(
    state: &AppState,
    id: Uuid,
) -> Result<PositionBookmark, crate::domain_error::DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let bookmark = sqlite::create(library, id).await?;
            state.wake_browse_saved_positions();
            Ok(bookmark)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            lock_position(&mut tx, id).await?;
            sqlx::query("INSERT INTO saved_positions(position_uuid) VALUES($1) ON CONFLICT(position_uuid) DO NOTHING")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
            crate::position_game_plans::refresh(&mut tx, Some(id))
                .await
                .map_err(anyhow::Error::from)?;
            crate::imported_analysis::projections::refresh(&mut tx, Some(id)).await?;
            let bookmark = load_bookmark(&mut tx, id).await?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            state.wake_browse_saved_positions();
            Ok(bookmark)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put, path="/api/positions/{id}/bookmark", params(("id"=Uuid, Path)), responses((status=200, body=PositionBookmark, description="Explicitly save this occurrence. Repeated saves retain its original saved_at."),(status=404, body=ErrorBody),(status=422, body=ErrorBody)), tag="Positions")]
async fn save_bookmark(
    State(state): State<AppState>,
    path: Result<Path<Uuid>, ApiError>,
) -> ApiResult<Json<PositionBookmark>> {
    let id = position_id(path)?;
    Ok(Json(create_bookmark(&state, id).await?))
}

pub(crate) async fn delete_bookmark(
    state: &AppState,
    id: Uuid,
) -> Result<(), crate::domain_error::DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::delete(library, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            lock_position(&mut tx, id).await?;
            sqlx::query("DELETE FROM saved_positions WHERE position_uuid=$1")
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(())
        }
    }
}

pub(crate) async fn batch_delete_bookmarks(
    state: &AppState,
    position_ids: Vec<Uuid>,
) -> Result<u64, crate::domain_error::DomainError> {
    if position_ids.is_empty() || position_ids.len() > 200 {
        return Err(crate::domain_error::DomainError::invalid(
            "position_ids must contain 1..200 UUIDs",
        ));
    }
    let mut unique: Vec<Uuid> = position_ids
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    unique.sort_unstable();
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::delete_many(library, unique).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            // Lock owning matches in deterministic UUID order to avoid deadlocks with match deletion.
            let _owners: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM matches
         WHERE id IN (SELECT match_uuid FROM positions WHERE id=ANY($1))
         ORDER BY id FOR KEY SHARE",
            )
            .bind(&unique)
            .fetch_all(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
            let deleted = sqlx::query("DELETE FROM saved_positions WHERE position_uuid=ANY($1)")
                .bind(&unique)
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?
                .rows_affected();
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(deleted)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(delete, path="/api/positions/{id}/bookmark", params(("id"=Uuid, Path)), responses((status=204, description="Remove collection membership while retaining the source position, notes, analysis and learning cards. Repeated removal succeeds for an existing position."),(status=404, body=ErrorBody),(status=422, body=ErrorBody)), tag="Positions")]
async fn remove_bookmark(
    State(state): State<AppState>,
    path: Result<Path<Uuid>, ApiError>,
) -> ApiResult<StatusCode> {
    let id = position_id(path)?;
    delete_bookmark(&state, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(get_bookmark, save_bookmark, remove_bookmark),
    components(schemas(PositionBookmark))
)]
pub struct PositionBookmarksDoc;
