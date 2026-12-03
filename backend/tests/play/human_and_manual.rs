use super::*;

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires PostgreSQL and native GNUbg"]
async fn human_vs_human_with_manual_dice_archives_to_unsorted_and_catalogs_both_players(
    pool: PgPool,
) {
    let app = api::router(AppState::new(pool.clone(), engine()));
    let (status, s) = call(
        app.clone(),
        "POST",
        "/api/play/sessions",
        json!({
            "opponent": "human",
            "manual_dice": true,
            "human_player": 0,
            "match_length": 5,
            "human_name": "Alice",
            "opponent_name": "Bob"
        }),
    )
    .await;
    assert_eq!(status, 201, "{s}");
    assert_eq!(s["opponent"], "human");
    assert_eq!(s["opponent_name"], "Bob");
    assert_eq!(s["manual_dice"], true);
    assert_eq!(s["play_mode"], "competition");
    assert_eq!(s["phase"], "opening_roll");

    let id = uuid::Uuid::parse_str(s["id"].as_str().unwrap()).unwrap();
    let match_id = uuid::Uuid::parse_str(s["library_match_id"].as_str().unwrap()).unwrap();
    let unsorted_id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM databases WHERE is_default")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (db_id, white, black, play_mode, play_human_side): (
        uuid::Uuid,
        String,
        String,
        Option<String>,
        Option<i16>,
    ) = sqlx::query_as(
        "SELECT database_id, white, black, play_mode, play_human_side FROM matches WHERE id=$1",
    )
    .bind(match_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(db_id, unsorted_id);
    assert_eq!(white, "Alice");
    assert_eq!(black, "Bob");
    assert_eq!(play_mode, None);
    assert_eq!(play_human_side, None);

    // Both human players are catalogued as standard match players (platform '').
    let cataloged: Vec<(i16, String, String)> = sqlx::query_as(
        "SELECT mp.side, a.name, a.platform
         FROM match_players mp
         JOIN player_aliases a ON a.id = mp.alias_id
         WHERE mp.match_id = $1
         ORDER BY mp.side",
    )
    .bind(match_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        cataloged,
        vec![
            (0, "Alice".to_string(), String::new()),
            (1, "Bob".to_string(), String::new()),
        ]
    );

    let uri = format!("/api/play/sessions/{id}/actions");
    // Equal opening dice must be rejected with 422.
    let (status, _) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "opening_roll", "dice": [4, 4]}),
    )
    .await;
    assert_eq!(status, 422);

    // Enter opening dice 5-3 -> White wins and moves.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "opening_roll", "dice": [5, 3]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "opening_result");
    assert_eq!(s["opening"]["white_die"], 5);
    assert_eq!(s["opening"]["black_die"], 3);
    assert_eq!(s["opening"]["winner"], 0);

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "start_opening_move"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");
    assert_eq!(s["position"]["player"], 0);
    assert_eq!(s["position"]["dice"], json!([5, 3]));
    assert!(!s["legal_moves"].as_array().unwrap().is_empty());

    // White plays move 0 -> transitions to Black's roll (no bot auto-play!).
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "move", "move": 0}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["can_double"], true);

    // Black doubles -> White sees double_response.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "double"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "double_response");
    assert_eq!(s["position"]["player"], 0);

    // White takes -> Black rolls manual dice [4, 4].
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["can_double"], false);

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "roll", "dice": [4, 4]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["position"]["dice"], json!([4, 4]));

    // Pause and resume returns the match to Unsorted.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "pause"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["paused"], true);
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "resume"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["paused"], false);
    let resumed_db: uuid::Uuid = sqlx::query_scalar("SELECT database_id FROM matches WHERE id=$1")
        .bind(match_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(resumed_db, unsorted_id);

    // Black resigns single game on cube 2 -> immediately accepted, White gets 2 pts.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "resign", "resign_level": 1}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "game_over");
    assert_eq!(s["scores"], json!([2, 0]));
    assert_eq!(s["winner"], 0);

    // SGF export uses both custom human names.
    let (status, sgf) = call(
        app.clone(),
        "GET",
        &format!("/api/play/sessions/{id}/sgf"),
        Value::Null,
    )
    .await;
    assert_eq!(status, 200);
    let sgf = sgf.as_str().unwrap();
    assert!(sgf.contains("PW[Alice]"), "{sgf}");
    assert!(sgf.contains("PB[Bob]"), "{sgf}");
}

#[sqlx::test(migrations = "./migrations")]
#[ignore = "requires PostgreSQL and native GNUbg"]
async fn human_vs_bot_with_manual_dice_pauses_for_bot_roll_and_plays_entered_dice(pool: PgPool) {
    let app = api::router(AppState::new(pool.clone(), engine()));
    let (status, s) = call(
        app.clone(),
        "POST",
        "/api/play/sessions",
        json!({
            "opponent": "bot",
            "manual_dice": true,
            "human_player": 0,
            "match_length": 5,
            "play_mode": "competition",
            "play_engine": "gnubg",
            "play_plies": 1
        }),
    )
    .await;
    assert_eq!(status, 201, "{s}");
    assert_eq!(s["manual_dice"], true);
    assert_eq!(s["phase"], "opening_roll");

    let id = s["id"].as_str().unwrap();
    let uri = format!("/api/play/sessions/{id}/actions");

    // Enter opening roll 3-5 -> Black (bot) wins and plays 5-3 on start_opening_move.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "opening_roll", "dice": [3, 5]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["opening"]["winner"], 1);

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "start_opening_move"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 0);
    assert_eq!(s["history"].as_array().unwrap().len(), 1);
    assert_eq!(s["history"][0]["player"], 1);
    assert_eq!(s["history"][0]["dice"], json!([5, 3]));

    // Human rolls manual [6, 1] and plays move 0.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "roll", "dice": [6, 1]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");
    assert_eq!(s["position"]["player"], 0);
    assert_eq!(s["position"]["dice"], json!([6, 1]));

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "move", "move": 0}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    // Bot declines to double and pauses at Roll waiting for manual dice for the bot!
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["can_double"], false);

    // User enters bot's manual roll [4, 2] -> bot plays 4-2 and yields back to human.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "roll", "dice": [4, 2]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 0);
    let history = s["history"].as_array().unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[2]["player"], 1);
    let mut bot_dice: Vec<i64> = history[2]["dice"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_i64().unwrap())
        .collect();
    bot_dice.sort_unstable();
    assert_eq!(bot_dice, vec![2, 4]);
}
