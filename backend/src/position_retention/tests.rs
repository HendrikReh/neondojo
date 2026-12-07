use super::*;
use crate::{api, engine::Engine, import, store};
use axum::{body::Body, http::Request};
use sqlx::PgPool;
use tower::ServiceExt;

async fn source(pool: &PgPool) -> (Uuid, Uuid) {
    let sgf = "(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:7][ws:0][bs:0];W[31hefe])";
    let result = store::import_match(
        pool,
        "race.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let id = result.r#match.id;
    let position: Uuid = sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO saved_positions(position_uuid) VALUES($1)")
        .bind(position)
        .execute(pool)
        .await
        .unwrap();
    (id, position)
}

async fn bookmark(pool: PgPool, position: Uuid, method: &str) -> u16 {
    api::router(api::AppState::new(pool, Engine::new("unused".into())))
        .oneshot(
            Request::builder()
                .method(method)
                .uri(format!("/api/positions/{position}/bookmark"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status()
        .as_u16()
}




