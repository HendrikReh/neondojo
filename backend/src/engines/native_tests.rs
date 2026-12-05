//! The native runtime against the Python sidecar of the NeonGammon 4.1.0
//! wheel: the same requests through both transports must give the same
//! results, bit for bit.
//!
//! Run with `NEONDOJO_SAGE_PYTHON` naming the locked 4.1.0 interpreter, for
//! example `local-data/neongammon-4.1.0/venv/bin/python`:
//! `cargo test -p neondojo --lib native_matches_the_wheel -- --ignored`.

use super::Worker;
use crate::engines::{SageEngine, SageSnapshot};
use serde_json::{Value, json};

/// Cube owner, cube, away scores, Crawford, Jacoby: money with and without
/// Jacoby, owned cubes, match scores, Crawford and post-Crawford.
const CONTEXTS: [(&str, i32, i32, i32, bool, bool); 8] = [
    ("centered", 1, 0, 0, false, true),
    ("centered", 1, 0, 0, false, false),
    ("player", 2, 0, 0, false, true),
    ("opponent", 4, 0, 0, false, false),
    ("centered", 1, 5, 3, false, false),
    ("player", 2, 7, 4, false, false),
    ("centered", 1, 1, 4, true, false),
    ("opponent", 2, 1, 3, false, false),
];

fn context(index: usize) -> Value {
    let (owner, cube, away1, away2, crawford, jacoby) = CONTEXTS[index % CONTEXTS.len()];
    json!({"cube_owner": owner, "cube_value": cube, "away1": away1, "away2": away2,
           "is_crawford": crawford, "jacoby": jacoby})
}

/// Boards and rolls of the engine crate's core fixture: every network slot,
/// bar entries, hits and bear-offs, from the mover's perspective.
fn positions() -> Vec<([i32; 26], [i32; 2])> {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../crates/neongammon-engine/tests/fixtures/core-4.1.0.json"
    ))
    .unwrap();
    fixture["positions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                serde_json::from_value(p["board"].clone()).unwrap(),
                serde_json::from_value(p["dice"].clone()).unwrap(),
            )
        })
        .collect()
}

/// The requests a worker of `profile` serves, spread over the positions.
fn requests(profile: &SageSnapshot, count: usize) -> Vec<Value> {
    let positions = positions();
    let step = positions.len() / count.max(1);
    let mut requests = Vec::new();
    for i in 0..count {
        let (board, dice) = positions[(i * step + i / 3) % positions.len()];
        let ctx = context(i);
        let checker = json!({"operation": "checker", "board": board, "dice": dice, "context": ctx});
        requests.push(checker.clone());
        match i % 4 {
            0 => requests.push(json!({"operation": "checker", "board": board, "dice": dice,
                                       "context": ctx, "all_legal": true})),
            1 => {
                let legal =
                    neongammon_engine::moves::possible_boards(&board, dice[0], dice[1]).unwrap();
                let played = legal[legal.len() / 2];
                requests.push(json!({"operation": "checker", "board": board, "dice": dice,
                                     "context": ctx, "force_board": played}));
            }
            2 if profile.plies == 2 && !profile.cubeless => {
                requests.push(json!({"operation": "checker", "board": board, "dice": dice,
                                     "context": ctx, "top_two": true}));
            }
            _ => {}
        }
        if profile.cubeless {
            continue;
        }
        requests.push(json!({"operation": "cube", "board": board, "context": ctx}));
        requests.push(json!({"operation": "cube", "board": board, "context": ctx,
                             "decision_only": true}));
        if i % 3 == 0 {
            let dice = if i % 2 == 0 { dice } else { [0, 0] };
            requests.push(
                json!({"operation": "resignation", "board": board, "dice": dice,
                                 "context": ctx, "level": 1 + i as i32 % 3}),
            );
        }
        for (difficulty, plies) in [
            ("beginner", 1),
            ("casual", 1),
            ("intermediate", 1),
            ("full_strength", 2),
            ("full_strength", 3),
        ] {
            if plies != profile.plies || i % 2 == 1 {
                continue;
            }
            let seed = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            requests.push(
                json!({"operation": "opponent_checker", "board": board, "dice": dice,
                                 "context": ctx, "difficulty": difficulty, "seed": seed}),
            );
            requests.push(
                json!({"operation": "opponent_cube", "board": board, "context": ctx,
                                 "difficulty": difficulty, "seed": seed}),
            );
        }
    }
    requests
}

/// Short rollouts: checker and cube, with and without the bearoff database
/// and the cube, beaver contexts and a truncated and a played-out trial.
fn rollouts() -> Vec<Value> {
    let positions = positions();
    let mut requests = Vec::new();
    for (i, (board, dice)) in positions.iter().step_by(37).take(6).enumerate() {
        let after = neongammon_engine::moves::possible_boards(board, dice[0], dice[1]).unwrap()[0];
        let cubeful = i % 3 != 2;
        let money = i % 2 == 0;
        let ctx = if money { context(1) } else { context(4) };
        let common = json!({"context": ctx, "trials": 36 + 36 * (i % 2),
            "truncation_plies": if i == 3 { 0 } else { 2 + i as i64 },
            "seed": 1000 + i, "max_cube_value": if i == 4 { 8 } else { 0 },
            "beaver": money && cubeful, "cube_enabled": cubeful,
            "bearoff_db": i % 2 == 1});
        let mut checker = common.clone();
        checker["operation"] = json!("rollout_checker");
        checker["board"] = json!(after);
        checker["decision_plies"] = json!(1 + (i % 2));
        requests.push(checker);
        if cubeful {
            let mut cube = common;
            cube["operation"] = json!("rollout_cube");
            cube["board"] = json!(board);
            cube["decision_plies"] = json!(1);
            requests.push(cube);
        }
    }
    requests
}

/// Exact equality, else the request and both results. The wheel's numbers
/// reach NeonDojo as JSON text, and serde_json's default float parser can
/// round a shortest decimal one ULP away from the value Python wrote; the
/// native result passes through the same text and parser to compare alike.
fn compare(mismatches: &mut Vec<String>, request: &Value, wheel: &Value, native: &Value) {
    let native: Value = serde_json::from_str(&native.to_string()).unwrap();
    if *wheel != native {
        mismatches.push(format!("{request}\n  wheel:  {wheel}\n  native: {native}"));
    }
}

async fn run(
    python: &str,
    plies: i32,
    cubeless: bool,
    count: usize,
    with_rollouts: bool,
) -> (usize, Vec<String>) {
    let threads = 4;
    let mut wheel_profile = SageEngine::probe_profile(python.into(), plies, threads)
        .await
        .unwrap();
    assert_eq!(
        wheel_profile.package_version, "4.1.0",
        "needs the 4.1.0 wheel"
    );
    wheel_profile.cubeless = cubeless;
    let native_profile = SageSnapshot {
        cubeless,
        ..SageSnapshot::native(plies, threads)
    };
    let mut wheel = Worker::initialize(&wheel_profile).await.unwrap();
    let mut native = Worker::initialize(&native_profile).await.unwrap();
    let mut requests = requests(&wheel_profile, count);
    // WC2014 game 1: bearing in against a checker on the bar, where the
    // networks put a lost backgammon above a lost gammon until the analyzer
    // nests them.
    let bearing_in = [
        1, 2, 2, -5, 3, 5, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -3, 0, -2, -4, 0,
    ];
    requests.push(
        json!({"operation": "checker", "board": bearing_in, "dice": [3, 1],
                         "context": context(4), "all_legal": true}),
    );
    if !cubeless {
        requests.push(json!({"operation": "cube", "board": bearing_in, "context": context(4)}));
    }
    if with_rollouts {
        requests.extend(rollouts());
    }
    let mut mismatches = Vec::new();
    for request in &requests {
        // Rollouts are not typed by the shared validation: their callers check them.
        let rollout = request["operation"]
            .as_str()
            .is_some_and(|op| op.starts_with("rollout_"));
        let (w, n) = if rollout {
            (
                wheel.exchange(request.clone()).await.unwrap().0,
                native.exchange(request.clone()).await.unwrap().0,
            )
        } else {
            (
                wheel.validated_exchange(request.clone()).await.unwrap().0,
                native.validated_exchange(request.clone()).await.unwrap().0,
            )
        };
        compare(&mut mismatches, request, &w, &n);
    }
    // A verified batch of rows through both.
    let rows: Vec<Value> = requests
        .iter()
        .filter(|r| r["operation"] == "checker" && r.get("top_two").is_none())
        .take(8)
        .cloned()
        .collect();
    let mut batches = vec![json!({"operation": "checker_batch", "rows": rows})];
    if !cubeless {
        let cubes: Vec<Value> = requests
            .iter()
            .filter(|r| r["operation"] == "cube" && r.get("decision_only").is_none())
            .take(6)
            .cloned()
            .collect();
        batches.push(json!({"operation": "cube_batch_nply", "rows": cubes}));
    }
    for worker in [&mut wheel, &mut native] {
        worker
            .validated_exchange(json!({"operation": "begin_batch"}))
            .await
            .unwrap();
    }
    for batch in &batches {
        let (w, _) = wheel.validated_exchange(batch.clone()).await.unwrap();
        let (n, _) = native.validated_exchange(batch.clone()).await.unwrap();
        compare(&mut mismatches, batch, &w, &n);
    }
    for worker in [&mut wheel, &mut native] {
        worker
            .validated_exchange(json!({"operation": "end_batch"}))
            .await
            .unwrap();
    }
    wheel.shutdown().await.unwrap();
    native.shutdown().await.unwrap();
    (requests.len() + batches.len(), mismatches)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the locked NeonGammon 4.1.0 interpreter in NEONDOJO_SAGE_PYTHON"]
async fn native_matches_the_wheel() {
    let python = std::env::var("NEONDOJO_SAGE_PYTHON").unwrap();
    let mut total = 0;
    let mut mismatches = Vec::new();
    for (plies, cubeless, count, with_rollouts) in [
        (1, false, 48, true),
        (2, false, 32, true),
        (3, false, 12, false),
        (4, false, 3, false),
        (1, true, 24, false),
        (2, true, 12, false),
        (3, true, 6, false),
    ] {
        let (n, found) = run(&python, plies, cubeless, count, with_rollouts).await;
        eprintln!(
            "{plies}-ply {}: {n} requests, {} differ",
            if cubeless { "cubeless" } else { "cubeful" },
            found.len()
        );
        total += n;
        mismatches.extend(found);
    }
    assert!(
        mismatches.is_empty(),
        "{} of {total} requests differ:\n{}",
        mismatches.len(),
        mismatches[..mismatches.len().min(5)].join("\n")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn native_worker_fails_closed() {
    if crate::engines::native::assets_dir().is_none() {
        eprintln!("NeonGammon assets not installed: native worker check skipped");
        return;
    }
    let profile = SageSnapshot::native(2, 2);
    let mut worker = Worker::initialize(&profile).await.unwrap();
    let opening = json!({"operation": "checker", "board": neongammon_engine::STARTING_BOARD,
                         "dice": [3, 1], "context": context(0)});
    let (moves, cost) = worker.validated_exchange(opening.clone()).await.unwrap();
    assert_eq!(moves[0]["notation"], "8/5 6/5");
    assert!(cost.is_some());
    // An invalid request ends the worker, as it ends a sidecar.
    let empty = [0i32; 26];
    let error = worker
        .exchange(
            json!({"operation": "checker", "board": empty, "dice": [7, 1],
                         "context": context(0)}),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().starts_with("NeonGammon: "), "{error:#}");
    assert!(worker.exchange(opening).await.is_err());
    // Changed assets: a profile saved with another fingerprint is refused.
    let changed = SageSnapshot {
        artifact_fingerprint: "0".repeat(64),
        ..profile
    };
    let Err(error) = Worker::initialize(&changed).await else {
        panic!("a changed asset fingerprint must fail the handshake");
    };
    assert!(
        format!("{error:#}").contains("assets changed since submission"),
        "{error:#}"
    );
}
