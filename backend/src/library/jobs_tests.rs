use super::test_support::{MISSING_GNUBG, OnLibrary};
use serde_json::json;
use std::time::Duration;
use uuid::Uuid;
fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xd0 + n)
}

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
/// writer past the lease. The library fences on the token and the `running` status,
/// and a claim recovers only the leases no live task of this process holds.
/// Each step below meets a lease that ran out while it waited.
#[tokio::test]
async fn a_job_keeps_its_claim_while_another_write_holds_the_writer() -> anyhow::Result<()> {
    use crate::{
        jobs::{sqlite, with_heartbeat},
        sqlite_store::codec::{Id, Micros},
    };
    use rusqlite::params;

    let on_library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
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

/// Matches and rollouts resume from what they saved, so a job that goes back
/// to the queue shows that much progress, whether its worker gave it up or a
/// new process found it.
#[tokio::test]
async fn a_requeued_job_shows_the_progress_it_resumes_from() -> anyhow::Result<()> {
    use crate::{
        jobs::sqlite,
        sqlite_store::codec::{Id, Json, Micros},
    };
    use rusqlite::params;

    let on_library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/analysis-game1.sgf");
    let match_id = on_library
        .facade
        .import_match_path(&source, None)
        .await?
        .r#match
        .id;
    let library = on_library.store().clone();
    let rollout = |subject, lines| json!({"subject": subject, "lines": vec![0; lines]});
    let cases = [
        ("match", None, 40),
        ("analysis", None, 0),
        ("rollout", Some(rollout("checker", 0)), 0),
        ("rollout", Some(rollout("checker", 1)), 50),
        ("rollout", Some(rollout("checker", 2)), 99),
        ("rollout", Some(json!({"subject": "checker"})), 99),
        ("rollout", Some(rollout("cube", 2)), 0),
        ("rollout", Some(rollout("cube", 3)), 99),
        ("rollout", None, 0),
    ];
    for release in [true, false] {
        for (kind, result, expected) in cases.clone() {
            let (id, token) = (Uuid::new_v4(), Uuid::new_v4());
            library
                .write(move |tx| -> anyhow::Result<()> {
                    tx.execute(
                        "INSERT INTO jobs (id, position_uuid, match_uuid, kind, plies, status,
                             progress, attempts, lease_token, lease_until, engine_config,
                             engine_snapshot, source_revision, created_at, updated_at, result)
                         VALUES (?1, iif(?3 = 'analysis', (SELECT id FROM positions
                                 WHERE match_uuid = ?2 ORDER BY ordinal LIMIT 1), NULL),
                             iif(?3 = 'analysis', NULL, ?2), ?3, 1, 'running', 40, 1, ?4, ?5,
                             'test', '{\"engine_id\":\"gnubg\",\"gnubg_path\":\"gnubg\"}', 0,
                             ?5, ?5, ?6)",
                        params![
                            Id(id),
                            Id(match_id),
                            kind,
                            Id(token),
                            Micros(tx.now()),
                            result.map(Json)
                        ],
                    )?;
                    Ok(())
                })
                .await?;
            if release {
                assert_eq!(
                    sqlite::release_leases(&library, vec![(id, token)]).await?,
                    [id]
                );
            } else {
                assert_eq!(sqlite::recover_interrupted(&library).await?, 1);
            }
            let requeued: (String, i32) = library
                .write(move |tx| -> anyhow::Result<_> {
                    Ok(tx.query_row(
                        "DELETE FROM jobs WHERE id = ?1 RETURNING status, progress",
                        [Id(id)],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )?)
                })
                .await?;
            assert_eq!(
                requeued,
                ("queued".to_owned(), expected),
                "{kind}, release {release}"
            );
        }
    }
    on_library.close().await;
    Ok(())
}
