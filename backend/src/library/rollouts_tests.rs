//! Parity of position rollouts: targets read, rollouts submitted, refused
//! and deduplicated, then claimed and run with NeonGammon (native), on
//! PostgreSQL and on a library transferred from it. The library alone then
//! keeps the jobs of earlier submissions and their checkpoints, fences
//! checkpoints by the lease token, and fences submissions as PostgreSQL does.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::seed,
    parity::{self, Transcript},
};
use crate::{
    domain_error::{DomainError, ErrorKind},
    facade::BackendFacade,
    model::Job,
    position_rollouts::{
        CreateRolloutRequest, LocalRolloutResult, RolloutSubject, RolloutTargetQuery,
        rollout_fingerprint, sqlite as rollouts,
    },
    settings::EngineSnapshot,
    sqlite_store::codec::{Id, Json, Micros},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// The engine path is never started: rollouts run on NeonGammon (native).
const GNUBG: &str = parity::MISSING_GNUBG;

/// The rollout targets of the scenario.
#[derive(Clone, Copy)]
struct Targets {
    /// The first checker decision of a money session whose rules only its
    /// original file records.
    checker: Uuid,
    /// A checker move of a match, whose pre-roll cube decision is rolled out.
    cube: Uuid,
    /// The position of that move: the occurrence its rollouts name.
    cube_position: Uuid,
    /// A checker move of a match played without the cube.
    no_cube: Uuid,
    /// A position of a match in an unfinished competition.
    competition: Uuid,
}

async fn id(pool: &PgPool, sql: &str) -> Uuid {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

/// The browse seed without jobs a worker would claim; a money session that
/// records a beaver rule other than its file's and no cube limit, so both
/// the record and the file are read; and a match played without the cube.
async fn prepare(pool: &PgPool) -> Targets {
    seed(pool).await;
    for sql in [
        "UPDATE jobs SET status = 'failed', lease_token = NULL, lease_until = NULL
         WHERE status IN ('queued', 'running')",
        "UPDATE matches SET beaver_enabled = NOT beaver_enabled, max_cube_value = NULL
         WHERE filename = 'xg-rollout.xg'",
        // Rollouts remember the revision of the match they read.
        "UPDATE matches SET source_revision = 2
         WHERE filename IN ('xg-rollout.xg', 'analysis-game1.sgf')",
        "UPDATE match_games SET cube_enabled = false
         WHERE match_uuid = (SELECT id FROM matches WHERE filename = 'rollout-54.sgf')",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
    Targets {
        checker: id(
            pool,
            "SELECT id FROM positions WHERE match_uuid =
                 (SELECT id FROM matches WHERE filename = 'xg-rollout.xg')
             ORDER BY ordinal LIMIT 1",
        )
        .await,
        cube: id(
            pool,
            "SELECT id FROM match_moves WHERE kind = 'checker' AND game_no = 1 AND match_uuid =
                 (SELECT id FROM matches WHERE filename = 'analysis-game1.sgf')
             ORDER BY move_no OFFSET 2 LIMIT 1",
        )
        .await,
        cube_position: id(
            pool,
            "SELECT position_uuid FROM match_moves WHERE kind = 'checker' AND game_no = 1
                 AND match_uuid = (SELECT id FROM matches WHERE filename = 'analysis-game1.sgf')
             ORDER BY move_no OFFSET 2 LIMIT 1",
        )
        .await,
        no_cube: id(
            pool,
            "SELECT id FROM match_moves WHERE kind = 'checker' AND game_no = 1 AND match_uuid =
                 (SELECT id FROM matches WHERE filename = 'rollout-54.sgf')
             ORDER BY move_no OFFSET 2 LIMIT 1",
        )
        .await,
        competition: id(
            pool,
            "SELECT id FROM positions WHERE match_uuid =
                 (SELECT id FROM matches WHERE filename = 'WC2014.xg')
             ORDER BY ordinal LIMIT 1",
        )
        .await,
    }
}

fn query(
    position_id: Option<Uuid>,
    move_id: Option<Uuid>,
    subject: Option<RolloutSubject>,
) -> RolloutTargetQuery {
    RolloutTargetQuery {
        position_id,
        move_id,
        subject,
    }
}

/// A short NeonGammon rollout of `subject` at a position or a move.
fn request(
    subject: RolloutSubject,
    (position_id, move_id): (Option<Uuid>, Option<Uuid>),
    boards: Vec<Vec<i32>>,
) -> CreateRolloutRequest {
    CreateRolloutRequest {
        position_id,
        move_id,
        subject,
        boards,
        decision_plies: None,
        trials: 36,
        truncation_plies: Some(2),
        seed: 7,
        engine: None,
        cubeful: None,
    }
}

/// A worker's answer, with its error as text.
fn outcome<T: Serialize>(result: anyhow::Result<T>) -> Result<Value, DomainError> {
    Ok(match result {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": format!("{error:#}") }),
    })
}

async fn scenario(facade: &BackendFacade, t: &mut Transcript, at: Targets) {
    let checker = (Some(at.checker), None);
    let cube = (None, Some(at.cube));

    // Targets.
    let target = t
        .step(
            "checker target",
            facade
                .rollout_target(query(Some(at.checker), None, None))
                .await,
        )
        .unwrap();
    assert!(target.choices.len() >= 2, "{:?}", target.choices);
    assert!(target.jobs.is_empty());
    t.step(
        "cube target",
        facade
            .rollout_target(query(None, Some(at.cube), None))
            .await,
    )
    .unwrap();
    t.step(
        "checker history of a move",
        facade
            .rollout_target(query(None, Some(at.cube), Some(RolloutSubject::Checker)))
            .await,
    )
    .unwrap();
    let invalid = ErrorKind::UnprocessableEntity;
    for (name, refused, kind) in [
        (
            "both ids",
            query(Some(at.checker), Some(at.cube), None),
            invalid,
        ),
        ("no id", query(None, None, None), invalid),
        (
            "unknown position",
            query(Some(Uuid::from_u128(0xbad)), None, None),
            ErrorKind::NotFound,
        ),
        (
            "unknown move",
            query(None, Some(Uuid::from_u128(0xbad)), None),
            ErrorKind::NotFound,
        ),
        (
            "competition",
            query(Some(at.competition), None, None),
            invalid,
        ),
    ] {
        let error = t
            .step(name, facade.rollout_target(refused).await)
            .unwrap_err();
        assert_eq!(error.kind, kind, "{name}: {}", error.body.error);
    }

    // Submissions the service refuses.
    let boards: Vec<_> = target.choices[..2]
        .iter()
        .map(|choice| choice.board.clone())
        .collect();
    let valid = || request(RolloutSubject::Checker, checker, boards.clone());
    for (name, refused) in [
        (
            "too few trials",
            CreateRolloutRequest {
                trials: 35,
                ..valid()
            },
        ),
        (
            "too many half-moves",
            CreateRolloutRequest {
                truncation_plies: Some(25),
                ..valid()
            },
        ),
        (
            "another engine",
            CreateRolloutRequest {
                engine: Some("gnubg".into()),
                ..valid()
            },
        ),
        (
            "one board twice",
            CreateRolloutRequest {
                boards: vec![boards[0].clone(), boards[0].clone()],
                ..valid()
            },
        ),
        (
            "checker boards for a cube",
            request(RolloutSubject::Cube, cube, boards.clone()),
        ),
        (
            "cube of a game without the cube",
            request(RolloutSubject::Cube, (None, Some(at.no_cube)), Vec::new()),
        ),
        (
            "competition rollout",
            request(
                RolloutSubject::Cube,
                (Some(at.competition), None),
                Vec::new(),
            ),
        ),
    ] {
        let error = t
            .step(name, facade.create_rollout(refused).await)
            .unwrap_err();
        assert_eq!(error.kind, invalid, "{name}: {}", error.body.error);
    }

    // Submissions, the same one twice.
    let first = t
        .step("checker rollout", facade.create_rollout(valid()).await)
        .unwrap();
    assert_eq!(first.status, "queued");
    let again = t
        .step("same checker rollout", facade.create_rollout(valid()).await)
        .unwrap();
    assert_eq!(again.id, first.id);
    let other_seed = t
        .step(
            "checker rollout on other dice",
            facade
                .create_rollout(CreateRolloutRequest { seed: 8, ..valid() })
                .await,
        )
        .unwrap();
    assert_ne!(other_seed.id, first.id);
    t.step("cancel it", facade.cancel_job(other_seed.id).await)
        .unwrap();
    t.step(
        "cube rollout",
        facade
            .create_rollout(request(RolloutSubject::Cube, cube, Vec::new()))
            .await,
    )
    .unwrap();
    let queued = t
        .step(
            "checker target with its rollouts",
            facade
                .rollout_target(query(Some(at.checker), None, None))
                .await,
        )
        .unwrap();
    assert_eq!(queued.jobs.len(), 2);

    // A worker claims and runs both, then finds nothing.
    let state = facade.state();
    for round in 1..=3 {
        t.step(
            &format!("run {round}"),
            outcome(crate::jobs::run_one(state).await),
        )
        .unwrap();
    }
    // The cube rollout belongs to the move's position, and to its cube.
    let history = t
        .step(
            "checker history of the move after the run",
            facade
                .rollout_target(query(None, Some(at.cube), Some(RolloutSubject::Checker)))
                .await,
        )
        .unwrap();
    assert!(history.jobs.is_empty());
    let position = t
        .step(
            "cube history of the move's position",
            facade
                .rollout_target(query(
                    Some(at.cube_position),
                    None,
                    Some(RolloutSubject::Cube),
                ))
                .await,
        )
        .unwrap();
    assert_eq!(position.jobs.len(), 1);
    for (name, query) in [
        (
            "checker target after the run",
            query(Some(at.checker), None, None),
        ),
        (
            "cube target after the run",
            query(None, Some(at.cube), None),
        ),
    ] {
        let target = t.step(name, facade.rollout_target(query).await).unwrap();
        // The rollout on other dice was cancelled.
        let ran = target
            .jobs
            .iter()
            .find(|job| job.result.as_ref().unwrap()["seed"] == 7)
            .expect("a rollout that ran");
        assert_eq!(ran.status, "completed", "{:?}", ran.error);
        assert_ne!(
            ran.result.as_ref().unwrap()["occurrence_id"],
            at.cube.to_string(),
            "a move with a position is that position's occurrence"
        );
        assert!(
            ran.result.as_ref().unwrap()["lines"]
                .as_array()
                .is_some_and(|lines| !lines.is_empty())
        );
    }
}

/// The scenario's rollouts, oldest first, with their match as text.
const JOBS: (&str, &str) = (
    "SELECT json_build_array(match_uuid, source_revision, kind, plies, status, progress,
         attempts, engine_config, lease_token IS NULL)::text
     FROM jobs WHERE kind = 'rollout' AND (result ->> 'seed')::int IN (7, 8)
     ORDER BY created_at",
    "SELECT json_array(lower(concat_ws('-', substr(hex(match_uuid), 1, 8),
         substr(hex(match_uuid), 9, 4), substr(hex(match_uuid), 13, 4),
         substr(hex(match_uuid), 17, 4), substr(hex(match_uuid), 21))), source_revision, kind,
         plies, status, progress, attempts, engine_config,
         json(iif(lease_token IS NULL, 'true', 'false')))
     FROM jobs WHERE kind = 'rollout' AND result ->> 'seed' IN (7, 8)
     ORDER BY created_at",
);

/// The events of the scenario's rollouts, oldest rollout first.
const EVENTS: (&str, &str) = (
    "SELECT json_build_array(e.event, e.data)::text FROM job_events e
     JOIN jobs j ON j.id = e.job_id
     WHERE j.kind = 'rollout' AND (j.result ->> 'seed')::int IN (7, 8)
     ORDER BY j.created_at, e.id",
    "SELECT json_array(e.event, json(e.data)) FROM job_events e
     JOIN jobs j ON j.id = e.job_id
     WHERE j.kind = 'rollout' AND j.result ->> 'seed' IN (7, 8)
     ORDER BY j.created_at, e.id",
);

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn rollouts_match_postgres(pool: PgPool) {
    // The rollouts run on the process-wide NeonGammon worker.
    let workers = crate::engines::hold_workers().await;
    let at = prepare(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, GNUBG, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, at)).await;
    for (name, sql) in [("jobs", JOBS.0), ("events", EVENTS.0)] {
        expected
            .step::<Vec<Value>>(name, Ok(rows_on_postgres(&pool, sql).await))
            .unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, at)).await;
    for (name, sql) in [("jobs", JOBS.1), ("events", EVENTS.1)] {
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
}

/// The status and progress of a job, and its number of events.
async fn job_state(library: &parity::OnLibrary, id: Uuid) -> (String, i32, i64) {
    library
        .store()
        .read(move |db| -> anyhow::Result<_> {
            Ok(db.query_row(
                "SELECT status, progress, (SELECT count(*) FROM job_events e WHERE e.job_id = jobs.id)
                 FROM jobs WHERE id = ?1",
                [Id(id)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?)
        })
        .await
        .unwrap()
}

/// What `enqueue_rollout`'s PostgreSQL test checks, on a library: a job
/// queued before the fingerprint left out the match revision is found
/// again with its checkpoint, and a finished one is not.
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_library_keeps_earlier_rollouts_and_fences_their_checkpoints(pool: PgPool) {
    // Submissions probe the NeonGammon installation.
    let workers = crate::engines::hold_workers().await;
    let at = prepare(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, GNUBG, |state| state).await;
    let facade = &library.facade;
    let target = facade
        .rollout_target(query(Some(at.checker), None, None))
        .await
        .unwrap();
    let boards: Vec<_> = target.choices[..2]
        .iter()
        .map(|choice| choice.board.clone())
        .collect();
    let checker = || {
        request(
            RolloutSubject::Checker,
            (Some(at.checker), None),
            boards.clone(),
        )
    };
    let submitted = facade.create_rollout(checker()).await.unwrap();
    let result: LocalRolloutResult =
        serde_json::from_value(submitted.result.clone().unwrap()).unwrap();
    let snapshot: EngineSnapshot = submitted.engine_snapshot.clone();

    // The job of an earlier submission at revision 7 of the match: its key
    // hashed that revision.
    let earlier = Uuid::from_u128(0xea);
    let mut at_seven = result.clone();
    at_seven.source_revision = 7;
    let earlier_key = rollout_fingerprint(&result, &snapshot, 7).unwrap();
    let submitted_id = submitted.id;
    let (seeded, seeded_snapshot) = (at_seven.clone(), snapshot.clone());
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO jobs (id, kind, match_uuid, source_revision, plies, status,
                     engine_config, engine_snapshot, result, created_at, updated_at)
                 VALUES (?1, 'rollout', ?2, 7, 1, 'queued', ?3, ?4, ?5, ?6, ?6)",
                rusqlite::params![
                    Id(earlier),
                    Id(seeded.match_uuid),
                    earlier_key,
                    Json(&seeded_snapshot),
                    Json(&seeded),
                    Micros(tx.now() - chrono::Duration::hours(1))
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    // Of two active rollouts under the request's keys, the oldest answers.
    assert_eq!(facade.create_rollout(checker()).await.unwrap().id, earlier);
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET status = 'completed' WHERE id = ?1",
                [Id(submitted_id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    // Running with a checkpoint: two submissions at once find it as it is.
    let token = Uuid::from_u128(0x70);
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET status = 'running', progress = 50, lease_token = ?2,
                     lease_until = ?3, attempts = 1,
                     result = json_set(result, '$.lines', json('[{\"label\": \"first checkpoint\"}]'))
                 WHERE id = ?1",
                rusqlite::params![
                    Id(earlier),
                    Id(token),
                    Micros(tx.now() + chrono::Duration::hours(1))
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        facade.create_rollout(checker()),
        facade.create_rollout(checker())
    );
    let (a, b): (Job, Job) = (a.unwrap(), b.unwrap());
    assert_eq!((a.id, b.id), (earlier, earlier));
    assert_eq!(a.progress, 50);
    assert_eq!(a.result.unwrap()["lines"][0]["label"], "first checkpoint");
    assert_eq!(
        job_state(&library, earlier).await,
        ("running".into(), 50, 0)
    );

    // Only the lease holder saves a checkpoint, with a progress event.
    let store = library.store();
    let lost = rollouts::checkpoint(store, earlier, Uuid::from_u128(1), json!({}), 60)
        .await
        .unwrap_err();
    assert_eq!(lost.to_string(), "Job lease was lost");
    let mut checkpoint = at_seven.clone();
    checkpoint.lines.clear();
    rollouts::checkpoint(
        store,
        earlier,
        token,
        serde_json::to_value(&checkpoint).unwrap(),
        60,
    )
    .await
    .unwrap();
    assert_eq!(
        job_state(&library, earlier).await,
        ("running".into(), 60, 1)
    );
    // An expired lease still saves: the checkpoint may have waited behind
    // another write, and this process alone holds the library.
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET lease_until = ?2 WHERE id = ?1",
                rusqlite::params![Id(earlier), Micros(tx.now() - chrono::Duration::seconds(1))],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    rollouts::checkpoint(
        store,
        earlier,
        token,
        serde_json::to_value(&checkpoint).unwrap(),
        70,
    )
    .await
    .unwrap();
    assert_eq!(
        job_state(&library, earlier).await,
        ("running".into(), 70, 2)
    );

    // Finished, it is no longer found: the next submission queues a job
    // under the key without the revision, once.
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET status = 'completed', lease_token = NULL, lease_until = NULL
                 WHERE id = ?1",
                [Id(earlier)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let (a, b) = tokio::join!(
        facade.create_rollout(checker()),
        facade.create_rollout(checker())
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a.id, earlier);
    assert_ne!(a.id, submitted_id);
    assert_eq!(a.id, b.id);
    assert_eq!(job_state(&library, a.id).await, ("queued".into(), 0, 1));

    // A submission whose match is gone, or no longer holds the occurrence,
    // is a conflict.
    let other_match: Uuid = store
        .read(|db| -> anyhow::Result<_> {
            Ok(db
                .query_row(
                    "SELECT id FROM matches WHERE filename = 'analysis-game1.sgf'",
                    [],
                    |row| row.get::<_, Id>(0),
                )?
                .0)
        })
        .await
        .unwrap();
    // So is the review of a match whose competition started meanwhile.
    let competition: Uuid = store
        .read(|db| -> anyhow::Result<_> {
            Ok(db
                .query_row(
                    "SELECT id FROM matches WHERE filename = 'WC2014.xg'",
                    [],
                    |row| row.get::<_, Id>(0),
                )?
                .0)
        })
        .await
        .unwrap();
    let mut in_competition = result.clone();
    in_competition.match_uuid = competition;
    let blocked = rollouts::enqueue(
        store,
        query(Some(at.competition), None, Some(RolloutSubject::Checker)),
        in_competition,
        snapshot.clone(),
    )
    .await
    .unwrap_err();
    assert_eq!(blocked.kind, ErrorKind::UnprocessableEntity);
    for match_uuid in [Uuid::from_u128(0xbad), other_match] {
        let mut elsewhere = result.clone();
        elsewhere.match_uuid = match_uuid;
        let changed = rollouts::enqueue(
            store,
            query(Some(at.checker), None, Some(RolloutSubject::Checker)),
            elsewhere,
            snapshot.clone(),
        )
        .await
        .unwrap_err();
        assert_eq!(changed.kind, ErrorKind::Conflict);
        assert_eq!(
            changed.body.error,
            "The source match changed during rollout submission"
        );
    }
    library.close().await;
    workers.release().await;
}
