use super::*;

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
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

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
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

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and native GNUbg"]
async fn human_vs_human_manual_dice_multi_step_take_back_rewinds_session_and_library(pool: PgPool) {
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
    assert_eq!(s["can_take_back"], false);
    assert_eq!(s["take_back_count"], 0);
    assert!(s.get("undo_stack").is_none());

    let id = uuid::Uuid::parse_str(s["id"].as_str().unwrap()).unwrap();
    let match_id = uuid::Uuid::parse_str(s["library_match_id"].as_str().unwrap()).unwrap();
    let uri = format!("/api/play/sessions/{id}/actions");

    // Empty stack rejects take_back with 422.
    let (status, _) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 422);

    // 1. Opening roll [5, 3] + start_opening_move -> exactly 1 undo checkpoint.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "opening_roll", "dice": [5, 3]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "start_opening_move"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");
    assert_eq!(s["can_take_back"], true);
    assert_eq!(s["take_back_count"], 1);

    // 2. White plays move 0 -> record surviving position & move UUIDs.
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
    assert_eq!(s["take_back_count"], 2);
    let pos0_id: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 AND ordinal=0")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let move0_id: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM match_moves WHERE match_uuid=$1 AND game_no=1 AND move_no=1",
    )
    .bind(match_id)
    .fetch_one(&pool)
    .await
    .unwrap();

    // 3. Black doubles -> White takes -> Black rolls [4, 4] -> Black plays move 0.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "double"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "double_response");

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "roll", "dice": [4, 4]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "move", "move": 0}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 0);
    assert_eq!(s["take_back_count"], 6);

    // 4. White resigns single game on cube 2 -> game_over [0, 2] -> Next game -> game 2 opening_roll.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "resign", "resign_level": 1}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "game_over");
    assert_eq!(s["scores"], json!([0, 2]));

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "next_game"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["game_no"], 2);
    assert_eq!(s["phase"], "opening_roll");
    assert_eq!(s["take_back_count"], 8);

    // Now step backward all the way to Game 1 opening_roll!
    // Undo next_game -> Game 1 game_over [0, 2].
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["game_no"], 1);
    assert_eq!(s["phase"], "game_over");
    assert_eq!(s["scores"], json!([0, 2]));

    // Undo White's resign -> White's roll [0, 0].
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 0);
    assert_eq!(s["scores"], json!([0, 0]));

    // Undo Black's move -> Black's move with [4, 4]; surviving pos0 & move0 UUIDs preserved!
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["position"]["dice"], json!([4, 4]));

    let (pos_count, remaining_pos0): (i64, uuid::Uuid) = (
        sqlx::query_scalar("SELECT count(*) FROM positions WHERE match_uuid=$1")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 AND ordinal=0")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
    );
    assert_eq!(pos_count, 1);
    assert_eq!(remaining_pos0, pos0_id);
    let remaining_move0: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM match_moves WHERE match_uuid=$1 AND game_no=1 AND move_no=1",
    )
    .bind(match_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remaining_move0, move0_id);
    let move_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM match_moves WHERE match_uuid=$1")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(move_count, 3);

    // Undo Black's roll -> Black's roll (cube already taken).
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["can_double"], false);

    // Undo White's take -> double_response.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "double_response");
    assert_eq!(s["position"]["player"], 0);

    // Undo Black's double -> Black's roll with can_double=true.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["can_double"], true);

    // Undo White's move -> White's opening move [5, 3]; 0 positions in library!
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "move");
    assert_eq!(s["position"]["player"], 0);
    assert_eq!(s["position"]["dice"], json!([5, 3]));
    assert_eq!(s["take_back_count"], 1);
    let (lib_pos_count, fingerprint): (i32, Option<Vec<u8>>) =
        sqlx::query_as("SELECT position_count, played_record_fingerprint FROM matches WHERE id=$1")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(lib_pos_count, 0);
    assert!(fingerprint.is_none());

    // Undo opening roll [5, 3] -> back at opening_roll with empty stack.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "opening_roll");
    assert_eq!(s["can_take_back"], false);
    assert_eq!(s["take_back_count"], 0);

    // Replay a different opening roll [6, 1] and play forward cleanly.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "opening_roll", "dice": [6, 1]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "start_opening_move"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["position"]["dice"], json!([6, 1]));
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "move", "move": 0}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    let new_dice: Vec<i32> =
        sqlx::query_scalar("SELECT dice FROM positions WHERE match_uuid=$1 AND ordinal=0")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(new_dice, vec![6, 1]);

    // Forfeit match then take back -> restores ongoing match and removes forfeit annotation.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "forfeit_match"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "match_over");
    assert_eq!(s["match_forfeited"], true);

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["match_forfeited"], false);
    assert_eq!(s["scores"], json!([0, 0]));
    let result_state: String = sqlx::query_scalar("SELECT result_state FROM matches WHERE id=$1")
        .bind(match_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(result_state, "ongoing");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and native GNUbg"]
async fn human_vs_bot_manual_dice_take_back_undoes_bot_roll_and_auto_bot_rejects_it(pool: PgPool) {
    let app = api::router(AppState::new(pool.clone(), engine()));

    // Regular auto-dice bot session must never allow take_back.
    let (status, auto_bot) = call(
        app.clone(),
        "POST",
        "/api/play/sessions",
        json!({
            "opponent": "bot",
            "manual_dice": false,
            "human_player": 0,
            "match_length": 5,
            "play_mode": "competition",
            "play_engine": "gnubg",
            "play_plies": 1
        }),
    )
    .await;
    assert_eq!(status, 201, "{auto_bot}");
    assert_eq!(auto_bot["can_take_back"], false);
    let auto_uri = format!(
        "/api/play/sessions/{}/actions",
        auto_bot["id"].as_str().unwrap()
    );
    let (status, _) = call(
        app.clone(),
        "POST",
        &auto_uri,
        json!({"version": auto_bot["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 422);

    // Human vs Bot with manual dice allows stepping back bot's manual roll + reply.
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
    let uri = format!("/api/play/sessions/{}/actions", s["id"].as_str().unwrap());

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "opening_roll", "dice": [3, 5]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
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

    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "roll", "dice": [6, 1]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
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

    // Enter wrong bot dice [4, 2] -> bot plays and yields to White.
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
    assert_eq!(s["history"].as_array().unwrap().len(), 3);

    // Take back -> reverts bot's [4, 2] roll + reply back to bot's Roll phase!
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "take_back"}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    assert_eq!(s["phase"], "roll");
    assert_eq!(s["position"]["player"], 1);
    assert_eq!(s["history"].as_array().unwrap().len(), 2);

    // Re-enter corrected bot dice [5, 4] -> bot plays 5-4.
    let (status, s) = call(
        app.clone(),
        "POST",
        &uri,
        json!({"version": s["version"], "action": "roll", "dice": [5, 4]}),
    )
    .await;
    assert_eq!(status, 200, "{s}");
    let mut bot_dice: Vec<i64> = s["history"][2]["dice"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_i64().unwrap())
        .collect();
    bot_dice.sort_unstable();
    assert_eq!(bot_dice, vec![4, 5]);
}
