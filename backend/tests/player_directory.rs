use axum::{body::Body, http::Request};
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

async fn call(app: &axum::Router, method: &str, uri: &str, data: Value, status: u16) -> Value {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(data.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let actual = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(actual, status, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).unwrap()
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn source_aliases_stay_separate_until_assigned_and_apply_to_future_imports(pool: PgPool) {
    let app = api::router(AppState::new(pool.clone(), Engine::new("gnubg".into())));
    for (file, site, player) in [
        ("one.sgf", "BackgammonGalaxy", "example"),
        ("two.sgf", "OpenGammon", "example"),
    ] {
        let sgf = format!("(;GM[6]PW[{player}]PB[Opponent]PC[{site}]MI[length:7];W[31hefe])");
        let parsed = import::parse_sgf(&sgf).unwrap();
        store::import_match(&pool, file, "sgf", sgf.as_bytes(), &sgf, &parsed)
            .await
            .unwrap();
    }
    let profiles = call(&app, "GET", "/api/players?q=example", Value::Null, 200).await;
    let items = profiles["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    // Equal display names list each profile's platforms to tell them apart.
    let mut platforms: Vec<&Value> = items.iter().map(|item| &item["name_platforms"]).collect();
    platforms.sort_by_key(|value| value.to_string());
    assert_eq!(
        platforms,
        [&json!(["backgammongalaxy.com"]), &json!(["opengammon.com"])]
    );
    let id = items[0]["id"].as_str().unwrap();
    let version = items[0]["version"].as_i64().unwrap();
    let uri = format!("/api/players/{id}");
    let updated = call(
        &app,
        "PUT",
        &uri,
        json!({"first_name":"Anna","last_name":"Beispiel","version":version}),
        200,
    )
    .await;
    assert_eq!(updated["display_name"], "Anna Beispiel");
    let renamed = call(
        &app,
        "GET",
        "/api/players?q=example&page=1",
        Value::Null,
        200,
    )
    .await;
    assert_eq!(renamed["items"][0]["id"], id);
    // Distinct names need no platform.
    for item in renamed["items"].as_array().unwrap() {
        assert!(item.get("name_platforms").is_none(), "{item}");
    }
    assert_eq!(renamed["items"][0]["matching_alias"]["name"], "example");
    assert_eq!(
        renamed["items"][0]["matching_alias"]["platform"],
        updated["aliases"][0]["platform"]
    );
    let other_profiles = call(
        &app,
        "GET",
        &format!("/api/players?q=example&page=1&exclude_id={id}"),
        Value::Null,
        200,
    )
    .await;
    assert_eq!(other_profiles["total"], 1);
    assert_ne!(other_profiles["items"][0]["id"], id);
    call(
        &app,
        "PUT",
        &uri,
        json!({"first_name":"Stale","last_name":"","version":version}),
        409,
    )
    .await;
    let other = items[1]["id"].as_str().unwrap();
    let merged = call(&app, "POST", &format!("{uri}/merge"), json!({"source_id":other,"version":updated["version"],"source_version":items[1]["version"]}), 200).await;
    assert_eq!(merged["match_count"], 2);
    let sgf = "(;GM[6]PW[Someone]PB[example]PC[OpenGammon]MI[length:5];W[31hefe])";
    store::import_match(
        &pool,
        "three.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let profile = call(&app, "GET", &uri, Value::Null, 200).await;
    assert_eq!(profile["match_count"], 3);
    assert_eq!(profile["game_count"], 3);
    assert_eq!(profile["ratings"], json!([]));
    let matches = call(
        &app,
        "GET",
        &format!("/api/library/matches?player_id={id}&limit=2"),
        Value::Null,
        200,
    )
    .await;
    assert_eq!(matches["items"].as_array().unwrap().len(), 2);
    assert!(matches["next_cursor"].is_string());
    for sort in ["opponent", "player_score", "player_pr"] {
        let page = call(
            &app,
            "GET",
            &format!(
                "/api/library/matches?player_id={id}&sort={sort}&direction=desc&page=1&limit=1"
            ),
            Value::Null,
            200,
        )
        .await;
        assert_eq!(page["total"], 3);
        if sort == "opponent" {
            assert_eq!(page["items"][0]["white"], "Someone");
        }
    }
    let matches = call(
        &app,
        "GET",
        &format!("/api/library/matches?player_id={id}&page=1"),
        Value::Null,
        200,
    )
    .await;
    for row in matches["items"].as_array().unwrap() {
        let expected = if row["white"] == "example" { 0 } else { 1 };
        assert_eq!(row["player_sides"], json!([expected]));
        let opponent = row["opponent_player_id"].as_str().unwrap();
        assert_ne!(opponent, id.to_string());
        let name = if expected == 0 {
            &row["black"]
        } else {
            &row["white"]
        };
        let profile = call(
            &app,
            "GET",
            &format!("/api/players/{opponent}"),
            Value::Null,
            200,
        )
        .await;
        assert_eq!(&profile["display_name"], name);
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn numbered_player_pages_preserve_search_order_and_total(pool: PgPool) {
    sqlx::query(
        "INSERT INTO player_profiles(source_name,first_name)
         SELECT 'Player ' || to_char(52-n,'FM00'),
                'Search group ' || to_char(least(n,50),'FM00')
         FROM generate_series(1,51) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    let app = api::router(AppState::new(pool, Engine::new("unused".into())));
    let path = "/api/players?q=Search%20group";
    let first = call(&app, "GET", &format!("{path}&page=1"), Value::Null, 200).await;
    assert_eq!(first["total"], 51);
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    assert_eq!(first["items"][0]["display_name"], "Search group 01");
    assert_eq!(first["items"][49]["display_name"], "Search group 50");
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = call(&app, "GET", &format!("{path}&page=2"), Value::Null, 200).await;
    let continued = call(
        &app,
        "GET",
        &format!("{path}&after={cursor}"),
        Value::Null,
        200,
    )
    .await;
    assert_eq!(second["total"], 51);
    assert_eq!(second["items"], continued["items"]);
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    let beyond = call(&app, "GET", &format!("{path}&page=3"), Value::Null, 200).await;
    assert_eq!(beyond["total"], 51);
    assert_eq!(beyond["items"], json!([]));
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn players_sort_by_name_or_counts_with_name_as_tie_break(pool: PgPool) {
    for (index, (white, black)) in [
        ("Anna", "Bob"),
        ("Anna", "Bob"),
        ("Anna", "Cara"),
        ("Dora", "Emil"),
    ]
    .into_iter()
    .enumerate()
    {
        let sgf = format!(
            "(;GM[6]PW[{white}]PB[{black}]MI[length:{}];W[31hefe])",
            index + 3
        );
        store::import_match(
            &pool,
            &format!("sort-{index}.sgf"),
            "sgf",
            sgf.as_bytes(),
            &sgf,
            &import::parse_sgf(&sgf).unwrap(),
        )
        .await
        .unwrap();
    }
    let app = api::router(AppState::new(pool, Engine::new("unused".into())));
    for (params, expected) in [
        ("", ["Anna", "Bob", "Cara", "Dora", "Emil"]),
        (
            "&sort=name&direction=desc",
            ["Emil", "Dora", "Cara", "Bob", "Anna"],
        ),
        ("&sort=matches", ["Anna", "Bob", "Cara", "Dora", "Emil"]),
        (
            "&sort=matches&direction=asc",
            ["Cara", "Dora", "Emil", "Bob", "Anna"],
        ),
        ("&sort=games", ["Anna", "Bob", "Cara", "Dora", "Emil"]),
        (
            "&sort=games&direction=asc",
            ["Cara", "Dora", "Emil", "Bob", "Anna"],
        ),
    ] {
        let page = call(
            &app,
            "GET",
            &format!("/api/players?page=1{params}"),
            Value::Null,
            200,
        )
        .await;
        let names: Vec<_> = page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["display_name"].as_str().unwrap())
            .collect();
        assert_eq!(names, expected, "{params}");
    }
    let first = call(&app, "GET", "/api/players?sort=matches", Value::Null, 200).await;
    let anna = first["items"][0]["id"].as_str().unwrap();
    assert_eq!(first["items"][0]["match_count"], 3);
    for rejected in [
        format!("/api/players?sort=matches&after={anna}"),
        format!("/api/players?direction=desc&after={anna}"),
        "/api/players?sort=rating".to_owned(),
    ] {
        call(&app, "GET", &rejected, Value::Null, 422).await;
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn ratings_weight_decisions_and_keep_analysis_profiles_separate(pool: PgPool) {
    use neondojo::model::{
        MatchAnalysisSummary, PerformanceRatingSummary, PlayerAnalysisSummary,
        PlayerPerformanceRating,
    };
    let app = api::router(AppState::new(pool.clone(), Engine::new("gnubg".into())));
    for (length, plies, checker, cube, loss, saved_checker_loss) in [
        (7, 1, 99, 1, 0.02, Some(0.0_f64)),
        (5, 1, 1, 99, 0.20, Some(0.20)),
        (9, 1, 25, 25, 0.08, None),
        (3, 3, 20, 0, 0.12, None),
    ] {
        let sgf = format!("(;GM[6]PW[Anna]PB[Bob]MI[length:{length}];W[31hefe])");
        let parsed = import::parse_sgf(&sgf).unwrap();
        let match_id =
            store::import_match(&pool, "match.sgf", "sgf", sgf.as_bytes(), &sgf, &parsed)
                .await
                .unwrap()
                .r#match
                .id;
        let result = MatchAnalysisSummary {
            engine: "GNUbg".into(),
            plies,
            total_games: 1,
            completed_games: 1,
            total_moves: 1,
            analyzed_moves: 1,
            players: [
                PlayerAnalysisSummary::default(),
                PlayerAnalysisSummary {
                    player: 1,
                    ..Default::default()
                },
            ],
            performance_rating: Some(PerformanceRatingSummary {
                method: "gnubg_emg_500_v1".into(),
                profile: format!("GNUbg; {plies}-ply cubeful deterministic"),
                games: 1,
                players: [
                    PlayerPerformanceRating {
                        value: Some(500.0 * loss / f64::from(checker + cube)),
                        normalized_equity_loss: loss,
                        unforced_checker_moves: checker,
                        close_cube_decisions: cube,
                        ..Default::default()
                    },
                    PlayerPerformanceRating {
                        player: 1,
                        ..Default::default()
                    },
                ],
            }),
        };
        let job: Uuid = sqlx::query_scalar(
            "INSERT INTO jobs(id,match_uuid,kind,plies,status,total_games,completed_games,engine_config,engine_snapshot,result)
                     VALUES(gen_random_uuid(),$1,'match',$2,'completed',1,1,'gnubg:1','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$3) RETURNING id",
        )
        .bind(match_id)
        .bind(plies)
        .bind(serde_json::to_value(result).unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
        if let Some(checker_loss) = saved_checker_loss {
            sqlx::query(
                "INSERT INTO move_analyses(job_id,game_no,decision_no,player,kind,equity_loss,data)
                VALUES($1,1,1,0,'checker',$2,'{}')",
            )
            .bind(job)
            .bind(checker_loss)
            .execute(&pool)
            .await
            .unwrap();
        }
    }
    let page = call(&app, "GET", "/api/players?q=Anna", Value::Null, 200).await;
    let id = page["items"][0]["id"].as_str().unwrap();
    let profile = call(&app, "GET", &format!("/api/players/{id}"), Value::Null, 200).await;
    let ratings = profile["ratings"].as_array().unwrap();
    assert_eq!(ratings.len(), 2);
    assert_eq!(ratings[0]["profile"], "GNUbg; 1-ply cubeful deterministic");
    assert_eq!(ratings[0]["match_count"], 3);
    // The legacy match contributes to overall PR but has no recorded split.
    for (field, expected) in [("value", 0.6), ("checker_value", 1.0), ("cube_value", 0.1)] {
        assert!(
            (ratings[0][field].as_f64().unwrap() - expected).abs() < 1e-9,
            "{field}"
        );
    }
    assert_eq!(
        ratings[1],
        json!({
            "profile":"GNUbg; 3-ply cubeful deterministic", "value":3.0, "match_count":1
        })
    );
}
