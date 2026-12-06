#![allow(dead_code)]
pub use crate::support::call;
use neondojo::{
    api::{self, AppState},
    engine::Engine,
};
use serde_json::{Value, json};
use sqlx::PgPool;

pub fn config() -> Value {
    let columns = vec![
        "id",
        "white",
        "white_pr",
        "black",
        "black_pr",
        "play_mode",
        "match_length",
        "score",
        "played_at",
        "created_at",
        "tournament",
        "position_count",
        "analysis_status",
        "tags",
        "comment",
    ];
    json!({"schema_version":1,
        "general":{"player_name":"","locale":"de","play_sounds":false},
        "analysis":{"engine":"gnubg","plies":3,"scope":"game","search_filter":"engine_default","error_thresholds":{"questionable":0.005,"error":0.02,"blunder":0.08,"large_blunder":0.12}},
        "play":{"engine":"gnubg","plies":1,"top_two":false,"default_mode":"coach","tutor_threshold":0.04,"training_auto_analysis":true,"human_player":0,"match_length":7},
        "appearance":{"ui_theme":"graphite","mode":"system","board_theme":"walnut","bearoff_direction":"right","board_view":"arrows"},
        "opening_book":{"provider":"off","path":"/unused/client/book","xg_path":"/unused/client/xg"},
        "library":{"database_id":"00000000-0000-0000-0000-000000000001","filters":{"q":"","player":"","date_from":"","date_to":"","date_field":"played","tag":"","comment":"","position_id":"","tournament":"","round":"","match_name":"","match_type":"","result":"","match_points_min":"","match_points_max":""},"sort":"created_at","direction":"desc","visible_columns":columns,"column_order":columns,"column_widths":null},
        "positions":{"definition":{"schema_version":1,"sort":"match"},"show_played":false,"column_widths":null,"visible_columns":["origin","game","ply","player","dice","score","loss"]},
        "learning":{"deck_id":"__all__","filters":{"q":"","player":"","tag":"","comment":"","position_id":"","kind":"","status":""},"generation":{"min_loss":0.04,"player":""}},
        "annotations":{"filters":null},"review":{"player":"","kind":"","severity":"","errors_only":true}})
}
pub async fn initialized(pool: &PgPool, native: bool) -> (axum::Router, Value) {
    let app = api::router(AppState::new(
        pool.clone(),
        Engine::new(if native {
            std::env::var("GNUBG_BIN").unwrap_or("gnubg".into())
        } else {
            "/missing/gnubg".into()
        }),
    ));
    let (code, _) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    assert_eq!(code, 200);
    let (_, book) = call(app.clone(), "GET", "/api/opening-book", Value::Null).await;
    let mut book_config = book["config"].clone();
    book_config["provider"] = json!("off");
    let (code, book) = call(app.clone(), "PUT", "/api/opening-book", book_config).await;
    assert_eq!(code, 200, "{book}");
    let (code, current) = call(app.clone(), "GET", "/api/configuration", Value::Null).await;
    assert_eq!(code, 200, "{current}");
    let mut desired = config();
    desired["opening_book"] = json!({
        "provider": book["config"]["provider"],
        "path": book["config"]["path"],
        "xg_path": book["config"]["xg_path"],
    });
    if !native {
        desired["analysis"]["engine"] =
            current["current_configuration"]["analysis"]["engine"].clone();
        desired["play"]["engine"] = current["current_configuration"]["play"]["engine"].clone();
    }
    let profile_id = current["active_profile"]["id"].as_str().unwrap();
    let (code, state) = call(
        app.clone(),
        "PUT",
        &format!("/api/profiles/{profile_id}/snapshot"),
        json!({
            "expected_state_revision": current["revision"],
            "expected_profile_revision": current["active_profile"]["revision"],
            "configuration": desired,
        }),
    )
    .await;
    assert_eq!(code, 200, "{state}");
    let (code, state) = call(app.clone(), "GET", "/api/configuration", Value::Null).await;
    assert_eq!(code, 200, "{state}");
    (app, state)
}
pub async fn create(app: &axum::Router, state: &Value, name: &str, config: Value) -> Value {
    let (code, result) = call(
        app.clone(),
        "POST",
        "/api/profiles",
        json!({"name":name,"expected_state_revision":state["revision"],"configuration":config}),
    )
    .await;
    assert_eq!(code, 200, "{result}");
    result
}
pub fn activate(state: &Value, target: &Value, action: &str) -> Value {
    json!({"expected_state_revision":state["revision"],"expected_target_revision":target["revision"],"expected_source_revision":state["active_profile"]["revision"],"source_action":action,"current_configuration":state["current_configuration"]})
}
