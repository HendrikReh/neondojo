use super::test_support::{MISSING_GNUBG, OnLibrary};
use crate::sqlite_store::codec::{Id, Json, Micros};
use serde_json::json;
use uuid::Uuid;
fn seeded(n: u128) -> Uuid {
    Uuid::from_u128(0xbe00 + n)
}

async fn run_state(
    library: &OnLibrary,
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
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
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
