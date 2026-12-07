use crate::support;
use neondojo::{
    api::{self, AppState},
    engine::Engine,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use support::call;

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires the NeonGammon assets"]
async fn native_analysis_is_independent_of_play_and_limits_depths(pool: PgPool) {
    let app = api::router(AppState::new(pool.clone(), Engine::new("gnubg".into())));
    let (_, mut retired) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    retired["analysis_engine"] = json!("bgsage");
    retired["analysis_plies"] = json!(2);
    assert_eq!(
        call(app.clone(), "PUT", "/api/settings", retired).await.0,
        422
    );
    let (_, mut settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    settings["play_engine"] = json!("gnubg");
    settings["play_plies"] = json!(1);
    let (status, settings) = call(app.clone(), "PUT", "/api/settings", settings).await;
    assert_eq!(status, 200, "{settings}");
    let mut settings = settings;
    settings["analysis_engine"] = json!("neongammon");
    settings["analysis_plies"] = json!(2);
    let (status, changed) = call(app.clone(), "PUT", "/api/settings", settings).await;
    assert_eq!(status, 200, "{changed}");
    assert_eq!(changed["play_engine"], "gnubg");
    assert_eq!(changed["analysis_engine"], "neongammon");
    let (status, catalog) = call(app.clone(), "GET", "/api/engines", Value::Null).await;
    assert_eq!(status, 200);
    let sage = catalog
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "neongammon")
        .unwrap();
    assert_eq!(sage["available"], true);
    assert_eq!(sage["plies"], json!([1, 2, 3, 4]));
    let mut deep = changed;
    deep["analysis_plies"] = json!(4);
    let (status, saved) = call(app.clone(), "PUT", "/api/settings", deep).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["analysis_plies"], 4);
    let mut invalid = saved;
    invalid["analysis_plies"] = json!(5);
    assert_eq!(call(app, "PUT", "/api/settings", invalid).await.0, 422);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn saved_result_catalog_is_engine_independent_and_legacy_remains_gnubg(pool: PgPool) {
    use uuid::Uuid;
    let app = api::router(AppState::new(pool.clone(), Engine::new("gnubg".into())));
    assert_eq!(call(app, "GET", "/api/settings", Value::Null).await.0, 200);
    let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";
    let imported = neondojo::import::parse_sgf(sgf).unwrap();
    let saved =
        neondojo::store::import_match(&pool, "provider.sgf", "sgf", sgf.as_bytes(), sgf, &imported)
            .await
            .unwrap();
    let position: Uuid = sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 LIMIT 1")
        .bind(saved.r#match.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let legacy = Uuid::new_v4();
    let sage = Uuid::new_v4();
    for (id, snapshot) in [
        (
            legacy,
            json!({"engine_id":"gnubg","gnubg_path":"gnubg","engine_version":null}),
        ),
        (sage, json!({"engine_id":"neongammon"})),
    ] {
        sqlx::query("INSERT INTO jobs(id,kind,plies,status,engine_config,engine_snapshot,position_uuid,result) VALUES($1,'analysis',2,'completed','test:2',$2,$3,'{\"engine\":\"fixture\",\"plies\":2,\"candidates\":[{\"rank\":1,\"notation\":\"8/5 6/5\",\"equity\":0.1,\"probabilities\":[]}]}')")
            .bind(id).bind(snapshot).bind(position).execute(&pool).await.unwrap();
    }
    let selected: Vec<Uuid> = sqlx::query_scalar(
        "SELECT job_id FROM analysis_catalog_sources WHERE source='native' ORDER BY job_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected = vec![legacy, sage];
    expected.sort();
    assert_eq!(selected, expected);
    sqlx::query("UPDATE app_settings SET analysis_engine='neongammon',analysis_plies=2")
        .execute(&pool)
        .await
        .unwrap();
    let selected: Vec<Uuid> = sqlx::query_scalar(
        "SELECT job_id FROM analysis_catalog_sources WHERE source='native' ORDER BY job_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(selected, expected);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs")
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    sqlx::query("DELETE FROM app_settings")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, Uuid>(
            "SELECT job_id FROM analysis_catalog_sources WHERE source='native' ORDER BY job_id"
        )
        .fetch_all(&pool)
        .await
        .unwrap(),
        expected
    );
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires the NeonGammon assets"]
async fn sage_benchmark_snapshots_are_independent_and_complete(pool: PgPool) {
    let state = AppState::new(pool.clone(), Engine::new("gnubg".into()));
    let app = api::router(state.clone());
    let (_, mut settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    settings["analysis_engine"] = json!("gnubg");
    settings["analysis_plies"] = json!(3);
    assert_eq!(
        call(app.clone(), "PUT", "/api/settings", settings).await.0,
        200
    );
    let (status, runs) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"neongammon","plies":[2]}),
    )
    .await;
    assert_eq!(status, 202, "{runs}");
    assert_eq!(runs[0]["engine_id"], "neongammon");
    assert_eq!(
        runs[0]["protocol"]["id"],
        "neongammon-match-v1-2ply-4threads"
    );
    assert_eq!(
        call(app.clone(), "GET", "/api/settings", Value::Null)
            .await
            .1["analysis_engine"],
        "gnubg"
    );
    assert_eq!(
        call(
            app.clone(),
            "POST",
            "/api/benchmarks",
            json!({"engine_id":"neongammon","plies":[5]})
        )
        .await
        .0,
        422
    );
    assert!(neondojo::benchmarks::run_one(&state).await.unwrap());
    let (_, history) = call(app.clone(), "GET", "/api/benchmarks", Value::Null).await;
    let run = &history["runs"][0];
    assert_eq!(run["status"], "completed", "{run}");
    assert_eq!(run["analyzed_moves"], 460);
    assert_eq!(run["completed_games"], 10);
    let startup = run["startup_elapsed_ms"].as_f64().unwrap();
    assert!(startup > 0.0 && run["total_elapsed_ms"].as_f64().unwrap() > startup);
    let benchmark_id = run["id"].clone();
    // The engine identity must match both pre-job and running-job ETA.
    let (_, mut settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    settings["analysis_engine"] = json!("neongammon");
    settings["analysis_plies"] = json!(2);
    assert_eq!(
        call(app.clone(), "PUT", "/api/settings", settings).await.0,
        200
    );
    let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";
    let source = neondojo::store::import_match(
        &pool,
        "eta.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &neondojo::import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let uri = format!("/api/matches/{}/analysis", source.r#match.id);
    let (status, estimate) =
        call(app.clone(), "GET", &format!("{uri}/estimate"), Value::Null).await;
    assert_eq!(status, 200, "{estimate}");
    assert_eq!(estimate["benchmark"]["id"], benchmark_id, "{estimate}");
    let (status, job) = call(app.clone(), "POST", &uri, json!({})).await;
    assert_eq!(status, 202, "{job}");
    assert!(neondojo::jobs::run_one(&state).await.unwrap());
    let job_id = uuid::Uuid::parse_str(job["id"].as_str().unwrap()).unwrap();
    let saved_id: Option<uuid::Uuid> =
        sqlx::query_scalar("SELECT benchmark_id FROM match_analysis_timing WHERE job_id=$1")
            .bind(job_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(saved_id.map(|v| json!(v)), Some(benchmark_id));

    let (status, play) = call(
        app.clone(),
        "POST",
        "/api/benchmarks/play",
        json!({"engine_id":"neongammon","plies":2}),
    )
    .await;
    assert_eq!(status, 202, "{play}");
    assert!(neondojo::benchmarks::run_one(&state).await.unwrap());
    let (_, history) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    let run = &history["runs"][0];
    assert_eq!(run["status"], "completed", "{run}");
    assert_eq!(run["completed_turns"], 11);
    assert!(run["average_move_ms"].is_null());
    assert!(run["average_turn_ms"].as_f64().unwrap() > 0.0);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires GNUbg and the NeonGammon assets"]
async fn jobs_pin_provider_across_settings_changes_and_dice_keep_36_weight(pool: PgPool) {
    use neondojo::{import, jobs, store};
    let state = AppState::new(pool.clone(), Engine::new("gnubg".into()));
    let app = api::router(state.clone());
    let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";
    let imported = store::import_match(
        &pool,
        "snapshot.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let position: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 LIMIT 1")
            .bind(imported.r#match.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let (_, mut settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    settings["analysis_engine"] = json!("neongammon");
    settings["analysis_plies"] = json!(2);
    let custom_threads = std::thread::available_parallelism().unwrap().get().min(6);
    settings["neongammon_threads"] = json!(custom_threads);
    let (status, saved) = call(app.clone(), "PUT", "/api/settings", settings).await;
    assert_eq!(status, 200, "{saved}");
    let (status, sage) = call(
        app.clone(),
        "POST",
        "/api/jobs",
        json!({"position_id":position,"kind":"analysis"}),
    )
    .await;
    assert_eq!(status, 202, "{sage}");
    let (status, dice) = call(
        app.clone(),
        "POST",
        "/api/jobs",
        json!({"position_id":position,"kind":"dice"}),
    )
    .await;
    assert_eq!(status, 202, "{dice}");
    let mut settings = saved;
    settings["analysis_engine"] = json!("gnubg");
    settings["analysis_plies"] = json!(1);
    settings["neongammon_threads"] = Value::Null;
    assert_eq!(
        call(app.clone(), "PUT", "/api/settings", settings).await.0,
        200
    );
    let (status, gnu) = call(
        app.clone(),
        "POST",
        "/api/jobs",
        json!({"position_id":position,"kind":"analysis"}),
    )
    .await;
    assert_eq!(status, 202, "{gnu}");
    assert_ne!(sage["id"], gnu["id"]);
    for _ in 0..3 {
        assert!(jobs::run_one(&state).await.unwrap());
    }
    for (job, provider) in [
        (&sage, "neongammon"),
        (&gnu, "gnubg"),
        (&dice, "neongammon"),
    ] {
        let (_, done) = call(
            app.clone(),
            "GET",
            &format!("/api/jobs/{}", job["id"].as_str().unwrap()),
            Value::Null,
        )
        .await;
        assert_eq!(done["status"], "completed", "{done}");
        assert_eq!(done["engine_snapshot"]["engine_id"], provider);
        assert_eq!(done["engine_snapshot"], job["engine_snapshot"]);
        if provider == "neongammon" {
            assert_eq!(
                done["engine_snapshot"]["neongammon"]["threads"],
                json!(custom_threads)
            );
        }
        if job["kind"] == "dice" {
            let rolls = done["result"]["rolls"].as_array().unwrap();
            assert_eq!(rolls.len(), 21);
            assert_eq!(
                rolls
                    .iter()
                    .map(|r| r["weight"].as_i64().unwrap())
                    .sum::<i64>(),
                36
            );
        }
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires isolated PostgreSQL; builds synthetic provider-selectivity fixture"]
async fn provider_lookup_uses_index_with_many_other_engine_results(pool: PgPool) {
    let state = AppState::new(pool.clone(), Engine::new("gnubg".into()));
    assert_eq!(
        call(api::router(state), "GET", "/api/settings", Value::Null)
            .await
            .0,
        200
    );
    let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";
    let saved = neondojo::store::import_match(
        &pool,
        "performance.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &neondojo::import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let position: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 LIMIT 1")
            .bind(saved.r#match.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query("UPDATE app_settings SET analysis_engine='neongammon',analysis_plies=2")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO jobs(id,position_uuid,kind,plies,status,engine_config,result,engine_snapshot) SELECT md5('provider-'||n)::uuid,$1,'analysis',CASE WHEN n=10000 THEN 2 ELSE 4 END,'completed','test','{}'::jsonb,CASE WHEN n=10000 THEN '{\"engine_id\":\"neongammon\"}'::jsonb ELSE '{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\"}'::jsonb END FROM generate_series(1,10000) n")
        .bind(position).execute(&pool).await.unwrap();
    sqlx::query("ANALYZE jobs").execute(&pool).await.unwrap();
    let plan:Value=sqlx::query_scalar("EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON) SELECT id,result FROM jobs WHERE coalesce(engine_snapshot->>'engine_id','gnubg')='neongammon' AND position_uuid=$1 AND kind='analysis' AND status='completed' AND result IS NOT NULL ORDER BY plies DESC,created_at DESC,id DESC LIMIT 1")
        .bind(position).fetch_one(&pool).await.unwrap();
    assert!(
        plan.to_string().contains("jobs_engine_position_ready"),
        "{plan}"
    );
    assert_eq!(plan[0]["Plan"]["Actual Rows"], 1);
    println!(
        "provider lookup: 10000 synthetic jobs, one matching NeonGammon result; database execution_ms={}, shared_hit_blocks={}",
        plan[0]["Execution Time"], plan[0]["Plan"]["Shared Hit Blocks"]
    );
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires GNUbg and the NeonGammon assets"]
async fn native_depths_are_pinned_in_sessions_duels_and_benchmarks(pool: PgPool) {
    let state = AppState::new(pool.clone(), Engine::new("gnubg".into()));
    let app = api::router(state.clone());
    let (_, mut settings) = call(app.clone(), "GET", "/api/settings", Value::Null).await;
    settings["analysis_engine"] = json!("neongammon");
    settings["analysis_plies"] = json!(1);
    settings["play_engine"] = json!("neongammon");
    settings["play_plies"] = json!(1);
    let (status, saved) = call(app.clone(), "PUT", "/api/settings", settings).await;
    assert_eq!(status, 200, "{saved}");
    let (status, session) = call(
        app.clone(),
        "POST",
        "/api/play/sessions",
        json!({"play_mode":"competition","human_player":0,"match_length":5}),
    )
    .await;
    assert_eq!(status, 201, "{session}");
    for side in ["bot", "analysis"] {
        assert_eq!(session["engine_snapshots"][side]["engine_id"], "neongammon");
        assert_eq!(session["engine_snapshots"][side]["neongammon"]["plies"], 1);
    }
    let (status, series) = call(app.clone(), "POST", "/api/engine-matches", json!({"a":{"engine_id":"neongammon","plies":1},"b":{"engine_id":"neongammon","plies":2},"match_length":1,"count":1})).await;
    assert_eq!(status, 201, "{series}");
    let id = uuid::Uuid::parse_str(series["id"].as_str().unwrap()).unwrap();
    let engines: Value = sqlx::query_scalar("SELECT engines FROM engine_match_runs WHERE id=$1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(engines["a"]["neongammon"]["plies"], 1);
    assert_eq!(engines["b"]["neongammon"]["plies"], 2);
    let (status, runs) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"neongammon","plies":[1,2]}),
    )
    .await;
    assert_eq!(status, 202, "{runs}");
    for (index, depth) in [1, 2].into_iter().enumerate() {
        let id = uuid::Uuid::parse_str(runs[index]["id"].as_str().unwrap()).unwrap();
        let saved: Value =
            sqlx::query_scalar("SELECT engine_snapshot FROM benchmark_runs WHERE id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(saved["engine"]["neongammon"]["plies"], depth);
        assert_eq!(
            runs[index]["protocol"]["id"],
            format!("neongammon-match-v1-{depth}ply-4threads")
        );
    }
    // Exercise both complete analysis depths through the durable benchmark worker.
    for _ in 0..2 {
        assert!(neondojo::benchmarks::run_one(&state).await.unwrap());
    }
    let complete: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM benchmark_runs WHERE status='completed' AND analyzed_moves=460",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(complete, 2);
    let (status, play) = call(
        app.clone(),
        "POST",
        "/api/benchmarks/play",
        json!({"engine_id":"neongammon","plies":1}),
    )
    .await;
    assert_eq!(status, 202, "{play}");
    assert!(neondojo::benchmarks::run_one(&state).await.unwrap());
    let (_, history) = call(app.clone(), "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(history["runs"][0]["status"], "completed", "{history}");
    assert_eq!(history["runs"][0]["completed_turns"], 11);
    let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";
    let source = neondojo::store::import_match(
        &pool,
        "depth.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &neondojo::import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let uri = format!("/api/matches/{}/analysis", source.r#match.id);
    let (status, job) = call(app.clone(), "POST", &uri, json!({"plies":2})).await;
    assert_eq!(status, 202, "{job}");
    let job_id = uuid::Uuid::parse_str(job["id"].as_str().unwrap()).unwrap();
    let saved: Value = sqlx::query_scalar("SELECT engine_snapshot FROM jobs WHERE id=$1")
        .bind(job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        saved["neongammon"]["plies"], 2,
        "request overrides the 1-ply default"
    );
    assert!(neondojo::jobs::run_one(&state).await.unwrap());
    let status: String = sqlx::query_scalar("SELECT status FROM jobs WHERE id=$1")
        .bind(job_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "completed");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires the NeonGammon assets"]
async fn api_rejects_neongammon_submissions_above_25_away_with_422(pool: PgPool) {
    let source = concat!(
        "(;GM[6]MI[length:31][ws:5][bs:5]RE[W+1R];W[31hefe])",
        "(;GM[6]MI[length:31][ws:6][bs:6];W[31hefe])",
    );
    let imported = neondojo::store::import_match(
        &pool,
        "long-match.sgf",
        "sgf",
        source.as_bytes(),
        source,
        &neondojo::import::parse_sgf(source).unwrap(),
    )
    .await
    .unwrap();
    let match_id = imported.r#match.id;
    let positions: Vec<(uuid::Uuid, i32)> =
        sqlx::query_as("SELECT id,game_no FROM positions WHERE match_uuid=$1 ORDER BY ordinal")
            .bind(match_id)
            .fetch_all(&pool)
            .await
            .unwrap();
    let app = api::router(AppState::new(pool.clone(), Engine::new("gnubg".into())));

    // Position job on game 1 (26-away vs 26-away) is rejected with 422.
    let (status, rejected_pos) = call(
        app.clone(),
        "POST",
        "/api/jobs",
        json!({"position_id": positions[0].0, "kind": "analysis", "engine_id": "neongammon", "plies": 2}),
    )
    .await;
    assert_eq!(status, 422, "{rejected_pos}");
    assert!(rejected_pos["error"].as_str().unwrap().contains("25-away"));

    // Position job on game 2 (25-away vs 25-away) is accepted.
    let (status, accepted_pos) = call(
        app.clone(),
        "POST",
        "/api/jobs",
        json!({"position_id": positions[1].0, "kind": "analysis", "engine_id": "neongammon", "plies": 2}),
    )
    .await;
    assert_eq!(status, 202, "{accepted_pos}");

    // Whole-match and game-1 analysis submissions are rejected with 422.
    let analysis_uri = format!("/api/matches/{match_id}/analysis");
    for body in [
        json!({"engine_id": "neongammon", "plies": 2}),
        json!({"game_no": 1, "engine_id": "neongammon", "plies": 2}),
    ] {
        let (status, rejected) = call(app.clone(), "POST", &analysis_uri, body).await;
        assert_eq!(status, 422, "{rejected}");
        assert!(rejected["error"].as_str().unwrap().contains("25-away"));
    }

    // Scoped game-2 analysis (25-away vs 25-away) is accepted.
    let (status, accepted_game) = call(
        app,
        "POST",
        &analysis_uri,
        json!({"game_no": 2, "engine_id": "neongammon", "plies": 2}),
    )
    .await;
    assert_eq!(status, 202, "{accepted_game}");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn submissions_reject_the_retired_python_engine_with_422(pool: PgPool) {
    let sgf = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";
    let imported = neondojo::store::import_match(
        &pool,
        "retired.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &neondojo::import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let match_id = imported.r#match.id;
    let position: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 LIMIT 1")
            .bind(match_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let app = api::router(AppState::new(pool.clone(), Engine::new("gnubg".into())));
    for (uri, body) in [
        (
            "/api/jobs".to_owned(),
            json!({"position_id": position, "kind": "analysis", "engine_id": "bgsage", "plies": 2}),
        ),
        (
            format!("/api/matches/{match_id}/analysis"),
            json!({"engine_id": "bgsage", "plies": 2}),
        ),
        (
            "/api/benchmarks".to_owned(),
            json!({"engine_id": "bgsage", "plies": [2]}),
        ),
    ] {
        let (status, rejected) = call(app.clone(), "POST", &uri, body).await;
        assert_eq!(status, 422, "POST {uri}: {rejected}");
    }
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(jobs, 0);
    let (status, _) = call(app, "GET", "/api/engines/bgsage", Value::Null).await;
    assert_eq!(status, 404, "the installation routes are gone");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn engine_catalog_lists_the_engines_during_a_benchmark(pool: PgPool) {
    // A running benchmark keeps the catalog from checking engines again.
    sqlx::query(
        "INSERT INTO benchmark_runs(id,status,lease_until,machine,engine_id,engine_name,
            engine_version,engine_path,plies,reference,protocol,reference_sgf)
         VALUES($1,'running',now()+interval '1 hour','{}','gnubg','GNUbg',
            'GNU Backgammon test','/usr/bin/gnubg',1,'{}','{}','')",
    )
    .bind(uuid::Uuid::new_v4())
    .execute(&pool)
    .await
    .unwrap();
    let app = api::router(AppState::new(pool, Engine::new("gnubg".into())));
    let (status, engines) = call(app, "GET", "/api/engines", Value::Null).await;
    assert_eq!(status, 200, "{engines}");
    let ids: Vec<&str> = engines
        .as_array()
        .unwrap()
        .iter()
        .map(|engine| engine["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["gnubg", "neongammon", "tachiai", "puretd"],
        "{engines}"
    );
}
