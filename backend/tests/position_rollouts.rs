use crate::support::{call, send};
use neondojo::{
    api::{self, AppState},
    engine::Engine,
    import, jobs, store,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn fixture(pool: &PgPool, match_length: u32) -> (AppState, Uuid, Uuid, Uuid) {
    let sgf = format!(
        "(;GM[6]FF[4]PW[A]PB[B]MI[length:{match_length}][ws:0][bs:0];W[31hefe];B[double];W[take];B[42qusu])"
    );
    let saved = store::import_match(
        pool,
        "rollout.sgf",
        "sgf",
        sgf.as_bytes(),
        &sgf,
        &import::parse_sgf(&sgf).unwrap(),
    )
    .await
    .unwrap();
    let id = saved.r#match.id;
    let position =
        sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 ORDER BY ordinal LIMIT 1")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap();
    let response = sqlx::query_scalar(
        "SELECT id FROM match_moves WHERE match_uuid=$1 AND lower(notation)='take'",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap();
    (
        AppState::new(pool.clone(), Engine::new("gnubg".into())),
        id,
        position,
        response,
    )
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn target_accepts_all_legal_boards_and_rejects_identical_selections_before_engine_probe(
    pool: PgPool,
) {
    let (state, _, position, _) = fixture(&pool, 5).await;
    let app = api::router(state);
    let (code, view) = send(
        &app,
        "GET",
        &format!("/api/rollouts?position_id={position}"),
        Value::Null,
    )
    .await;
    assert_eq!(code, 200, "{view}");
    let choices = view["choices"].as_array().unwrap();
    assert!(choices.len() > 2);
    assert_eq!(choices.iter().filter(|c| c["played"] == true).count(), 1);
    let (status,detail)=call(app,"POST","/api/rollouts",json!({"subject":"checker","position_id":position,"boards":[choices[0]["board"],choices[0]["board"]],"trials":36,"seed":1})).await;
    assert_eq!(status, 422, "{detail}");
    assert!(detail["error"].as_str().unwrap().contains("distinct"));
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires the NeonGammon assets"]
async fn real_worker_deduplicates_recovers_checker_checkpoint_and_rolls_out_cube_response(
    pool: PgPool,
) {
    let (state, match_id, position, response) = fixture(&pool, 5).await;
    let app = api::router(state.clone());
    let (_, view) = send(
        &app,
        "GET",
        &format!("/api/rollouts?position_id={position}"),
        Value::Null,
    )
    .await;
    let a = &view["choices"][0]["board"];
    let b = &view["choices"][1]["board"];
    let request = json!({"position_id":position,"subject":"checker","boards":[a,b],"trials":36,"truncation_plies":2,"seed":42});
    let reverse = json!({"boards":[b,a]});
    let mut reversed = request.clone();
    reversed["boards"] = reverse["boards"].clone();
    let ((code, first), (other, second)) = tokio::join!(
        send(&app, "POST", "/api/rollouts", request.clone()),
        send(&app, "POST", "/api/rollouts", reversed)
    );
    assert_eq!(code, 202, "{first}");
    assert_eq!(other, 202, "{second}");
    assert_eq!(first["id"], second["id"]);
    assert_eq!(first["engine_snapshot"]["engine_id"], "neongammon");
    assert!(first["engine_snapshot"]["neongammon"].is_object());
    let job: Uuid = serde_json::from_value(first["id"].clone()).unwrap();
    // Recreate a pre-upgrade job, then advance the match as live play would.
    // Submitting through the HTTP API must retain the queued job and its provenance.
    let mut legacy: neondojo::position_rollouts::LocalRolloutResult =
        serde_json::from_value(first["result"].clone()).unwrap();
    legacy.source_revision = 11;
    let snapshot: neondojo::settings::EngineSnapshot =
        serde_json::from_value(first["engine_snapshot"].clone()).unwrap();
    let legacy_key = format!(
        "{:x}",
        <sha2::Sha256 as sha2::Digest>::digest(serde_json::to_vec(&(&legacy, &snapshot)).unwrap())
    );
    sqlx::query("UPDATE jobs SET source_revision=$2,engine_config=$3,result=$4 WHERE id=$1")
        .bind(job)
        .bind(legacy.source_revision)
        .bind(legacy_key)
        .bind(sqlx::types::Json(&legacy))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE matches SET source_revision=$2 WHERE id=$1")
        .bind(match_id)
        .bind(legacy.source_revision + 1)
        .execute(&pool)
        .await
        .unwrap();
    let (status, resumed) = send(&app, "POST", "/api/rollouts", request.clone()).await;
    assert_eq!(status, 202, "{resumed}");
    assert_eq!(resumed["id"], first["id"]);
    assert_eq!(resumed["result"]["source_revision"], legacy.source_revision);
    // Reproduce a queued checker job saved before the 2-ply rollout default.
    sqlx::query("UPDATE jobs SET plies=1, engine_snapshot=jsonb_set(engine_snapshot,'{neongammon,plies}','1'), result=result || $2 WHERE id=$1")
        .bind(job)
        .bind(json!({"checker_plies":1,"cube_plies":1,"bearoff_db":false}))
        .execute(&pool)
        .await
        .unwrap();
    Box::pin(jobs::run_one(&state)).await.unwrap();
    let completed = store::get_job(&pool, job).await.unwrap().unwrap();
    assert_eq!(completed.status, "completed", "{:?}", completed.error);
    let result = completed.result.unwrap();
    assert_eq!(result["checker_plies"], 1);
    assert_eq!(result["cube_plies"], 1);
    assert_eq!(result["bearoff_db"], false);
    assert_eq!(result["lines"].as_array().unwrap().len(), 2);
    assert_ne!(result["stream_seeds"][0], result["stream_seeds"][1]);
    assert!(result["gap_interval"].is_array());
    let old_first = result["lines"][0].clone();
    let mut checkpoint = result.clone();
    checkpoint["lines"] = json!([old_first]);
    checkpoint["gap"] = Value::Null;
    checkpoint["gap_interval"] = Value::Null;
    // Recover an expired claim with one line already committed.
    sqlx::query("UPDATE jobs SET status='running',lease_token=gen_random_uuid(),lease_until=now()-interval '1 second',progress=74,result=$2 WHERE id=$1")
        .bind(job).bind(&checkpoint).execute(&pool).await.unwrap();
    Box::pin(jobs::run_one(&state)).await.unwrap();
    let recovered = store::get_job(&pool, job).await.unwrap().unwrap();
    assert_eq!(recovered.status, "completed", "{:?}", recovered.error);
    assert_eq!(recovered.attempts, 2);
    assert_eq!(recovered.result.as_ref().unwrap()["lines"][0], old_first);
    // A new request can be cancelled independently of the previous evidence.
    let (code, new) = send(&app, "POST", "/api/rollouts", request).await;
    assert_eq!(code, 202, "{new}");
    let new_id = new["id"].as_str().unwrap();
    assert_eq!(
        send(
            &app,
            "POST",
            &format!("/api/jobs/{new_id}/cancel"),
            Value::Null
        )
        .await
        .0,
        200
    );
    let cube_request = json!({"move_id":response,"subject":"cube","boards":[],"trials":36,"truncation_plies":2,"seed":2});
    let (code, cube) = send(&app, "POST", "/api/rollouts", cube_request).await;
    assert_eq!(code, 202, "{cube}");
    let cube_id: Uuid = serde_json::from_value(cube["id"].clone()).unwrap();
    Box::pin(jobs::run_one(&state)).await.unwrap();
    let completed = store::get_job(&pool, cube_id).await.unwrap().unwrap();
    assert_eq!(completed.status, "completed", "{:?}", completed.error);
    let cube = completed.result.unwrap();
    assert_eq!(cube["responder"], true);
    assert_eq!(cube["player"], 0);
    assert_eq!(cube["lines"][2]["trials"], 0);
    assert_eq!(cube["lines"][2]["equity"], -1.);
    assert_eq!(cube["gap_interval"], Value::Null);
    assert_eq!(cube["pre_roll_probabilities"].as_array().unwrap().len(), 6);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM analysis_catalog_sources WHERE match_id=$1 AND source='native'",
    )
    .bind(match_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and a BGBlitz install"]
async fn tachiai_rolls_out_plays_on_the_same_dice_and_a_cube_response(pool: PgPool) {
    let (state, _, position, response) = fixture(&pool, 5).await;
    let app = api::router(state.clone());
    let (_, view) = send(
        &app,
        "GET",
        &format!("/api/rollouts?position_id={position}"),
        Value::Null,
    )
    .await;
    let a = &view["choices"][0]["board"];
    let b = &view["choices"][1]["board"];
    let mut request = json!({"position_id":position,"subject":"checker","boards":[a,b],"decision_plies":1,
        "trials":36,"truncation_plies":2,"seed":42,"engine":"tachiai"});
    let ((code, first), (other, second)) = tokio::join!(
        send(&app, "POST", "/api/rollouts", request.clone()),
        send(&app, "POST", "/api/rollouts", request.clone())
    );
    assert_eq!((code, other), (202, 202), "{first} {second}");
    assert_eq!(first["id"], second["id"]);
    assert_eq!(first["engine_snapshot"]["engine_id"], "tachiai");
    assert!(first["engine_snapshot"]["tachiai"]["weights_fingerprint"].is_string());
    assert_eq!(first["engine_snapshot"]["neongammon"], Value::Null);
    let run = |id: Value| {
        let (state, pool) = (state.clone(), pool.clone());
        async move {
            let id: Uuid = serde_json::from_value(id).unwrap();
            Box::pin(jobs::run_one(&state)).await.unwrap();
            let job = store::get_job(&pool, id).await.unwrap().unwrap();
            assert_eq!(job.status, "completed", "{:?}", job.error);
            job.result.unwrap()
        }
    };
    // BGBlitz's standard: cubeless at the score, the luck taken out.
    let cubeless = run(first["id"].clone()).await;
    assert_eq!(cubeless["cube_enabled"], false);
    assert_eq!(cubeless["variance_reduction"], true);
    assert_eq!(cubeless["equity_unit"], "cubeless_equity");
    assert_eq!(cubeless["beaver"], false);
    assert_eq!(cubeless["stream_seeds"][0], cubeless["stream_seeds"][1]);
    let lines = cubeless["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    for (line, board) in lines.iter().zip([a, b]) {
        assert_eq!(line["trials"], 36);
        assert_eq!(&line["board"], board);
        assert!(line["standard_error"].as_f64().unwrap() > 0.);
        assert_eq!(line["probabilities"].as_array().unwrap().len(), 6);
    }
    // The interval of the gap comes from the plays' difference trial by trial.
    let gap = cubeless["gap"].as_f64().unwrap();
    let interval = cubeless["gap_interval"].as_array().unwrap();
    let (low, high) = (interval[0].as_f64().unwrap(), interval[1].as_f64().unwrap());
    assert!(low < gap && gap < high);
    assert!(
        (gap - (lines[0]["equity"].as_f64().unwrap() - lines[1]["equity"].as_f64().unwrap())).abs()
            < 1e-12
    );
    // With the cube: another rollout, without variance reduction.
    request["cubeful"] = json!(true);
    let (code, job) = send(&app, "POST", "/api/rollouts", request.clone()).await;
    assert_eq!(code, 202, "{job}");
    assert_ne!(job["id"], first["id"]);
    let cubeful = run(job["id"].clone()).await;
    assert_eq!(cubeful["cube_enabled"], true);
    assert_eq!(cubeful["variance_reduction"], Value::Null);
    assert_eq!(cubeful["equity_unit"], "cubeful_equity");
    assert_eq!(cubeful["lines"].as_array().unwrap().len(), 2);
    assert!(cubeful["gap_interval"].is_array());
    // The same request on the same dice gives the same lines.
    let (_, job) = send(&app, "POST", "/api/rollouts", request.clone()).await;
    assert_eq!(run(job["id"].clone()).await["lines"], cubeful["lines"]);
    // White's take of Black's double, from White's side.
    let cube_request = json!({"move_id":response,"subject":"cube","boards":[],"trials":36,"truncation_plies":2,"seed":2,"engine":"tachiai"});
    let (code, job) = send(&app, "POST", "/api/rollouts", cube_request.clone()).await;
    assert_eq!(code, 202, "{job}");
    let cube = run(job["id"].clone()).await;
    assert_eq!(cube["responder"], true);
    assert_eq!(cube["player"], 0);
    assert_eq!(cube["cube_enabled"], true);
    let lines = cube["lines"].as_array().unwrap();
    assert_eq!(
        lines
            .iter()
            .map(|l| l["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["no_double", "double_take", "double_pass"]
    );
    assert_eq!(lines[1]["trials"], 36);
    assert_eq!(lines[2]["trials"], 0);
    assert_eq!(lines[2]["equity"], -1.);
    assert_eq!(lines[2]["standard_error"], Value::Null);
    assert_eq!(cube["gap_interval"], Value::Null);
    assert_eq!(cube["pre_roll_probabilities"].as_array().unwrap().len(), 6);
    // Requests TachiAI's rollouts do not take.
    for (field, value) in [("cubeful", json!(true)), ("engine", json!("gnubg"))] {
        let mut refused = cube_request.clone();
        refused[field] = value;
        let (code, detail) = send(&app, "POST", "/api/rollouts", refused).await;
        assert_eq!(code, 422, "{detail}");
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn puretd_rolls_out_plays_on_the_same_dice_and_a_cube_response(pool: PgPool) {
    let (state, _, position, response) = fixture(&pool, 5).await;
    let app = api::router(state.clone());
    let (status, engines) = send(&app, "GET", "/api/engines", Value::Null).await;
    assert_eq!(status, 200, "{engines}");
    let available = engines
        .as_array()
        .and_then(|list| list.iter().find(|e| e["id"] == "puretd"))
        .and_then(|e| e["available"].as_bool())
        .unwrap_or(false);
    if !available {
        return;
    }

    let (_, view) = send(
        &app,
        "GET",
        &format!("/api/rollouts?position_id={position}"),
        Value::Null,
    )
    .await;
    let a = &view["choices"][0]["board"];
    let b = &view["choices"][1]["board"];
    let request = json!({
        "position_id": position,
        "subject": "checker",
        "boards": [a, b],
        "decision_plies": 1,
        "trials": 36,
        "truncation_plies": 2,
        "seed": 42,
        "engine": "puretd"
    });
    let ((code, first), (other, second)) = tokio::join!(
        send(&app, "POST", "/api/rollouts", request.clone()),
        send(&app, "POST", "/api/rollouts", request.clone())
    );
    assert_eq!((code, other), (202, 202), "{first} {second}");
    assert_eq!(first["id"], second["id"]);
    assert_eq!(first["engine_snapshot"]["engine_id"], "puretd");
    assert!(first["engine_snapshot"]["puretd"]["weights_fingerprint"].is_string());
    assert!(
        first["engine_snapshot"]["puretd"]["threads"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );
    assert_eq!(first["engine_snapshot"]["neongammon"], Value::Null);
    let run = |id: Value| {
        let (state, pool) = (state.clone(), pool.clone());
        async move {
            let id: Uuid = serde_json::from_value(id).unwrap();
            Box::pin(jobs::run_one(&state)).await.unwrap();
            let job = store::get_job(&pool, id).await.unwrap().unwrap();
            assert_eq!(job.status, "completed", "{:?}", job.error);
            job.result.unwrap()
        }
    };
    let cubeful = run(first["id"].clone()).await;
    assert_eq!(cubeful["cube_enabled"], true);
    assert_eq!(cubeful["variance_reduction"], true);
    assert_eq!(cubeful["equity_unit"], "cubeful_equity");
    assert_eq!(cubeful["beaver"], false);
    assert_eq!(cubeful["bearoff_db"], true);
    assert_eq!(cubeful["stream_seeds"][0], cubeful["stream_seeds"][1]);
    let lines = cubeful["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    for (line, board) in lines.iter().zip([a, b]) {
        assert_eq!(line["trials"], 36);
        assert_eq!(&line["board"], board);
        assert!(line["standard_error"].as_f64().unwrap() > 0.);
        assert_eq!(line["probabilities"].as_array().unwrap().len(), 6);
    }
    let gap = cubeful["gap"].as_f64().unwrap();
    let interval = cubeful["gap_interval"].as_array().unwrap();
    let (low, high) = (interval[0].as_f64().unwrap(), interval[1].as_f64().unwrap());
    assert!(low < gap && gap < high);
    assert!(
        (gap - (lines[0]["equity"].as_f64().unwrap() - lines[1]["equity"].as_f64().unwrap())).abs()
            < 1e-12
    );
    // Deterministic repeat on the same seed gives bit-identical lines.
    let (_, repeat_job) = send(&app, "POST", "/api/rollouts", request.clone()).await;
    assert_eq!(
        run(repeat_job["id"].clone()).await["lines"],
        cubeful["lines"]
    );

    // White's take of Black's double, from White's perspective.
    let cube_request = json!({
        "move_id": response,
        "subject": "cube",
        "boards": [],
        "trials": 36,
        "truncation_plies": 2,
        "seed": 2,
        "engine": "puretd"
    });
    let (code, job) = send(&app, "POST", "/api/rollouts", cube_request.clone()).await;
    assert_eq!(code, 202, "{job}");
    let cube = run(job["id"].clone()).await;
    assert_eq!(cube["responder"], true);
    assert_eq!(cube["player"], 0);
    assert_eq!(cube["cube_enabled"], true);
    assert_eq!(cube["variance_reduction"], true);
    let lines = cube["lines"].as_array().unwrap();
    assert_eq!(
        lines
            .iter()
            .map(|l| l["label"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["no_double", "double_take", "double_pass"]
    );
    assert_eq!(lines[1]["trials"], 36);
    assert_eq!(lines[2]["trials"], 0);
    assert_eq!(lines[2]["equity"], -1.);
    assert_eq!(lines[2]["standard_error"], Value::Null);
    assert_eq!(cube["gap_interval"], Value::Null);
    assert_eq!(cube["pre_roll_probabilities"].as_array().unwrap().len(), 6);

    // PureTD does not accept TachiAI's `cubeful` override flag.
    let mut refused = request;
    refused["cubeful"] = json!(false);
    let (code, detail) = send(&app, "POST", "/api/rollouts", refused).await;
    assert_eq!(code, 422, "{detail}");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn competition_restricts_target_submission_history_progress_and_cancellation(pool: PgPool) {
    let (state, mat, position, _) = fixture(&pool, 5).await;
    let job:Uuid=sqlx::query_scalar("INSERT INTO jobs(id,kind,match_uuid,plies,status,engine_config,engine_snapshot,result) VALUES(gen_random_uuid(),'rollout',$1,1,'queued','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$2) RETURNING id")
        .bind(mat).bind(json!({"occurrence_id":position,"subject":"checker","lines":[]})).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO play_sessions(id,state,gnubg_path,sgf,native_id,library_match_id) VALUES(gen_random_uuid(),$1,'','','',$2)")
        .bind(json!({"phase":"roll","play_mode":"competition","match_length":5})).bind(mat).execute(&pool).await.unwrap();
    let app = api::router(state);
    let (code, body) = send(
        &app,
        "POST",
        "/api/rollouts",
        json!({"position_id":position,"subject":"checker","boards":[],"trials":36,"seed":1}),
    )
    .await;
    assert_eq!(code, 422, "{body}");
    assert!(body["error"].as_str().unwrap().contains("competition"));
    for path in [
        format!("/api/rollouts?position_id={position}"),
        format!("/api/jobs/{job}"),
        format!("/api/jobs/{job}/events"),
    ] {
        assert_eq!(send(&app, "GET", &path, Value::Null).await.0, 422);
    }
    let (_, batch) = send(&app, "POST", "/api/jobs/status", json!({"ids":[job]})).await;
    assert_eq!(batch["restricted"], json!([job]));
    assert_eq!(
        send(
            &app,
            "POST",
            &format!("/api/jobs/{job}/cancel"),
            Value::Null
        )
        .await
        .0,
        422
    );
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn history_filters_the_requested_subject_before_limiting_a_shared_occurrence(pool: PgPool) {
    let (state, mat, position, _) = fixture(&pool, 5).await;
    let checker_move: Uuid =
        sqlx::query_scalar("SELECT id FROM match_moves WHERE position_uuid=$1")
            .bind(position)
            .fetch_one(&pool)
            .await
            .unwrap();
    // The same checker occurrence is a legal target for a rollout of its pre-roll cube.
    // Every cube job is newer than both checker jobs.
    sqlx::query(
        "INSERT INTO jobs(id,match_uuid,kind,plies,status,engine_config,engine_snapshot,result,created_at)
        SELECT gen_random_uuid(),$1,'rollout',1,'completed','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}'::jsonb,
            jsonb_build_object('subject',CASE WHEN n<=2 THEN 'checker' ELSE 'cube' END,
                              'occurrence_id',$2::uuid),
            now() + n * interval '1 second' FROM generate_series(1,58) AS n",
    )
    .bind(mat)
    .bind(position)
    .execute(&pool)
    .await
    .unwrap();
    let app = api::router(state);
    for (query, subject, count) in [
        (format!("position_id={position}"), "checker", 2),
        (format!("move_id={checker_move}"), "cube", 50),
        (
            format!("move_id={checker_move}&subject=checker"),
            "checker",
            2,
        ),
        (format!("position_id={position}&subject=cube"), "cube", 50),
    ] {
        let (code, view) = send(&app, "GET", &format!("/api/rollouts?{query}"), Value::Null).await;
        assert_eq!(code, 200, "{view}");
        let jobs = view["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), count, "{query}");
        assert!(jobs.iter().all(|job| job["result"]["subject"] == subject));
    }
}

/// End-to-end reference for neongammon#54. New jobs use NeonGammon
/// 4.1.0 and NeonDojo's independent dice streams, so compare equity gaps with the published 3.2.2
/// reference intervals rather than requiring identical Monte Carlo estimates.
#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires the NeonGammon assets and full 20,736-trial rollouts"]
async fn checker_comparison_issue_54(pool: PgPool) {
    let sgf = include_str!("fixtures/rollout-54.sgf");
    let imported = store::import_match(
        &pool,
        "rollout-54.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let match_id = imported.r#match.id;
    let id: Uuid = sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 AND position_id='xs7BgCGY88gDQA' AND gnubg_match_id='cAmvAAAAAAAE'")
        .bind(match_id).fetch_one(&pool).await.unwrap();
    let state = AppState::new(pool.clone(), Engine::new("gnubg".into()));
    let app = api::router(state.clone());
    let path = format!("/api/rollouts?position_id={id}");
    let (code, target) = send(&app, "GET", &path, Value::Null).await;
    assert_eq!(code, 200, "{target}");
    let choices = serde_json::from_value::<neondojo::position_rollouts::RolloutTargetView>(target)
        .unwrap()
        .choices;
    assert_eq!(choices.len(), 3);
    let find = |step: &str| {
        &choices
            .iter()
            .find(|c| c.notation.contains(step))
            .unwrap()
            .board
    };
    let played = &choices.iter().find(|c| c.played).unwrap().board;
    let middle = find("13/7");
    let last = find("8/2");
    for trials in [1296, 20736] {
        for (a, b, reference) in [
            (played, middle, [0.3439, 0.3673]),
            (middle, last, [0.0133, 0.0395]),
        ] {
            let (code, queued) = send(
                &app,
                "POST",
                "/api/rollouts",
                json!({
                    "position_id":id, "subject":"checker", "boards":[a,b],
                    "trials":trials, "truncation_plies":null, "seed":1
                }),
            )
            .await;
            assert_eq!(code, 202, "{queued}");
            let job_id: Uuid = serde_json::from_value(queued["id"].clone()).unwrap();
            jobs::run_one(&state).await.unwrap();
            let job = store::get_job(&pool, job_id).await.unwrap().unwrap();
            assert_eq!(job.status, "completed", "{:?}", job.error);
            let result: neondojo::position_rollouts::LocalRolloutResult =
                serde_json::from_value(job.result.unwrap()).unwrap();
            assert_eq!((result.checker_plies, result.cube_plies), (2, 2));
            assert!(result.bearoff_db && result.cube_enabled);
            assert_eq!(result.truncation_plies, None);
            assert_eq!(result.lines.len(), 2);
            assert!(result.lines.iter().all(|l| l.trials == trials));
            assert!(result.lines.iter().any(|l| l.board.as_ref() == Some(a)));
            assert!(result.lines.iter().any(|l| l.board.as_ref() == Some(b)));
            assert_ne!(result.stream_seeds[0], result.stream_seeds[1]);
            let sign = if result.lines[0].board.as_ref() == Some(a) {
                1.0
            } else {
                -1.0
            };
            let gap = sign * result.gap.unwrap();
            let [lo, hi] = result.gap_interval.unwrap();
            let [lo, hi] = if sign > 0.0 { [lo, hi] } else { [-hi, -lo] };
            eprintln!(
                "NG54 {trials} trials, first candidate {}, gap {gap:.5}, 95% [{lo:.5}, {hi:.5}], seeds {:?}",
                if a == played { "bar/16" } else { "bar/22 13/7" },
                result.stream_seeds
            );
            assert!(
                hi >= reference[0] && lo <= reference[1],
                "gap {gap}, interval [{lo}, {hi}] vs {reference:?}"
            );
            if a == played || trials == 20736 {
                assert!(lo > 0.0);
            } else {
                assert!(lo <= 0.0 && hi >= 0.0);
            }
        }
    }
    let (_, history) = send(&app, "GET", &path, Value::Null).await;
    assert_eq!(history["jobs"].as_array().unwrap().len(), 4);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn deleting_source_match_preserves_saved_position_rollouts_and_gates_xg_attachments(
    pool: PgPool,
) {
    let (state, mat, saved_pos, _) = fixture(&pool, 0).await;
    let unsaved_pos: Uuid = sqlx::query_scalar(
        "SELECT id FROM positions WHERE match_uuid=$1 AND id<>$2 ORDER BY ordinal LIMIT 1",
    )
    .bind(mat)
    .bind(saved_pos)
    .fetch_one(&pool)
    .await
    .unwrap();
    let saved_move: Uuid =
        sqlx::query_scalar("SELECT id FROM match_moves WHERE position_uuid=$1 LIMIT 1")
            .bind(saved_pos)
            .fetch_one(&pool)
            .await
            .unwrap();

    // Model an imported XG money session with recorded rules and rollout attachments.
    sqlx::query("UPDATE matches SET format='xg', original=$2, beaver_enabled=true, max_cube_value=64 WHERE id=$1")
        .bind(mat)
        .bind(&b"synthetic-xg-bytes"[..])
        .execute(&pool)
        .await
        .unwrap();
    let xg_checker = json!({
        "game_no": 1,
        "source_move_no": 1,
        "checker_ply": null,
        "kind": "checker",
        "player": 1,
        "played": "8/5 6/5",
        "engine": "eXtreme Gammon",
        "engine_version": null,
        "method": "rollout",
        "depth": "Rollout",
        "depth_plies": null,
        "candidates": [{
            "rank": 1,
            "notation": "8/5 6/5",
            "equity": 0.2,
            "equity_kind": "cubeful",
            "probabilities": {},
            "depth": "Rollout",
            "raw": {"rollout_index": 0}
        }],
        "cube": null,
        "raw": {}
    });
    let xg_cube = json!({
        "game_no": 1,
        "source_move_no": 1,
        "checker_ply": null,
        "kind": "cube",
        "player": 1,
        "played": "Double",
        "engine": "eXtreme Gammon",
        "engine_version": null,
        "method": "rollout",
        "depth": "Rollout",
        "depth_plies": null,
        "candidates": [],
        "cube": {},
        "raw": {"raw": {"rollout_index": 1}}
    });
    sqlx::query(
        "INSERT INTO imported_analyses(match_uuid,position_uuid,source_ordinal,game_no,source_move_no,kind,data)
         VALUES($1,$2,0,1,1,'checker',$3),($1,$2,1,1,1,'cube',$4)",
    )
    .bind(mat)
    .bind(saved_pos)
    .bind(&xg_checker)
    .bind(&xg_cube)
    .execute(&pool)
    .await
    .unwrap();

    // Bookmark the saved position.
    sqlx::query("INSERT INTO saved_positions(position_uuid) VALUES($1)")
        .bind(saved_pos)
        .execute(&pool)
        .await
        .unwrap();

    // Insert completed local rollouts: one for saved_pos, one keyed by saved_move, and one for unsaved_pos.
    let saved_pos_job: Uuid = sqlx::query_scalar(
        "INSERT INTO jobs(id,match_uuid,kind,plies,status,engine_config,engine_snapshot,result)
         VALUES(gen_random_uuid(),$1,'rollout',2,'completed','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$2) RETURNING id",
    )
    .bind(mat)
    .bind(json!({"subject":"checker","occurrence_id":saved_pos,"match_uuid":mat,"lines":[]}))
    .fetch_one(&pool)
    .await
    .unwrap();
    let saved_move_job: Uuid = sqlx::query_scalar(
        "INSERT INTO jobs(id,match_uuid,kind,plies,status,engine_config,engine_snapshot,result)
         VALUES(gen_random_uuid(),$1,'rollout',1,'completed','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$2) RETURNING id",
    )
    .bind(mat)
    .bind(json!({"subject":"cube","occurrence_id":saved_move,"match_uuid":mat,"lines":[]}))
    .fetch_one(&pool)
    .await
    .unwrap();
    let unsaved_job: Uuid = sqlx::query_scalar(
        "INSERT INTO jobs(id,match_uuid,kind,plies,status,engine_config,engine_snapshot,result)
         VALUES(gen_random_uuid(),$1,'rollout',2,'completed','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$2) RETURNING id",
    )
    .bind(mat)
    .bind(json!({"subject":"checker","occurrence_id":unsaved_pos,"match_uuid":mat,"lines":[]}))
    .fetch_one(&pool)
    .await
    .unwrap();

    let app = api::router(state);

    // Before deleting the source match, XG rollout attachments are advertised.
    let before_records = neondojo::imported_analysis::position_records(&pool, saved_pos)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(before_records.len(), 2);
    assert_eq!(before_records[0].rollout_slots, vec![0]);
    assert!(before_records[1].cube_rollout);

    // Delete the source match via library actions.
    let (code, action) = send(
        &app,
        "POST",
        "/api/library/actions",
        json!({"action":"delete","match_ids":[mat]}),
    )
    .await;
    assert_eq!(code, 200, "{action}");
    assert_eq!(action["results"][0]["status"], "deleted");

    let host: Uuid = sqlx::query_scalar("SELECT match_uuid FROM positions WHERE id=$1")
        .bind(saved_pos)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(host, mat);

    // Both completed local rollouts attached to retained occurrences survive on host,
    // while the unsaved position's rollout cascaded away.
    for job_id in [saved_pos_job, saved_move_job] {
        let (job_match, result_match): (Uuid, String) =
            sqlx::query_as("SELECT match_uuid, result->>'match_uuid' FROM jobs WHERE id=$1")
                .bind(job_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(job_match, host);
        assert_eq!(result_match, host.to_string());
    }
    let unsaved_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM jobs WHERE id=$1)")
        .bind(unsaved_job)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!unsaved_exists);

    // Rollout history API returns the preserved rollout on the retained position.
    let (code, target) = send(
        &app,
        "GET",
        &format!("/api/rollouts?position_id={saved_pos}"),
        Value::Null,
    )
    .await;
    assert_eq!(code, 200, "{target}");
    assert_eq!(target["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(target["jobs"][0]["id"], saved_pos_job.to_string());

    // After retention clears original bytes, XG rollout attachments are no longer advertised.
    let after_records = neondojo::imported_analysis::position_records(&pool, saved_pos)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_records.len(), 2);
    assert!(after_records[0].rollout_slots.is_empty());
    assert!(!after_records[1].cube_rollout);

    let retained_rules: (bool, i32) =
        sqlx::query_as("SELECT beaver_enabled, max_cube_value FROM matches WHERE id=$1")
            .bind(host)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(retained_rules, (true, 64));

    // A money position retained before migration 0104 has neither the original
    // file nor its recorded rules. Reject the request before probing an engine.
    sqlx::query("UPDATE matches SET beaver_enabled=NULL, max_cube_value=NULL WHERE id=$1")
        .bind(host)
        .execute(&pool)
        .await
        .unwrap();
    let choices = target["choices"].as_array().unwrap();
    let (code, body) = send(
        &app,
        "POST",
        "/api/rollouts",
        json!({
            "position_id": saved_pos,
            "subject": "checker",
            "boards": [choices[0]["board"], choices[1]["board"]],
            "trials": 36,
            "seed": 1
        }),
    )
    .await;
    assert_eq!(code, 422, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("Original source rules are unavailable"),
        "unexpected error: {body}"
    );
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn deleting_legacy_xg_money_match_with_unreadable_source_preserves_unknown_rules(
    pool: PgPool,
) {
    let (state, source, position, _) = fixture(&pool, 0).await;
    sqlx::query(
        "UPDATE matches SET format='xg', original=$2, beaver_enabled=NULL, max_cube_value=NULL
         WHERE id=$1",
    )
    .bind(source)
    .bind(&b"unreadable-xg"[..])
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO saved_positions(position_uuid) VALUES($1)")
        .bind(position)
        .execute(&pool)
        .await
        .unwrap();

    let app = api::router(state);
    let (status, action) = send(
        &app,
        "POST",
        "/api/library/actions",
        json!({"action":"delete","match_ids":[source]}),
    )
    .await;
    assert_eq!(status, 200, "{action}");
    assert_eq!(action["results"][0]["status"], "deleted");

    let (host, beaver, max_cube): (Uuid, Option<bool>, Option<i32>) = sqlx::query_as(
        "SELECT m.id, m.beaver_enabled, m.max_cube_value
         FROM positions p JOIN matches m ON m.id=p.match_uuid WHERE p.id=$1",
    )
    .bind(position)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_ne!(host, source);
    assert_eq!((beaver, max_cube), (None, None));

    let (status, body) = send(
        &app,
        "POST",
        "/api/rollouts",
        json!({"position_id":position,"subject":"cube","boards":[],"trials":36,"seed":1}),
    )
    .await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body["error"], "Original source rules are unavailable");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn live_play_source_revision_advance_preserves_earlier_rollouts(pool: PgPool) {
    let (state, mat, position, _) = fixture(&pool, 5).await;
    let initial_rev: i64 = sqlx::query_scalar("SELECT source_revision FROM matches WHERE id=$1")
        .bind(mat)
        .fetch_one(&pool)
        .await
        .unwrap();

    // Insert a completed rollout and an in-flight queued rollout recorded at initial_rev.
    let completed_job: Uuid = sqlx::query_scalar(
        "INSERT INTO jobs(id,match_uuid,source_revision,kind,plies,status,engine_config,engine_snapshot,result)
         VALUES(gen_random_uuid(),$1,$2,'rollout',2,'completed','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$3) RETURNING id",
    )
    .bind(mat)
    .bind(initial_rev)
    .bind(json!({"subject":"checker","occurrence_id":position,"match_uuid":mat,"lines":[]}))
    .fetch_one(&pool)
    .await
    .unwrap();
    let queued_job: Uuid = sqlx::query_scalar(
        "INSERT INTO jobs(id,match_uuid,source_revision,kind,plies,status,engine_config,engine_snapshot,result)
         VALUES(gen_random_uuid(),$1,$2,'rollout',2,'queued','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$3) RETURNING id",
    )
    .bind(mat)
    .bind(initial_rev)
    .bind(json!({"subject":"checker","occurrence_id":position,"match_uuid":mat,"lines":[]}))
    .fetch_one(&pool)
    .await
    .unwrap();

    // Simulate an append-only Coach/Tutor live-play turn advancing matches.source_revision
    // while keeping earlier positions intact.
    sqlx::query("UPDATE matches SET source_revision = source_revision + 3 WHERE id=$1")
        .bind(mat)
        .execute(&pool)
        .await
        .unwrap();

    let app = api::router(state);
    let (code, view) = send(
        &app,
        "GET",
        &format!("/api/rollouts?position_id={position}"),
        Value::Null,
    )
    .await;
    assert_eq!(code, 200, "{view}");
    let ids: Vec<String> = view["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["id"].as_str().unwrap().to_owned())
        .collect();
    assert!(ids.contains(&completed_job.to_string()), "{ids:?}");
    assert!(ids.contains(&queued_job.to_string()), "{ids:?}");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn open_watch_job_events_stream_terminates_when_restore_begins(pool: PgPool) {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header},
    };
    use futures_util::StreamExt;
    use std::time::Duration;
    use tower::ServiceExt;

    let (state, mat, position, _) = fixture(&pool, 5).await;
    let job_id: Uuid = sqlx::query_scalar(
        "INSERT INTO jobs(id,match_uuid,kind,plies,status,engine_config,engine_snapshot,result)
         VALUES(gen_random_uuid(),$1,'rollout',2,'running','gnubg:rollout','{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\",\"engine_version\":null}',$2) RETURNING id",
    )
    .bind(mat)
    .bind(json!({"subject":"checker","occurrence_id":position,"match_uuid":mat,"lines":[]}))
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO job_events(job_id,event,data) VALUES($1,'queued',$2)")
        .bind(job_id)
        .bind(json!({"status":"queued","progress":0}))
        .execute(&pool)
        .await
        .unwrap();

    let app = api::router(state.clone());
    let archive = app
        .clone()
        .oneshot(
            Request::get("/api/database-backup")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(archive.status(), StatusCode::OK);
    let archive = to_bytes(archive.into_body(), 16 * 1024 * 1024)
        .await
        .unwrap();

    // Open a facade job-event stream and consume the initial queued event so it parks on select!.
    let facade = neondojo::facade::BackendFacade::new(state.clone());
    let mut stream = facade.watch_job_events(job_id, 0).await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("initial event")
        .expect("queued event");
    assert_eq!(first.event, "queued");

    // Start a real restore; the open stream must terminate promptly as restore begins.
    let restore_task = tokio::spawn(async move {
        app.oneshot(
            Request::post("/api/database-backup?replace=true")
                .header(header::CONTENT_TYPE, "application/vnd.neondojo.backup")
                .body(Body::from(archive))
                .unwrap(),
        )
        .await
        .unwrap()
    });

    let next_event = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("watch_job_events must terminate promptly when restore begins");
    assert!(
        next_event.is_none(),
        "expected stream termination on restore, got {next_event:?}"
    );

    let restore_response = tokio::time::timeout(Duration::from_secs(10), restore_task)
        .await
        .expect("restore completes")
        .unwrap();
    assert_eq!(restore_response.status(), StatusCode::NO_CONTENT);
}
