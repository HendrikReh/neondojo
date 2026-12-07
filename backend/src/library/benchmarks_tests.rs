//! Parity of benchmarks: the history and status, submissions with their
//! refusals and conflicts, cancellation and deletion, and the worker that
//! fails an expired run, measures queued runs with NeonGammon (native) and
//! calibrates an estimate, on PostgreSQL and on a library transferred from
//! it. TachiAI and PureTD runs join the scenario where they are installed.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    benchmarks::{BenchmarkHistory, BenchmarkRequest, BenchmarkRun, PlayBenchmarkRequest},
    domain_error::{DomainError, ErrorKind},
    facade::BackendFacade,
    sqlite_store::codec::{Id, Json, Micros},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// The engine path is never started: the runs measure NeonGammon (native).
const GNUBG: &str = MISSING_GNUBG;

/// A run the seed adds.
fn seeded(n: u128) -> Uuid {
    Uuid::from_u128(0xbe00 + n)
}
/// A finished analysis run that a match analysis's timing used.
const TIMED: u128 = 1;
/// The run whose worker stopped renewing its lease.
const EXPIRED: u128 = 4;
/// A queued NeonGammon play run.
const QUEUED_PLAY: u128 = 5;
/// The whole-match job whose timing used [`TIMED`].
const TIMED_JOB: u128 = 0xbe50;

/// The engines installed here besides NeonGammon, which the scenario
/// measures too.
#[derive(Clone, Copy, Default)]
struct Optional {
    tachiai: bool,
    puretd: bool,
}

/// What the scenario needs from the seed.
#[derive(Clone, Copy)]
struct Seeded {
    /// The match whose analysis a benchmark calibrates.
    match_id: Uuid,
    optional: Optional,
    /// Whether GNU Backgammon is installed at the path the stores start with.
    gnubg: bool,
}

/// A history of runs of every status and kind, two of them created at the
/// same instant; a run left running by another process whose lease
/// expired; a queued NeonGammon play run; and a whole-match analysis whose
/// timing used a finished run.
async fn seed(pool: &PgPool, gnubg: &str) -> Seeded {
    // A completed analysis run records the machine.
    crate::benchmarks::seed_completed_run(
        pool,
        "gnubg",
        "GNU Backgammon 1.08",
        "/seeded/gnubg",
        3,
        30.0,
    )
    .await;
    let machine: Value = sqlx::query_scalar("SELECT machine FROM benchmark_runs")
        .fetch_one(pool)
        .await
        .unwrap();
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/analysis-game1.sgf"),
    )
    .unwrap();
    let imported = crate::store::import_match(
        pool,
        "analysis-game1.sgf",
        "sgf",
        source.as_bytes(),
        &source,
        &crate::import::parse_sgf(&source).unwrap(),
    )
    .await
    .unwrap();
    let state = crate::api::AppState::new(pool.clone(), crate::engine::Engine::new(GNUBG.into()));
    let play_snapshot = crate::settings::snapshot_for(
        &state,
        "neongammon",
        GNUBG,
        None,
        crate::settings::neongammon_default_play_threads(),
        2,
    )
    .await
    .unwrap();
    let (analysis, _) = crate::benchmarks::seed_references("neongammon", 3);
    let (_, play) = crate::benchmarks::seed_references("neongammon", 2);
    let (_, gnubg_play) = crate::benchmarks::seed_references("gnubg", 2);
    let insert = "INSERT INTO benchmark_runs (id, status, created_at, started_at, finished_at,
            machine, engine_id, engine_name, engine_version, engine_path, plies, reference,
            protocol, reference_sgf, play_reference, engine_snapshot, startup_elapsed_ms,
            total_elapsed_ms, average_move_ms, average_turn_ms, completed_games, analyzed_moves,
            completed_turns, error, worker_token, lease_until)
        VALUES ($1, $2, $3::timestamptz, $4::timestamptz, $5::timestamptz, $6, $7, $8, $9, $10,
            $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $22, $23, $24, $25,
            $26::timestamptz)";
    struct Run<'a> {
        n: u128,
        status: &'a str,
        at: &'a str,
        started: Option<&'a str>,
        finished: Option<&'a str>,
        engine: (&'a str, &'a str, &'a str, &'a str),
        plies: i32,
        play: Option<&'a Value>,
        snapshot: Option<Value>,
        startup: Option<f64>,
        timing: (Option<f64>, Option<f64>, Option<f64>),
        progress: (i32, i32, i32),
        error: Option<&'a str>,
        lease: Option<&'a str>,
    }
    let native = (
        "neongammon",
        "NeonGammon (native)",
        "NeonGammon test",
        "NeonGammon (native)",
    );
    let gnubg_engine = (
        "gnubg",
        "GNU Backgammon",
        "GNU Backgammon 1.08",
        "/seeded/gnubg",
    );
    let at = |day: u32| format!("2026-01-0{day} 08:00:00+00");
    let (day1, day2, day3, day4, day5) = (at(1), at(2), at(3), at(4), at(5));
    let runs = [
        Run {
            n: TIMED,
            status: "completed",
            at: &day1,
            started: Some(&day1),
            finished: Some(&day1),
            engine: native,
            plies: 3,
            play: None,
            snapshot: None,
            startup: Some(400.0),
            timing: (Some(4600.0), Some(10.0), None),
            progress: (10, 460, 0),
            error: None,
            lease: None,
        },
        Run {
            n: 2,
            status: "failed",
            at: &day2,
            started: Some(&day2),
            finished: Some(&day2),
            engine: native,
            plies: 3,
            play: None,
            snapshot: None,
            startup: None,
            timing: (None, None, None),
            progress: (2, 49, 0),
            error: Some("Benchmark game 3/10 failed (no time limit)"),
            lease: None,
        },
        // Two play runs created at the same instant: the queue number
        // orders them.
        Run {
            n: 3,
            status: "completed",
            at: &day3,
            started: Some(&day3),
            finished: Some(&day3),
            engine: gnubg_engine,
            plies: 2,
            play: Some(&gnubg_play),
            snapshot: None,
            startup: None,
            timing: (Some(1100.0), None, Some(100.0)),
            progress: (0, 0, 11),
            error: None,
            lease: None,
        },
        Run {
            n: 6,
            status: "cancelled",
            at: &day3,
            started: Some(&day3),
            finished: Some(&day3),
            engine: native,
            plies: 2,
            play: Some(&play),
            snapshot: None,
            startup: None,
            timing: (None, None, None),
            progress: (0, 0, 4),
            error: None,
            lease: None,
        },
        Run {
            n: EXPIRED,
            status: "running",
            at: &day4,
            started: Some(&day4),
            finished: None,
            engine: gnubg_engine,
            plies: 2,
            play: None,
            snapshot: None,
            startup: None,
            timing: (None, None, None),
            progress: (1, 8, 0),
            error: None,
            lease: Some("2026-01-04 09:00:00+00"),
        },
        Run {
            n: QUEUED_PLAY,
            status: "queued",
            at: &day5,
            started: None,
            finished: None,
            engine: native,
            plies: 2,
            play: Some(&play),
            snapshot: Some(json!({"engine": play_snapshot, "rules_version": null})),
            startup: None,
            timing: (None, None, None),
            progress: (0, 0, 0),
            error: None,
            lease: None,
        },
    ];
    for run in runs {
        let analysis = run.play.is_none().then_some(&analysis);
        sqlx::query(insert)
            .bind(seeded(run.n))
            .bind(run.status)
            .bind(run.at)
            .bind(run.started)
            .bind(run.finished)
            .bind(&machine)
            .bind(run.engine.0)
            .bind(run.engine.1)
            .bind(run.engine.2)
            .bind(run.engine.3)
            .bind(run.plies)
            .bind(analysis.map(sqlx::types::Json))
            .bind(analysis.map(|reference| sqlx::types::Json(&reference.protocol)))
            .bind(analysis.map(|_| crate::benchmarks::REFERENCE_SGF))
            .bind(run.play)
            .bind(run.snapshot)
            .bind(run.startup)
            .bind(run.timing.0)
            .bind(run.timing.1)
            .bind(run.timing.2)
            .bind(run.progress.0)
            .bind(run.progress.1)
            .bind(run.progress.2)
            .bind(run.error)
            .bind(run.lease.map(|_| Uuid::from_u128(0x70c)))
            .bind(run.lease)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("run {}: {error}", run.n));
    }
    // A whole-match analysis whose timing copied the timed run's average.
    sqlx::query(
        "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games,
             completed_games, engine_config, engine_snapshot, created_at)
         VALUES ($1, $2, 'match', 3, 'completed', 1, 1, 'timed', $3,
             timestamptz '2026-01-01 09:00:00+00')",
    )
    .bind(Uuid::from_u128(TIMED_JOB))
    .bind(imported.r#match.id)
    .bind(sqlx::types::Json(&play_snapshot))
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO match_analysis_timing (job_id, total_moves, completed_moves,
             benchmark_id, benchmark_average_move_ms, lease_token, attempt)
         VALUES ($1, 40, 40, $2, 10, $3, 1)",
    )
    .bind(Uuid::from_u128(TIMED_JOB))
    .bind(seeded(TIMED))
    .bind(Uuid::from_u128(0x70b))
    .execute(pool)
    .await
    .unwrap();
    Seeded {
        match_id: imported.r#match.id,
        optional: Optional {
            tachiai: crate::engines::TachiSnapshot::installed().await.is_some(),
            puretd: crate::engines::PureTdSnapshot::installed().await.is_some(),
        },
        gnubg: gnubg != MISSING_GNUBG,
    }
}

/// A run as both stores answer it: its times and measured durations only
/// as whether they are set.
fn blank(run: &BenchmarkRun) -> Value {
    let mut value = serde_json::to_value(run).unwrap();
    for key in [
        "started_at",
        "finished_at",
        "startup_elapsed_ms",
        "total_elapsed_ms",
        "average_move_ms",
        "average_turn_ms",
    ] {
        let set = !value[key].is_null();
        value[key] = json!(set);
    }
    value
}

fn one(result: Result<BenchmarkRun, DomainError>) -> Result<Value, DomainError> {
    result.map(|run| blank(&run))
}

fn many(result: Result<Vec<BenchmarkRun>, DomainError>) -> Result<Value, DomainError> {
    result.map(|runs| runs.iter().map(blank).collect())
}

fn history(result: Result<BenchmarkHistory, DomainError>) -> Result<Value, DomainError> {
    result.map(|history| {
        json!({
            "active": history.active,
            "runs": history.runs.iter().map(blank).collect::<Vec<_>>(),
        })
    })
}

/// A worker's answer, with its error as text.
fn outcome<T: Serialize>(result: anyhow::Result<T>) -> Result<Value, DomainError> {
    Ok(match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": format!("{error:#}") }),
    })
}

fn request(engine_id: &str, plies: Vec<i32>) -> BenchmarkRequest {
    BenchmarkRequest {
        engine_id: engine_id.into(),
        plies,
    }
}

/// Run every queued benchmark, then nothing.
async fn drain(facade: &BackendFacade, t: &mut Transcript, name: &str) {
    let state = facade.state();
    let ran = t
        .step(name, outcome(crate::jobs::run_one(state).await))
        .unwrap();
    assert_eq!(ran, json!({ "ok": true }), "{name}");
}

async fn scenario(facade: &BackendFacade, t: &mut Transcript, at: Seeded) {
    // Both stores report the seeded history as active while a run is queued.
    let listed = t
        .step("history", history(facade.list_benchmarks().await))
        .unwrap();
    assert_eq!(listed["active"], true);
    assert_eq!(listed["runs"].as_array().unwrap().len(), 7);
    t.step(
        "status",
        facade.benchmark_status().await.map(|status| status.active),
    )
    .unwrap();

    // Refusals: invalid requests first, then the queued run.
    let invalid = ErrorKind::UnprocessableEntity;
    for (name, refused, kind) in [
        ("no depth", request("neongammon", vec![]), invalid),
        (
            "one depth twice",
            request("neongammon", vec![1, 1]),
            invalid,
        ),
        ("depth 0", request("neongammon", vec![0]), invalid),
        ("depth 5", request("neongammon", vec![5]), invalid),
        (
            "six depths",
            request("gnubg", vec![1, 2, 3, 4, 5, 1]),
            invalid,
        ),
        ("retired engine", request("bgsage", vec![2]), invalid),
        (
            "while one is queued",
            request("neongammon", vec![1]),
            ErrorKind::Conflict,
        ),
    ] {
        let error = t
            .step(name, many(facade.start_benchmark(refused).await))
            .unwrap_err();
        assert_eq!(error.kind, kind, "{name}: {}", error.body.error);
    }
    for (name, refused, kind) in [
        (
            "unsupported play depth",
            Some(PlayBenchmarkRequest {
                engine_id: "neongammon".into(),
                plies: 9,
            }),
            invalid,
        ),
        ("play while one is queued", None, ErrorKind::Conflict),
    ] {
        let error = t
            .step(name, one(facade.start_play_benchmark(refused).await))
            .unwrap_err();
        assert_eq!(error.kind, kind, "{name}: {}", error.body.error);
    }

    // Deletion and cancellation.
    for (name, id, kind) in [
        (
            "delete the queued run",
            seeded(QUEUED_PLAY),
            ErrorKind::Conflict,
        ),
        (
            "delete the running run",
            seeded(EXPIRED),
            ErrorKind::Conflict,
        ),
        (
            "delete an unknown run",
            Uuid::from_u128(0xbad),
            ErrorKind::NotFound,
        ),
    ] {
        let error = t.step(name, facade.delete_benchmark(id).await).unwrap_err();
        assert_eq!(error.kind, kind, "{name}: {}", error.body.error);
    }
    let error = t
        .step(
            "cancel an unknown run",
            one(facade.cancel_benchmark(Uuid::from_u128(0xbad)).await),
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound);
    let failed = t
        .step(
            "cancel a failed run",
            one(facade.cancel_benchmark(seeded(2)).await),
        )
        .unwrap();
    assert_eq!(failed["status"], "failed");
    t.step(
        "delete the timed run",
        facade.delete_benchmark(seeded(TIMED)).await,
    )
    .unwrap();
    let error = t
        .step(
            "delete it again",
            facade.delete_benchmark(seeded(TIMED)).await,
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NotFound);

    // The worker fails the expired run, then measures the queued play run,
    // which fails at its first turn: its GNU Backgammon rules engine is
    // missing.
    drain(facade, t, "run the play benchmark").await;
    let listed = t
        .step(
            "history after the play benchmark",
            history(facade.list_benchmarks().await),
        )
        .unwrap();
    assert_eq!(listed["active"], false);

    if at.gnubg {
        // GNU Backgammon measures a depth.
        t.step(
            "queue GNU Backgammon",
            many(facade.start_benchmark(request("gnubg", vec![1])).await),
        )
        .unwrap();
        drain(facade, t, "run GNU Backgammon").await;
    } else {
        // A depth GNU Backgammon would measure, but its engine is missing.
        let error = t
            .step(
                "missing engine",
                many(facade.start_benchmark(request("gnubg", vec![1])).await),
            )
            .unwrap_err();
        assert_eq!(error.kind, invalid, "{}", error.body.error);
    }

    // Two depths in one request, then the same request again.
    let queued = t
        .step(
            "queue two depths",
            many(
                facade
                    .start_benchmark(request("neongammon", vec![1, 2]))
                    .await,
            ),
        )
        .unwrap();
    assert_eq!(queued.as_array().unwrap().len(), 2);
    let ids: Vec<Uuid> = facade
        .list_benchmarks()
        .await
        .unwrap()
        .runs
        .iter()
        .filter(|run| run.status == "queued")
        .map(|run| (run.plies, run.id))
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_values()
        .collect();
    let error = t
        .step(
            "queue them again",
            many(
                facade
                    .start_benchmark(request("neongammon", vec![1, 2]))
                    .await,
            ),
        )
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict);
    t.step(
        "status with queued runs",
        facade.benchmark_status().await.map(|status| status.active),
    )
    .unwrap();
    // Cancelling the second leaves the first to run.
    for name in ["cancel the 2-ply run", "cancel it again"] {
        let cancelled = t
            .step(name, one(facade.cancel_benchmark(ids[1]).await))
            .unwrap();
        assert_eq!(cancelled["status"], "cancelled");
    }
    drain(facade, t, "run the 1-ply benchmark").await;
    let nothing = t
        .step(
            "nothing left to run",
            outcome(crate::jobs::run_one(facade.state()).await),
        )
        .unwrap();
    assert_eq!(nothing, json!({ "ok": false }));

    // The measured run calibrates the estimate of a match's analysis.
    let estimate = facade
        .estimate_analysis_time(
            at.match_id,
            crate::benchmarks::estimate::EstimateQuery {
                plies: Some(1),
                game_no: None,
                engine_id: Some("neongammon".into()),
            },
        )
        .await
        .map(|estimate| {
            json!({
                "benchmark": estimate.benchmark.map(|benchmark| benchmark.id),
                "unavailable": estimate.unavailable_reason,
                "estimated": estimate.estimated_ms.is_some(),
            })
        });
    let estimate = t.step("estimate from the run", estimate).unwrap();
    assert_eq!(estimate["benchmark"], ids[0].to_string());

    if at.gnubg {
        // A play benchmark times NeonGammon's turns under GNU Backgammon's
        // rules.
        let play = t
            .step(
                "queue a play benchmark",
                one(facade
                    .start_play_benchmark(Some(PlayBenchmarkRequest {
                        engine_id: "neongammon".into(),
                        plies: 2,
                    }))
                    .await),
            )
            .unwrap();
        assert_eq!(play["status"], "queued");
        drain(facade, t, "run the NeonGammon play benchmark").await;
    }

    // The optional engines' analysis benchmarks.
    for (installed, engine) in [
        (at.optional.tachiai, "tachiai"),
        (at.optional.puretd, "puretd"),
    ] {
        if !installed {
            continue;
        }
        t.step(
            &format!("queue {engine}"),
            many(facade.start_benchmark(request(engine, vec![1])).await),
        )
        .unwrap();
        drain(facade, t, &format!("run {engine}")).await;
    }

    let listed = t
        .step(
            "history at the end",
            history(facade.list_benchmarks().await),
        )
        .unwrap();
    assert_eq!(listed["active"], false);
    t.step(
        "status at the end",
        facade.benchmark_status().await.map(|status| status.active),
    )
    .unwrap();
}

/// The benchmark runs and the timings that used them, in an order both
/// stores share. Measured durations are compared by their consistency.
const TABLES: [(&str, &str, &str); 3] = [
    (
        "runs",
        "SELECT json_build_array(id::text, queue_no, status, engine_id, engine_name,
             engine_version, engine_path, plies, protocol ->> 'id',
             play_reference ->> 'protocol_id', (reference_sgf IS NULL)::int,
             engine_snapshot -> 'engine' ->> 'engine_id', machine ->> 'id',
             (started_at IS NULL)::int, (finished_at IS NULL)::int,
             (finished_at >= started_at)::int, (startup_elapsed_ms IS NULL)::int,
             (total_elapsed_ms > 0)::int,
             (abs(average_move_ms * analyzed_moves - total_elapsed_ms) < 0.001)::int,
             (abs(average_turn_ms * completed_turns - total_elapsed_ms) < 0.001)::int,
             completed_games, analyzed_moves, completed_turns, error,
             (worker_token IS NULL)::int, (lease_until IS NULL)::int,
             (finished_at < timestamptz '2026-02-01 00:00:00+00')::int)::text
         FROM benchmark_runs ORDER BY created_at, queue_no",
        "SELECT json_array(nd_uuid(id), queue_no, status, engine_id, engine_name,
             engine_version, engine_path, plies, protocol ->> 'id',
             play_reference ->> 'protocol_id', reference_sgf IS NULL,
             engine_snapshot -> 'engine' ->> 'engine_id', machine ->> 'id',
             started_at IS NULL, finished_at IS NULL,
             finished_at >= started_at, startup_elapsed_ms IS NULL,
             total_elapsed_ms > 0,
             abs(average_move_ms * analyzed_moves - total_elapsed_ms) < 0.001,
             abs(average_turn_ms * completed_turns - total_elapsed_ms) < 0.001,
             completed_games, analyzed_moves, completed_turns, error,
             worker_token IS NULL, lease_until IS NULL,
             -- 1 February 2026 in microseconds.
             finished_at < 1769904000000000)
         FROM benchmark_runs ORDER BY created_at, queue_no",
    ),
    (
        "timings",
        "SELECT json_build_array(job_id::text, benchmark_id::text,
             round(benchmark_average_move_ms)::int8)::text
         FROM match_analysis_timing ORDER BY job_id",
        "SELECT json_array(nd_uuid(job_id), nd_uuid(benchmark_id),
             CAST(round(benchmark_average_move_ms) AS INTEGER))
         FROM match_analysis_timing ORDER BY job_id",
    ),
    (
        "machines",
        "SELECT json_build_array(id::text)::text FROM benchmark_machine",
        "SELECT json_array(nd_uuid(id)) FROM benchmark_machine",
    ),
];

fn step(found: &Transcript, name: &str) -> Value {
    found
        .steps()
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("no step {name}"))["answer"]
        .clone()
}

/// The scenario reached the cases it is there for.
fn covered(found: &Transcript, at: Seeded) {
    let ok = |name: &str| step(found, name)["ok"].clone();
    let error = |name: &str| step(found, name)["body"]["error"].clone();
    assert_eq!(
        error("while one is queued"),
        "A benchmark is already running; wait for it to finish"
    );
    assert_eq!(
        error("delete the queued run"),
        "Cancel the benchmark before deleting it"
    );
    if !at.gnubg {
        assert!(
            error("missing engine")
                .as_str()
                .unwrap()
                .starts_with("Engine unavailable"),
            "{}",
            error("missing engine")
        );
    }
    let after_play = ok("history after the play benchmark");
    let runs = after_play["runs"].as_array().unwrap();
    let by_status = |status: &str| {
        runs.iter()
            .filter(|run| run["status"] == status)
            .collect::<Vec<_>>()
    };
    // The expired run and the play run failed, with their reasons.
    let failed = by_status("failed");
    let errors: Vec<&str> = failed
        .iter()
        .map(|run| run["error"].as_str().unwrap())
        .collect();
    assert!(
        errors.contains(&"Benchmark worker lease expired; start a new measurement"),
        "{errors:?}"
    );
    let play = failed
        .iter()
        .find(|run| !run["play_reference"].is_null())
        .expect("the failed play run");
    assert!(
        play["error"]
            .as_str()
            .unwrap()
            .starts_with("Play benchmark game"),
        "{}",
        play["error"]
    );
    assert_eq!(play["started_at"], true, "the measurement started");
    assert_eq!(play["startup_elapsed_ms"], true, "the cold start was timed");
    assert_eq!(play["total_elapsed_ms"], false);
    // The timing that used the deleted run kept its average.
    let rows = ok("timings");
    assert_eq!(rows[0][1], Value::Null, "{rows}");
    assert_eq!(rows[0][2], 10);
    // The 1-ply run completed with a consistent average; the 2-ply run was
    // cancelled before it started.
    let end = ok("history at the end");
    let measured = end["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["engine_id"] == "neongammon" && run["plies"] == 1)
        .unwrap();
    assert_eq!(measured["status"], "completed", "{measured}");
    assert_eq!(
        (&measured["completed_games"], &measured["analyzed_moves"]),
        (&json!(10), &json!(460))
    );
    let rows = ok("runs");
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[3] == "neongammon" && row[7] == 1)
        .unwrap();
    assert_eq!(row[17], 1, "a positive total: {row}");
    assert_eq!(row[18], 1, "the average of 460 moves: {row}");
    // Cancelling a failed run kept its finish.
    let failed = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[23] == "Benchmark game 3/10 failed (no time limit)")
        .unwrap();
    assert_eq!((&failed[2], &failed[26]), (&json!("failed"), &json!(1)));
    for row in rows.as_array().unwrap() {
        assert_eq!(
            (&row[24], &row[25]),
            (&json!(1), &json!(1)),
            "no lease left: {row}"
        );
    }
    let optional = usize::from(at.optional.tachiai) + usize::from(at.optional.puretd);
    eprintln!(
        "benchmark parity: TachiAI {}, PureTD {}",
        if at.optional.tachiai {
            "measured"
        } else {
            "not installed"
        },
        if at.optional.puretd {
            "measured"
        } else {
            "not installed"
        },
    );
    let completed = rows
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row[2] == "completed")
        .count();
    // The two seeded GNUbg runs, then every run the scenario measured.
    assert_eq!(completed, 3 + optional + 2 * usize::from(at.gnubg));
    if at.gnubg {
        let played = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row[2] == "completed" && row[3] == "neongammon" && !row[9].is_null())
            .expect("the completed play run");
        assert_eq!(played[22], 11, "every turn: {played}");
        assert_eq!(played[19], 1, "the average of its turns: {played}");
    }
}

async fn compare(pool: PgPool, gnubg: &str) {
    // The runs measure on the process-wide NeonGammon worker.
    let workers = crate::engines::hold_workers().await;
    let at = seed(&pool, gnubg).await;
    let library = parity::OnLibrary::transferred(&pool, gnubg, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(gnubg.into()),
    ));
    // The library's runtime saved its settings when it opened; the app does
    // the same on PostgreSQL before an estimate reads them.
    crate::settings::load(postgres.state()).await.unwrap();
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, at)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, at)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap();
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    workers.release().await;
    parity::require_same(&found, &expected);
    covered(&found, at);
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn benchmarks_match_postgres(pool: PgPool) {
    compare(pool, GNUBG).await;
}

/// [`benchmarks_match_postgres`] with GNU Backgammon: a GNU Backgammon
/// analysis benchmark and a NeonGammon play benchmark under its rules
/// complete too. Opt-in: `GNUBG_BIN=<gnubg> cargo test -p neondojo --lib
/// library::benchmarks_tests -- --ignored`
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[ignore = "needs GNU Backgammon in GNUBG_BIN or on the path"]
async fn benchmarks_with_gnubg_match_postgres(pool: PgPool) {
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into());
    compare(pool, &gnubg).await;
}

/// The status, error, completed games, total and lease of a run.
async fn run_state(
    library: &parity::OnLibrary,
    id: Uuid,
) -> (String, Option<String>, i32, Option<f64>, bool) {
    library
        .store()
        .read(move |db| -> anyhow::Result<_> {
            Ok(db.query_row(
                "SELECT status, error, completed_games, total_elapsed_ms,
                     worker_token IS NOT NULL OR lease_until IS NOT NULL
                 FROM benchmark_runs WHERE id = ?1",
                [Id(id)],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )?)
        })
        .await
        .unwrap()
}

/// What `runner`'s PostgreSQL tests check of a worker's lease, on a
/// library: one run at a time, oldest first; only the holder records,
/// renews and publishes; an expired lease fails its run at the next claim;
/// a cancelled run is lost to its worker; and a stopping worker fails only
/// its own run. Unlike on PostgreSQL, a holder whose lease expired keeps
/// the run until a claim, a cancellation or a release takes it.
#[tokio::test]
async fn a_library_fences_benchmark_workers_by_their_lease() {
    use crate::benchmarks::sqlite::{
        INTERRUPTED, LEASE_EXPIRED, Progress, cancel, claim, finish, record, release,
    };
    use crate::worker_lease::{Owner, holds_library, renew_library};
    let renew = |store: &crate::sqlite_store::Store, id: Uuid, token: Uuid| {
        let store = store.clone();
        async move { renew_library(Owner::Benchmark, &store, id, token).await }
    };
    let holds = |db: &rusqlite::Connection, id: Uuid, token: Uuid| {
        holds_library(Owner::Benchmark, db, id, token)
    };
    let library = parity::OnLibrary::open(GNUBG, |state| state).await;
    let store = library.store().clone();
    let (first, second, third) = (seeded(1), seeded(2), seeded(3));
    // Three queued runs: two created at the same instant, the second
    // queued first, and one created earlier, queued last.
    store
        .write(move |tx| -> anyhow::Result<()> {
            let now = tx.now();
            for (id, queue_no, created) in [
                (first, 2, now),
                (second, 1, now + chrono::Duration::seconds(1)),
                (third, 3, now - chrono::Duration::seconds(1)),
            ] {
                tx.execute(
                    "INSERT INTO benchmark_runs (id, queue_no, created_at, machine, engine_id,
                         engine_name, engine_version, engine_path, plies, reference, protocol,
                         reference_sgf)
                     VALUES (?1, ?2, ?3, ?4, 'gnubg', 'GNU Backgammon', 'test', 'unused', 1,
                         ?5, ?6, '')",
                    rusqlite::params![
                        Id(id),
                        queue_no,
                        Micros(created),
                        json!({"id": Uuid::nil(), "name": "Test", "os": "macos",
                            "architecture": "aarch64"})
                        .to_string(),
                        Json(crate::benchmarks::reference()),
                        Json(crate::benchmarks::reference().protocol),
                    ],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let (token, stale) = (Uuid::from_u128(0x70), Uuid::from_u128(0x71));

    // The oldest run first; none while it runs.
    let claimed = claim(&store, token).await.unwrap().unwrap();
    assert_eq!(claimed.id, third);
    assert_eq!(claimed.status, "running");
    assert!(claim(&store, stale).await.unwrap().is_none());
    // The running run holds its engine: its version stands in for a probe.
    let state = library.facade.state();
    let running = async || {
        (
            crate::benchmarks::has_live_run(state).await.unwrap(),
            crate::benchmarks::running_engine_version_in(state, "unused")
                .await
                .unwrap(),
            crate::benchmarks::needs_worker(state).await.unwrap(),
        )
    };
    assert_eq!(running().await, (true, Some("test".into()), true));

    // Only the holder records, renews and holds.
    let games = || Progress::Games { games: 1, moves: 8 };
    for progress in [
        games(),
        Progress::Started,
        Progress::Startup(5.0),
        Progress::Turns(1),
    ] {
        assert!(!record(&store, third, stale, progress).await.unwrap());
    }
    assert!(record(&store, third, token, games()).await.unwrap());
    assert!(
        record(&store, third, token, Progress::Started)
            .await
            .unwrap()
    );
    assert!(!renew(&store, third, stale).await.unwrap());
    assert!(renew(&store, third, token).await.unwrap());
    let held = store
        .read(move |db| {
            Ok::<_, anyhow::Error>((holds(db, third, token)?, holds(db, third, stale)?))
        })
        .await
        .unwrap();
    assert_eq!(held, (true, false));
    // A stale worker neither publishes nor fails the run.
    finish(&store, third, stale, Ok(100.0)).await.unwrap();
    finish(&store, third, stale, Err("stale failure".into()))
        .await
        .unwrap();
    assert_eq!(release(&store, stale).await.unwrap(), None);
    assert_eq!(
        run_state(&library, third).await,
        ("running".into(), None, 1, None, true)
    );

    // Its lease runs out, as when a renewal waits behind a long write.
    let expire = async || {
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "UPDATE benchmark_runs SET lease_until = ?2 WHERE id = ?1",
                    rusqlite::params![Id(third), Micros(tx.now())],
                )?;
                Ok(())
            })
            .await
            .unwrap()
    };
    expire().await;
    // An expired run reserves its engine until a worker reaps it.
    assert_eq!(running().await, (true, Some("test".into()), true));
    // Nothing else took the run, so its holder still records, holds and
    // renews it: one process owns the library.
    assert!(record(&store, third, token, games()).await.unwrap());
    assert!(store.read(move |db| holds(db, third, token)).await.unwrap());
    assert!(renew(&store, third, token).await.unwrap());
    assert_eq!(running().await, (true, Some("test".into()), true));
    // The next claim fails a run whose lease expired, as one whose task
    // died leaves it, and takes the next run by its queue number.
    expire().await;
    let next = claim(&store, stale).await.unwrap().unwrap();
    assert_eq!(next.id, first);
    assert_eq!(
        run_state(&library, third).await,
        ("failed".into(), Some(LEASE_EXPIRED.into()), 1, None, false)
    );
    // Its former holder then can do nothing.
    assert!(!record(&store, third, token, games()).await.unwrap());
    assert!(!renew(&store, third, token).await.unwrap());
    assert!(!store.read(move |db| holds(db, third, token)).await.unwrap());
    finish(&store, third, token, Ok(100.0)).await.unwrap();
    assert_eq!(
        run_state(&library, third).await,
        ("failed".into(), Some(LEASE_EXPIRED.into()), 1, None, false)
    );

    // A cancelled run is lost to its worker, which publishes nothing.
    assert_eq!(
        cancel(&store, first).await.unwrap().unwrap().status,
        "cancelled"
    );
    assert!(!store.read(move |db| holds(db, first, stale)).await.unwrap());
    finish(&store, first, stale, Ok(100.0)).await.unwrap();
    assert_eq!(release(&store, stale).await.unwrap(), None);
    let (status, error, _, total, _) = run_state(&library, first).await;
    assert_eq!((status.as_str(), error, total), ("cancelled", None, None));

    // A stopping worker fails its own run, once.
    assert_eq!(claim(&store, token).await.unwrap().unwrap().id, second);
    assert_eq!(release(&store, token).await.unwrap(), Some(second));
    assert_eq!(
        run_state(&library, second).await,
        ("failed".into(), Some(INTERRUPTED.into()), 0, None, false)
    );
    assert_eq!(release(&store, token).await.unwrap(), None);
    assert!(claim(&store, token).await.unwrap().is_none());
    assert_eq!(running().await, (false, None, false));
    // With nothing queued, a lone expired run still needs a worker to fail it.
    store
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE benchmark_runs SET status = 'running', error = NULL,
                     finished_at = NULL, worker_token = ?2, lease_until = ?3
                 WHERE id = ?1",
                rusqlite::params![Id(second), Id(token), Micros(tx.now())],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(running().await, (true, Some("test".into()), true));
    assert!(crate::benchmarks::read_status(state).await.unwrap().active);
    assert!(crate::benchmarks::list_history(state).await.unwrap().active);
    library.close().await;
}
