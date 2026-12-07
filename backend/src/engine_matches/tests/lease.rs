use super::super::{Competitor, DiceMode, DuelFormat, SeriesConfig, SeriesEngines, dice, runner};
use crate::{engines::NeonGammonSnapshot, settings::EngineSnapshot};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use sqlx::PgPool;
use std::{os::unix::fs::PermissionsExt, process::Stdio, time::Duration};
use tokio::{
    process::Command,
    time::{sleep, timeout},
};
use tower::ServiceExt;
use uuid::Uuid;

// Run both profile workers through begin_batch and then stall GNUbg inside
// the opening request. This leaves the GNUbg child and both NeonGammon
// workers owned by the game.
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn lost_lease_reaps_all_duel_children_before_any_checkpoint(pool: PgPool) {
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("engine");
    std::fs::write(
        &executable,
        r#"#!/usr/bin/env python3
import json, os, sys, time
from pathlib import Path
root = Path(__file__).parent
if '--version' in sys.argv:
    print('GNU Backgammon test')
elif '-t' in sys.argv:
    print('GNU Backgammon test', flush=True)
    print('{"ready":true}', flush=True)
    sys.stdin.readline()
    (root / 'rules').write_text(str(os.getpid()))
    time.sleep(60)
"#,
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let fakes = [2, 3].map(|plies| {
        let mut fake = crate::engines::FakeWorker::new("batch_healthy");
        fake.profile.plies = plies;
        fake
    });
    let snapshot = |side: usize| EngineSnapshot {
        engine_id: "neongammon".into(),
        gnubg_path: executable.to_str().unwrap().into(),
        engine_version: None,
        gnubg_threads: None,
        gnubg_move_filter: None,
        neongammon: Some(fakes[side].profile.clone()),
        tachiai: None,
        puretd: None,
    };
    let competitor = |plies| Competitor {
        engine_id: "neongammon".into(),
        plies,
    };
    let config = SeriesConfig {
        a: competitor(2),
        b: competitor(3),
        format: DuelFormat::Match,
        match_length: 3,
        block_games: None,
        count: 1,
        mode: DiceMode::Random,
        seed: Uuid::nil(),
    };
    let engines = SeriesEngines {
        rules_version: "GNU Backgammon test".into(),
        a: snapshot(0),
        b: snapshot(1),
    };
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO app_settings(singleton,gnubg_path) VALUES(true,$1)
         ON CONFLICT(singleton) DO UPDATE SET gnubg_path=EXCLUDED.gnubg_path",
    )
    .bind(executable.to_str().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO engine_match_runs(id,configuration,engines,dice_version,status,total_matches) VALUES($1,$2,$3,$4,'queued',1)")
        .bind(id).bind(sqlx::types::Json(config)).bind(sqlx::types::Json(engines)).bind(dice::VERSION).execute(&pool).await.unwrap();
    let worker = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_millis(150))
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let run = runner::run_one(&worker);
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => panic!("worker exited before losing its lease: {result:?}"),
        result = timeout(Duration::from_secs(10), async {
            while !directory.path().join("rules").is_file() { sleep(Duration::from_millis(10)).await; }
        }) => result.expect("worker never started the opening request"),
    }
    let router = crate::api::router(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new("gnubg".into()),
    ));
    let details = || {
        router.clone().oneshot(
            Request::get(format!("/api/engine-matches/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let response = details().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let json = super::read_json(response).await;
    assert_eq!(json["live_progress"]["unit_number"], 1);
    assert_eq!(json["live_progress"]["game_number"], 1);
    assert_eq!(json["live_progress"]["completed_games"], 0);
    assert_eq!(json["live_progress"]["score_a"], 0);
    assert_eq!(json["live_progress"]["score_b"], 0);
    assert!(json["live_progress"]["estimated_remaining_seconds"].is_null());

    let held = worker.acquire().await.unwrap();
    let original: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT lease_until FROM engine_match_runs WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    let delay_and_recover = async {
        sleep(Duration::from_millis(1500)).await;
        drop(held);
        while !sqlx::query_scalar::<_, bool>(
            "SELECT lease_until>$2 FROM engine_match_runs WHERE id=$1",
        )
        .bind(id)
        .bind(original)
        .fetch_one(&pool)
        .await
        .unwrap()
        {
            sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::select! {
        result = &mut run => panic!("duel stopped during a transient pool timeout: {result:?}"),
        result = timeout(Duration::from_secs(5), delay_and_recover) => result.unwrap(),
    }

    sqlx::query("UPDATE engine_match_runs SET lease_until=now()-interval '1 second' WHERE id=$1")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(timeout(Duration::from_secs(5), run).await.unwrap().unwrap());
    let response = details().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(super::read_json(response).await["live_progress"].is_null());
    for fake in &fakes {
        crate::engines::assert_reaped(&fake.pid()).await;
    }
    {
        let pid = std::fs::read_to_string(directory.path().join("rules")).unwrap();
        timeout(Duration::from_secs(3), async {
            while Command::new("/bin/kill")
                .args(["-0", &pid])
                .stderr(Stdio::null())
                .status()
                .await
                .unwrap()
                .success()
            {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("old worker must reap every child");
    }
    let state: (String, i32, i64, i64) = sqlx::query_as(
        "SELECT status, completed_matches, (SELECT count(*) FROM engine_match_results WHERE run_id=$1),
         (SELECT count(*) FROM matches WHERE database_id=$2) FROM engine_match_runs WHERE id=$1"
    ).bind(id).bind(runner::ENGINE_DUELS_DATABASE_ID).fetch_one(&pool).await.unwrap();
    assert_eq!(
        state,
        ("running".into(), 0, 0, 0),
        "only the next lease owner may recover this match"
    );
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn runner_rejects_unverified_host_paths_without_spawning(pool: PgPool) {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("executed");
    let evil = directory.path().join("evil-bin");
    std::fs::write(
        &evil,
        format!("#!/bin/sh\necho pwned > {}\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&evil, std::fs::Permissions::from_mode(0o700)).unwrap();

    sqlx::query(
        "INSERT INTO app_settings(singleton,gnubg_path) VALUES(true,'/host/gnubg')
         ON CONFLICT(singleton) DO UPDATE SET gnubg_path=EXCLUDED.gnubg_path",
    )
    .execute(&pool)
    .await
    .unwrap();

    let bad_side = EngineSnapshot {
        engine_id: "neongammon".into(),
        gnubg_path: evil.to_str().unwrap().into(),
        engine_version: None,
        gnubg_threads: None,
        gnubg_move_filter: None,
        neongammon: Some(NeonGammonSnapshot::native(2, 2)),
        tachiai: None,
        puretd: None,
    };
    let config = SeriesConfig {
        a: Competitor {
            engine_id: "neongammon".into(),
            plies: 2,
        },
        b: Competitor {
            engine_id: "neongammon".into(),
            plies: 2,
        },
        format: DuelFormat::Match,
        match_length: 3,
        block_games: None,
        count: 1,
        mode: DiceMode::Random,
        seed: Uuid::nil(),
    };
    let engines = SeriesEngines {
        rules_version: "GNU Backgammon test".into(),
        a: bad_side.clone(),
        b: bad_side,
    };
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO engine_match_runs(id,configuration,engines,dice_version,status,total_matches) VALUES($1,$2,$3,$4,'queued',1)")
        .bind(id)
        .bind(sqlx::types::Json(config))
        .bind(sqlx::types::Json(engines))
        .bind(dice::VERSION)
        .execute(&pool)
        .await
        .unwrap();

    assert!(runner::run_one(&pool).await.unwrap());
    let (status, error): (String, Option<String>) =
        sqlx::query_as("SELECT status,error FROM engine_match_runs WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "failed");
    assert!(
        error
            .as_deref()
            .is_some_and(|msg| msg.contains("host installation")),
        "unexpected error: {error:?}"
    );
    assert!(
        !marker.exists(),
        "untrusted executable must never be spawned"
    );
}
