//! Parity of the analysis job queue: position jobs submitted, read, watched,
//! cancelled, claimed, released and run, and leases recovered, on
//! PostgreSQL and on a library transferred from it.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::{SOURCES, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    api::{JobRequest, MatchAnalysisEngine, PositionJobKind},
    domain_error::DomainError,
    facade::BackendFacade,
};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::time::Duration;
use uuid::Uuid;

/// A job the seed adds.
fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xd0 + n)
}

/// The position at `offset` in the analysed SGF match, as SQL.
fn position(offset: u32) -> String {
    format!(
        "(SELECT id FROM positions WHERE match_uuid =
             (SELECT id FROM matches WHERE filename = 'analysis-game1.sgf')
         ORDER BY ordinal OFFSET {offset} LIMIT 1)"
    )
}

const MATCH: &str = "(SELECT id FROM matches WHERE filename = 'analysis-game1.sgf')";
/// A match in an unfinished competition, see the browse seed.
const COMPETITION: &str = "(SELECT id FROM matches WHERE filename = 'WC2014.xg')";
const SAGE: &str =
    r#"'{"engine_id": "neongammon", "gnubg_path": "gnubg", "engine_version": null}'"#;

/// Add jobs in every state the queue handles to the browse seed. Running
/// jobs whose lease expired are recovered by the first claim: with fewer
/// than three attempts they are queued again, with three they fail. Every
/// queued job a worker could claim on PostgreSQL is one a library runs.
async fn seed_jobs(pool: &PgPool) {
    let expired = "now() - interval '1 minute'";
    let held = "now() + interval '1 day'";
    let gnubg_snap =
        r#"'{"engine_id":"gnubg","gnubg_path":"/missing/gnubg","engine_version":null}'::jsonb"#;
    let rollout = |n: u128, result: &str, minute: u32| {
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, progress, attempts,
                 lease_token, lease_until, engine_config, engine_snapshot, result, created_at)
             VALUES ('{}', {MATCH}, 'rollout', 1, 'running', 12, 3, gen_random_uuid(), {expired},
                 'rollout {n}', {gnubg_snap}, '{result}', timestamptz '2026-03-01 07:{minute:02}:00+00')",
            job(n)
        )
    };
    for sql in [
        // The browse seed's queued whole-match job would be claimed on
        // PostgreSQL only.
        format!(
            "UPDATE jobs SET status = 'failed' WHERE id = '{}'",
            super::browse_tests::job(4)
        ),
        // Jobs remember the revision of the source they analyse.
        format!("UPDATE matches SET source_revision = 2 WHERE id = {MATCH}"),
        // Expired after one attempt, with a progress event.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, progress, attempts,
                 lease_token, lease_until, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {}, 'analysis', 2, 'running', 40, 1, gen_random_uuid(), {expired},
                 'j1', {gnubg_snap}, timestamptz '2026-03-01 08:00:00+00')",
            job(1),
            position(1)
        ),
        // Expired after three attempts, with progress events.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, progress, attempts,
                 lease_token, lease_until, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {}, 'dice', 2, 'running', 60, 3, gen_random_uuid(), {expired},
                 'j2', {gnubg_snap}, timestamptz '2026-03-01 08:01:00+00')",
            job(2),
            position(2)
        ),
        format!(
            "INSERT INTO job_events (job_id, event, data)
             SELECT id, e.event, e.data::jsonb FROM jobs, (VALUES
                 ('running', '{{\"status\": \"running\", \"progress\": 0, \"attempt\": 1}}'),
                 ('progress', '{{\"status\": \"running\", \"progress\": 40}}'),
                 ('progress', '{{\"status\": \"running\", \"progress\": 60}}')) e(event, data)
             WHERE id IN ('{}', '{}')",
            job(1),
            job(2)
        ),
        // Expired rollouts: a checker rollout with one line, a cube rollout
        // with three, and a checker rollout without lines.
        rollout(3, r#"{"subject": "checker", "lines": [{}]}"#, 1),
        rollout(4, r#"{"subject": "cube", "lines": [{}, {}, {}]}"#, 2),
        rollout(5, r#"{"subject": "checker"}"#, 3),
        // An expired whole-match job with its timing and a saved revision.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, progress, attempts,
                 lease_token, lease_until, total_games, completed_games, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {MATCH}, 'match', 1, 'running', 30, 3, '{}', {expired}, 1, 0, 'm6',
                 {gnubg_snap}, timestamptz '2026-03-01 07:04:00+00')",
            job(6),
            job(60)
        ),
        format!(
            "INSERT INTO match_analysis_timing (job_id, total_moves, completed_moves, lease_token,
                 attempt, active_elapsed_ms, active_started_at)
             VALUES ('{}', 40, 12, '{}', 3, 2500, now() - interval '5 minutes')",
            job(6),
            job(60)
        ),
        format!(
            "INSERT INTO native_analysis_revisions (job_id, revision) VALUES ('{}', 'seeded')",
            job(6)
        ),
        // A running analysis whose lease still holds, and a NeonGammon one.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, progress, attempts,
                 lease_token, lease_until, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {}, 'analysis', 3, 'running', 0, 1, gen_random_uuid(), {held},
                 'j7', {gnubg_snap}, timestamptz '2026-03-01 08:02:00+00')",
            job(7),
            position(3)
        ),
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, progress, attempts,
                 lease_token, lease_until, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {}, 'analysis', 2, 'running', 0, 1, gen_random_uuid(), {held}, 's8',
                 {SAGE}, timestamptz '2026-03-01 08:03:00+00')",
            job(8),
            position(4)
        ),
        // Queued: a NeonGammon analysis and a legacy GNU Backgammon analysis.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, engine_config,
                 engine_snapshot, created_at)
             VALUES ('{}', {}, 'analysis', 3, 'queued', 's9', {SAGE},
                 timestamptz '2026-03-02 08:00:00+00')",
            job(9),
            position(5)
        ),
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {}, 'analysis', 1, 'queued', 'j10', {gnubg_snap}, timestamptz '2026-03-03 08:00:00+00')",
            job(10),
            position(6)
        ),
        // A finished analysis of a position in an unfinished competition.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, progress, engine_config, engine_snapshot, result, created_at)
             SELECT '{}', id, 'analysis', 1, 'completed', 100, 'j11', {gnubg_snap}, '{{\"candidates\": []}}',
                 timestamptz '2026-03-04 08:00:00+00'
             FROM positions WHERE match_uuid = {COMPETITION} ORDER BY ordinal LIMIT 1",
            job(11)
        ),
    ] {
        sqlx::query(&sql)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }
}

/// The ids of the positions the scenario submits jobs for.
struct Positions {
    first: Uuid,
    second: Uuid,
    competition: Uuid,
}

async fn positions(pool: &PgPool) -> Positions {
    let id = async |sql: String| -> Uuid {
        sqlx::query_scalar(&format!("SELECT {sql}"))
            .fetch_one(pool)
            .await
            .unwrap()
    };
    Positions {
        first: id(position(0)).await,
        second: id(position(7)).await,
        competition: id(format!(
            "(SELECT id FROM positions WHERE match_uuid = {COMPETITION} ORDER BY ordinal LIMIT 1)"
        ))
        .await,
    }
}

/// An internal outcome with its error text, which a [`DomainError`] made
/// from it would hide.
fn outcome<T: Serialize>(result: anyhow::Result<T>) -> Result<Value, DomainError> {
    Ok(match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": format!("{error:#}") }),
    })
}

/// The events a watcher of job `id` receives after event `after`, until the
/// stream ends or waits for more.
async fn watched(facade: &BackendFacade, id: Uuid, after: i64) -> Result<Value, DomainError> {
    let mut stream = facade.watch_job_events(id, after).await?;
    let mut seen = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_millis(300), stream.next()).await {
            Ok(Some(event)) => seen.push(json!([event.event, event.data])),
            Ok(None) => {
                seen.push(json!("end"));
                break;
            }
            Err(_) => {
                seen.push(json!("waiting"));
                break;
            }
        }
    }
    Ok(json!(seen))
}

/// [`BackendFacade::job_status_batch`] with the jobs in the order they were
/// created: both stores list them by id, and new jobs get random ids.
async fn batch(
    facade: &BackendFacade,
    ids: Vec<Uuid>,
) -> Result<crate::api::JobStatusBatch, DomainError> {
    let mut batch = facade.job_status_batch(ids).await?;
    batch.jobs.sort_by_key(|job| (job.created_at, job.id));
    Ok(batch)
}

fn request(position_id: Uuid, kind: PositionJobKind, plies: Option<i32>) -> JobRequest {
    JobRequest {
        position_id,
        kind,
        engine_id: Some(MatchAnalysisEngine::Gnubg),
        plies,
    }
}

async fn jobs(facade: &BackendFacade, t: &mut Transcript, at: &Positions) {
    let state = facade.state();
    let missing = Uuid::from_u128(0xdead);

    // Reads before anything moves.
    t.step("running job", facade.get_job(job(7)).await).unwrap();
    t.step("job in a competition", facade.get_job(job(11)).await)
        .unwrap_err();
    t.step("missing job", facade.get_job(missing).await)
        .unwrap_err();
    t.step("position", facade.get_position(at.first).await)
        .unwrap();
    t.step(
        "position in a competition",
        facade.get_position(at.competition).await,
    )
    .unwrap_err();
    t.step("missing position", facade.get_position(missing).await)
        .unwrap_err();
    t.step(
        "status batch before",
        batch(facade, vec![job(1), job(7), job(11), missing]).await,
    )
    .unwrap();
    t.step(
        "too many ids",
        facade.job_status_batch(vec![missing; 101]).await,
    )
    .unwrap_err();

    // Submissions, deduplication and refusals.
    let analysis = t
        .step(
            "submit an analysis",
            facade
                .create_position_job(request(at.first, PositionJobKind::Analysis, Some(2)))
                .await,
        )
        .unwrap();
    let again = t
        .step(
            "submit the same analysis",
            facade
                .create_position_job(request(at.first, PositionJobKind::Analysis, Some(2)))
                .await,
        )
        .unwrap();
    assert_eq!(again.id, analysis.id);
    let dice = t
        .step(
            "submit dice",
            facade
                .create_position_job(request(at.first, PositionJobKind::Dice, Some(1)))
                .await,
        )
        .unwrap();
    let shallow = t
        .step(
            "submit another depth",
            facade
                .create_position_job(request(at.second, PositionJobKind::Analysis, None))
                .await,
        )
        .unwrap();
    for (name, request) in [
        (
            "unverified depth",
            request(at.first, PositionJobKind::Analysis, Some(6)),
        ),
        (
            "missing position",
            request(missing, PositionJobKind::Analysis, Some(1)),
        ),
        (
            "position in a competition",
            request(at.competition, PositionJobKind::Analysis, Some(1)),
        ),
    ] {
        t.step(name, facade.create_position_job(request).await)
            .unwrap_err();
    }
    t.step(
        "events of a queued job",
        watched(facade, analysis.id, 0).await,
    )
    .unwrap();
    t.step(
        "invalid event id",
        facade.watch_job_events(analysis.id, -1).await.map(|_| ()),
    )
    .unwrap_err();

    // Cancelling a queued job, twice, and refusals.
    t.step("cancel queued", facade.cancel_job(shallow.id).await)
        .unwrap();
    t.step("cancel again", facade.cancel_job(shallow.id).await)
        .unwrap_err();
    t.step("cancel missing", facade.cancel_job(missing).await)
        .unwrap_err();
    t.step("cancel in a competition", facade.cancel_job(job(11)).await)
        .unwrap_err();
    t.step(
        "events of a cancelled job",
        watched(facade, shallow.id, 0).await,
    )
    .unwrap();
    // A cancelled job does not count as the active one.
    let resubmitted = t
        .step(
            "resubmit the cancelled analysis",
            facade
                .create_position_job(request(at.second, PositionJobKind::Analysis, None))
                .await,
        )
        .unwrap();
    let active = t
        .step(
            "resubmit it again",
            facade
                .create_position_job(request(at.second, PositionJobKind::Analysis, None))
                .await,
        )
        .unwrap();
    assert_ne!(resubmitted.id, shallow.id);
    assert_eq!(active.id, resubmitted.id);

    // The first claim recovers expired leases and takes the oldest job.
    let (first, token) = crate::jobs::claim_for_test(state)
        .await
        .unwrap()
        .expect("a queued job");
    t.step("first claim", Ok::<_, DomainError>(&first)).unwrap();
    t.step(
        "progress",
        outcome(crate::jobs::progress(state, first.id, token, 40).await),
    )
    .unwrap();
    t.step(
        "progress of another lease",
        outcome(crate::jobs::progress(state, first.id, Uuid::from_u128(1), 50).await),
    )
    .unwrap();
    t.step("events while running", watched(facade, first.id, 0).await)
        .unwrap();
    t.step("cancel running", facade.cancel_job(first.id).await)
        .unwrap();
    t.step(
        "progress after cancelling",
        outcome(crate::jobs::progress(state, first.id, token, 60).await),
    )
    .unwrap();
    t.step(
        "events of a claimed job",
        watched(facade, first.id, 0).await,
    )
    .unwrap();

    // The queued NeonGammon analysis.
    let (second, token) = crate::jobs::claim_for_test(state)
        .await
        .unwrap()
        .expect("a queued job");
    t.step("second claim", Ok::<_, DomainError>(&second))
        .unwrap();
    // Released with a progress event, which the job keeps until it finishes.
    t.step(
        "progress of the second claim",
        outcome(crate::jobs::progress(state, second.id, token, 20).await),
    )
    .unwrap();
    t.step(
        "release",
        outcome(
            crate::jobs::release_leases_in(
                state,
                vec![(second.id, token), (job(7), Uuid::from_u128(1))],
            )
            .await,
        ),
    )
    .unwrap();

    // Run the rest; GNU Backgammon cannot start, so each job fails.
    for round in 1..=5 {
        t.step(
            &format!("run {round}"),
            outcome(crate::jobs::run_one(state).await),
        )
        .unwrap();
    }
    t.step("events of a run job", watched(facade, analysis.id, 0).await)
        .unwrap();
    t.step(
        "events of a run dice job",
        watched(facade, dice.id, 0).await,
    )
    .unwrap();
    let after = first_event_id(facade, analysis.id).await;
    t.step(
        "events after the first",
        watched(facade, analysis.id, after).await,
    )
    .unwrap();
    // Later jobs have newer events; the stream of a finished job still ends.
    let last = last_event_id(facade, analysis.id).await;
    t.step(
        "events after the last",
        watched(facade, analysis.id, last).await,
    )
    .unwrap();
    t.step(
        "status batch after",
        batch(
            facade,
            vec![
                job(1),
                job(2),
                job(9),
                job(10),
                analysis.id,
                dice.id,
                shallow.id,
            ],
        )
        .await,
    )
    .unwrap();
}

/// The id of a job's first event, which differs between the stores.
async fn first_event_id(facade: &BackendFacade, id: Uuid) -> i64 {
    let mut stream = facade.watch_job_events(id, 0).await.unwrap();
    stream.next().await.expect("an event").id
}

/// The id of a finished job's last event, its terminal one.
async fn last_event_id(facade: &BackendFacade, id: Uuid) -> i64 {
    let stream = facade.watch_job_events(id, 0).await.unwrap();
    let events: Vec<_> = stream.collect().await;
    events.last().expect("an event").id
}

/// Jobs, their events, timings and revisions, in an order both stores share.
const TABLES: [(&str, &str, &str); 4] = [
    (
        "jobs",
        "SELECT json_build_array(id::text, kind, plies, status, progress, error, attempts,
             lease_token IS NOT NULL, lease_until IS NOT NULL, total_games, completed_games,
             engine_config, source_revision, result)::text
         FROM jobs ORDER BY created_at, id",
        "SELECT json_array(nd_uuid(id), kind, plies, status, progress, error, attempts,
             json(iif(lease_token IS NOT NULL, 'true', 'false')),
             json(iif(lease_until IS NOT NULL, 'true', 'false')), total_games, completed_games,
             engine_config, source_revision, json(result))
         FROM jobs ORDER BY created_at, id",
    ),
    (
        "job events",
        "SELECT json_build_array(j.id::text, e.event, e.data)::text
         FROM job_events e JOIN jobs j ON j.id = e.job_id ORDER BY j.created_at, j.id, e.id",
        "SELECT json_array(nd_uuid(j.id), e.event, json(e.data))
         FROM job_events e JOIN jobs j ON j.id = e.job_id ORDER BY j.created_at, j.id, e.id",
    ),
    (
        "timings",
        "SELECT json_build_array(job_id::text, completed_moves, round(active_elapsed_ms)::int8,
             active_started_at IS NULL)::text
         FROM match_analysis_timing ORDER BY job_id",
        "SELECT json_array(nd_uuid(job_id), completed_moves, CAST(round(active_elapsed_ms) AS INTEGER),
             json(iif(active_started_at IS NULL, 'true', 'false')))
         FROM match_analysis_timing ORDER BY job_id",
    ),
    (
        "native revisions",
        "SELECT json_build_array(job_id::text, revision = 'seeded')::text
         FROM native_analysis_revisions ORDER BY job_id",
        "SELECT json_array(nd_uuid(job_id), json(iif(revision = 'seeded', 'true', 'false')))
         FROM native_analysis_revisions ORDER BY job_id",
    ),
];

/// Run the scenario on PostgreSQL and on a library transferred from it,
/// with `gnubg` as the engine, and require the same answers and tables.
async fn compare_jobs(pool: PgPool, gnubg: &str) -> (parity::OnLibrary, Transcript) {
    assert_eq!(SOURCES.len(), 8);
    seed(&pool).await;
    seed_jobs(&pool).await;
    let at = positions(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, gnubg, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(gnubg.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(jobs(&postgres, &mut expected, &at)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(jobs(&library.facade, &mut found, &at)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap();
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    parity::require_same(&found, &expected);
    covered(&found);
    (library, found)
}

/// The scenario reached the cases it is there for.
fn covered(found: &Transcript) {
    let step = |name: &str| {
        found
            .steps()
            .iter()
            .find(|step| step["step"] == name)
            .unwrap_or_else(|| panic!("no step {name}"))["answer"]
            .clone()
    };
    let rows = |name: &str| step(name)["ok"].as_array().unwrap().clone();
    let status = |rows: &[Value], id: &str| -> String {
        rows.iter()
            .find(|row| row[0] == id)
            .map(|row| row[3].as_str().unwrap().to_owned())
            .unwrap_or_default()
    };
    let jobs = rows("jobs");
    let named = |n: u128| job(n).to_string();
    assert_eq!(
        status(&jobs, &named(1)),
        "failed",
        "requeued, claimed, cancelled"
    );
    assert_eq!(status(&jobs, &named(2)), "failed", "out of attempts");
    assert_eq!(status(&jobs, &named(7)), "running", "lease held");
    // NeonGammon analyses no longer wait for a running one.
    assert_eq!(status(&jobs, &named(9)), "failed", "claimed beside job 8");
    let progress = |n: u128| {
        jobs.iter().find(|row| row[0] == named(n).as_str()).unwrap()[4]
            .as_i64()
            .unwrap()
    };
    assert_eq!(
        [progress(3), progress(4), progress(5), progress(6)],
        [50, 99, 99, 30]
    );
    let events = rows("job events");
    assert!(
        !events
            .iter()
            .any(|row| row[0] == named(2).as_str() && row[1] == "progress"),
        "a failed job keeps no progress events"
    );
    assert!(
        !events
            .iter()
            .any(|row| row[0] == named(10).as_str() && row[1] == "progress"),
        "a released job's progress events go when it finishes"
    );
    assert_eq!(step("events after the last")["ok"], json!(["end"]));
    assert!(
        rows("native revisions")
            .iter()
            .any(|row| row[0] == named(6).as_str() && row[1] == false),
        "the expired match job has a new revision"
    );
    assert_eq!(step("first claim")["ok"]["id"], named(1));
    assert_eq!(step("second claim")["ok"]["id"], named(9));
    assert!(step("progress of another lease")["ok"]["error"].is_string());
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn job_queue_matches_postgres(pool: PgPool) {
    let (library, _) = compare_jobs(pool, MISSING_GNUBG).await;

    // A library claims every kind a worker runs, rollouts included, the
    // oldest first.
    let state = library.facade.state();
    let rollout = Uuid::from_u128(0xd0ff);
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET status = 'queued', lease_token = NULL, lease_until = NULL
                 WHERE kind = 'analysis' AND status = 'running'",
                [],
            )?;
            tx.execute(
                "INSERT INTO jobs (id, match_uuid, kind, plies, status, engine_config,
                     engine_snapshot, source_revision, created_at, updated_at)
                 SELECT ?1, id, 'rollout', 1, 'queued', 'queued rollout',
                     '{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}',
                     0, 0, 0 FROM matches
                 WHERE filename = 'analysis-game1.sgf'",
                [crate::sqlite_store::codec::Id(rollout)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut claimed = Vec::new();
    while let Some((job, _)) = crate::jobs::claim_for_test(state).await.unwrap() {
        claimed.push(job.kind);
    }
    assert_eq!(claimed, ["rollout", "analysis", "analysis"]);
    assert_eq!(
        library.facade.get_job(rollout).await.unwrap().status,
        "running"
    );
    library.close().await;
}

/// [`job_queue_matches_postgres`] with a real GNU Backgammon, so the jobs
/// complete with their analyses. Opt-in: `GNUBG_BIN=<gnubg> cargo test -p
/// neondojo --lib library::jobs_tests -- --ignored`
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[ignore = "needs GNU Backgammon in GNUBG_BIN or on the path"]
async fn job_queue_with_gnubg_matches_postgres(pool: PgPool) {
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into());
    let (library, found) = compare_jobs(pool, &gnubg).await;
    let batch = found
        .steps()
        .iter()
        .find(|step| step["step"] == "status batch after")
        .unwrap()["answer"]["ok"]["jobs"]
        .clone();
    let completed: Vec<_> = batch
        .as_array()
        .unwrap()
        .iter()
        .filter(|job| job["status"] == "completed" && job["result"].is_object())
        .map(|job| job["kind"].clone())
        .collect();
    assert_eq!(completed, ["analysis", "analysis", "dice"], "{batch:#}");
    library.close().await;
}

/// Hold the library's writer for [`HOLD`] in a write that first moves the
/// leases of `jobs` into the past, standing in for a write that keeps the
/// writer longer than the lease. Return once the hold has started, with the
/// hold's task; every write queued meanwhile starts after a lease ran out.
async fn hold_writer(
    library: &crate::sqlite_store::Store,
    jobs: Vec<Uuid>,
) -> anyhow::Result<tokio::task::JoinHandle<anyhow::Result<()>>> {
    use crate::sqlite_store::codec::{Ids, Micros};
    let (started, hold_started) = tokio::sync::oneshot::channel();
    let library = library.clone();
    let hold = tokio::spawn(async move {
        library
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "UPDATE jobs SET lease_until = ?1
                     WHERE id IN (SELECT unhex(value) FROM json_each(?2))",
                    rusqlite::params![Micros(tx.now() - chrono::Duration::seconds(1)), Ids(&jobs)],
                )?;
                let _ = started.send(());
                std::thread::sleep(HOLD);
                Ok(())
            })
            .await
    });
    hold_started.await?;
    Ok(hold)
}

/// Long enough for several heartbeats to queue behind a hold.
const HOLD: Duration = Duration::from_millis(400);
const HEARTBEAT: Duration = Duration::from_millis(20);

/// A job keeps its claim on a library while another write holds the only
/// writer past the lease. PostgreSQL refuses a write once the lease has
/// expired; a library fences on the token and the `running` status alone,
/// and a claim recovers only the leases no live task of this process holds.
/// Each step below meets a lease that ran out while it waited.
#[tokio::test]
async fn a_job_keeps_its_claim_while_another_write_holds_the_writer() -> anyhow::Result<()> {
    use crate::{
        jobs::{sqlite, with_heartbeat},
        sqlite_store::codec::{Id, Micros},
    };
    use rusqlite::params;

    let on_library = parity::OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/analysis-game1.sgf");
    let imported = on_library.facade.import_match_path(&source, None).await?;
    let library = on_library.store().clone();
    let (running, dead, waiting) = (job(101), job(102), job(103));
    let match_id = imported.r#match.id;
    library
        .write(move |tx| -> anyhow::Result<()> {
            let jobs: i64 = tx.query_row("SELECT count(*) FROM jobs", [], |row| row.get(0))?;
            anyhow::ensure!(jobs == 0, "the import queued {jobs} jobs");
            for (n, id) in [running, dead, waiting].into_iter().enumerate() {
                tx.execute(
                    "INSERT INTO jobs (id, position_uuid, kind, plies, status, engine_config,
                         engine_snapshot, source_revision, created_at, updated_at)
                     VALUES (?1, (SELECT id FROM positions WHERE match_uuid = ?2
                             ORDER BY ordinal LIMIT 1 OFFSET ?3),
                         'analysis', 1, 'queued', 'test', ?4, 0, ?5, ?5)",
                    params![
                        Id(id),
                        Id(match_id),
                        n,
                        r#"{"engine_id":"gnubg","gnubg_path":"gnubg","engine_version":null}"#,
                        Micros(tx.now() + chrono::Duration::seconds(n as i64)),
                    ],
                )?;
            }
            Ok(())
        })
        .await?;
    // `running` is this worker's live task; `dead` was claimed by a task
    // that died without finishing.
    let (token, dead_token, next_token) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let claimed = sqlite::claim(&library, token, vec![]).await?.job.unwrap();
    assert_eq!(claimed.id, running);
    let claim = sqlite::claim(&library, dead_token, vec![token]).await?;
    assert_eq!(claim.job.map(|job| job.id), Some(dead));

    // A claim queued behind the hold recovers the dead task's job and claims
    // it again, and keeps the live task's.
    let hold = hold_writer(&library, vec![running, dead]).await?;
    let claim = sqlite::claim(&library, next_token, vec![token]).await?;
    hold.await??;
    assert_eq!(claim.expired, [dead]);
    assert_eq!(claim.job.map(|job| job.id), Some(dead));

    // Renewals queued behind the hold keep the claim: a refused one would
    // end the heartbeat with "Job lease was lost".
    let work = async {
        hold_writer(&library, vec![running]).await?.await??;
        tokio::time::sleep(HEARTBEAT * 5).await;
        anyhow::Ok(json!("worked"))
    };
    let outcome = with_heartbeat(&library, running, token, work, HEARTBEAT).await?;

    // Progress, timing, the engine snapshot and the finish too.
    let hold = hold_writer(&library, vec![running]).await?;
    sqlite::progress(&library, running, token, 50).await?;
    hold.await??;
    let hold = hold_writer(&library, vec![running]).await?;
    crate::match_jobs::sqlite::initialize_timing(&library, &claimed, token, 10, 0, None).await?;
    hold.await??;
    let hold = hold_writer(&library, vec![running]).await?;
    crate::match_jobs::sqlite::start_game(&library, &claimed, token).await?;
    hold.await??;
    let hold = hold_writer(&library, vec![running]).await?;
    assert!(crate::match_jobs::sqlite::sample_game(&library, &claimed, token, 5.0).await?);
    hold.await??;
    let sampled: f64 = library
        .read(move |db| -> anyhow::Result<_> {
            Ok(db.query_row(
                "SELECT active_elapsed_ms FROM match_analysis_timing WHERE job_id = ?1",
                [Id(running)],
                |row| row.get(0),
            )?)
        })
        .await?;
    assert_eq!(sampled, 5.0);
    let hold = hold_writer(&library, vec![running]).await?;
    sqlite::claimed_engine_snapshot(&library, running, token).await?;
    assert!(sqlite::finish(&library, running, token, "completed", Some(outcome), None).await?);
    hold.await??;

    // A finished job, a stale token and a cancelled job are still refused.
    assert!(!sqlite::renew(&library, running, token).await?);
    assert!(!sqlite::renew(&library, dead, dead_token).await?);
    assert!(
        sqlite::progress(&library, dead, dead_token, 60)
            .await
            .is_err()
    );
    assert!(!sqlite::finish(&library, dead, dead_token, "completed", None, None).await?);
    assert!(
        sqlite::cancel(&library, dead)
            .await?
            .is_some_and(|(cancelled, _)| cancelled)
    );
    assert!(!sqlite::renew(&library, dead, next_token).await?);
    assert!(
        sqlite::progress(&library, dead, next_token, 10)
            .await
            .is_err()
    );
    assert!(
        sqlite::claimed_engine_snapshot(&library, dead, next_token)
            .await
            .is_err()
    );

    let statuses = library
        .read(move |db| -> anyhow::Result<Vec<(String, i32, bool)>> {
            let mut statement = db.prepare(
                "SELECT status, progress, lease_token IS NULL FROM jobs ORDER BY created_at",
            )?;
            let rows =
                statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    assert_eq!(
        statuses,
        [
            ("completed".to_owned(), 100, true),
            ("failed".to_owned(), 0, true),
            ("queued".to_owned(), 0, true),
        ]
    );
    on_library.close().await;
    Ok(())
}
