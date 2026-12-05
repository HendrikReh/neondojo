//! Parity of match analysis: estimates, submissions, the latest job and the
//! comparison runs, the worker's timing, checkpoints and completion, the
//! remaining time and the pages of move analyses, on PostgreSQL and on a
//! library transferred from it.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::{SOURCES, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    api::{MatchAnalysisEngine, MatchAnalysisQuery, MatchAnalysisRequest, MoveAnalysisQuery},
    benchmarks::estimate::EstimateQuery,
    domain_error::DomainError,
    engines::{SageEngine, SageSnapshot},
    facade::BackendFacade,
    jobs::JobStore,
    match_analysis::{AnalyzedGame, Decision},
    model::{MatchAnalysisSummary, MoveSeverity, PlayerAnalysisSummary},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Instant;
use uuid::Uuid;

/// A job the seed adds.
fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xe0 + n)
}

fn by_name(name: &str) -> String {
    format!("(SELECT id FROM matches WHERE filename = '{name}')")
}

const ANALYSED: &str = "analysis-game1.sgf";
/// A match in an unfinished competition, see the browse seed.
const COMPETITION: &str = "WC2014.xg";

/// A NeonGammon installation whose interpreter only has to exist, and the
/// version its verified snapshot reports at 4 plies.
fn sage(dir: &std::path::Path) -> (SageSnapshot, String) {
    let python = dir.join("python");
    std::fs::write(&python, "#!/bin/sh\nexit 1\n").unwrap();
    let installed = SageSnapshot {
        python: python.to_str().unwrap().into(),
        package_version: "3.1.0".into(),
        artifact_fingerprint: "26e7701c27c6c5e0cd3cc864768e27675f0d72149c2ad545ffb0c5293ff705d5"
            .into(),
        threads: 2,
        plies: 2,
        adapter_version: 1,
        one_ply_verified: true,
        rollouts: None,
        cubeless: false,
        native: false,
    };
    let version = SageEngine::new(SageSnapshot {
        plies: 4,
        threads: crate::settings::sage_default_analysis_threads(),
        ..installed.clone()
    })
    .unwrap()
    .saved_version()
    .unwrap()
    .to_owned();
    (installed, version)
}

/// A collection-only copy of a match whose source was removed, see
/// `position_retention`.
const REMOVED: u128 = 0xc0de;

/// Insert `removed-source.bgf`, the collection-only copy `id` of the browse
/// seed's tutorial match, whose source was removed, see `position_retention`.
pub(super) fn removed_source_copy(id: Uuid) -> String {
    format!(
        "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
             position_count, original, sgf, created_at, database_id, display_name,
             played_on, tournament, round, place, result_state, white_score, black_score,
             metadata_version, moves_cataloged, games_cataloged, source_metadata_loaded,
             imported_analysis_loaded, collection_only, source_match_id, source_match_no,
             source_database_id, source_database_name, play_mode, play_assisted,
             play_human_side, source_revision, import_warnings, beaver_enabled,
             max_cube_value)
         SELECT '{id}', 'removed-source.bgf', m.format, 'removed-source', m.white, m.black,
             m.match_length, 0, ''::bytea, '', m.created_at,
             '00000000-0000-0000-0000-000000000002', m.display_name, m.played_on,
             m.tournament, m.round, m.place, m.result_state, m.white_score, m.black_score,
             m.metadata_version, true, true, true, true, true, m.id, m.match_no,
             m.database_id, d.name, m.play_mode, m.play_assisted, m.play_human_side,
             m.source_revision, m.import_warnings, m.beaver_enabled, m.max_cube_value
         FROM matches m JOIN databases d ON d.id = m.database_id
         WHERE m.filename = 'tutorial.bgf'"
    )
}
/// A match the seed takes the game catalog from.
const UNCATALOGED: &str = "tutorial.bgf";

/// Add to the browse seed a NeonGammon installation with a benchmark on
/// this machine; running match jobs whose remaining time is estimated from
/// observed moves, from the benchmark alone, and not at all, one on a stale
/// attempt and one whose lease expired; and finished jobs that the latest
/// job and the comparison runs have to tell apart. Returns the NeonGammon
/// installation at the benchmark's depth and its version.
async fn seed_analysis(pool: &PgPool, dir: &std::path::Path) -> (SageSnapshot, String) {
    let (installed, version) = sage(dir);
    sqlx::query(
        "UPDATE engine_installations SET python_path = $1, snapshot = $2 WHERE engine_id = 'bgsage'",
    )
    .bind(&installed.python)
    .bind(sqlx::types::Json(&installed))
    .execute(pool)
    .await
    .unwrap();
    // An older matching run, the matching run, and newer runs that each
    // differ in one column the estimate has to match. Their rates tell them
    // apart.
    let python = installed.python.as_str();
    for (engine, version, path, plies, rate) in [
        ("bgsage", version.as_str(), python, 4, 1400.0),
        ("bgsage", version.as_str(), python, 4, 1260.0),
        ("bgsage", version.as_str(), "/other/python", 4, 3000.0),
        ("bgsage", "other version", python, 4, 3100.0),
        ("bgsage", version.as_str(), python, 2, 3200.0),
        ("gnubg", version.as_str(), python, 4, 3300.0),
    ] {
        crate::benchmarks::seed_completed_run(pool, engine, version, path, plies, rate).await;
    }
    let held = "now() + interval '1 day'";
    let running = |n: u128, name: &str, plies: i32, attempts: i32| {
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, attempts, lease_token,
                 lease_until, total_games, completed_games, engine_config, created_at)
             VALUES ('{}', {}, 'match', {plies}, 'running', {attempts}, '{}', {held}, 2, 1,
                 'e{n}', timestamptz '2026-03-0{n} 08:00:00+00')",
            job(n),
            by_name(name),
            job(10 + n)
        )
    };
    let timing = |n: u128, timed: i64, measured: f64, benchmark: &str, attempt: i32| {
        format!(
            "INSERT INTO match_analysis_timing (job_id, total_moves, completed_moves, timed_moves,
                 measured_elapsed_ms, benchmark_average_move_ms, lease_token, attempt,
                 active_elapsed_ms, active_started_at)
             VALUES ('{}', 40, 10, {timed}, {measured}, {benchmark}, '{}', {attempt}, 1200,
                 now())",
            job(n),
            job(10 + n)
        )
    };
    let finished = |n: u128, name: &str, status: &str, plies: i32, games: &str, at: &str| {
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 engine_config, created_at)
             VALUES ('{}', {}, 'match', {plies}, '{status}', {games}, 'e{n}',
                 timestamptz '{at}')",
            job(n),
            by_name(name),
        )
    };
    let all_games = |name: &str| {
        let count = format!(
            "(SELECT count(*) FROM match_games WHERE match_uuid = {})",
            by_name(name)
        );
        format!("{count}, {count}")
    };
    // A complete summary for the first game of the browse seed's
    // whole-match analysis.
    let mut game = summary(40);
    game.completed_games = 1;
    sqlx::query("UPDATE match_analysis_games SET summary = $2 WHERE job_id = $1 AND game_no = 1")
        .bind(super::browse_tests::job(1))
        .bind(sqlx::types::Json(&game))
        .execute(pool)
        .await
        .unwrap();
    let game = serde_json::to_string(&game).unwrap();
    let results = "game-results-match.sgf";
    for sql in [
        // On its second attempt.
        running(1, "xg-rollout.xg", 2, 2),
        timing(1, 10, 5000.0, "NULL", 2),
        running(2, "WC2014.gnubg.sgf", 2, 2),
        timing(2, 0, 0.0, "250", 2),
        // Running without timing yet, at the benchmark's depth.
        running(3, "rollout-54.sgf", 4, 1),
        // A second attempt whose timing is still the first one's.
        running(4, "xg-rollout.xg", 2, 2),
        timing(4, 0, 0.0, "NULL", 1),
        // A third attempt whose lease expired before its first game: lease
        // recovery fails it at the first claim.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, attempts, lease_token,
                 lease_until, total_games, completed_games, engine_config, created_at)
             VALUES ('{}', {}, 'match', 2, 'running', 3, '{}', now() - interval '1 hour', 2, 0,
                 'e5', timestamptz '2026-03-05 08:00:00+00')",
            job(5),
            by_name(ANALYSED),
            job(15)
        ),
        timing(5, 0, 0.0, "NULL", 3),
        // The newest whole-match job of the results match is of an earlier
        // source revision.
        finished(
            21,
            results,
            "completed",
            2,
            "3, 3",
            "2026-04-01 08:00:00+00",
        ),
        format!(
            "UPDATE jobs SET source_revision = source_revision + 1 WHERE id = '{}'",
            job(21)
        ),
        // A newer whole-match analysis than the browse seed's whose first
        // game has no summary: a game's runs prefer the one with a summary.
        finished(
            22,
            "WC2014.gnubg.sgf",
            "completed",
            2,
            &all_games("WC2014.gnubg.sgf"),
            "2026-02-05 08:00:00+00",
        ),
        format!(
            "INSERT INTO match_analysis_games (job_id, game_no, summary) VALUES ('{}', 1, NULL)",
            job(22)
        ),
        // Two failed whole-match jobs beside the queued one: the runs show
        // the newest of each status.
        finished(23, results, "failed", 2, "3, 0", "2026-02-01 12:00:00+00"),
        finished(24, results, "failed", 2, "3, 0", "2026-01-31 08:00:00+00"),
        // A completed job that did not complete every game: its game
        // checkpoint is no comparison run.
        finished(
            25,
            "WC2014.gnubg.sgf",
            "completed",
            3,
            "9, 1",
            "2026-02-06 08:00:00+00",
        ),
        format!(
            "INSERT INTO match_analysis_games (job_id, game_no, summary) VALUES ('{}', 1, '{game}')",
            job(25)
        ),
        // The collection-only copy of a match whose source was removed, with
        // the analysis it kept.
        removed_source_copy(Uuid::from_u128(REMOVED)),
        finished(
            26,
            "removed-source.bgf",
            "completed",
            2,
            "1, 1",
            "2026-02-07 08:00:00+00",
        ),
        // A match imported before the game catalog existed.
        format!(
            "DELETE FROM match_games WHERE match_uuid = {}",
            by_name(UNCATALOGED)
        ),
        format!("UPDATE matches SET games_cataloged = false WHERE filename = '{UNCATALOGED}'"),
    ] {
        sqlx::query(&sql)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }
    let installed = SageSnapshot {
        plies: 4,
        threads: crate::settings::sage_default_analysis_threads(),
        ..installed
    };
    (installed, version)
}

/// What the scenario needs to know about the seeded database.
struct Seeded {
    analysed: Uuid,
    competition: Uuid,
    gnubg: Uuid,
    results: Uuid,
    /// The player and dice of each position of the analysed game.
    positions: Vec<(i32, [i32; 2])>,
    position_job: Uuid,
    /// The NeonGammon installation at the benchmark's depth, and its version.
    sage: (SageSnapshot, String),
    /// The second games of the seeded running jobs' matches.
    xg_second: Vec<(i32, [i32; 2])>,
    gnubg_second: Vec<(i32, [i32; 2])>,
    uncataloged: Uuid,
}

/// The player and dice of each position of game `game_no` of `name`.
async fn game_positions(pool: &PgPool, name: &str, game_no: i32) -> Vec<(i32, [i32; 2])> {
    let positions: Vec<(i32, Vec<i32>)> = sqlx::query_as(&format!(
        "SELECT player, dice FROM positions WHERE match_uuid = {} AND game_no = $1
         ORDER BY ordinal",
        by_name(name)
    ))
    .bind(game_no)
    .fetch_all(pool)
    .await
    .unwrap();
    positions
        .into_iter()
        .map(|(player, dice)| (player, [dice[0], dice[1]]))
        .collect()
}

async fn seeded(pool: &PgPool, sage: (SageSnapshot, String)) -> Seeded {
    let id = async |name: &str| -> Uuid {
        sqlx::query_scalar(&format!("SELECT {}", by_name(name)))
            .fetch_one(pool)
            .await
            .unwrap()
    };
    let analysed = id(ANALYSED).await;
    Seeded {
        analysed,
        competition: id(COMPETITION).await,
        gnubg: id("WC2014.gnubg.sgf").await,
        results: id("game-results-match.sgf").await,
        positions: game_positions(pool, ANALYSED, 1).await,
        position_job: super::browse_tests::job(5),
        sage,
        xg_second: game_positions(pool, "xg-rollout.xg", 2).await,
        gnubg_second: game_positions(pool, "WC2014.gnubg.sgf", 2).await,
        uncataloged: id(UNCATALOGED).await,
    }
}

/// The saved-analysis revision of job `id`.
async fn revision(state: &crate::api::AppState, id: Uuid) -> Option<String> {
    match state.library() {
        Some(library) => library
            .read(move |db| -> anyhow::Result<Option<String>> {
                use rusqlite::OptionalExtension;
                Ok(db
                    .query_row(
                        "SELECT revision FROM native_analysis_revisions WHERE job_id = ?1",
                        [crate::sqlite_store::codec::Id(id)],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await
            .unwrap(),
        None => {
            sqlx::query_scalar("SELECT revision FROM native_analysis_revisions WHERE job_id = $1")
                .bind(id)
                .fetch_optional(&state.pool)
                .await
                .unwrap()
        }
    }
}

/// A summary after the first of two games.
fn after_one_game() -> MatchAnalysisSummary {
    let mut done = summary(0);
    done.total_games = 2;
    done.completed_games = 1;
    done
}

/// An internal outcome with its error text, which a [`DomainError`] made
/// from it would hide.
fn outcome<T: Serialize>(result: anyhow::Result<T>) -> Result<Value, DomainError> {
    Ok(match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": format!("{error:#}") }),
    })
}

/// A remaining-time estimate without the instant it was sampled at, and
/// with only whether a checkpoint measured time: the scenario's checkpoint
/// measures the wall clock.
async fn remaining(facade: &BackendFacade, id: Uuid) -> Result<Value, DomainError> {
    let mut sample = serde_json::to_value(facade.job_remaining_time(id).await?).unwrap();
    sample["sampled_at"] = json!("sampled");
    if sample["status"] == "completed" {
        sample["measured_elapsed_ms"] = json!(sample["measured_elapsed_ms"].as_f64() > Some(0.0));
    }
    Ok(sample)
}

/// The analysed game as an engine would return it: a checker decision for
/// every position, with every grade, a forced and an unavailable move whose
/// losses no grade counts, and a cube decision.
fn analysed_game(positions: &[(i32, [i32; 2])]) -> AnalyzedGame {
    analysed_game_no(positions, 1)
}

fn analysed_game_no(positions: &[(i32, [i32; 2])], game_no: i32) -> AnalyzedGame {
    let losses = [0.0, 0.03, 0.06, 0.1, 0.2, 0.5];
    let mut decisions: Vec<Decision> = positions
        .iter()
        .enumerate()
        .map(|(index, &(player, dice))| Decision {
            decision_no: index as i32 + 1,
            checker_no: Some(index as i32 + 1),
            player,
            kind: "checker".into(),
            played: format!("move {index}"),
            best: "8/5 6/5".into(),
            played_equity: Some(0.1 - losses[index % losses.len()]),
            best_equity: Some(0.1),
            equity_loss: match index {
                0 => 0.2,
                1 => 0.5,
                _ => losses[index % losses.len()],
            },
            severity: "none".into(),
            dice: Some(dice),
            evaluation_status: match index {
                0 => "forced",
                1 => "unavailable",
                _ => "evaluated",
            }
            .into(),
            checker_candidates: Vec::new(),
            cube_evaluation: None,
        })
        .collect();
    decisions.push(Decision {
        decision_no: decisions.len() as i32 + 1,
        checker_no: None,
        player: 0,
        kind: "cube".into(),
        played: "No double".into(),
        best: "Double, take".into(),
        played_equity: Some(0.4),
        best_equity: Some(0.52),
        equity_loss: 0.12,
        severity: "none".into(),
        dice: None,
        evaluation_status: "evaluated".into(),
        checker_candidates: Vec::new(),
        cube_evaluation: None,
    });
    AnalyzedGame {
        cube_enabled: true,
        engine: "GNU Backgammon fixture".into(),
        game_no,
        decisions,
        statistics: None,
    }
}

fn summary(moves: usize) -> MatchAnalysisSummary {
    MatchAnalysisSummary {
        engine: "GNU Backgammon fixture".into(),
        plies: 1,
        total_games: 1,
        completed_games: 0,
        total_moves: moves as i32,
        analyzed_moves: 0,
        performance_rating: None,
        players: [
            PlayerAnalysisSummary::default(),
            PlayerAnalysisSummary {
                player: 1,
                ..Default::default()
            },
        ],
    }
}

fn analysis(game_no: Option<i32>, plies: Option<i32>) -> MatchAnalysisRequest {
    MatchAnalysisRequest {
        game_no,
        engine_id: Some(MatchAnalysisEngine::Gnubg),
        plies,
    }
}

#[allow(clippy::too_many_lines)]
async fn scenario(facade: &BackendFacade, t: &mut Transcript, at: &Seeded) {
    let state = facade.state();
    let missing = Uuid::from_u128(0xdead);

    // Estimates.
    for (name, id, query) in [
        ("estimate", at.analysed, EstimateQuery::default()),
        (
            "estimate with NeonGammon",
            at.analysed,
            EstimateQuery {
                plies: Some(4),
                game_no: None,
                engine_id: Some("bgsage".into()),
            },
        ),
        (
            "estimate of a game",
            at.results,
            EstimateQuery {
                plies: Some(4),
                game_no: Some(2),
                engine_id: Some("bgsage".into()),
            },
        ),
        (
            "estimate of a game outside",
            at.analysed,
            EstimateQuery {
                game_no: Some(9),
                ..Default::default()
            },
        ),
        (
            "estimate at an unverified depth",
            at.analysed,
            EstimateQuery {
                plies: Some(5),
                game_no: None,
                engine_id: Some("bgsage".into()),
            },
        ),
        (
            "estimate of a game of an uncataloged match",
            at.uncataloged,
            EstimateQuery {
                game_no: Some(1),
                ..Default::default()
            },
        ),
        (
            "estimate of a game outside an uncataloged match",
            at.uncataloged,
            EstimateQuery {
                game_no: Some(9),
                ..Default::default()
            },
        ),
        (
            "estimate in a competition",
            at.competition,
            EstimateQuery::default(),
        ),
        (
            "estimate of a missing match",
            missing,
            EstimateQuery::default(),
        ),
    ] {
        let _ = t.step(name, facade.estimate_analysis_time(id, query).await);
    }

    // The latest job and the comparison runs before anything runs.
    for (name, id, game_no, engine_id) in [
        ("latest", at.results, None, None),
        ("latest of a game", at.results, Some(1), None),
        (
            "latest of NeonGammon",
            at.results,
            None,
            Some(MatchAnalysisEngine::Bgsage),
        ),
        ("latest of a game outside", at.results, Some(9), None),
        ("latest in a competition", at.competition, None, None),
        ("latest of a missing match", missing, None, None),
    ] {
        let _ = t.step(
            name,
            facade
                .latest_match_analysis(id, MatchAnalysisQuery { game_no, engine_id })
                .await,
        );
    }
    for (name, id, game_no) in [
        ("runs", at.results, None),
        ("runs of a game", at.results, Some(1)),
        ("runs of a whole-match checkpoint", at.gnubg, Some(1)),
        ("runs of the whole-match analyses", at.gnubg, None),
        ("runs of a removed source", Uuid::from_u128(REMOVED), None),
        ("runs of a game outside", at.results, Some(9)),
        ("runs in a competition", at.competition, None),
        ("runs of a missing match", missing, None),
    ] {
        let _ = t.step(name, facade.list_match_analysis_jobs(id, game_no).await);
    }

    // Remaining time of every kind of job.
    for (name, id) in [
        ("remaining observed", job(1)),
        ("remaining from the benchmark", job(2)),
        ("remaining without timing", job(3)),
        ("remaining of a stale attempt", job(4)),
        ("remaining after the lease expired", job(5)),
        ("remaining of a queued job", super::browse_tests::job(4)),
        ("remaining of a finished job", super::browse_tests::job(3)),
        ("remaining of a rated analysis", super::browse_tests::job(1)),
        ("remaining of a position job", at.position_job),
        ("remaining of a missing job", missing),
    ] {
        let _ = t.step(name, remaining(facade, id).await);
    }

    // Timing writes of the seeded running jobs, each fenced by its lease and
    // attempt.
    let store = JobStore::of(state);
    let engine: crate::engines::AnalysisEngine =
        crate::engine::Engine::new(MISSING_GNUBG.into()).into();
    let seeded_job = async |n: u128| facade.get_job(job(n)).await.unwrap();
    let expired = seeded_job(5).await;
    t.step(
        "start a game after the lease expired",
        outcome(crate::analysis_timing::start_game(store, &expired, job(15)).await),
    )
    .unwrap();
    t.step(
        "sample after the lease expired",
        outcome(crate::analysis_timing::sample_game(store, &expired, job(15), 900.0).await),
    )
    .unwrap();
    t.step(
        "checkpoint after the lease expired",
        outcome(
            crate::match_jobs::checkpoint(
                store,
                &expired,
                job(15),
                &analysed_game(&at.positions),
                &mut summary(at.positions.len()),
                None,
            )
            .await,
        ),
    )
    .unwrap();
    let stale = seeded_job(4).await;
    t.step(
        "start a game of a stale attempt",
        outcome(crate::analysis_timing::start_game(store, &stale, job(14)).await),
    )
    .unwrap();
    let untimed = seeded_job(3).await;
    t.step(
        "start a game without timing",
        outcome(crate::analysis_timing::start_game(store, &untimed, job(13)).await),
    )
    .unwrap();
    let sage =
        crate::engines::AnalysisEngine::OpenSage(SageEngine::new(at.sage.0.clone()).unwrap());
    t.step(
        "initialize with a benchmark",
        outcome(
            crate::analysis_timing::initialize(store, &untimed, job(13), &sage, &at.sage.1, 40, 5)
                .await,
        ),
    )
    .unwrap();
    t.step(
        "sample before the game starts",
        outcome(crate::analysis_timing::sample_game(store, &untimed, job(13), 700.0).await),
    )
    .unwrap();
    t.step(
        "remaining before the game starts",
        remaining(facade, job(3)).await,
    )
    .unwrap();
    let resumed = seeded_job(1).await;
    t.step(
        "initialize a resumed attempt",
        outcome(
            crate::analysis_timing::initialize(
                store,
                &resumed,
                job(11),
                &engine,
                "GNU Backgammon fixture",
                40,
                10,
            )
            .await,
        ),
    )
    .unwrap();
    let touched = seeded_job(1).await;
    t.step(
        "touched by the timing",
        Ok::<_, DomainError>(touched.updated_at > resumed.updated_at),
    )
    .unwrap();
    t.step(
        "remaining after re-initializing",
        remaining(facade, job(1)).await,
    )
    .unwrap();

    // Checkpoints of the seeded jobs' second games: timed on top of the
    // time measured before, and untimed.
    t.step(
        "start the next game",
        outcome(crate::analysis_timing::start_game(store, &resumed, job(11)).await),
    )
    .unwrap();
    t.step(
        "checkpoint a timed game",
        outcome(
            crate::match_jobs::checkpoint(
                store,
                &resumed,
                job(11),
                &analysed_game_no(&at.xg_second, 2),
                &mut after_one_game(),
                Some(Instant::now()),
            )
            .await,
        ),
    )
    .unwrap();
    let untimed_game = seeded_job(2).await;
    let before = revision(state, job(2)).await;
    t.step(
        "checkpoint an untimed game",
        outcome(
            crate::match_jobs::checkpoint(
                store,
                &untimed_game,
                job(12),
                &analysed_game_no(&at.gnubg_second, 2),
                &mut after_one_game(),
                None,
            )
            .await,
        ),
    )
    .unwrap();
    t.step(
        "checkpoint renews the revision",
        Ok::<_, DomainError>(revision(state, job(2)).await != before),
    )
    .unwrap();

    // The browse seed's queued whole-match job runs first.
    t.step(
        "run the queued job",
        outcome(crate::jobs::run_one(state).await),
    )
    .unwrap();

    // Submissions, deduplication and refusals.
    let game = t
        .step(
            "submit a game",
            facade
                .create_match_analysis(at.analysed, analysis(Some(1), Some(1)))
                .await,
        )
        .unwrap();
    let again = t
        .step(
            "submit it again",
            facade
                .create_match_analysis(at.analysed, analysis(Some(1), Some(1)))
                .await,
        )
        .unwrap();
    assert_eq!(again.id, game.id);
    let whole = t
        .step(
            "submit the whole match",
            facade
                .create_match_analysis(at.analysed, analysis(None, Some(2)))
                .await,
        )
        .unwrap();
    for (name, id, request) in [
        (
            "submit a game outside",
            at.analysed,
            analysis(Some(9), None),
        ),
        (
            "submit an unverified depth",
            at.analysed,
            analysis(None, Some(6)),
        ),
        (
            "submit in a competition",
            at.competition,
            analysis(None, None),
        ),
        ("submit for a missing match", missing, analysis(None, None)),
        (
            "submit for a removed source",
            Uuid::from_u128(REMOVED),
            analysis(None, None),
        ),
    ] {
        t.step(name, facade.create_match_analysis(id, request).await)
            .unwrap_err();
    }
    t.step(
        "latest after submitting",
        facade
            .latest_match_analysis(
                at.analysed,
                MatchAnalysisQuery {
                    game_no: Some(1),
                    engine_id: Some(MatchAnalysisEngine::Gnubg),
                },
            )
            .await,
    )
    .unwrap();

    // A worker claims the game and checkpoints it.
    let (claimed, token) = crate::jobs::claim_for_test(state)
        .await
        .unwrap()
        .expect("a queued job");
    t.step("claim", Ok::<_, DomainError>(&claimed)).unwrap();
    assert_eq!(claimed.id, game.id);
    let checker_moves = at.positions.len();
    let stranger = Uuid::from_u128(1);
    t.step(
        "initialize for another lease",
        outcome(
            crate::analysis_timing::initialize(
                store,
                &claimed,
                stranger,
                &engine,
                "GNU Backgammon fixture",
                checker_moves as i32,
                0,
            )
            .await,
        ),
    )
    .unwrap();
    t.step(
        "initialize the timing",
        outcome(
            crate::analysis_timing::initialize(
                store,
                &claimed,
                token,
                &engine,
                "GNU Backgammon fixture",
                checker_moves as i32,
                0,
            )
            .await,
        ),
    )
    .unwrap();
    t.step(
        "start the game",
        outcome(crate::analysis_timing::start_game(store, &claimed, token).await),
    )
    .unwrap();
    t.step(
        "start the game for another lease",
        outcome(crate::analysis_timing::start_game(store, &claimed, stranger).await),
    )
    .unwrap();
    t.step(
        "sample the game",
        outcome(crate::analysis_timing::sample_game(store, &claimed, token, 1234.0).await),
    )
    .unwrap();
    t.step(
        "sample a shorter time",
        outcome(crate::analysis_timing::sample_game(store, &claimed, token, 1000.0).await),
    )
    .unwrap();
    t.step(
        "sample for another lease",
        outcome(crate::analysis_timing::sample_game(store, &claimed, stranger, 1500.0).await),
    )
    .unwrap();
    t.step("remaining while running", remaining(facade, game.id).await)
        .unwrap();
    let analysed = analysed_game(&at.positions);
    let mut progress = summary(checker_moves);
    t.step(
        "checkpoint for another lease",
        outcome(
            crate::match_jobs::checkpoint(
                store,
                &claimed,
                stranger,
                &analysed,
                &mut progress.clone(),
                None,
            )
            .await,
        ),
    )
    .unwrap();
    t.step(
        "checkpoint",
        outcome(
            crate::match_jobs::checkpoint(
                store,
                &claimed,
                token,
                &analysed,
                &mut progress,
                Some(Instant::now()),
            )
            .await,
        ),
    )
    .unwrap();
    t.step(
        "checkpoint again",
        outcome(
            crate::match_jobs::checkpoint(store, &claimed, token, &analysed, &mut progress, None)
                .await,
        ),
    )
    .unwrap();
    t.step(
        "release",
        outcome(crate::jobs::release_leases_in(state, vec![(claimed.id, token)]).await),
    )
    .unwrap();

    // The checkpointed game completes without an engine; the whole match
    // needs one.
    for round in 1..=2 {
        t.step(
            &format!("run {round}"),
            outcome(crate::jobs::run_one(state).await),
        )
        .unwrap();
    }

    // Reads after the work.
    t.step("game job", facade.get_job(game.id).await).unwrap();
    t.step("whole-match job", facade.get_job(whole.id).await)
        .unwrap();
    t.step("remaining when done", remaining(facade, game.id).await)
        .unwrap();

    // Resubmissions after the work: a submission returns the active job of
    // its own scope, never a finished one or one of another scope.
    let rewhole = t
        .step(
            "resubmit the whole match",
            facade
                .create_match_analysis(at.analysed, analysis(None, Some(1)))
                .await,
        )
        .unwrap();
    let regame = t
        .step(
            "resubmit the game",
            facade
                .create_match_analysis(at.analysed, analysis(Some(1), Some(1)))
                .await,
        )
        .unwrap();
    let again = t
        .step(
            "resubmit the game again",
            facade
                .create_match_analysis(at.analysed, analysis(Some(1), Some(1)))
                .await,
        )
        .unwrap();
    assert_ne!(regame.id, game.id);
    assert_ne!(regame.id, rewhole.id);
    assert_eq!(again.id, regame.id);
    t.step(
        "latest after the work",
        facade
            .latest_match_analysis(
                at.analysed,
                MatchAnalysisQuery {
                    game_no: None,
                    engine_id: None,
                },
            )
            .await,
    )
    .unwrap();
    // A game of a longer match: its job times only that game's moves.
    t.step(
        "submit a game of a longer match",
        facade
            .create_match_analysis(at.results, analysis(Some(2), Some(1)))
            .await,
    )
    .unwrap();
    for name in [
        "run the resubmitted match",
        "run the resubmitted game",
        "run the game of a longer match",
    ] {
        t.step(name, outcome(crate::jobs::run_one(state).await))
            .unwrap();
    }
    for (name, game_no) in [("runs after", None), ("runs of the game after", Some(1))] {
        t.step(
            name,
            facade.list_match_analysis_jobs(at.analysed, game_no).await,
        )
        .unwrap();
    }
    let first = t
        .step(
            "moves",
            facade
                .move_analyses(
                    game.id,
                    MoveAnalysisQuery {
                        limit: Some(3),
                        ..Default::default()
                    },
                )
                .await,
        )
        .unwrap();
    let cursor = first.next_cursor.expect("a second page");
    let forced = first.items[0].id;
    for (name, query) in [
        (
            "next moves",
            MoveAnalysisQuery {
                after: Some(cursor),
                limit: Some(3),
                ..Default::default()
            },
        ),
        (
            "errors",
            MoveAnalysisQuery {
                errors_only: true,
                ..Default::default()
            },
        ),
        (
            "moves of a player",
            MoveAnalysisQuery {
                player: Some(1),
                ..Default::default()
            },
        ),
        (
            "cube decisions",
            MoveAnalysisQuery {
                kind: Some("cube".into()),
                ..Default::default()
            },
        ),
        (
            "blunders",
            MoveAnalysisQuery {
                severity: Some(MoveSeverity::Blunder),
                ..Default::default()
            },
        ),
        (
            "moves of the game",
            MoveAnalysisQuery {
                game_no: Some(1),
                ..Default::default()
            },
        ),
        (
            "moves of another game",
            MoveAnalysisQuery {
                game_no: Some(2),
                ..Default::default()
            },
        ),
        (
            "unknown cursor",
            MoveAnalysisQuery {
                after: Some(i64::from(i32::MAX)),
                ..Default::default()
            },
        ),
        (
            "cursor outside the filters",
            MoveAnalysisQuery {
                after: Some(cursor),
                kind: Some("cube".into()),
                ..Default::default()
            },
        ),
        (
            "invalid kind",
            MoveAnalysisQuery {
                kind: Some("resign".into()),
                ..Default::default()
            },
        ),
        (
            "negative cursor",
            MoveAnalysisQuery {
                after: Some(-1),
                ..Default::default()
            },
        ),
        (
            "cursor at a forced move among errors",
            MoveAnalysisQuery {
                after: Some(forced),
                errors_only: true,
                ..Default::default()
            },
        ),
    ] {
        let _ = t.step(name, facade.move_analyses(game.id, query).await);
    }
    t.step(
        "moves of the first game of a later checkpoint",
        facade
            .move_analyses(
                job(2),
                MoveAnalysisQuery {
                    game_no: Some(1),
                    ..Default::default()
                },
            )
            .await,
    )
    .unwrap();
    t.step(
        "moves of a position job",
        facade
            .move_analyses(at.position_job, MoveAnalysisQuery::default())
            .await,
    )
    .unwrap_err();
    t.step(
        "moves of a missing job",
        facade
            .move_analyses(missing, MoveAnalysisQuery::default())
            .await,
    )
    .unwrap_err();

    // Last: PostgreSQL inserts the decisions before the timing check rolls
    // them back, and a rolled-back insert still uses up decision ids there.
    let stale = facade.get_job(job(4)).await.unwrap();
    t.step(
        "checkpoint a stale attempt",
        outcome(
            crate::match_jobs::checkpoint(
                store,
                &stale,
                job(14),
                &analysed_game_no(&at.xg_second, 2),
                &mut after_one_game(),
                Some(Instant::now()),
            )
            .await,
        ),
    )
    .unwrap();
}

/// Jobs, events, timings, saved decisions, game checkpoints and revisions of
/// match analyses, in an order both stores share.
const TABLES: [(&str, &str, &str); 6] = [
    (
        "jobs",
        "SELECT json_build_array(id::text, game_no, plies, status, progress, error, attempts,
             lease_token IS NOT NULL, total_games, completed_games, engine_config, source_revision,
             result)::text
         FROM jobs WHERE kind = 'match' ORDER BY created_at, id",
        "SELECT json_array(nd_uuid(id), game_no, plies, status, progress, error, attempts,
             json(iif(lease_token IS NOT NULL, 'true', 'false')), total_games, completed_games,
             engine_config, source_revision, json(result))
         FROM jobs WHERE kind = 'match' ORDER BY created_at, id",
    ),
    (
        "job events",
        "SELECT json_build_array(j.id::text, e.event, e.data)::text
         FROM job_events e JOIN jobs j ON j.id = e.job_id WHERE j.kind = 'match'
         ORDER BY j.created_at, j.id, e.id",
        "SELECT json_array(nd_uuid(j.id), e.event, json(e.data))
         FROM job_events e JOIN jobs j ON j.id = e.job_id WHERE j.kind = 'match'
         ORDER BY j.created_at, j.id, e.id",
    ),
    (
        "timings",
        "SELECT json_build_array(job_id::text, total_moves, completed_moves, timed_moves,
             measured_elapsed_ms > 0, benchmark_id IS NULL, round(benchmark_average_move_ms)::int8,
             t.lease_token::text, attempt, round(active_elapsed_ms)::int8, active_started_at IS NULL,
             measured_elapsed_ms >= 5000)::text
         FROM match_analysis_timing t JOIN jobs j ON j.id = t.job_id ORDER BY j.created_at, j.id",
        "SELECT json_array(nd_uuid(job_id), total_moves, completed_moves, timed_moves,
             json(iif(measured_elapsed_ms > 0, 'true', 'false')),
             json(iif(benchmark_id IS NULL, 'true', 'false')),
             CAST(round(benchmark_average_move_ms) AS INTEGER),
             nd_uuid(t.lease_token), attempt, CAST(round(active_elapsed_ms) AS INTEGER),
             json(iif(active_started_at IS NULL, 'true', 'false')),
             json(iif(measured_elapsed_ms >= 5000, 'true', 'false')))
         FROM match_analysis_timing t JOIN jobs j ON j.id = t.job_id ORDER BY j.created_at, j.id",
    ),
    (
        "move analyses",
        "SELECT json_build_array(id, job_id::text, position_uuid::text, game_no, decision_no,
             player, kind, round(equity_loss * 1000)::int8, data)::text
         FROM move_analyses ORDER BY id",
        "SELECT json_array(id, nd_uuid(job_id), nd_uuid(position_uuid), game_no, decision_no,
             player, kind, CAST(round(equity_loss * 1000) AS INTEGER), json(data))
         FROM move_analyses ORDER BY id",
    ),
    (
        "game checkpoints",
        "SELECT json_build_array(c.job_id::text, c.game_no, c.summary)::text
         FROM match_analysis_games c JOIN jobs j ON j.id = c.job_id
         ORDER BY j.created_at, j.id, c.game_no",
        "SELECT json_array(nd_uuid(c.job_id), c.game_no, json(c.summary))
         FROM match_analysis_games c JOIN jobs j ON j.id = c.job_id
         ORDER BY j.created_at, j.id, c.game_no",
    ),
    (
        "native revisions",
        "SELECT json_build_array(r.job_id::text)::text
         FROM native_analysis_revisions r JOIN jobs j ON j.id = r.job_id ORDER BY j.created_at, j.id",
        "SELECT json_array(nd_uuid(r.job_id))
         FROM native_analysis_revisions r JOIN jobs j ON j.id = r.job_id ORDER BY j.created_at, j.id",
    ),
];

/// Run the scenario on PostgreSQL and on a library transferred from it,
/// with `gnubg` as the engine, and require the same answers and tables.
async fn compare(pool: PgPool, gnubg: &str) -> (parity::OnLibrary, Transcript) {
    assert_eq!(SOURCES.len(), 8);
    let dir = std::env::temp_dir().join(format!("neondojo-match-analysis-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    seed(&pool).await;
    let sage = seed_analysis(&pool, &dir).await;
    let at = seeded(&pool, sage).await;
    let library = parity::OnLibrary::transferred(&pool, gnubg, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(gnubg.into()),
    ));
    // The library's runtime saved its settings when it opened; the app does
    // the same on PostgreSQL before an estimate reads them.
    crate::settings::load(postgres.state()).await.unwrap();
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, &at)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, &at)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap();
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    parity::require_same(&found, &expected);
    covered(&found, &at);
    std::fs::remove_dir_all(&dir).ok();
    (library, found)
}

fn step(found: &Transcript, name: &str) -> Value {
    found
        .steps()
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("no step {name}"))["answer"]
        .clone()
}

/// The scenario reached the cases it is there for.
fn covered(found: &Transcript, at: &Seeded) {
    let ok = |name: &str| step(found, name)["ok"].clone();
    assert!(
        ok("estimate with NeonGammon")["estimated_ms"].is_number(),
        "{}",
        ok("estimate with NeonGammon")
    );
    // Without GNU Backgammon the engine is unavailable; with it, no
    // benchmark matches.
    assert!(
        ok("estimate")["unavailable_reason"].is_string(),
        "{}",
        ok("estimate")
    );
    assert_eq!(ok("remaining observed")["basis"], "observed");
    assert_eq!(ok("remaining from the benchmark")["basis"], "benchmark");
    assert_eq!(ok("remaining without timing")["state"], "unavailable");
    assert_eq!(
        ok("remaining while running")["current_game_elapsed_ms"],
        1234.0
    );
    assert!(
        ok("runs of a whole-match checkpoint")
            .as_array()
            .unwrap()
            .iter()
            .any(|run| run["game_summary"].is_object()),
        "a whole-match run carries the game's checkpoint"
    );
    assert_eq!(
        ok("start the game for another lease")["error"],
        "Job lease was lost"
    );
    assert_eq!(ok("sample for another lease")["ok"], false);
    assert_eq!(
        ok("initialize for another lease")["error"],
        "Job lease was lost"
    );
    assert_eq!(
        ok("start a game after the lease expired")["error"],
        "Job lease was lost"
    );
    assert_eq!(ok("sample after the lease expired")["ok"], false);
    assert_eq!(
        ok("checkpoint after the lease expired")["error"],
        "Job lease was lost"
    );
    for unowned in [
        "start a game of a stale attempt",
        "start a game without timing",
    ] {
        assert_eq!(
            ok(unowned)["error"],
            "Job timing ownership was lost",
            "{unowned}"
        );
    }
    assert_eq!(ok("sample before the game starts")["ok"], true);
    assert_eq!(ok("touched by the timing"), true);
    assert_eq!(
        ok("remaining after re-initializing")["current_game_elapsed_ms"],
        0.0,
        "a new attempt starts without an active game"
    );
    assert_eq!(
        ok("checkpoint a timed game")["ok"],
        json!(null),
        "{}",
        ok("checkpoint a timed game")
    );
    assert_eq!(
        ok("checkpoint an untimed game")["ok"],
        json!(null),
        "{}",
        ok("checkpoint an untimed game")
    );
    assert_eq!(
        ok("checkpoint a stale attempt")["error"],
        "Job timing ownership was lost"
    );
    assert_eq!(ok("checkpoint renews the revision"), true);
    assert_eq!(
        ok("moves of the first game of a later checkpoint")["items"],
        json!([])
    );
    assert!(ok("remaining of a rated analysis")["completed_moves"].as_i64() > Some(0));
    assert!(ok("estimate of a game of an uncataloged match").is_object());
    for inactive in [
        "remaining of a stale attempt",
        "remaining after the lease expired",
    ] {
        assert_eq!(ok(inactive)["current_game_elapsed_ms"], 0.0, "{inactive}");
    }
    assert_eq!(ok("runs of a removed source"), json!([]));
    assert!(
        ok("runs of the whole-match analyses")
            .as_array()
            .unwrap()
            .len()
            > 1
    );
    assert_eq!(
        ok("checkpoint for another lease")["error"],
        "Job lease was lost"
    );
    assert_eq!(
        ok("checkpoint again")["error"],
        "Unexpected analyzed game order"
    );
    assert_eq!(ok("game job")["status"], "completed", "{}", ok("game job"));
    assert_eq!(ok("game job")["completed_games"], 1);
    let page = |name: &str| ok(name)["items"].as_array().unwrap().len();
    assert_eq!(page("moves"), 3);
    assert_eq!(page("moves of the game"), at.positions.len() + 1);
    assert!(page("errors") > 0 && page("errors") < at.positions.len());
    assert_eq!(page("cube decisions"), 1);
    assert!(page("blunders") > 0);
    for refused in [
        "estimate of a game outside",
        "estimate in a competition",
        "estimate of a game outside an uncataloged match",
        "cursor at a forced move among errors",
        "latest in a competition",
        "runs of a game outside",
        "moves of another game",
        "unknown cursor",
        "cursor outside the filters",
        "invalid kind",
    ] {
        assert!(
            step(found, refused)["error"].is_string(),
            "{refused} is refused: {}",
            step(found, refused)
        );
    }
    let timings = ok("timings");
    let game = timings
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[0] == ok("game job")["id"])
        .expect("the game's timing");
    assert_eq!(game[3], at.positions.len(), "timed moves");
    assert_eq!(game[4], true, "measured time");
    let row = |n: u128| {
        timings
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row[0] == job(n).to_string())
            .unwrap_or_else(|| panic!("the timing of job {n}"))
            .clone()
    };
    assert_eq!(row(1)[11], true, "time added to what was measured");
    assert_eq!(row(1)[10], true, "no game is active after a checkpoint");
    assert_eq!(row(1)[8], 1, "a checkpoint resets the attempt");
    assert_eq!(row(2)[8], 1, "an untimed checkpoint resets the attempt");
    let benchmarked = timings
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row[0] == job(3).to_string())
        .expect("the timing initialized with a benchmark");
    assert_eq!(benchmarked[2], 5, "completed moves");
    assert_eq!(benchmarked[5], false, "a benchmark");
    assert_eq!(benchmarked[6], 1260, "the benchmark's rate");
}

#[sqlx::test]
async fn match_analysis_matches_postgres(pool: PgPool) {
    let (library, _) = compare(pool, MISSING_GNUBG).await;
    library.close().await;
}

/// [`match_analysis_matches_postgres`] with a real GNU Backgammon, so the
/// whole-match jobs complete with their analyses. Opt-in: `GNUBG_BIN=<gnubg>
/// cargo test -p neondojo --lib library::match_analysis_tests -- --ignored`
#[sqlx::test]
#[ignore = "needs GNU Backgammon in GNUBG_BIN or on the path"]
async fn match_analysis_with_gnubg_matches_postgres(pool: PgPool) {
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into());
    let (library, found) = compare(pool, &gnubg).await;
    let ok = |name: &str| step(&found, name)["ok"].clone();
    assert_eq!(
        ok("whole-match job")["status"],
        "completed",
        "{}",
        ok("whole-match job")
    );
    library.close().await;
}
