//! Playing against TachiAI: GNUbg runs the game, TachiAI decides the bot's
//! checker plays, cube actions and answers to resignations.
use crate::support;
use neondojo::{
    api::{self, AppState},
    engine::Engine,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use support::call;

async fn setup(pool: &PgPool) -> axum::Router {
    let app = api::router(AppState::new(
        pool.clone(),
        Engine::new(std::env::var("GNUBG_BIN").unwrap_or("gnubg".into())),
    ));
    let (_, mut settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    settings["play_engine"] = json!("tachiai");
    settings["play_plies"] = json!(2);
    settings["analysis_engine"] = json!("tachiai");
    settings["analysis_plies"] = json!(2);
    let (status, changed) = call(app.clone(), "PUT", "/api/settings", settings).await;
    assert_eq!(status, 200, "{changed}");
    app
}

async fn action(app: &axum::Router, session: &Value, name: &str, extra: Value) -> (u16, Value) {
    let mut request = json!({"version":session["version"],"action":name});
    for (key, value) in extra.as_object().unwrap() {
        request[key] = value.clone();
    }
    call(
        app.clone(),
        "POST",
        &format!(
            "/api/play/sessions/{}/actions",
            session["id"].as_str().unwrap()
        ),
        request,
    )
    .await
}

/// Replaces the session's saved game with `sgf` at `native_id`.
async fn place(pool: &PgPool, session: &Value, sgf: &str, native_id: &str) {
    let id = uuid::Uuid::parse_str(session["id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE play_sessions SET state=$1,sgf=$2,native_id=$3 WHERE id=$4")
        .bind(session)
        .bind(sgf)
        .bind(native_id)
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn settings_accept_tachiai_at_its_playing_depths(pool: PgPool) {
    sqlx::query("INSERT INTO app_settings(singleton,gnubg_path) VALUES(true,'/opt/gnubg')")
        .execute(&pool)
        .await
        .unwrap();
    let mut accepted = vec![];
    for (engine, plies) in [
        ("tachiai", 4),
        ("tachiai", 1),
        ("tachiai", 5),
        ("tachiai", 0),
        ("gnubg", 4),
        ("bgsage", 3),
    ] {
        accepted.push(
            sqlx::query("UPDATE app_settings SET play_engine=$1, play_plies=$2")
                .bind(engine)
                .bind(plies)
                .execute(&pool)
                .await
                .is_ok(),
        );
    }
    assert_eq!(accepted, [true, true, false, false, false, false]);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires isolated PostgreSQL, GNUbg Python and a BGBlitz install"]
async fn tachiai_bot_plays_a_match_from_both_colours(pool: PgPool) {
    let app = setup(&pool).await;
    for human in [0, 1] {
        let (status, mut session) = call(
            app.clone(),
            "POST",
            "/api/play/sessions",
            json!({"human_player":human,"match_length":1,"play_mode":"competition"}),
        )
        .await;
        assert_eq!(status, 201, "{session}");
        let snapshots = session["engine_snapshots"].clone();
        assert_eq!(snapshots["rules"]["engine_id"], "gnubg");
        assert_eq!(snapshots["bot"]["engine_id"], "tachiai");
        assert_eq!(snapshots["bot"]["tachiai"]["threads"], 2);
        assert_eq!(snapshots["analysis"]["tachiai"]["threads"], 4);
        assert!(
            session["engine"]["version"]
                .as_str()
                .unwrap()
                .starts_with("TachiAI (BGBlitz")
        );
        let mut finished = false;
        for turn in 0..500 {
            if turn == 3 {
                let (status, paused) = action(&app, &session, "pause", json!({})).await;
                assert_eq!(status, 200, "{paused}");
                let (status, resumed) = action(&app, &paused, "resume", json!({})).await;
                assert_eq!(status, 200, "{resumed}");
                assert_eq!(resumed["engine_snapshots"], snapshots);
                session = resumed;
            }
            let next = match session["phase"].as_str().unwrap() {
                "opening_roll" => "opening_roll",
                "opening_result" => "start_opening_move",
                "roll" => "roll",
                "double_response" => "take",
                "move" if session["legal_moves"].as_array().unwrap().is_empty() => "pass",
                "move" => "move",
                "match_over" => {
                    finished = true;
                    break;
                }
                phase => panic!("Unexpected phase {phase}"),
            };
            let extra = if next == "move" {
                json!({"move": 0})
            } else {
                json!({})
            };
            let (status, result) = action(&app, &session, next, extra).await;
            assert_eq!(status, 200, "{result}");
            session = result;
            assert_eq!(session["engine_snapshots"], snapshots);
            if session["phase"] != "opening_result" && session["phase"] != "match_over" {
                assert_eq!(session["position"]["player"], human);
            }
        }
        assert!(finished, "Bounded game did not finish");
        // The bot's turns are in the history alongside the human's.
        let history = session["history"].as_array().unwrap();
        assert!(history.iter().any(|turn| turn["player"] == 1 - human));
        let (status, report) = call(
            app.clone(),
            "POST",
            &format!(
                "/api/play/sessions/{}/review",
                session["id"].as_str().unwrap()
            ),
            json!({"version":session["version"]}),
        )
        .await;
        assert_eq!(status, 200, "{report}");
        let games = report["review"]["games"].as_array().unwrap();
        assert!(!games.is_empty());
        assert!(
            games
                .iter()
                .all(|game| game["engine"].as_str().unwrap().starts_with("TachiAI"))
        );
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires isolated PostgreSQL, GNUbg Python and a BGBlitz install"]
async fn tachiai_drops_a_hopeless_double_and_accepts_resignations(pool: PgPool) {
    let app = setup(&pool).await;
    // White (the human) on roll with every checker on her 1-point; Black
    // has none off.
    for (action_name, level, expected_score) in [
        ("double", None, 1),
        ("resign", Some(1), 1),
        ("resign", Some(2), 2),
        ("resign", Some(3), 3),
    ] {
        let (_, mut session) = call(
            app.clone(),
            "POST",
            "/api/play/sessions",
            json!({"human_player":0,"match_length":5,"play_mode":"competition"}),
        )
        .await;
        let sgf = format!(
            "(;FF[4]GM[6]MI[length:5][game:0][ws:0][bs:0]PW[White]PB[Black]RU[Crawford];PL[W];PL[W]AE[a:y]AW[a]AB{})",
            "[s]".repeat(15)
        );
        session["phase"] = json!("roll");
        session["can_double"] = json!(true);
        session["position"]["position_id"] = json!("4P8PAAABAAAAAA");
        session["position"]["gnubg_match_id"] = json!("MAGgAAAAAAAE");
        place(&pool, &session, &sgf, "4P8PAAABAAAAAA:MAGgAAAAAAAE").await;
        let extra = level.map_or(json!({}), |level| json!({"resign_level":level}));
        let (status, result) = action(&app, &session, action_name, extra).await;
        assert_eq!(status, 200, "{action_name} {level:?}: {result}");
        assert_eq!(result["phase"], "game_over");
        assert_eq!(
            result["scores"][if level.is_some() { 1 } else { 0 }],
            expected_score
        );
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires isolated PostgreSQL, GNUbg Python and a BGBlitz install"]
async fn tachiai_declines_a_resignation_worth_less_than_playing_on(pool: PgPool) {
    let app = setup(&pool).await;
    let (_, mut session) = call(
        app.clone(),
        "POST",
        "/api/play/sessions",
        json!({"human_player":0,"match_length":5,"play_mode":"competition"}),
    )
    .await;
    // White (the human) on roll after a blocked 2-1, all fifteen checkers
    // far back; Black, the bot, has one checker left.
    let sgf = format!(
        "(;FF[4]GM[6]MI[length:5][game:0][ws:0][bs:0]PW[White]PB[Black]RU[Crawford];PL[W]DI[21];PL[W]AE[a:y]AW{}AB[x])",
        "[g]".repeat(15)
    );
    session["phase"] = json!("move");
    session["legal_moves"] = json!([]);
    session["position"]["position_id"] = json!("AQAAAP9/AAAAAA");
    session["position"]["gnubg_match_id"] = json!("MAGlAAAAAAAE");
    place(&pool, &session, &sgf, "AQAAAP9/AAAAAA:MAGlAAAAAAAE").await;
    let id = uuid::Uuid::parse_str(session["id"].as_str().unwrap()).unwrap();
    let before: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM play_sessions s WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let (status, rejected) = action(&app, &session, "resign", json!({"resign_level":1})).await;
    assert_eq!(status, 422, "{rejected}");
    assert!(rejected["error"].as_str().unwrap().contains("declined"));
    let after: Value = sqlx::query_scalar("SELECT to_jsonb(s) FROM play_sessions s WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(after, before);
}
