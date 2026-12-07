//! Stable played-event identities, independent of engine analysis runs.
use crate::api::AppState;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::{ApiResult, ErrorBody};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path};
#[cfg(any(test, feature = "postgres-reference"))]
use anyhow::Context;
use anyhow::Result;
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{Postgres, QueryBuilder};
#[cfg(any(test, feature = "postgres-reference"))]
use std::collections::HashMap;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

pub(crate) mod sqlite;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct StoredMove {
    pub id: Uuid,
    pub match_uuid: Uuid,
    pub game_no: i32,
    /// One-based actual source event, including explicit cube actions.
    pub move_no: i32,
    #[cfg_attr(any(test, feature = "postgres-reference"), schema(value_type=String, examples("checker", "cube", "resign")))]
    pub kind: String,
    pub player: i32,
    pub notation: String,
    /// Checker notes use this canonical position occurrence; cube notes use id.
    pub position_uuid: Option<Uuid>,
    pub board: Vec<i32>,
    pub dice: Vec<i32>,
    pub position_id: String,
    pub gnubg_match_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct GameDecisions {
    pub game_id: Uuid,
    pub game_no: i32,
    pub items: Vec<StoredMove>,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/matches/{id}/games/{game_no}/decisions",
            get(game_decisions),
        )
        .route("/api/moves/{id}", get(get_move))
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Persist played source moves in the caller's transaction.
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn insert_moves(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    match_id: Uuid,
    moves: &[crate::import::sgf::SourceMove],
) -> Result<()> {
    let positions: Vec<(Uuid, i32, i32)> =
        sqlx::query_as("SELECT id,game_no,ply FROM positions WHERE match_uuid=$1")
            .bind(match_id)
            .fetch_all(&mut **tx)
            .await?;
    let positions: HashMap<_, _> = positions
        .into_iter()
        .map(|(id, game, ply)| ((game, ply), id))
        .collect();
    let moves = moves
        .iter()
        .map(|event| {
            let position_uuid = event
                .checker_ply
                .map(|ply| {
                    positions
                        .get(&(event.game_no, ply))
                        .copied()
                        .context("Source checker position is missing from the library")
                })
                .transpose()?;
            Ok((event, position_uuid))
        })
        .collect::<Result<Vec<_>>>()?;
    for batch in moves.chunks(500) {
        let mut query = QueryBuilder::<Postgres>::new(
            "INSERT INTO match_moves(match_uuid,game_no,move_no,kind,player,notation,position_uuid,board,dice,position_id,gnubg_match_id) ",
        );
        query.push_values(batch, |mut row, (event, position_uuid)| {
            row.push_bind(match_id)
                .push_bind(event.game_no)
                .push_bind(event.move_no)
                .push_bind(event.kind)
                .push_bind(event.player)
                .push_bind(&event.notation)
                .push_bind(*position_uuid)
                .push_bind(&event.board)
                .push_bind(event.dice.to_vec())
                .push_bind(&event.position_id)
                .push_bind(&event.match_id);
        });
        query.push(" ON CONFLICT(match_uuid,game_no,move_no) DO NOTHING");
        query.build().execute(&mut **tx).await?;
    }
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Remove tail moves after rewinding a live play session while preserving surviving move identities.
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn trim_moves(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    match_id: Uuid,
    games: &[crate::model::MatchGame],
    moves: &[crate::import::sgf::SourceMove],
) -> Result<()> {
    let mut max_move_by_game: HashMap<i32, i32> = HashMap::new();
    for event in moves {
        max_move_by_game
            .entry(event.game_no)
            .and_modify(|max_no| *max_no = (*max_no).max(event.move_no))
            .or_insert(event.move_no);
    }
    for game in games {
        let max_move_no = max_move_by_game.get(&game.game_no).copied().unwrap_or(0);
        sqlx::query("DELETE FROM match_moves WHERE match_uuid=$1 AND game_no=$2 AND move_no>$3")
            .bind(match_id)
            .bind(game.game_no)
            .bind(max_move_no)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

pub(crate) async fn load_game_decisions(
    state: &AppState,
    id: Uuid,
    game_no: i32,
) -> Result<GameDecisions, crate::domain_error::DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(_) => sqlite::game_decisions(state, id, game_no).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
            crate::play::require_review_available_on(&mut *tx, id).await?;
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM matches WHERE id=$1)")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(anyhow::Error::from)?;
            if !exists {
                return Err(crate::domain_error::DomainError::missing());
            }
            let game_id: Option<Uuid> =
                sqlx::query_scalar("SELECT id FROM match_games WHERE match_uuid=$1 AND game_no=$2")
                    .bind(id)
                    .bind(game_no)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(anyhow::Error::from)?;
            let game_id = game_id.ok_or_else(crate::domain_error::DomainError::missing)?;
            let items = sqlx::query_as(
                "SELECT * FROM match_moves WHERE match_uuid=$1 AND game_no=$2 ORDER BY move_no",
            )
            .bind(id)
            .bind(game_no)
            .fetch_all(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(GameDecisions {
                game_id,
                game_no,
                items,
            })
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/matches/{id}/games/{game_no}/decisions",params(("id"=Uuid,Path),("game_no"=i32,Path)),responses((status=200,body=GameDecisions),(status=404,body=ErrorBody),(status=422,body=ErrorBody),(status=503,body=ErrorBody)),tag="Library")]
async fn game_decisions(
    State(state): State<AppState>,
    Path((id, game_no)): Path<(Uuid, i32)>,
) -> ApiResult<Json<GameDecisions>> {
    Ok(Json(load_game_decisions(&state, id, game_no).await?))
}

pub(crate) async fn load_move(
    state: &AppState,
    id: Uuid,
) -> Result<StoredMove, crate::domain_error::DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(_) => sqlite::load_move(state, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let event: Option<StoredMove> = sqlx::query_as("SELECT * FROM match_moves WHERE id=$1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(anyhow::Error::from)?;
            let event = event.ok_or_else(crate::domain_error::DomainError::missing)?;
            crate::play::require_review_available(pool, event.match_uuid).await?;
            Ok(event)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/moves/{id}",params(("id"=Uuid,Path)),responses((status=200,body=StoredMove),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Library")]
async fn get_move(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<StoredMove>> {
    Ok(Json(load_move(&state, id).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(game_decisions, get_move),
    components(schemas(StoredMove, GameDecisions))
)]
pub struct MoveCatalogDoc;
