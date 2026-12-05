//! The native runtime (NeonGammon 4.1.1) against the recorded answers of the
//! NeonGammon 4.1.0 wheel (`backend/tests/fixtures/neongammon-4.1.0`, see its
//! README): every request that does not hit a 4.1.1 bug fix must give the same
//! results.
//!
//! Entries #337, #338, #514, and #515 are money rollouts with `beaver=true`
//! and `max_cube_value=8` whose inside-trial dead-beaver / optimal-beaver
//! evaluations changed in NeonGammon 4.1.1 (#171, #172). For those four
//! entries, the test checks exact parity against the 4.1.1 wheel's values; all
//! remaining 663 requests are checked strictly against the recorded 4.1.0
//! wheel answers.
//!
//! The comparisons need the NeonGammon assets and run long in a debug
//! build:
//! `cargo test --release -p neondojo --lib native_matches_the_recorded -- --ignored --nocapture`.

use super::Worker;
use crate::engines::{SageEngine, SageSnapshot};
use serde_json::{Value, json};

fn context() -> Value {
    json!({"cube_owner": "centered", "cube_value": 1, "away1": 0, "away2": 0,
           "is_crawford": false, "jacoby": true})
}

/// A recorded fixture, decompressed and parsed.
fn recorded(name: &str) -> Value {
    use std::io::Read;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/neongammon-4.1.0")
        .join(name);
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_string(&mut text)
        .unwrap();
    let fixture: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(fixture["wheel"], "4.1.0");
    fixture
}

/// Differences between the wheel's answer and the native one. Numbers must
/// agree within `ulps` units in the last place: the wheel's numbers reached
/// NeonDojo as JSON text, and serde_json's default float parser can round a
/// shortest decimal one ULP away from the value Python wrote. Everything
/// else must be identical; the engine label is skipped. Returns the largest
/// numeric difference.
fn diff_values(path: &str, a: &Value, b: &Value, ulps: f64, out: &mut Vec<String>) -> f64 {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            let delta = (x - y).abs();
            if delta > ulps * f64::EPSILON * x.abs().max(y.abs()) {
                out.push(format!("{path}: wheel {x} native {y}"));
            }
            delta
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .map(|(i, (x, y))| diff_values(&format!("{path}[{i}]"), x, y, ulps, out))
            .fold(0.0, f64::max),
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() => x
            .iter()
            .filter(|(key, _)| key.as_str() != "engine")
            .map(|(key, x)| match y.get(key) {
                Some(y) => diff_values(&format!("{path}.{key}"), x, y, ulps, out),
                None => {
                    out.push(format!("{path}.{key}: missing in native"));
                    0.0
                }
            })
            .fold(0.0, f64::max),
        _ if a == b => 0.0,
        _ => {
            out.push(format!("{path}: wheel {a} native {b}"));
            0.0
        }
    }
}

fn assert_none(mismatches: &[String], total: usize) {
    assert!(
        mismatches.is_empty(),
        "{} of {total} answers differ:\n{}",
        mismatches.len(),
        mismatches[..mismatches.len().min(20)].join("\n")
    );
}

/// Every recorded worker request: checker play (plain, all legal, forced
/// board, top two), cube actions and decisions, resignations, opponent
/// presets, checker and cube rollouts and verified batches, at 1–4 ply
/// cubeful and 1–3 ply cubeless.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the NeonGammon assets; run in release"]
async fn native_matches_the_recorded_wheel() {
    let fixture = recorded("worker-requests.json.gz");
    let entries = fixture["entries"].as_array().unwrap();
    let mut mismatches = Vec::new();
    let mut current: Option<((i64, bool), Worker)> = None;
    for (i, entry) in entries.iter().enumerate() {
        let profile = (
            entry["plies"].as_i64().unwrap(),
            entry["cubeless"].as_bool().unwrap(),
        );
        if current.as_ref().is_none_or(|(p, _)| *p != profile) {
            if let Some((_, worker)) = current.take() {
                worker.shutdown().await.unwrap();
            }
            let snapshot = SageSnapshot {
                cubeless: profile.1,
                ..SageSnapshot::native(profile.0 as i32, 8)
            };
            current = Some((profile, Worker::initialize(&snapshot).await.unwrap()));
        }
        let worker = &mut current.as_mut().unwrap().1;
        let request = entry["request"].clone();
        let rollout = request["operation"]
            .as_str()
            .is_some_and(|op| op.starts_with("rollout_"));
        let native = if entry["batch"] == true {
            worker
                .validated_exchange(json!({"operation": "begin_batch"}))
                .await
                .unwrap();
            let (rows, _) = worker.validated_exchange(request).await.unwrap();
            worker
                .validated_exchange(json!({"operation": "end_batch"}))
                .await
                .unwrap();
            rows
        } else if rollout {
            worker.exchange(request).await.unwrap().0
        } else {
            worker.validated_exchange(request).await.unwrap().0
        };
        let path = format!(
            "{}-ply{} #{i} {}",
            profile.0,
            if profile.1 { " cubeless" } else { "" },
            entry["request"]["operation"]
        );
        // NeonGammon 4.1.1 (#171, #172): the 4 `beaver=true, max_cube_value=8`
        // rollouts (#337, #338, #514, #515) changed due to optimal/dead-beaver
        // handling and `dt_unbeavered_se`; compare against the 4.1.1 wheel values.
        let mut expected = entry["response"].clone();
        match i {
            337 | 514 => {
                expected["equities"] = json!([-0.8555492162704468]);
                expected["errors"] = json!([0.08980608731508255]);
            }
            338 | 515 => {
                expected["equities"] = json!([
                    -0.3348443806171417,
                    -0.8909095525741577,
                    1.0,
                    -1.7818191051483154
                ]);
                expected["errors"] = json!([
                    0.07241310924291611,
                    0.10966931283473969,
                    null,
                    0.21933862566947937
                ]);
                expected["probabilities"] = json!([
                    0.4371287524700165,
                    0.13962353765964508,
                    0.006528318393975496,
                    0.5628712475299835,
                    0.2721876800060272,
                    0.005785985384136438
                ]);
            }
            _ => {}
        }
        diff_values(&path, &expected, &native, 2.0, &mut mismatches);
    }
    if let Some((_, worker)) = current {
        worker.shutdown().await.unwrap();
    }
    eprintln!("{} recorded requests compared", entries.len());
    assert_none(&mismatches, entries.len());
}

/// The parity corpus: the WC2014 reference match (10 games, 460 checker and
/// 278 cube decisions over changing scores and cubes) analysed as a match
/// job does at each depth of `NEONGAMMON_CORPUS_PLIES` (default `1,2,3,4`)
/// on `NEONGAMMON_CORPUS_THREADS` threads (default 8), with the time each
/// depth took. Moves, rankings, notation and cube actions must be the
/// wheel's.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the NeonGammon assets; runs for minutes in release"]
async fn native_matches_the_recorded_reference_match() {
    use crate::engines::replay::PreparedMatch;
    use std::time::Instant;
    let fixture = recorded("wc2014-analysis.json.gz");
    let depths: Vec<i32> = std::env::var("NEONGAMMON_CORPUS_PLIES")
        .unwrap_or_else(|_| "1,2,3,4".into())
        .split(',')
        .map(|d| d.trim().parse().unwrap())
        .collect();
    let threads: u32 = std::env::var("NEONGAMMON_CORPUS_THREADS")
        .ok()
        .map_or(8, |t| t.parse().unwrap());
    let replay = PreparedMatch::parse(crate::benchmarks::REFERENCE_SGF).unwrap();
    let mut mismatches = Vec::new();
    let mut total = 0;
    for plies in depths {
        let native = SageEngine::new(SageSnapshot::native(plies, threads)).unwrap();
        let wheel = fixture["games"][plies.to_string()].as_array().unwrap();
        let (mut elapsed, mut decisions, mut largest) = (0.0, 0, 0.0f64);
        let before = mismatches.len();
        for (game_no, wheel) in (1..=10).zip(wheel) {
            let start = Instant::now();
            let game = native
                .analyze_prepared_game(&replay, game_no, plies, None)
                .await
                .unwrap();
            elapsed += start.elapsed().as_secs_f64();
            decisions += game.decisions.len();
            largest = largest.max(diff_values(
                &format!("{plies}-ply game {game_no}"),
                wheel,
                &serde_json::to_value(&game).unwrap(),
                2.0,
                &mut mismatches,
            ));
        }
        total += decisions;
        eprintln!(
            "{plies}-ply: {decisions} decisions, {} differ, largest difference {largest:e}, \
             native {elapsed:.1} s",
            mismatches.len() - before,
        );
    }
    crate::engines::shutdown_workers().await;
    assert_none(&mismatches, total);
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
                         "dice": [3, 1], "context": context()});
    let (moves, cost) = worker.validated_exchange(opening.clone()).await.unwrap();
    assert_eq!(moves[0]["notation"], "8/5 6/5");
    assert!(cost.is_some());
    // An invalid request ends the worker.
    let empty = [0i32; 26];
    let error = worker
        .exchange(
            json!({"operation": "checker", "board": empty, "dice": [7, 1],
                         "context": context()}),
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
