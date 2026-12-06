//! Shared helpers for the integration test targets. Each target that uses them
//! declares `mod support;`; not every target needs every helper.
#![allow(dead_code, unused_imports)]
mod historical_schema;
pub use historical_schema::{insert_historical_match, insert_opening_checker, migrate_through};

use axum::{Router, body::Body, http::Request};
use http_body_util::BodyExt;
use neondojo::{
    api::{self, AppState},
    engine::Engine,
    import, store,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

/// Default GNUbg engine snapshot for integration test job creation.
pub fn gnubg_snapshot() -> neondojo::settings::EngineSnapshot {
    neondojo::settings::EngineSnapshot::gnubg(
        std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()),
    )
}

/// Complete valid `PlaySession` JSON for raw `play_sessions` test fixtures,
/// applying any top-level fields from `overrides`.
pub fn play_session_json(id: Uuid, overrides: Value) -> Value {
    let mut value = json!({
        "opponent": "bot",
        "manual_dice": false,
        "can_take_back": false,
        "take_back_count": 0,
        "paused": false,
        "engine_snapshots": {
            "rules": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null },
            "bot": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null },
            "analysis": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null }
        },
        "library_match_id": null,
        "learning_used": false,
        "game_learning_used": false,
        "money_session_ended": false,
        "match_forfeited": false,
        "review": null,
        "play_mode": "competition",
        "tutor_threshold": 0.04,
        "error_thresholds": { "questionable": 0.005, "error": 0.02, "blunder": 0.08, "large_blunder": 0.12 },
        "training_auto_analysis": false,
        "analysis_plies": 1,
        "pending_decision": null,
        "decisions": [],
        "id": id,
        "version": 1,
        "human_player": 0,
        "human_name": "Human",
        "match_length": 5,
        "bearoff_direction": "right",
        "engine": { "id": "gnubg", "version": "fixture", "plies": 1 },
        "position": {
            "id": id,
            "match_uuid": id,
            "ordinal": 0,
            "game_no": 1,
            "ply": 0,
            "player": 0,
            "dice": [],
            "board": [],
            "position_id": "",
            "gnubg_match_id": "",
            "notation": ""
        },
        "phase": "move",
        "can_double": false,
        "legal_moves": [],
        "history": [],
        "scores": [0, 0],
        "game_no": 1,
        "winner": null,
        "opening": null
    });
    if let (Some(base), Some(extra)) = (value.as_object_mut(), overrides.as_object()) {
        for (key, val) in extra {
            base.insert(key.clone(), val.clone());
        }
    }
    value
}

/// The API router with an engine path. Tests pass a path that cannot be
/// launched when the behavior under test must not start GNUbg.
pub fn app(pool: &PgPool, engine: &str) -> Router {
    api::router(AppState::new(pool.clone(), Engine::new(engine.into())))
}

/// Selects GNUbg for analysis and play. NeonGammon (native) is the default
/// engine of a new library (migration 0113); tests of GNUbg behavior select
/// GNUbg first. Reading the settings creates them with the app's GNUbg path.
pub async fn use_gnubg(app: &Router, pool: &PgPool) {
    let (status, settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    assert_eq!(status, 200, "{settings}");
    sqlx::query("UPDATE app_settings SET analysis_engine='gnubg',play_engine='gnubg'")
        .execute(pool)
        .await
        .unwrap();
}

/// Sends `body` as JSON, including a literal `null`. A response body that is
/// not JSON becomes `Value::Null`.
pub async fn call(app: Router, method: &str, uri: &str, body: Value) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    respond(app, request).await
}

/// Like [`call`], but `Value::Null` sends an empty body.
pub async fn send(app: &Router, method: &str, uri: &str, body: Value) -> (u16, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        })
        .unwrap();
    respond(app.clone(), request).await
}

async fn respond(app: Router, request: Request<Body>) -> (u16, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Waits until `count` sessions of this test database wait for a heavyweight
/// lock (relation, row, transaction or advisory) with a query matching the
/// SQL `LIKE` pattern. Tests observe the lock wait instead of sleeping.
pub async fn wait_for_lock_waiters(pool: &PgPool, query: &str, count: i64) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity WHERE datname=current_database()
                 AND wait_event_type='Lock' AND query LIKE $1",
            )
            .bind(query)
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting >= count {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{count} sessions should wait for a lock on {query}"));
}

/// Two seven-point-match games between Alice and Bob with one opening move
/// each, imported as SGF and then marked as an XG import.
pub const FOREIGN_SOURCE: &str = "(;GM[6]PW[Alice]PB[Bob]MI[length:7];W[31hefe])(;GM[6]PW[Alice]PB[Bob]MI[length:7][ws:1];W[31hefe])";

/// Imports [`FOREIGN_SOURCE`] with one eXtreme Gammon checker analysis on the
/// first decision of each game. Returns the match and the analysis row IDs.
pub async fn foreign_analysis(pool: &PgPool) -> (Uuid, Vec<Uuid>) {
    let id = store::import_match(
        pool,
        "foreign.sgf",
        "sgf",
        FOREIGN_SOURCE.as_bytes(),
        FOREIGN_SOURCE,
        &import::parse_sgf(FOREIGN_SOURCE).unwrap(),
    )
    .await
    .unwrap()
    .r#match
    .id;
    (id, add_foreign_analysis(pool, id).await)
}

pub async fn add_foreign_analysis(pool: &PgPool, id: Uuid) -> Vec<Uuid> {
    sqlx::query("UPDATE matches SET format='xg',imported_analysis_loaded=true WHERE id=$1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    let mut ids = vec![];
    for game in 1..=2 {
        let (position_id, gnubg_match_id): (String, String) = sqlx::query_as(
            "SELECT position_id,gnubg_match_id FROM positions WHERE match_uuid=$1 AND game_no=$2",
        )
        .bind(id)
        .bind(game)
        .fetch_one(pool)
        .await
        .unwrap();
        let record = json!({"game_no":game,"source_move_no":1,"checker_ply":1,"position_id":position_id,"gnubg_match_id":gnubg_match_id,"dice":[3,1],"kind":"checker","player":0,"played":"8/5 6/5","engine":"eXtreme Gammon","engine_version":"2.19","method":"evaluation","depth":"XGRoller++","depth_plies":null,"candidates":[{"rank":1,"notation":"6/3 6/5","equity":0.2,"equity_kind":"cubeful","probabilities":{},"depth":"XGRoller++","raw":{}},{"rank":2,"notation":"8/5 6/5","equity":0.0,"equity_kind":"cubeful","probabilities":{},"raw":{}}],"cube":null,"raw":{}});
        ids.push(insert_opening_checker(pool, id, game, &record).await);
    }
    ids
}

/// Keeps the `progress` events of jobs that finish in this test database.
/// Finishing a job normally deletes them (migration 0094); tests that check
/// which progress events a running job commits read them after it finished.
pub async fn keep_finished_job_progress(pool: &PgPool) {
    sqlx::query("ALTER TABLE jobs DISABLE TRIGGER jobs_prune_finished_progress")
        .execute(pool)
        .await
        .unwrap();
}
