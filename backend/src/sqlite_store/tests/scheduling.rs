//! Queue real store operations while a transaction owns the writer. Polling a
//! prepared write once enqueues it synchronously, so ordering needs no sleeps.
use super::*;
use crate::{
    jobs::sqlite as jobs,
    library::{
        query_tests::{benchmark, matches},
        test_support::{MISSING_GNUBG, OnLibrary},
    },
    match_jobs::sqlite::{Checkpoint, MoveRow, write_checkpoint},
    sqlite_store::codec::Id,
    store::{MatchImport, matches_sqlite},
};
use futures_util::{FutureExt, future::LocalBoxFuture};
use serde_json::json;
use std::sync::mpsc;
use uuid::Uuid;

async fn block_writer(store: &Store) -> Result<mpsc::Sender<()>> {
    let (release, gate) = mpsc::channel();
    let (started, ready) = oneshot::channel();
    let store = store.clone();
    tokio::spawn(async move {
        store
            .write(move |_| -> Result<()> {
                let _ = started.send(());
                gate.recv()?;
                Ok(())
            })
            .await
    });
    ready.await?;
    Ok(release)
}

fn queue<'a, T>(future: impl Future<Output = T> + 'a) -> LocalBoxFuture<'a, T> {
    let mut pending = future.boxed_local();
    assert!(pending.as_mut().now_or_never().is_none());
    pending
}

async fn running_job(store: &Store, games: i32) -> Result<(Uuid, Uuid)> {
    let id = Uuid::new_v4();
    let token = Uuid::new_v4();
    store.write(move |tx| -> Result<_> {
        matches(tx, 1)?;
        tx.execute(
            "INSERT INTO jobs(id,match_uuid,kind,plies,status,created_at,updated_at,engine_config,
                              engine_snapshot,source_revision,total_games,attempts,lease_token,lease_until)
             SELECT ?1,id,'match',2,'running',1,1,'cfg',?2,0,?3,1,?4,0 FROM matches",
            rusqlite::params![Id(id),r#"{"engine_id":"gnubg","gnubg_path":"gnubg","engine_version":null}"#, games, Id(token)]
        )?;
        Ok((id, token))
    }).await
}

fn checkpoint(job_id: Uuid, token: Uuid, game_no: i32) -> Checkpoint {
    Checkpoint {
        job_id,
        token,
        game_no,
        attempts: 1,
        rows: (1..=100)
            .map(|decision_no| MoveRow {
                position_uuid: None,
                decision_no,
                player: decision_no % 2,
                kind: "checker".into(),
                equity_loss: 0.0,
                data: json!({}),
            })
            .collect(),
        game_summary: json!({}),
        confirmed: None,
        completed_games: game_no,
        progress: game_no,
        result: json!({}),
        event: json!({}),
    }
}

#[tokio::test]
async fn edit_overtakes_prepared_imports() -> Result<()> {
    measure_backlog(true).await
}

#[tokio::test]
async fn edit_overtakes_game_checkpoints() -> Result<()> {
    measure_backlog(false).await
}

async fn measure_backlog(imports: bool) -> Result<()> {
    let depth = if benchmark() { 12 } else { 2 };
    let samples = if benchmark() { 8 } else { 1 };
    let mut edits = Vec::new();
    let mut drains = Vec::new();
    let mut ahead = Vec::new();
    for _ in 0..samples {
        let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
        let store = app.store();
        let (sources, parsed);
        let mut writes = Vec::new();
        let release;
        if imports {
            let db = store.read(matches_sqlite::default_database_id).await?;
            // Different hashes, identical games and decision counts.
            let source = include_str!("../../../tests/fixtures/analysis-game1.sgf");
            parsed = crate::import::parse_sgf(source)?;
            sources = (1..=depth)
                .map(|i| format!("{source}{}", " ".repeat(i as usize)))
                .collect::<Vec<_>>();
            release = block_writer(store).await?;
            for sgf in &sources {
                let prepared =
                    MatchImport::prepare("test.sgf", "sgf", sgf.as_bytes(), sgf, &parsed).await?;
                writes.push(queue(async move {
                    let result = matches_sqlite::insert_match_import(store, db, prepared).await?;
                    assert!(!result.duplicate);
                    Ok(())
                }));
            }
        } else {
            let (job, token) = running_job(store, depth).await?;
            release = block_writer(store).await?;
            for game in 1..=depth {
                writes.push(queue(write_checkpoint(store, checkpoint(job, token, game))));
            }
        }
        let edit = queue(store.write(move |tx| -> Result<i32> {
            tx.execute(
                "UPDATE databases SET version=version+1 WHERE is_default",
                [],
            )?;
            let sql = if imports {
                "SELECT count(*) FROM matches"
            } else {
                "SELECT count(*) FROM match_analysis_games"
            };
            Ok(tx.query_row(sql, [], |row| row.get(0))?)
        }));
        let start = Instant::now();
        release.send(())?;
        ahead.push(edit.await?);
        edits.push(start.elapsed());
        for write in writes {
            write.await?;
        }
        drains.push(start.elapsed());
        let count = store
            .read(move |db| -> Result<i32> {
                let sql = if imports {
                    "SELECT count(*) FROM matches"
                } else {
                    "SELECT count(*) FROM move_analyses"
                };
                Ok(db.query_row(sql, [], |r| r.get(0))?)
            })
            .await?;
        assert_eq!(count, if imports { depth } else { depth * 100 });
        app.close().await;
    }
    if benchmark() {
        let median = |times: &mut [Duration]| {
            times[1..].sort();
            times[4]
        };
        println!(
            "{} x {depth}: median edit {:?}, drain {:?}, writes before edit {ahead:?}",
            if imports { "imports" } else { "checkpoints" },
            median(&mut edits),
            median(&mut drains)
        );
    }
    assert_eq!(ahead, vec![0; samples]);
    Ok(())
}

#[tokio::test]
async fn renewal_and_cancellation_overtake_worker_updates() -> Result<()> {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    let (id, token) = running_job(store, 1).await?;
    let release = block_writer(store).await?;
    let claim = queue(jobs::claim(store, Uuid::new_v4(), vec![]));
    let progress = queue(jobs::progress(store, id, token, 25));
    let save = queue(write_checkpoint(store, checkpoint(id, token, 1)));
    let finish = queue(jobs::finish(store, id, token, "completed", None, None));
    let renew = queue(jobs::renew(store, id, token));
    let cancel = queue(jobs::cancel(store, id));
    release.send(())?;
    assert!(renew.await?);
    let (cancelled, job) = cancel.await?.unwrap();
    assert!(cancelled);
    assert_eq!((job.completed_games, job.progress), (0, 0));
    let claim = claim.await?;
    assert!(claim.expired.is_empty() && claim.job.is_none());
    assert!(progress.await.is_err());
    assert!(save.await.is_err());
    assert!(!finish.await?);
    app.close().await;
    Ok(())
}

#[tokio::test]
async fn decision_publication_queues_behind_edits() -> Result<()> {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    store
        .write(|tx| {
            matches(tx, 1)?;
            anyhow::Ok(())
        })
        .await?;
    let release = block_writer(store).await?;
    let refresh =
        crate::recurring_mistakes::sqlite::refresh_scope(store, None, vec!["alice".into()], false);
    let mut refresh = Box::pin(refresh);
    // Publication first reads a snapshot and projects decisions off the writer.
    let inner = store.current();
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_secs(10)) => panic!("publication did not reach the queue"),
        result = &mut refresh => panic!("refresh ended before publication: {result:?}"),
        () = async {
            loop {
                {
                    let lanes = lock(&inner.queue.lanes);
                    if !lanes.foreground.is_empty() || !lanes.background.is_empty() {
                        assert_eq!(lanes.background.len(), 1);
                        break;
                    }
                }
                tokio::task::yield_now().await;
            }
        } => {}
    }
    release.send(())?;
    refresh.await.unwrap();
    app.close().await;
    Ok(())
}

#[tokio::test]
async fn timings_separate_wait_from_transaction_and_omit_user_data() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let output = tempfile::NamedTempFile::new()?;
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(Mutex::new(output.reopen()?))
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let release = block_writer(&store).await?;
    let cancelled = queue(add(&store, "cancelled private note"));
    drop(cancelled);
    let write = queue(add(&store, "private note"));
    let blocked = Instant::now();
    // A snapshot can complete while the writer is occupied. Its duration
    // gives a lower bound for the edit's queue wait, independent of CPU speed.
    assert_eq!(count(&store).await, 0);
    let waited = blocked.elapsed().as_micros();
    release.send(())?;
    write.await?;
    let failed = store
        .write_with(Priority::Background, |_| -> Result<()> {
            bail!("private failure")
        })
        .await;
    assert!(failed.is_err());
    let panicked = store
        .write(|tx| -> Result<()> {
            tx.execute("INSERT INTO notes (body) VALUES ('private')", [])?;
            panic!("private panic")
        })
        .await;
    assert!(panicked.is_err());
    assert_eq!(count(&store).await, 1);
    let log = std::fs::read_to_string(output.path())?;
    assert!(!log.contains("private") && !log.contains("INSERT"));
    let mut adds = log.lines().filter(|line| line.contains("::add"));
    let add = adds.next().unwrap();
    assert!(adds.next().is_none(), "cancelled write was timed: {log}");
    let wait = add
        .split_whitespace()
        .find_map(|field| field.strip_prefix("wait_us="))
        .unwrap()
        .parse::<u128>()?;
    assert!(wait >= waited, "{log}");
    for (operation, priority, outcome) in [
        ("add", "Foreground", "ok"),
        ("timings_separate_wait", "Background", "error"),
        ("timings_separate_wait", "Foreground", "panic"),
        ("count", "Read", "ok"),
    ] {
        assert!(
            log.lines().any(|line| line.contains(operation)
                && line.contains(priority)
                && line.contains(outcome)
                && line.contains("wait_us=")
                && line.contains("transaction_us=")),
            "{log}"
        );
    }
    store.close().await
}

#[tokio::test]
async fn timing_subscriber_failure_preserves_commit_hooks_and_results() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let attempts = Arc::new(AtomicUsize::new(0));
    let observed = attempts.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || -> std::io::Sink {
            observed.fetch_add(1, Ordering::Relaxed);
            panic!("timing subscriber failed")
        })
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let (sent, received) = oneshot::channel();
    store
        .write_background(move |tx| -> Result<()> {
            tx.execute("INSERT INTO notes (body) VALUES ('committed')", [])?;
            tx.after_commit(move || {
                let _ = sent.send(());
            });
            Ok(())
        })
        .await?;
    received.await?;
    assert_eq!(count(&store).await, 1);
    assert!(attempts.load(Ordering::Relaxed) >= 2);
    store.close().await
}
