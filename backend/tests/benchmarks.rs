use crate::support;
use neondojo::{
    api::{self, AppState},
    engine::Engine,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use support::call;

fn engine() -> Engine {
    Engine::new(std::env::var("GNUBG_BIN").unwrap_or("gnubg".into()))
}

#[cfg(unix)]
#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn health_allows_gnubg_version_startup_past_300_ms(pool: PgPool) {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("gnubg");
    std::fs::write(
        &executable,
        "#!/bin/sh\nsleep 0.6\nprintf '%s\\n' 'GNU Backgammon test version'\n",
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    let app = api::router(AppState::new(
        pool,
        Engine::new(executable.to_str().unwrap().to_owned()),
    ));

    let (status, health) = call(app, "GET", "/api/health", Value::Null).await;
    assert_eq!(status, 200, "{health}");
    assert_eq!(health["gnubg"], "GNU Backgammon test version");
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn interrupted_play_measurements_never_publish_partial_times(pool: PgPool) {
    let state = AppState::new(pool.clone(), engine());
    let app = api::router(state.clone());
    for interruption in ["restart", "lease expired", "cancel"] {
        let (status, run) = call(app.clone(), "POST", "/api/benchmarks/play", Value::Null).await;
        assert_eq!(status, 202, "{run}");
        assert_eq!(run["play_reference"]["total_turns"], 11);
        let id = uuid::Uuid::parse_str(run["id"].as_str().unwrap()).unwrap();
        sqlx::query("UPDATE benchmark_runs SET status='running',started_at=now(),completed_turns=1,worker_token=$2,lease_until=now()-interval '1 second' WHERE id=$1")
            .bind(id).bind(uuid::Uuid::new_v4()).execute(&pool).await.unwrap();
        match interruption {
            "restart" => neondojo::benchmarks::recover_interrupted(&pool)
                .await
                .unwrap(),
            "lease expired" => assert!(!neondojo::benchmarks::run_one(&state).await.unwrap()),
            _ => {
                let (status, _) = call(
                    app.clone(),
                    "POST",
                    &format!("/api/benchmarks/{id}/cancel"),
                    Value::Null,
                )
                .await;
                assert_eq!(status, 200);
            }
        }
        let (_, history) = call(app.clone(), "GET", "/api/benchmarks", Value::Null).await;
        let saved = &history["runs"][0];
        assert_eq!(saved["id"], run["id"]);
        assert_eq!(
            saved["status"],
            if interruption == "cancel" {
                "cancelled"
            } else {
                "failed"
            }
        );
        assert_eq!(saved["completed_turns"], 1);
        assert!(saved["total_elapsed_ms"].is_null());
        assert!(saved["average_turn_ms"].is_null());
        assert!(saved["average_move_ms"].is_null());
        if interruption != "cancel" {
            assert!(saved["error"].as_str().unwrap().contains(interruption));
        }
        assert_eq!(history["active"], false);
    }
}

#[test]
fn reference_and_openapi_describe_the_fixed_workload() {
    use utoipa::OpenApi;
    let reference = serde_json::to_value(neondojo::benchmarks::reference()).unwrap();
    assert_eq!(reference["total_games"], 10);
    assert_eq!(reference["total_moves"], 460);
    assert_eq!(reference["sha256"].as_str().unwrap().len(), 64);
    assert!(reference["protocol"]["game_timeout_seconds"].is_null());
    assert_eq!(reference["protocol"]["id"], "gnubg-match-v4-unlimited");
    let schema = serde_json::to_value(api::ApiDoc::openapi()).unwrap();
    for path in [
        "/api/benchmarks",
        "/api/benchmarks/play",
        "/api/benchmarks/reference",
        "/api/benchmarks/{id}",
        "/api/benchmarks/{id}/cancel",
    ] {
        assert!(schema["paths"][path].is_object(), "{path}");
    }
    assert!(schema["paths"]["/api/benchmarks/{id}"]["delete"].is_object());
}

async fn insert_run(pool: &PgPool, status: &str) -> uuid::Uuid {
    let id = uuid::Uuid::new_v4();
    let reference = neondojo::benchmarks::reference();
    let completed = status == "completed";
    sqlx::query("INSERT INTO benchmark_runs(id,status,finished_at,machine,engine_id,engine_name,engine_version,engine_path,plies,reference,protocol,reference_sgf,completed_games,analyzed_moves,total_elapsed_ms,average_move_ms) VALUES($1,$2,CASE WHEN $2 IN ('queued','running') THEN NULL ELSE now() END,$3,'gnubg','GNUbg','GNU Backgammon test','/usr/bin/gnubg',2,$4,$5,$6,$7,$8,$9,$10)")
        .bind(id)
        .bind(status)
        .bind(json!({"id":uuid::Uuid::new_v4(),"name":"Test machine","os":"macos","architecture":"aarch64"}))
        .bind(serde_json::to_value(&reference).unwrap())
        .bind(serde_json::to_value(&reference.protocol).unwrap())
        .bind(neondojo::benchmarks::REFERENCE_SGF)
        .bind(if completed { 10 } else { 0 })
        .bind(if completed { 460 } else { 0 })
        .bind(completed.then_some(4600.0))
        .bind(completed.then_some(10.0))
        .execute(pool)
        .await
        .unwrap();
    id
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn play_start_resumes_after_a_benchmark_lease_expires(pool: PgPool) {
    let app = api::router(AppState::new(
        pool.clone(),
        Engine::new("/missing/gnubg".into()),
    ));
    let id = insert_run(&pool, "running").await;
    for (seconds, expected) in [(60.0, 409), (-1.0, 503)] {
        sqlx::query("UPDATE benchmark_runs SET worker_token=$2,lease_until=now()+make_interval(secs=>$3) WHERE id=$1")
            .bind(id).bind(uuid::Uuid::new_v4()).bind(seconds).execute(&pool).await.unwrap();
        let (status, body) = call(
            app.clone(),
            "POST",
            "/api/play/sessions",
            json!({"human_player":0,"match_length":1}),
        )
        .await;
        // Once the lease expires, Play can reach its own engine availability check.
        assert_eq!(status, expected, "{body}");
    }
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn deletes_only_finished_runs_from_the_history(pool: PgPool) {
    let app = api::router(AppState::new(pool.clone(), engine()));
    let mut kept = Vec::new();
    for status in ["queued", "running"] {
        let id = insert_run(&pool, status).await;
        let (code, body) = call(
            app.clone(),
            "DELETE",
            &format!("/api/benchmarks/{id}"),
            Value::Null,
        )
        .await;
        assert_eq!(code, 409, "{status}: {body}");
        assert_eq!(body["error"], "Cancel the benchmark before deleting it");
        kept.push(id);
    }
    for status in ["completed", "failed", "cancelled"] {
        let id = insert_run(&pool, status).await;
        let uri = format!("/api/benchmarks/{id}");
        let (code, body) = call(app.clone(), "DELETE", &uri, Value::Null).await;
        assert_eq!(code, 204, "{status}: {body}");
        let (code, _) = call(app.clone(), "DELETE", &uri, Value::Null).await;
        assert_eq!(code, 404, "{status} is gone");
    }
    let (code, _) = call(
        app.clone(),
        "DELETE",
        &format!("/api/benchmarks/{}", uuid::Uuid::new_v4()),
        Value::Null,
    )
    .await;
    assert_eq!(code, 404);
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    let ids: Vec<&str> = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{list}");
    for id in kept {
        assert!(ids.contains(&id.to_string().as_str()));
    }
    assert_eq!(list["active"], true);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn runs_are_immutable_snapshots_and_cancellation_survives_reload(pool: PgPool) {
    let app = api::router(AppState::new(pool.clone(), engine()));
    let body = json!({"engine_id":"gnubg","plies":[1,3]});
    let (left, right) = tokio::join!(
        call(app.clone(), "POST", "/api/benchmarks", body.clone()),
        call(app.clone(), "POST", "/api/benchmarks", body),
    );
    let ((accepted, first), (conflict, detail)) = if left.0 == 202 {
        (left, right)
    } else {
        (right, left)
    };
    assert_eq!(accepted, 202, "{first}");
    assert_eq!(conflict, 409, "{detail}");
    assert_eq!(first.as_array().unwrap().len(), 2);
    assert_eq!(first[0]["status"], "queued");
    assert!(first[0]["engine_path"].as_str().unwrap().starts_with('/'));
    assert!(
        first[0]["engine_version"]
            .as_str()
            .unwrap()
            .starts_with("GNU Backgammon")
    );
    assert!(first[0]["total_elapsed_ms"].is_null());
    assert!(!first[0]["machine"]["id"].as_str().unwrap().is_empty());
    assert_eq!(first[0]["machine"], first[1]["machine"]);
    let uri = format!(
        "/api/benchmarks/{}/cancel",
        first[0]["id"].as_str().unwrap()
    );
    let (status, cancelled) = call(app.clone(), "POST", &uri, Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(cancelled["status"], "cancelled");
    assert!(cancelled["average_move_ms"].is_null());
    assert_eq!(
        call(app, "POST", &uri, Value::Null).await.1["status"],
        "cancelled"
    );
    let reloaded = api::router(AppState::new(pool, Engine::new("/different-engine".into())));
    let (_, list) = call(reloaded, "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(list["runs"].as_array().unwrap().len(), 2);
    let saved = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == first[0]["id"])
        .unwrap();
    assert_eq!(saved["machine"], first[0]["machine"]);
    assert_eq!(saved["reference"], first[0]["reference"]);
    assert_eq!(saved["engine_path"], first[0]["engine_path"]);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn rejects_invalid_depths_and_unavailable_engines_without_partial_runs(pool: PgPool) {
    let app = api::router(AppState::new(pool, Engine::new("/missing/gnubg".into())));
    for body in [
        json!({"engine_id":"gnubg","plies":[]}),
        json!({"engine_id":"gnubg","plies":[1,1]}),
        json!({"engine_id":"gnubg","plies":[-1]}),
        json!({"engine_id":"gnubg","plies":[6]}),
        json!({"engine_id":"neongammon","plies":[0]}),
        json!({"engine_id":"neongammon","plies":[5]}),
        json!({"engine_id":"bgsage","plies":[2]}),
        json!({"engine_id":"gnubg","plies":[1]}),
        json!({}),
    ] {
        let (status, result) = call(app.clone(), "POST", "/api/benchmarks", body).await;
        assert_eq!(status, 422, "{result}");
    }
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(list["runs"], json!([]));
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn native_zero_ply_run_completes_all_games_and_moves(pool: PgPool) {
    let state = AppState::new(pool.clone(), engine());
    let app = api::router(state.clone());
    let (status, runs) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"gnubg","plies":[1]}),
    )
    .await;
    assert_eq!(status, 202, "{runs}");
    assert!(neondojo::jobs::run_one(&state).await.unwrap());
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    let run = &list["runs"][0];
    assert_eq!(run["status"], "completed", "{run}");
    assert_eq!(run["completed_games"], 10);
    assert_eq!(run["analyzed_moves"], 460);
    let total = run["total_elapsed_ms"].as_f64().unwrap();
    let avg = run["average_move_ms"].as_f64().unwrap();
    assert!(total > 0.0);
    assert!((avg - total / 460.0).abs() < 1e-6);
    assert_eq!(list["active"], false);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM matches")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn interrupted_runs_do_not_resume_and_queued_runs_keep_their_snapshots(pool: PgPool) {
    let state = AppState::new(pool.clone(), engine());
    let app = api::router(state);
    let (_, runs) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"gnubg","plies":[1,2]}),
    )
    .await;
    let id = uuid::Uuid::parse_str(runs[0]["id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE benchmark_runs SET status='running',started_at=now(),completed_games=1,analyzed_moves=10,worker_token=$2 WHERE id=$1")
        .bind(id).bind(uuid::Uuid::new_v4()).execute(&pool).await.unwrap();
    neondojo::benchmarks::recover_interrupted(&pool)
        .await
        .unwrap();
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    let failed = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == runs[0]["id"])
        .unwrap();
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["completed_games"], 1);
    assert!(failed["total_elapsed_ms"].is_null());
    assert!(failed["average_move_ms"].is_null());
    assert!(failed["error"].as_str().unwrap().contains("restart"));
    let queued = list["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == runs[1]["id"])
        .unwrap();
    assert_eq!(queued["status"], "queued");
    assert_eq!(queued["reference"], runs[1]["reference"]);
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn changed_engine_fails_without_a_partial_timing(pool: PgPool) {
    let state = AppState::new(pool.clone(), engine());
    let app = api::router(state.clone());
    let (status, runs) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"gnubg","plies":[1]}),
    )
    .await;
    assert_eq!(status, 202);
    let id = uuid::Uuid::parse_str(runs[0]["id"].as_str().unwrap()).unwrap();
    sqlx::query("UPDATE benchmark_runs SET engine_version='GNU Backgammon incompatible-version' WHERE id=$1").bind(id).execute(&pool).await.unwrap();
    assert!(neondojo::jobs::run_one(&state).await.unwrap());
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(list["runs"][0]["status"], "failed");
    assert!(
        list["runs"][0]["error"]
            .as_str()
            .unwrap()
            .contains("version changed")
    );
    assert!(list["runs"][0]["total_elapsed_ms"].is_null());
}

#[cfg(unix)]
#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn cancelling_running_measurement_kills_native_process_and_never_publishes_times(
    pool: PgPool,
) {
    assert_cancellation_kills_native_process(pool, false).await;
}

#[cfg(unix)]
#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL and GNUbg"]
async fn cancelling_play_measurement_kills_native_process_and_never_publishes_times(pool: PgPool) {
    assert_cancellation_kills_native_process(pool, true).await;
}

#[cfg(unix)]
async fn assert_cancellation_kills_native_process(pool: PgPool, play: bool) {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let script = directory.path().join("gnubg-benchmark-test");
    let pidfile = directory.path().join("native.pid");
    let real = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join("gnubg"))
        .find(|p| p.is_file())
        .unwrap();
    std::fs::write(
        &script,
        format!(
            r#"#!/usr/bin/env python3
import os,sys
real={real:?}
if '--version' not in sys.argv and {command:?} in open('commands.txt').read():
    with open({pidfile:?},'w') as f: f.write(str(os.getpid()))
    os.execv(sys.executable,[sys.executable,'-c','import time; time.sleep(30)'])
os.execv(real,[real]+sys.argv[1:])
"#,
            command = if play {
                "load python adapter.py"
            } else {
                "analyse game"
            },
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let state = AppState::new(pool, Engine::new(script.to_string_lossy().into_owned()));
    let app = api::router(state.clone());
    let (status, response) = call(
        app.clone(),
        "POST",
        if play {
            "/api/benchmarks/play"
        } else {
            "/api/benchmarks"
        },
        if play {
            json!({"engine_id":"gnubg","plies":1})
        } else {
            json!({"engine_id":"gnubg","plies":[1]})
        },
    )
    .await;
    let runs = if play { json!([response]) } else { response };
    assert_eq!(status, 202, "{runs}");
    let worker = tokio::spawn(async move { neondojo::jobs::run_one(&state).await.unwrap() });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !pidfile.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let pid = std::fs::read_to_string(pidfile).unwrap();
    let health = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        call(app.clone(), "GET", "/api/health", Value::Null),
    )
    .await
    .expect("health must stay responsive during a benchmark");
    assert_eq!(health.0, 200);
    assert_eq!(health.1["gnubg"], runs[0]["engine_version"]);
    let catalog = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        call(app.clone(), "GET", "/api/engines", Value::Null),
    )
    .await
    .expect("catalog must not run a competing probe or wait behind a benchmark");
    assert_eq!(catalog.1[0]["available"], true);
    assert_eq!(catalog.1[0]["version"], runs[0]["engine_version"]);
    let (busy, _) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"gnubg","plies":[1]}),
    )
    .await;
    assert_eq!(busy, 409);

    let uri = format!("/api/benchmarks/{}/cancel", runs[0]["id"].as_str().unwrap());
    assert_eq!(
        call(app.clone(), "POST", &uri, Value::Null).await.1["status"],
        "cancelled"
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(3), worker)
            .await
            .unwrap()
            .unwrap()
    );
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let alive = std::process::Command::new("kill")
                .args(["-0", &pid])
                .output()
                .unwrap()
                .status
                .success();
            if !alive {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("cancel must terminate the actual engine process");
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(list["runs"][0]["status"], "cancelled");
    assert!(list["runs"][0]["total_elapsed_ms"].is_null());
    assert!(list["runs"][0]["average_move_ms"].is_null());
    assert!(list["runs"][0]["average_turn_ms"].is_null());
}

#[cfg(unix)]
#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn stopping_the_worker_fails_its_benchmark_without_waiting_for_the_lease(pool: PgPool) {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let script = directory.path().join("gnubg");
    // Answer version probes; hang on the measurement itself.
    std::fs::write(
        &script,
        "#!/bin/sh\ncase \"$*\" in *--version*) printf '%s\\n' 'GNU Backgammon test version';; *) exec sleep 30;; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let state = AppState::new(
        pool.clone(),
        Engine::new(script.to_string_lossy().into_owned()),
    );
    let app = api::router(state.clone());
    // Queue the run directly: creating one through the API needs a real
    // GNUbg evaluation.
    let id = insert_run(&pool, "queued").await;
    sqlx::query("UPDATE benchmark_runs SET engine_path=$2,engine_version='GNU Backgammon test version' WHERE id=$1")
        .bind(id)
        .bind(script.to_str().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let stop = state.shutdown.clone();
    let worker = tokio::spawn(neondojo::jobs::worker(state, stop.clone()));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !sqlx::query_scalar::<_, bool>(
            "SELECT status='running' FROM benchmark_runs WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap()
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    stop.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), worker)
        .await
        .unwrap()
        .unwrap();
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(list["runs"][0]["status"], "failed", "{list}");
    assert!(
        list["runs"][0]["error"]
            .as_str()
            .unwrap()
            .contains("restart")
    );
    assert_eq!(list["active"], false);
    assert!(list["runs"][0]["total_elapsed_ms"].is_null());
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
async fn expired_worker_is_failed_without_resuming_or_publishing_partial_times(pool: PgPool) {
    let state = AppState::new(pool.clone(), engine());
    let app = api::router(state.clone());
    let id = insert_run(&pool, "queued").await;
    sqlx::query("UPDATE benchmark_runs SET status='running', started_at=now(), completed_games=1,analyzed_moves=10,worker_token=$2,lease_until=now()-interval '1 second' WHERE id=$1")
        .bind(id).bind(uuid::Uuid::new_v4()).execute(&pool).await.unwrap();
    let (_, status) = call(app.clone(), "GET", "/api/benchmarks/status", Value::Null).await;
    assert_eq!(status["active"], false);
    let stop = state.shutdown.clone();
    let worker = tokio::spawn(neondojo::jobs::worker(state, stop.clone()));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while sqlx::query_scalar::<_, bool>(
            "SELECT status='running' FROM benchmark_runs WHERE id=$1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap()
        {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    stop.cancel();
    worker.await.unwrap();
    let (_, list) = call(app, "GET", "/api/benchmarks", Value::Null).await;
    assert_eq!(list["runs"][0]["status"], "failed");
    assert!(
        list["runs"][0]["error"]
            .as_str()
            .unwrap()
            .contains("lease expired")
    );
    assert_eq!(list["active"], false);
    assert!(list["runs"][0]["total_elapsed_ms"].is_null());
    assert!(list["runs"][0]["average_move_ms"].is_null());
}

#[sqlx::test(migrator = "neondojo::schema_migrations::MIGRATOR")]
#[ignore = "requires PostgreSQL, GNUbg Python and a BGBlitz install"]
async fn tachiai_runs_analysis_and_play_benchmarks_that_calibrate_estimates(pool: PgPool) {
    let state = AppState::new(pool.clone(), engine());
    let app = api::router(state.clone());
    let source = neondojo::benchmarks::REFERENCE_SGF;
    let imported = neondojo::store::import_match(
        &pool,
        "estimate.sgf",
        "sgf",
        source.as_bytes(),
        source,
        &neondojo::import::parse_sgf(source).unwrap(),
    )
    .await
    .unwrap();
    let estimate = async |plies: i32| {
        call(
            app.clone(),
            "GET",
            &format!(
                "/api/matches/{}/analysis/estimate?engine_id=tachiai&plies={plies}",
                imported.r#match.id
            ),
            Value::Null,
        )
        .await
        .1
    };
    let before = estimate(2).await;
    assert_eq!(before["unavailable_reason"], "no_matching_benchmark");
    assert!(
        before["engine_version"]
            .as_str()
            .unwrap()
            .starts_with("TachiAI (BGBlitz")
    );

    let (status, runs) = call(
        app.clone(),
        "POST",
        "/api/benchmarks",
        json!({"engine_id":"tachiai","plies":[1, 2]}),
    )
    .await;
    assert_eq!(status, 202, "{runs}");
    assert_eq!(runs[0]["protocol"]["id"], "tachiai-match-v1-1ply-4threads");
    assert_eq!(runs[1]["protocol"]["id"], "tachiai-match-v1-2ply-4threads");
    assert_eq!(
        runs[0]["engine_snapshot"]["engine"]["tachiai"]["threads"],
        4
    );
    assert!(neondojo::jobs::run_one(&state).await.unwrap());
    assert!(neondojo::jobs::run_one(&state).await.unwrap());
    let (status, play) = call(
        app.clone(),
        "POST",
        "/api/benchmarks/play",
        json!({"engine_id":"tachiai","plies":4}),
    )
    .await;
    assert_eq!(status, 202, "{play}");
    assert_eq!(
        play["play_reference"]["protocol_id"],
        "tachiai-checker-turn-v1-4ply-2threads-gnubg-rules"
    );
    assert_eq!(play["engine_snapshot"]["engine"]["tachiai"]["threads"], 2);
    assert!(play["engine_snapshot"]["rules_version"].is_string());
    assert!(neondojo::jobs::run_one(&state).await.unwrap());

    let (_, list) = call(app.clone(), "GET", "/api/benchmarks", Value::Null).await;
    let runs = list["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 3);
    for run in runs {
        assert_eq!(run["status"], "completed", "{run}");
        assert_eq!(run["engine_name"], "TachiAI");
        assert!(run["total_elapsed_ms"].as_f64().unwrap() > 0.0);
    }
    let played = runs
        .iter()
        .find(|run| !run["play_reference"].is_null())
        .unwrap();
    assert_eq!(played["completed_turns"], 11);
    assert!(played["average_turn_ms"].as_f64().unwrap() > 0.0);
    let analysed = runs
        .iter()
        .find(|run| run["plies"] == 2 && run["play_reference"].is_null())
        .unwrap();
    assert_eq!(analysed["completed_games"], 10);
    assert_eq!(analysed["analyzed_moves"], 460);

    let after = estimate(2).await;
    assert!(after["unavailable_reason"].is_null(), "{after}");
    assert_eq!(after["benchmark"]["id"], analysed["id"]);
    assert_eq!(
        after["estimated_ms"].as_f64().unwrap(),
        analysed["average_move_ms"].as_f64().unwrap() * 460.0
    );
    // No run measured 3-ply.
    assert_eq!(
        estimate(3).await["unavailable_reason"],
        "no_matching_benchmark"
    );
}
