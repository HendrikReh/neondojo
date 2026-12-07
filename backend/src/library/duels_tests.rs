//! Engine duels on PostgreSQL and on a new library: the answers of every
//! call, the worker's store steps and the rows they leave behind.
//!
//! The first scenario starts no engine. It seeds series in every state with
//! their results, live progress and game checkpoints, and calls the facade
//! for the list and its cursor, details and their pages, exports, library
//! entries, cancel, resume and delete. It then drives the worker's store
//! steps directly: claims and expired leases, live progress, checkpoints,
//! unit commits, failures and the lease watch. An opt-in second scenario
//! plays duels with GNU Backgammon on both stores.

use super::{
    parity::{self, MISSING_GNUBG, Transcript},
    play_tests::{exec, rows},
};
use crate::{
    api::AppState,
    engine_matches::{Competitor, CreateSeries, DiceMode, DuelFormat, LiveProgress, testing},
    facade::BackendFacade,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;
use uuid::Uuid;

const DONE: Uuid = Uuid::from_u128(0xd001);
const LONG: Uuid = Uuid::from_u128(0xd002);
const MONEY: Uuid = Uuid::from_u128(0xd003);
const RUNNING: Uuid = Uuid::from_u128(0xd004);
const QUEUED_1: Uuid = Uuid::from_u128(0xd005);
const QUEUED_2: Uuid = Uuid::from_u128(0xd006);
const CANCELLED: Uuid = Uuid::from_u128(0xd007);
const FAILED: Uuid = Uuid::from_u128(0xd008);
const WATCHED: Uuid = Uuid::from_u128(0xd009);
const MISSING: Uuid = Uuid::from_u128(0xd0ff);
/// The fillers that give the list a second page.
const FILLERS: u128 = 0xf000;

/// Lease tokens: the seeded running series', then one per claim.
const SEEDED: Uuid = Uuid::from_u128(0x7001);
const STRANGER: Uuid = Uuid::from_u128(0x7002);
const FIRST: Uuid = Uuid::from_u128(0x7003);
const SECOND: Uuid = Uuid::from_u128(0x7004);
const THIRD: Uuid = Uuid::from_u128(0x7005);
const FOURTH: Uuid = Uuid::from_u128(0x7006);
const FIFTH: Uuid = Uuid::from_u128(0x7007);
const SIXTH: Uuid = Uuid::from_u128(0x7008);
const SEVENTH: Uuid = Uuid::from_u128(0x7009);
/// A second database that holds a newer copy of a played match.
const COPIES: Uuid = Uuid::from_u128(0xc0b1);

/// A real native SGF of two games, whose first game a checkpoint saves first.
const SOURCE: &str = include_str!("../../tests/fixtures/game-results-match.sgf");

fn first_game() -> &'static str {
    let end = SOURCE.find(")\n(").expect("a second game") + 2;
    &SOURCE[..end]
}

fn two_games() -> &'static str {
    let second = SOURCE[first_game().len()..]
        .find(")\n(")
        .map_or(SOURCE.len(), |end| first_game().len() + end + 2);
    &SOURCE[..second]
}

fn pg(id: Uuid) -> String {
    format!("'{id}'::uuid")
}

fn lib(id: Uuid) -> String {
    format!("x'{}'", id.simple())
}

fn text(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn competitor(plies: i32) -> Value {
    json!({"engine_id": "gnubg", "plies": plies})
}

fn engines() -> Value {
    let side = json!({
        "engine_id": "gnubg", "gnubg_path": MISSING_GNUBG, "engine_version": "test"
    });
    json!({"rules_version": "test", "a": side, "b": side})
}

fn match_config(count: i32, mode: &str) -> Value {
    json!({
        "a": competitor(1), "b": competitor(2), "format": "match", "match_length": 3,
        "count": count, "mode": mode, "seed": Uuid::from_u128(0x5eed),
    })
}

fn money_config() -> Value {
    json!({
        "a": competitor(1), "b": competitor(1), "format": "money_cubeless",
        "match_length": 0, "block_games": 3, "count": 1, "mode": "paired",
        "seed": Uuid::from_u128(0x5eee),
    })
}

/// A seeded series: its state, units and lease.
struct Seed {
    id: Uuid,
    minute: i64,
    status: &'static str,
    total: i32,
    completed: i32,
    attempts: i32,
    /// The lease token and how many seconds from now its lease runs out.
    lease: Option<(Uuid, i64)>,
    error: Option<&'static str>,
    configuration: Value,
}

impl Seed {
    fn new(id: Uuid, minute: i64, status: &'static str, total: i32, completed: i32) -> Self {
        Self {
            id,
            minute,
            status,
            total,
            completed,
            attempts: 0,
            lease: None,
            error: None,
            configuration: match_config(total, "random"),
        }
    }
}

async fn seed_series(state: &AppState, seed: Seed) {
    let created = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
        .unwrap()
        .to_utc()
        + chrono::Duration::minutes(seed.minute);
    let now = chrono::Utc::now();
    let lease = |id: fn(Uuid) -> String, time: &dyn Fn(i64) -> String| match seed.lease {
        Some((token, seconds)) => (id(token), time(seconds)),
        None => ("NULL".into(), "NULL".into()),
    };
    let (pg_token, pg_until) = lease(pg, &|seconds| {
        format!("now() + make_interval(secs => {seconds})")
    });
    let (lib_token, lib_until) = lease(lib, &|seconds| {
        (now + chrono::Duration::seconds(seconds))
            .timestamp_micros()
            .to_string()
    });
    let error = seed.error.map_or("NULL".into(), text);
    let columns = "id, configuration, engines, dice_version, status, total_matches,
        completed_matches, attempts, lease_token, lease_until, error, created_at";
    exec(
        state,
        format!(
            "INSERT INTO engine_match_runs ({columns}) VALUES ({}, {}::jsonb, {}::jsonb,
                 'test', '{}', {}, {}, {}, {pg_token}, {pg_until}, {error},
                 '{}'::timestamptz)",
            pg(seed.id),
            text(&seed.configuration.to_string()),
            text(&engines().to_string()),
            seed.status,
            seed.total,
            seed.completed,
            seed.attempts,
            created.to_rfc3339(),
        ),
        format!(
            "INSERT INTO engine_match_runs ({columns}) VALUES ({}, {}, {}, 'test', '{}', {},
                 {}, {}, {lib_token}, {lib_until}, {error}, {})",
            lib(seed.id),
            text(&seed.configuration.to_string()),
            text(&engines().to_string()),
            seed.status,
            seed.total,
            seed.completed,
            seed.attempts,
            created.timestamp_micros(),
        ),
    )
    .await;
}

/// A stored result of unit `index`: scores, games, the SGF, each side's
/// CPU µs, wall µs and turns, and a money block's outcomes.
async fn seed_result(
    state: &AppState,
    run: Uuid,
    index: i32,
    (scores, games): ([i32; 2], i32),
    sgf: &str,
    costs: Option<[i64; 6]>,
    outcomes: Option<[i32; 6]>,
) {
    let costs = costs.map_or("NULL, NULL, NULL, NULL, NULL, NULL".into(), |costs| {
        costs.map(|cost| cost.to_string()).join(", ")
    });
    let seed = Uuid::from_u128(0x5000 + index as u128);
    let insert = |id: fn(Uuid) -> String, outcomes: String| {
        format!(
            "INSERT INTO engine_match_results (run_id, match_index, seed, score_a, score_b,
                 games, sgf, cpu_us_a, wall_us_a, moves_a, cpu_us_b, wall_us_b, moves_b,
                 outcomes)
             VALUES ({}, {index}, {}, {}, {}, {games}, {}, {costs}, {outcomes})",
            id(run),
            id(seed),
            scores[0],
            scores[1],
            text(sgf),
        )
    };
    let listed = outcomes.map(|outcomes| outcomes.map(|n| n.to_string()).join(","));
    exec(
        state,
        insert(
            pg,
            listed
                .as_ref()
                .map_or("NULL".into(), |list| format!("ARRAY[{list}]::int[]")),
        ),
        insert(
            lib,
            listed.map_or("NULL".into(), |list| format!("'[{list}]'")),
        ),
    )
    .await;
}

/// A saved game of unit `index`: its number, the bytes it keeps of the
/// previous game's SGF and its own tail.
async fn seed_checkpoint(
    state: &AppState,
    id: Uuid,
    index: i32,
    game: i32,
    prefix: &str,
    tail: &str,
) {
    let checkpoint = json!({
        "progress": {"completed_games": game, "scores": [game, 0], "unit_finished": false},
        "native_id": "native", "outcomes": null, "costs": [null, null], "evaluations": [],
    });
    let payload: crate::play::engine_match::GameCheckpoint =
        serde_json::from_value(checkpoint).unwrap();
    let hex: String = serde_smile::to_vec(&payload)
        .unwrap()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let insert = |id: String, state: String| {
        format!(
            "INSERT INTO engine_match_game_checkpoints
                 (run_id, unit_index, game_number, sgf_prefix_bytes, sgf_suffix, state)
             VALUES ({id}, {index}, {game}, {}, {}, {state})",
            prefix.trim_end().len(),
            text(tail),
        )
    };
    exec(
        state,
        insert(pg(id), format!("decode('{hex}', 'hex')")),
        insert(lib(id), format!("x'{hex}'")),
    )
    .await;
}

async fn seed_progress(state: &AppState, id: Uuid, token: Uuid, unit: i32) {
    let insert = |id: String, token: String| {
        format!(
            "INSERT INTO engine_match_progress (run_id, lease_token, unit_number, game_number,
                 completed_games, score_a, score_b, estimated_remaining_seconds)
             VALUES ({id}, {token}, {unit}, 3, 2, 1, 2, 99)"
        )
    };
    exec(
        state,
        insert(pg(id), pg(token)),
        insert(lib(id), lib(token)),
    )
    .await;
}

async fn seed(state: &AppState) {
    for n in 0..52 {
        // Two fillers share a creation time across the end of the first
        // page: their ids order them, and the cursor parts them.
        let minute = if n == 9 { 10 } else { n };
        let mut filler = Seed::new(Uuid::from_u128(FILLERS + n as u128), minute, "failed", 1, 0);
        filler.error = Some("filler");
        seed_series(state, filler).await;
    }

    seed_series(state, Seed::new(DONE, 100, "completed", 3, 3)).await;
    seed_result(
        state,
        DONE,
        0,
        ([3, 1], 4),
        SOURCE,
        Some([10, 20, 30, 40, 50, 60]),
        None,
    )
    .await;
    seed_result(state, DONE, 1, ([0, 3], 2), "(;GM[6]C[r1])", None, None).await;
    seed_result(
        state,
        DONE,
        2,
        ([4, 2], 5),
        "(;GM[6]C[r2])",
        Some([1, 2, 3, 4, 5, 6]),
        None,
    )
    .await;

    seed_series(state, Seed::new(LONG, 101, "completed", 60, 60)).await;
    for index in 0..60 {
        let scores = if index % 3 == 0 { [3, 1] } else { [2, 3] };
        let sgf = format!("(;GM[6]C[long {index}])");
        seed_result(state, LONG, index, (scores, 3), &sgf, None, None).await;
    }

    let mut money = Seed::new(MONEY, 102, "completed", 2, 2);
    money.configuration = money_config();
    seed_series(state, money).await;
    let blocks = [([1, 1, 0, 1, 0, 0], [3, 1]), ([0, 0, 1, 2, 0, 0], [3, 2])];
    for (index, (outcomes, scores)) in blocks.into_iter().enumerate() {
        let sgf = format!("(;GM[6]C[block {index}])");
        let costs = Some([100, 200, 9, 300, 400, 8]);
        seed_result(
            state,
            MONEY,
            index as i32,
            (scores, 3),
            &sgf,
            costs,
            Some(outcomes),
        )
        .await;
    }

    let mut running = Seed::new(RUNNING, 103, "running", 4, 1);
    (running.attempts, running.lease) = (1, Some((SEEDED, 3600)));
    seed_series(state, running).await;
    seed_result(
        state,
        RUNNING,
        0,
        ([3, 0], 2),
        "(;GM[6]C[running 0])",
        None,
        None,
    )
    .await;
    seed_progress(state, RUNNING, SEEDED, 2).await;

    seed_series(state, Seed::new(QUEUED_1, 105, "queued", 2, 0)).await;
    seed_series(state, Seed::new(QUEUED_2, 106, "queued", 2, 0)).await;

    seed_series(state, Seed::new(CANCELLED, 107, "cancelled", 2, 0)).await;
    seed_checkpoint(state, CANCELLED, 0, 1, "", first_game()).await;
    let tail = &two_games()[first_game().trim_end().len()..];
    seed_checkpoint(state, CANCELLED, 0, 2, first_game(), tail).await;
    // A result past the committed units, which no read shows.
    seed_result(
        state,
        CANCELLED,
        0,
        ([1, 0], 1),
        "(;GM[6]C[uncommitted])",
        None,
        None,
    )
    .await;

    let mut failed = Seed::new(FAILED, 108, "failed", 3, 1);
    failed.error = Some("boom");
    seed_series(state, failed).await;
    seed_result(
        state,
        FAILED,
        0,
        ([3, 2], 5),
        "(;GM[6]C[failed 0])",
        None,
        None,
    )
    .await;
    seed_checkpoint(state, FAILED, 1, 1, "", first_game()).await;
    // A game left in a committed unit, which the saved games skip.
    seed_checkpoint(state, FAILED, 0, 2, first_game(), tail).await;
    // Saved games with a gap, which no restore accepts.
    seed_checkpoint(state, DONE, 3, 1, "", first_game()).await;
    seed_checkpoint(state, DONE, 3, 3, first_game(), tail).await;
}

/// The rows engine duels leave behind.
const TABLES: [(&str, &str, &str); 5] = [
    (
        "runs",
        "SELECT json_build_array(id::text, status, total_matches, completed_matches, attempts,
             lease_token::text, lease_until IS NOT NULL, error)::text
         FROM engine_match_runs ORDER BY id",
        "SELECT json_array(nd_uuid(id), status, total_matches, completed_matches, attempts,
             nd_uuid(lease_token), json(iif(lease_until IS NOT NULL, 'true', 'false')), error)
         FROM engine_match_runs ORDER BY id",
    ),
    (
        "results",
        "SELECT json_build_array(run_id::text, match_index, seed::text, score_a, score_b, games,
             sgf, cpu_us_a, wall_us_a, moves_a, cpu_us_b, wall_us_b, moves_b,
             to_json(outcomes))::text
         FROM engine_match_results ORDER BY run_id, match_index",
        "SELECT json_array(nd_uuid(run_id), match_index, nd_uuid(seed), score_a, score_b, games,
             sgf, cpu_us_a, wall_us_a, moves_a, cpu_us_b, wall_us_b, moves_b, json(outcomes))
         FROM engine_match_results ORDER BY run_id, match_index",
    ),
    (
        "progress",
        "SELECT json_build_array(run_id::text, lease_token::text, unit_number, game_number,
             completed_games, score_a, score_b, estimated_remaining_seconds)::text
         FROM engine_match_progress ORDER BY run_id",
        "SELECT json_array(nd_uuid(run_id), nd_uuid(lease_token), unit_number, game_number,
             completed_games, score_a, score_b, estimated_remaining_seconds)
         FROM engine_match_progress ORDER BY run_id",
    ),
    (
        "checkpoints",
        "SELECT json_build_array(run_id::text, unit_index, game_number, sgf_prefix_bytes,
             sgf_suffix, encode(state, 'hex'))::text
         FROM engine_match_game_checkpoints ORDER BY run_id, unit_index, game_number",
        "SELECT json_array(nd_uuid(run_id), unit_index, game_number, sgf_prefix_bytes,
             sgf_suffix, hex(state))
         FROM engine_match_game_checkpoints ORDER BY run_id, unit_index, game_number",
    ),
    (
        "duel matches",
        "SELECT json_build_array(m.filename, m.sha256, m.white, m.black, m.match_length,
             m.position_count, m.database_id::text, m.result_state,
             (SELECT count(*) FROM positions p WHERE p.match_uuid = m.id))::text
         FROM matches m WHERE m.filename LIKE 'Engine duel %'
         ORDER BY m.filename COLLATE \"C\", m.database_id",
        "SELECT json_array(m.filename, m.sha256, m.white, m.black, m.match_length,
             m.position_count, nd_uuid(m.database_id), m.result_state,
             (SELECT count(*) FROM positions p WHERE p.match_uuid = m.id))
         FROM matches m WHERE m.filename LIKE 'Engine duel %'
         ORDER BY m.filename, m.database_id",
    ),
];

async fn tables(state: &AppState, t: &mut Transcript, label: &str) {
    for (name, postgres, library) in TABLES {
        let mut found = rows(state, postgres, library).await;
        // PostgreSQL writes hex in lower case.
        if name == "checkpoints" {
            for row in &mut found {
                row[5] = json!(row[5].as_str().unwrap().to_lowercase());
            }
        }
        t.step::<Vec<Value>>(&format!("{name} {label}"), Ok(found))
            .unwrap();
    }
}

fn request(count: i32) -> CreateSeries {
    CreateSeries {
        a: Competitor {
            engine_id: "gnubg".into(),
            plies: 1,
        },
        b: Competitor {
            engine_id: "gnubg".into(),
            plies: 2,
        },
        format: DuelFormat::Match,
        match_length: 1,
        block_games: None,
        count,
        mode: DiceMode::Paired,
        seed: Some(Uuid::from_u128(0x5eef)),
    }
}

/// Record an outcome that is not a facade answer: its value or its error.
fn noted<T: serde::Serialize>(t: &mut Transcript, name: &str, outcome: anyhow::Result<T>) {
    let outcome = outcome.map_err(|error| format!("{error:#}"));
    let _ = t.step::<Result<T, String>>(name, Ok(outcome)).unwrap();
}

async fn facade_calls(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    // Requests refused before any engine starts.
    for (name, change) in [
        (
            "no units",
            (|r: &mut CreateSeries| r.count = 0) as fn(&mut CreateSeries),
        ),
        ("too long", |r| r.match_length = 26),
        ("money without a block", |r| {
            (r.format, r.match_length) = (DuelFormat::MoneyCubeless, 0)
        }),
        ("unknown engine", |r| r.b.engine_id = "nope".into()),
        ("unsupported depth", |r| r.a.plies = 9),
        ("missing engine", |_| {}),
    ] {
        let mut refused = request(1);
        change(&mut refused);
        t.step(name, facade.start_engine_match(refused).await).ok();
    }
    t.step("empty list", facade.list_engine_matches(None).await)
        .unwrap();
    t.step("missing details", facade.get_engine_match(MISSING, 0).await)
        .ok();
    t.step("missing cancel", facade.cancel_engine_match(MISSING).await)
        .ok();
    t.step("missing resume", facade.resume_engine_match(MISSING).await)
        .ok();
    t.step("missing delete", facade.delete_engine_match(MISSING).await)
        .ok();
    t.step("missing sgf", facade.engine_match_sgf(MISSING, 0).await)
        .ok();
    t.step(
        "missing library entry",
        facade.engine_match_library_entry(MISSING, 0).await,
    )
    .ok();

    seed(state).await;
    tables(state, t, "as seeded").await;

    // Two pages, the second from the first's cursor, and an unknown cursor.
    let first = t
        .step("list", facade.list_engine_matches(None).await)
        .unwrap();
    assert!(first.next_cursor.is_some());
    t.step(
        "second page",
        facade.list_engine_matches(first.next_cursor).await,
    )
    .unwrap();
    t.step(
        "unknown cursor",
        facade.list_engine_matches(Some(MISSING)).await,
    )
    .unwrap();

    for (name, id, offset) in [
        ("done", DONE, 0),
        ("long", LONG, 0),
        ("long from 50", LONG, 50),
        ("long from 30", LONG, 30),
        ("long past the end", LONG, 2000),
        ("long beyond the limit", LONG, 2001),
        ("long before the start", LONG, -1),
        ("money", MONEY, 0),
        ("running", RUNNING, 0),
        ("queued", QUEUED_1, 0),
        ("cancelled with saved games", CANCELLED, 0),
        ("failed with a saved game", FAILED, 0),
    ] {
        t.step(
            &format!("details {name}"),
            facade.get_engine_match(id, offset).await,
        )
        .ok();
    }
    for (id, index) in [(DONE, 0), (DONE, 2), (DONE, 3), (MONEY, 1), (FAILED, 1)] {
        t.step(
            &format!("sgf {id} {index}"),
            facade.engine_match_sgf(id, index).await,
        )
        .ok();
    }
    for (name, index) in [("a unit with no saved game", 2), ("past a gap", 3)] {
        noted(
            t,
            &format!("restore {name}"),
            testing::load_checkpoint(state, DONE, index).await,
        );
    }

    // A played match's library entry: restored, found, found after a move,
    // restored after a deletion, and preferred in Engine Duels over a copy.
    let archived = format!("Engine duel {DONE} #1.sgf");
    t.step(
        "library entry restored",
        facade.engine_match_library_entry(DONE, 0).await,
    )
    .unwrap();
    t.step(
        "library entry found",
        facade.engine_match_library_entry(DONE, 0).await,
    )
    .unwrap();
    let to_unsorted = format!(
        "UPDATE matches SET database_id = (SELECT id FROM databases WHERE is_default)
         WHERE filename = {}",
        text(&archived)
    );
    exec(state, to_unsorted.clone(), to_unsorted).await;
    t.step(
        "library entry moved",
        facade.engine_match_library_entry(DONE, 0).await,
    )
    .unwrap();
    let delete = format!("DELETE FROM matches WHERE filename = {}", text(&archived));
    exec(state, delete.clone(), delete.clone()).await;
    t.step(
        "library entry restored again",
        facade.engine_match_library_entry(DONE, 0).await,
    )
    .unwrap();
    // Two copies: an older one in Unsorted and a newer one in a second
    // database.
    let copy = |id: &str, filename: &str, database: &str, extra: &str, values: &str| {
        format!(
            "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                 position_count, original, sgf, database_id{extra})
             SELECT {id}, '{filename}', 'sgf', sha256, white, black, match_length, 0,
                 original, sgf, {database}{values}
             FROM matches WHERE filename = {};",
            text(&archived)
        )
    };
    let unsorted = "(SELECT id FROM databases WHERE is_default)";
    let bump = "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no';";
    let numbered =
        |at: i64| format!(", {at}, (SELECT value FROM counters WHERE name = 'matches.match_no')");
    exec(
        state,
        format!(
            "INSERT INTO databases (id, name) VALUES ({}, 'Copies');{}{}",
            pg(COPIES),
            copy("gen_random_uuid()", "copy.sgf", unsorted, "", ""),
            copy(
                "gen_random_uuid()",
                "newer copy.sgf",
                &pg(COPIES),
                ", created_at",
                ", now() + interval '1 minute'",
            ),
        ),
        format!(
            "INSERT INTO databases (id, name, created_at, updated_at)
                 VALUES ({}, 'Copies', 0, 0);{bump}{}{bump}{}",
            lib(COPIES),
            copy(
                "randomblob(16)",
                "copy.sgf",
                unsorted,
                ", created_at, match_no",
                &numbered(0),
            ),
            copy(
                "randomblob(16)",
                "newer copy.sgf",
                &lib(COPIES),
                ", created_at, match_no",
                &numbered(1),
            ),
        ),
    )
    .await;
    t.step(
        "library entry preferred over a copy",
        facade.engine_match_library_entry(DONE, 0).await,
    )
    .unwrap();
    exec(state, delete.clone(), delete).await;
    t.step(
        "library entry found in the older copy",
        facade.engine_match_library_entry(DONE, 0).await,
    )
    .unwrap();
    for (name, id) in [("empty block", MONEY), ("plain result", LONG)] {
        t.step(
            &format!("library entry of an unparsable {name}"),
            facade.engine_match_library_entry(id, 0).await,
        )
        .ok();
    }

    // Cancel and resume.
    for (name, id) in [
        ("cancel queued", QUEUED_2),
        ("cancel running", RUNNING),
        ("cancel completed", DONE),
        ("cancel failed", FAILED),
    ] {
        t.step(name, facade.cancel_engine_match(id).await).unwrap();
    }
    t.step(
        "details cancelled running",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();
    for (name, id) in [
        ("resume cancelled", QUEUED_2),
        ("resume completed", DONE),
        ("resume failed", FAILED),
        ("resume queued", QUEUED_2),
        ("resume cancelled running", RUNNING),
    ] {
        t.step(name, facade.resume_engine_match(id).await).ok();
    }
    // A series cancelled once its last unit was in stays finished.
    let cancel_finished =
        |id: String| format!("UPDATE engine_match_runs SET status = 'cancelled' WHERE id = {id}");
    exec(
        state,
        cancel_finished(pg(MONEY)),
        cancel_finished(lib(MONEY)),
    )
    .await;
    t.step(
        "resume a finished cancelled series",
        facade.resume_engine_match(MONEY).await,
    )
    .ok();

    // Delete: refused while queued; a stopped series archives its saved games.
    for (name, id) in [
        ("delete queued", QUEUED_1),
        ("delete cancelled with saved games", CANCELLED),
        ("delete failed with a saved game", FAILED),
        ("delete money", MONEY),
        ("delete again", MONEY),
    ] {
        t.step(name, facade.delete_engine_match(id).await).ok();
    }
    tables(state, t, "after the facade calls").await;
}

async fn worker_steps(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    // The oldest queued series is claimed; a second claim waits for it.
    t.step("claim", Ok(testing::claim(state, FIRST).await))
        .unwrap();
    t.step(
        "claim while one runs",
        Ok(testing::claim(state, STRANGER).await),
    )
    .unwrap();
    t.step("delete running", facade.delete_engine_match(RUNNING).await)
        .ok();

    // Live progress for the unit the lease plays only.
    let shown = |unit_number| LiveProgress {
        unit_number,
        game_number: 2,
        completed_games: 1,
        score_a: 1,
        score_b: 0,
        estimated_remaining_seconds: Some(42),
    };
    for (name, token, unit) in [
        ("progress", FIRST, 2),
        ("progress by a stranger", STRANGER, 2),
        ("progress of another unit", FIRST, 3),
    ] {
        t.step(
            name,
            Ok(testing::store_progress(state, RUNNING, token, shown(unit)).await),
        )
        .unwrap();
    }
    t.step(
        "details with progress",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();

    // Checkpoints of the unit the lease plays, and their restore.
    let games = (first_game(), two_games());
    for (name, token, index, (previous, sgf), game) in [
        ("save game 1", FIRST, 1, ("", games.0), 1),
        ("save by a stranger", STRANGER, 1, ("", games.0), 2),
        ("save another unit", FIRST, 2, ("", games.0), 1),
        ("save game 2", FIRST, 1, games, 2),
    ] {
        let saved = testing::save_checkpoint(
            state,
            RUNNING,
            token,
            index,
            (previous, sgf),
            game,
            [game, 0],
        )
        .await;
        noted(t, name, saved);
    }
    noted(
        t,
        "restore unit 1",
        testing::load_checkpoint(state, RUNNING, 1).await,
    );
    noted(
        t,
        "restore unit 2",
        testing::load_checkpoint(state, RUNNING, 2).await,
    );
    t.step(
        "details with saved games",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();
    tables(state, t, "while unit 2 plays").await;

    // Committing a unit publishes it once.
    let unit = |index: i32| {
        testing::result(
            Uuid::from_u128(0x6000 + index as u128),
            [3, 1],
            3,
            [Some((11, 12, 13)), None],
            None,
        )
    };
    noted(
        t,
        "commit unit 2",
        testing::commit(state, RUNNING, FIRST, 1, two_games(), unit(1)).await,
    );
    noted(
        t,
        "commit unit 2 again",
        testing::commit(state, RUNNING, FIRST, 1, two_games(), unit(1)).await,
    );
    noted(
        t,
        "commit by a stranger",
        testing::commit(state, RUNNING, STRANGER, 2, first_game(), unit(2)).await,
    );
    t.step(
        "details after a commit",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();
    tables(state, t, "after a commit").await;
    t.step(
        "progress of the next unit",
        Ok(testing::store_progress(state, RUNNING, FIRST, shown(3)).await),
    )
    .unwrap();

    // An expired lease is requeued, and failed after three attempts; a
    // commit starts the count again.
    let expire = |id: Uuid, attempts: &str| {
        (
            format!(
                "UPDATE engine_match_runs SET lease_until = now() - interval '1 second',
                     attempts = {attempts} WHERE id = {}",
                pg(id)
            ),
            format!(
                "UPDATE engine_match_runs SET lease_until = {}, attempts = {attempts}
                 WHERE id = {}",
                (chrono::Utc::now() - chrono::Duration::seconds(1)).timestamp_micros(),
                lib(id)
            ),
        )
    };
    t.step(
        "fail by a stranger",
        Ok(testing::fail(state, RUNNING, STRANGER, "nope").await),
    )
    .unwrap();
    let (postgres, library) = expire(RUNNING, "1");
    exec(state, postgres, library).await;
    // PostgreSQL refuses a worker's writes once its lease expired, since
    // another backend may have taken the series. A library fences them by
    // the claim alone, so they run on PostgreSQL only here;
    // `a_library_duel_keeps_its_series_past_its_lease` covers the library.
    if state.library().is_none() {
        assert!(!testing::store_progress(state, RUNNING, FIRST, shown(3)).await);
        assert!(!testing::fail(state, RUNNING, FIRST, "late").await);
    }
    t.step(
        "details after expiry",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();
    t.step(
        "claim after expiry",
        Ok(testing::claim(state, SECOND).await),
    )
    .unwrap();
    // Progress another lease showed, or of another unit, is not shown.
    t.step(
        "details of a new lease",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();
    let other_unit = |id: String, token: String| {
        format!(
            "UPDATE engine_match_progress SET lease_token = {token}, unit_number = 4
             WHERE run_id = {id}"
        )
    };
    exec(
        state,
        other_unit(pg(RUNNING), pg(SECOND)),
        other_unit(lib(RUNNING), lib(SECOND)),
    )
    .await;
    t.step(
        "details with progress of another unit",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();
    let (postgres, library) = expire(RUNNING, "attempts");
    exec(state, postgres, library).await;
    t.step(
        "claim after two attempts",
        Ok(testing::claim(state, SIXTH).await),
    )
    .unwrap();
    noted(
        t,
        "commit unit 3",
        testing::commit(state, RUNNING, SIXTH, 2, first_game(), unit(2)).await,
    );
    let (postgres, library) = expire(RUNNING, "attempts");
    exec(state, postgres, library).await;
    t.step(
        "claim after a commit",
        Ok(testing::claim(state, SEVENTH).await),
    )
    .unwrap();
    let (postgres, library) = expire(RUNNING, "3");
    exec(state, postgres, library).await;
    t.step(
        "claim after three attempts",
        Ok(testing::claim(state, THIRD).await),
    )
    .unwrap();
    t.step(
        "details after three attempts",
        facade.get_engine_match(RUNNING, 0).await,
    )
    .unwrap();

    // The last unit completes the series and drops its lease.
    for index in 0..2 {
        noted(
            t,
            &format!("commit queued unit {index}"),
            testing::commit(state, QUEUED_1, THIRD, index, first_game(), unit(index)).await,
        );
    }
    t.step(
        "details completed",
        facade.get_engine_match(QUEUED_1, 0).await,
    )
    .unwrap();

    // A failing worker records why.
    t.step(
        "claim the last queued",
        Ok(testing::claim(state, FOURTH).await),
    )
    .unwrap();
    t.step(
        "fail",
        Ok(testing::fail(state, QUEUED_2, FOURTH, "engine crashed").await),
    )
    .unwrap();
    t.step(
        "fail again",
        Ok(testing::fail(state, QUEUED_2, FOURTH, "again").await),
    )
    .unwrap();
    t.step(
        "claim with nothing queued",
        Ok(testing::claim(state, FIFTH).await),
    )
    .unwrap();

    // The lease watch renews a held lease and ends once it is cancelled.
    seed_series(state, Seed::new(WATCHED, 109, "queued", 1, 0)).await;
    t.step("claim to watch", Ok(testing::claim(state, FIFTH).await))
        .unwrap();
    // A lease about to run out lives on while the watch renews it.
    let soon = |id: String, until: String| {
        format!("UPDATE engine_match_runs SET lease_until = {until} WHERE id = {id}")
    };
    exec(
        state,
        soon(pg(WATCHED), "now() + interval '2 seconds'".into()),
        soon(
            lib(WATCHED),
            (chrono::Utc::now() + chrono::Duration::seconds(2))
                .timestamp_micros()
                .to_string(),
        ),
    )
    .await;
    let cancel = async {
        tokio::time::sleep(Duration::from_millis(3500)).await;
        let held = testing::store_progress(state, WATCHED, FIFTH, shown(1)).await;
        (held, facade.cancel_engine_match(WATCHED).await)
    };
    let watch = tokio::time::timeout(
        Duration::from_secs(10),
        testing::watch(state, WATCHED, FIFTH),
    );
    let (watched, (held, cancelled)) = tokio::join!(watch, cancel);
    t.step("lease renewed while watched", Ok(held)).unwrap();
    t.step("cancel while watched", cancelled).unwrap();
    noted(
        t,
        "watch",
        watched
            .map_err(anyhow::Error::from)
            .and_then(|result| result),
    );

    t.step("list at the end", facade.list_engine_matches(None).await)
        .unwrap();
    tables(state, t, "at the end").await;
}

async fn scenario(facade: &BackendFacade, t: &mut Transcript) {
    facade_calls(facade, t).await;
    worker_steps(facade, t).await;

    // Each refusal the scenario provokes, and only those.
    let refused = t
        .steps()
        .iter()
        .filter(|step| {
            let answer = &step["answer"];
            answer.get("error").is_some() || answer["ok"].get("Err").is_some()
        })
        .map(|step| step["step"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let sgf = |id: Uuid, index: i32| format!("sgf {id} {index}");
    assert_eq!(
        refused,
        [
            "no units".to_owned(),
            "too long".into(),
            "money without a block".into(),
            "unknown engine".into(),
            "unsupported depth".into(),
            "missing engine".into(),
            "missing details".into(),
            "missing cancel".into(),
            "missing resume".into(),
            "missing delete".into(),
            "missing sgf".into(),
            "missing library entry".into(),
            "details long beyond the limit".into(),
            "details long before the start".into(),
            sgf(DONE, 3),
            sgf(FAILED, 1),
            "restore past a gap".into(),
            "library entry of an unparsable empty block".into(),
            "library entry of an unparsable plain result".into(),
            "resume completed".into(),
            "resume failed".into(),
            "resume queued".into(),
            "resume a finished cancelled series".into(),
            "delete queued".into(),
            "delete again".into(),
            "delete running".into(),
            "save by a stranger".into(),
            "save another unit".into(),
            "commit unit 2 again".into(),
            "commit by a stranger".into(),
        ]
    );
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn engine_duels_match_postgres(pool: PgPool) {
    parity::compare(pool, MISSING_GNUBG, |state| state, scenario).await;
}

#[tokio::test]
async fn engine_duels_sqlite_facade_scenario() {
    parity::on_library(MISSING_GNUBG, |state| state, scenario).await;
}

/// A queued series reaches its engine even when the desktop only owns a local library.
#[tokio::test]
async fn the_library_runtime_claims_queued_engine_duels() {
    use crate::runtime::{CoreConfig, CoreRuntime};
    use std::time::Duration;

    let folder = tempfile::tempdir().unwrap();
    let mut config =
        CoreConfig::on_library(folder.path().join("duels.sqlite3")).allow_test_sqlite();
    config.gnubg_binary = MISSING_GNUBG.to_owned();
    let runtime = CoreRuntime::start(config).await.unwrap();
    let state = runtime.state();
    let mut updates = state.subscribe_engine_match_updates();
    seed_series(state, Seed::new(QUEUED_1, 0, "queued", 1, 0)).await;
    state.duel_wake.notify_one();

    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            assert_eq!(updates.recv().await.unwrap(), QUEUED_1);
            let details = runtime
                .facade()
                .get_engine_match(QUEUED_1, 0)
                .await
                .unwrap();
            if details.series.status == "failed" {
                assert!(details.series.error.is_some());
                break;
            }
        }
    })
    .await
    .expect("the SQLite worker should claim the series and report the unavailable engine");
    runtime.shutdown().await.unwrap();
}

/// A library that opens with a series left running requeues it, or fails
/// it once it used its three attempts, before any worker claims one.
#[tokio::test]
async fn opening_a_library_recovers_interrupted_duels() {
    let library = parity::OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let state = library.facade.state();
    let status = async || {
        rows(
            state,
            "",
            "SELECT json_array(nd_uuid(id), status, attempts, error,
                 lease_token IS NULL AND lease_until IS NULL)
             FROM engine_match_runs ORDER BY id",
        )
        .await
    };
    for (id, attempts) in [(RUNNING, 1), (FAILED, 3)] {
        let mut running = Seed::new(id, 0, "running", 2, 0);
        (running.attempts, running.lease) = (attempts, Some((SEEDED, 3600)));
        seed_series(state, running).await;
        let recovered = crate::engine_matches::recover_interrupted(library.store())
            .await
            .unwrap();
        assert_eq!(recovered, 1);
    }
    assert_eq!(
        status().await,
        [
            json!([RUNNING, "queued", 1, null, 1]),
            json!([
                FAILED,
                "failed",
                3,
                "Worker lease expired after three attempts",
                1
            ]),
        ]
    );
    library.close().await;
}

/// On a library a worker keeps its series after its lease ran out, as when
/// its renewal waited behind a long write: it still saves, shows progress,
/// commits and renews. A claim still requeues an expired series, as one
/// whose task died leaves it, and the former worker then holds nothing.
#[tokio::test]
async fn a_library_duel_keeps_its_series_past_its_lease() {
    use crate::worker_lease::{Owner, renew_library};
    let library = parity::OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let state = library.facade.state();
    seed_series(state, Seed::new(RUNNING, 0, "queued", 2, 0)).await;
    assert_eq!(testing::claim(state, FIRST).await, Some(RUNNING));
    let expire = async || {
        exec(
            state,
            String::new(),
            format!(
                "UPDATE engine_match_runs SET lease_until = {} WHERE id = {}",
                (chrono::Utc::now() - chrono::Duration::seconds(1)).timestamp_micros(),
                lib(RUNNING)
            ),
        )
        .await
    };
    let shown = LiveProgress {
        unit_number: 1,
        game_number: 1,
        completed_games: 0,
        score_a: 0,
        score_b: 0,
        estimated_remaining_seconds: None,
    };
    let result = || testing::result(Uuid::from_u128(0x6000), [3, 1], 3, [None, None], None);

    expire().await;
    testing::save_checkpoint(state, RUNNING, FIRST, 0, ("", first_game()), 1, [1, 0])
        .await
        .unwrap();
    assert!(testing::store_progress(state, RUNNING, FIRST, shown).await);
    testing::commit(state, RUNNING, FIRST, 0, first_game(), result())
        .await
        .unwrap();
    assert!(
        renew_library(Owner::EngineDuel, library.store(), RUNNING, FIRST)
            .await
            .unwrap()
    );

    expire().await;
    assert_eq!(testing::claim(state, SECOND).await, Some(RUNNING));
    let unit_two = LiveProgress {
        unit_number: 2,
        ..shown
    };
    assert!(!testing::store_progress(state, RUNNING, FIRST, unit_two).await);
    assert!(
        testing::commit(state, RUNNING, FIRST, 1, first_game(), result())
            .await
            .is_err()
    );
    assert!(!testing::fail(state, RUNNING, FIRST, "late").await);
    assert!(
        !renew_library(Owner::EngineDuel, library.store(), RUNNING, FIRST)
            .await
            .unwrap()
    );
    let series = crate::engine_matches::series_details(state, RUNNING, 0)
        .await
        .unwrap()
        .series;
    assert_eq!(
        (series.status.as_str(), series.completed_matches),
        ("running", 1)
    );
    library.close().await;
}

/// `value` without the engine times a run measures: they differ between runs.
fn untimed(mut value: Value) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                fields.retain(|key, _| !key.starts_with("cpu_") && !key.starts_with("wall_"));
                fields.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut value);
    value
}

/// Two duels played with GNU Backgammon: a pair of one-point matches between
/// two depths and a cubeless money block. Every answer and row is compared,
/// without the times each side's engine took.
async fn engine_scenario(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or("gnubg".into());
    let matches = t
        .step("start matches", facade.start_engine_match(request(1)).await)
        .unwrap();
    let mut money = request(1);
    (money.format, money.match_length, money.block_games) = (DuelFormat::MoneyCubeless, 0, Some(2));
    (money.b.plies, money.mode) = (1, DiceMode::Random);
    let money = t
        .step("start money", facade.start_engine_match(money).await)
        .unwrap();
    // A cancelled series waits; the others run in order.
    let cancelled = t
        .step("start a third", facade.start_engine_match(request(1)).await)
        .unwrap();
    t.step(
        "cancel the third",
        facade.cancel_engine_match(cancelled.id).await,
    )
    .unwrap();
    // The archived SGF names its series, whose id is new on each store.
    let named = |text: &str| {
        text.replace(&matches.id.to_string(), "<matches>")
            .replace(&money.id.to_string(), "<money>")
    };
    while testing::run_one(state, &gnubg).await.unwrap() {}
    t.step("list", facade.list_engine_matches(None).await)
        .unwrap();
    for (name, id, units) in [("matches", matches.id, 2), ("money", money.id, 1)] {
        let details = facade
            .get_engine_match(id, 0)
            .await
            .map(|details| untimed(serde_json::to_value(details).unwrap()));
        let details = t.step(&format!("details {name}"), details).unwrap();
        assert_eq!(details["series"]["status"], "completed", "{details}");
        for index in 0..units {
            t.step(
                &format!("sgf {name} {index}"),
                facade
                    .engine_match_sgf(id, index)
                    .await
                    .map(|sgf| named(&sgf)),
            )
            .unwrap();
            t.step(
                &format!("library entry {name} {index}"),
                facade
                    .engine_match_library_entry(id, index)
                    .await
                    .map(|mut entry| {
                        entry.filename = named(&entry.filename);
                        entry
                    }),
            )
            .unwrap();
        }
    }
    let results = rows(
        state,
        "SELECT json_build_array(run_id::text, match_index, seed::text, score_a, score_b, games,
             sgf, moves_a, moves_b, cpu_us_a IS NOT NULL, to_json(outcomes))::text
         FROM engine_match_results ORDER BY run_id, match_index",
        "SELECT json_array(nd_uuid(run_id), match_index, nd_uuid(seed), score_a, score_b, games,
             sgf, moves_a, moves_b, json(iif(cpu_us_a IS NOT NULL, 'true', 'false')),
             json(outcomes))
         FROM engine_match_results ORDER BY run_id, match_index",
    )
    .await;
    // The series ids are new on each store: order their results by content.
    let mut results = results;
    for row in &mut results {
        row[0] = json!("series");
        row[6] = json!(named(row[6].as_str().unwrap()));
    }
    results.sort_by_key(|row| row.to_string());
    t.step::<Vec<Value>>("results", Ok(results)).unwrap();
    let (_, _, library) = TABLES[4];
    let (_, postgres, _) = TABLES[4];
    let mut archived = rows(state, postgres, library).await;
    for row in &mut archived {
        // The filename names the series, and the hash covers its name.
        (row[0], row[1]) = (json!("Engine duel"), json!("hash"));
    }
    archived.sort_by_key(|row| row.to_string());
    t.step::<Vec<Value>>("archived matches", Ok(archived))
        .unwrap();
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[ignore = "requires native GNUbg in GNUBG_BIN"]
async fn duels_with_gnubg_match_postgres(pool: PgPool) {
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or("gnubg".into());
    parity::compare(pool, &gnubg, |state| state, engine_scenario).await;
}
