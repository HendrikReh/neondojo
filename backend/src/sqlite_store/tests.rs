use super::*;
use anyhow::bail;
use rusqlite::OptionalExtension;
use std::{
    sync::atomic::AtomicUsize,
    time::{Duration, Instant},
};

const APP: i32 = 0x4e44_4a32;

fn v1(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;
         CREATE TABLE counter (slot INTEGER PRIMARY KEY CHECK(slot=1), n INTEGER NOT NULL) STRICT;
         INSERT INTO counter VALUES (1, 0);",
    )?;
    Ok(())
}

fn v2(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch("ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0")?;
    Ok(())
}

fn failing(_: &Transaction<'_>) -> Result<()> {
    bail!("step failed")
}

static V1: Schema = Schema {
    application_id: APP,
    steps: &[v1],
    functions: functions::register,
    latest_unreleased: false,
};
static V2: Schema = Schema {
    application_id: APP,
    steps: &[v1, v2],
    functions: functions::register,
    latest_unreleased: false,
};
static V2_BROKEN: Schema = Schema {
    application_id: APP,
    steps: &[v1, v2, failing],
    functions: functions::register,
    latest_unreleased: false,
};
static OTHER_APP: Schema = Schema {
    application_id: 0x4e44_4a31,
    steps: &[v1],
    functions: functions::register,
    latest_unreleased: false,
};

struct Fixture {
    _directory: tempfile::TempDir,
    path: PathBuf,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("library.sqlite3");
    Fixture {
        _directory: directory,
        path,
    }
}

async fn count(store: &Store) -> i64 {
    store
        .read(|db| -> Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM notes", [], |row| row.get(0))?)
        })
        .await
        .unwrap()
}

async fn add(store: &Store, body: &'static str) -> Result<i64> {
    store
        .write(move |tx| -> Result<i64> {
            tx.execute("INSERT INTO notes (body) VALUES (?1)", [body])?;
            Ok(tx.last_insert_rowid())
        })
        .await
}

#[tokio::test]
async fn opens_upgrades_and_refuses_foreign_or_newer_libraries() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    add(&store, "kept").await?;
    store.close().await?;

    // A failing step leaves the previous version and its data untouched.
    assert!(Store::open(f.path.clone(), &V2_BROKEN).await.is_err());
    let db = Connection::open(&f.path)?;
    assert_eq!(identity(&db)?.1, 1);
    assert!(
        db.prepare("SELECT pinned FROM notes").is_err(),
        "v2 must be rolled back"
    );
    drop(db);

    let store = Store::open(f.path.clone(), &V2).await?;
    let pinned: i64 = store
        .read(|db| -> Result<i64> {
            Ok(
                db.query_row("SELECT pinned FROM notes WHERE body='kept'", [], |row| {
                    row.get(0)
                })?,
            )
        })
        .await?;
    assert_eq!(pinned, 0);
    store.close().await?;

    let before = std::fs::read(&f.path)?;
    let newer = Store::open(f.path.clone(), &V1).await.err().unwrap();
    assert!(newer.to_string().contains("newer NeonDojo"), "{newer}");
    assert_eq!(
        newer.downcast_ref(),
        Some(&OpenError::Newer {
            found: 2,
            supported: 1
        })
    );
    let foreign = Store::open(f.path.clone(), &OTHER_APP).await.err().unwrap();
    assert!(foreign.to_string().contains("not a NeonDojo library"));
    assert_eq!(foreign.downcast_ref(), Some(&OpenError::NotALibrary));
    assert_eq!(std::fs::read(&f.path)?, before, "refusal must not write");

    // A SQLite file that never was a library is refused as well.
    let stray = f.path.with_file_name("stray.sqlite3");
    Connection::open(&stray)?.execute_batch("CREATE TABLE t (x)")?;
    assert!(Store::open(stray, &V1).await.is_err());
    // So is a file that is not SQLite at all, and it stays as it was.
    let text = f.path.with_file_name("notes.txt");
    std::fs::write(&text, "not a library")?;
    let refused = Store::open(text.clone(), &V1).await.err().unwrap();
    assert_eq!(refused.downcast_ref(), Some(&OpenError::NotALibrary));
    assert_eq!(std::fs::read(&text)?, b"not a library");
    Ok(())
}

fn v1_redrafted(tx: &Transaction<'_>) -> Result<()> {
    v1(tx)?;
    tx.execute_batch("CREATE INDEX notes_body ON notes (body)")?;
    Ok(())
}

static V1_DRAFT: Schema = Schema {
    application_id: APP,
    steps: &[v1],
    functions: functions::register,
    latest_unreleased: true,
};
static V1_REDRAFTED: Schema = Schema {
    application_id: APP,
    steps: &[v1_redrafted],
    functions: functions::register,
    latest_unreleased: true,
};
static V2_DRAFT: Schema = Schema {
    application_id: APP,
    steps: &[v1, v2],
    functions: functions::register,
    latest_unreleased: true,
};

#[tokio::test]
async fn an_unreleased_version_refuses_files_from_another_draft() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1_DRAFT).await?;
    add(&store, "kept").await?;
    // SQLite's own objects, such as the statistics ANALYZE keeps, are no difference.
    store
        .write(|tx| -> Result<()> { Ok(tx.execute_batch("ANALYZE")?) })
        .await?;
    store.close().await?;
    let store = Store::open(f.path.clone(), &V1_DRAFT).await?;
    assert_eq!(count(&store).await, 1);
    store.close().await?;

    let before = std::fs::read(&f.path)?;
    let refused = Store::open(f.path.clone(), &V1_REDRAFTED)
        .await
        .err()
        .unwrap();
    assert!(matches!(
        refused.downcast_ref(),
        Some(OpenError::OtherDraft { differences }) if differences.contains("notes_body")
    ));
    let redrafted = refused.to_string();
    assert!(
        redrafted.contains("index notes_body is missing")
            && redrafted.contains("Open a compatible backup or create a new library file"),
        "{redrafted}"
    );
    assert_eq!(std::fs::read(&f.path)?, before, "refusal must not write");
    // The same draft can open as the released schema.
    Store::open(f.path.clone(), &V1).await?.close().await?;

    // An upgrade into the draft builds the same objects as a new file.
    Store::open(f.path.clone(), &V2_DRAFT)
        .await?
        .close()
        .await?;
    let store = Store::open(f.path.clone(), &V2_DRAFT).await?;
    assert_eq!(count(&store).await, 1);
    store.close().await?;

    Connection::open(&f.path)?.execute_batch("CREATE VIEW bodies AS SELECT body FROM notes")?;
    let extra = Store::open(f.path.clone(), &V2_DRAFT)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(
        extra.contains("view bodies is not in this build"),
        "{extra}"
    );
    Ok(())
}

/// Set in `.cargo/config.toml`. With the counters on, every allocation takes one
/// process-wide mutex and connections to different databases block each other.
#[test]
fn sqlite_is_built_without_allocation_counters() -> Result<()> {
    let db = Connection::open_in_memory()?;
    let off: bool = db.query_row(
        "SELECT sqlite_compileoption_used('DEFAULT_MEMSTATUS=0')",
        [],
        |row| row.get(0),
    )?;
    assert!(off, "LIBSQLITE3_FLAGS from .cargo/config.toml is missing");
    Ok(())
}

#[tokio::test]
async fn writer_enforces_durable_wal_settings_and_readers_are_read_only() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let settings = store
        .write(|tx| -> Result<(String, i64, i64, i64)> {
            Ok((
                tx.query_row("PRAGMA journal_mode", [], |row| row.get(0))?,
                tx.query_row("PRAGMA synchronous", [], |row| row.get(0))?,
                tx.query_row("PRAGMA fullfsync", [], |row| row.get(0))?,
                tx.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?,
            ))
        })
        .await?;
    assert_eq!(settings, ("wal".into(), 2, 1, 1));
    let refused = store
        .read(|db| -> Result<usize> {
            Ok(db.execute("INSERT INTO notes (body) VALUES ('x')", [])?)
        })
        .await;
    assert!(refused.is_err());
    assert_eq!(count(&store).await, 0);
    store.close().await
}

#[tokio::test]
async fn errors_and_panics_roll_back_and_the_writer_keeps_working() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let failed: Result<()> = store
        .write(|tx| {
            tx.execute("INSERT INTO notes (body) VALUES ('lost')", [])?;
            bail!("precondition failed")
        })
        .await;
    assert_eq!(failed.unwrap_err().to_string(), "precondition failed");
    let panicked: Result<()> = store
        .write(|tx| {
            tx.execute("INSERT INTO notes (body) VALUES ('lost too')", [])?;
            panic!("bug in a write closure")
        })
        .await;
    assert_eq!(
        panicked.unwrap_err().to_string(),
        "The SQLite write was aborted"
    );
    assert_eq!(count(&store).await, 0);
    add(&store, "kept").await?;
    assert_eq!(count(&store).await, 1);
    store.close().await
}

#[tokio::test]
async fn domain_errors_pass_through_unchanged() -> Result<()> {
    use crate::domain_error::{DomainError, ErrorKind};
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let conflict = store
        .write(|tx| -> Result<(), DomainError> {
            tx.execute("INSERT INTO notes (body) VALUES ('lost')", [])
                .map_err(anyhow::Error::from)?;
            Err(DomainError::conflict("The note changed"))
        })
        .await
        .unwrap_err();
    assert_eq!(conflict.kind, ErrorKind::Conflict);
    assert_eq!(conflict.body.error, "The note changed");
    let missing = store
        .read(|db| -> Result<String, DomainError> {
            db.query_row("SELECT body FROM notes WHERE id=7", [], |row| row.get(0))
                .optional()
                .map_err(anyhow::Error::from)?
                .ok_or_else(DomainError::missing)
        })
        .await
        .unwrap_err();
    assert_eq!(missing.kind, ErrorKind::NotFound);
    assert_eq!(count(&store).await, 0);
    store.close().await
}

#[tokio::test]
async fn after_commit_hooks_run_in_order_only_for_committed_writes() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel::<&'static str>();
    let rolled_back = events.clone();
    let _: Result<()> = store
        .write(move |tx| {
            tx.after_commit(move || {
                let _ = rolled_back.send("never");
            });
            bail!("rolled back")
        })
        .await;
    let reader = store.clone();
    let visible = Arc::new(AtomicUsize::new(usize::MAX));
    let seen = visible.clone();
    store
        .write(move |tx| -> Result<()> {
            tx.execute("INSERT INTO notes (body) VALUES ('published')", [])?;
            let first = events.clone();
            tx.after_commit(move || {
                // The commit is durable and visible to a fresh connection here.
                let db = open_reader(&reader.path(), &V1).unwrap();
                let n: i64 = db
                    .query_row("SELECT count(*) FROM notes", [], |row| row.get(0))
                    .unwrap();
                seen.store(n as usize, Ordering::Release);
                let _ = first.send("first");
            });
            tx.after_commit(move || {
                let _ = events.send("second");
            });
            Ok(())
        })
        .await?;
    // A panicking subscriber cannot undo or fail the commit it follows.
    store
        .write(|tx| -> Result<()> {
            tx.execute("INSERT INTO notes (body) VALUES ('still committed')", [])?;
            tx.after_commit(|| panic!("subscriber bug"));
            Ok(())
        })
        .await?;
    assert_eq!(count(&store).await, 2);
    assert_eq!(received.recv().await, Some("first"));
    assert_eq!(received.recv().await, Some("second"));
    assert_eq!(received.recv().await, None);
    assert_eq!(visible.load(Ordering::Acquire), 1);
    store.close().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_read_modify_writes_never_lose_an_update() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let mut tasks = tokio::task::JoinSet::new();
    for task in 0..8 {
        let store = store.clone();
        tasks.spawn(async move {
            for _ in 0..25 {
                let priority = if task % 2 == 0 {
                    Priority::Foreground
                } else {
                    Priority::Background
                };
                store
                    .write_with(priority, |tx| -> Result<()> {
                        let n: i64 = tx.query_row("SELECT n FROM counter", [], |row| row.get(0))?;
                        tx.execute("UPDATE counter SET n=?1", [n + 1])?;
                        Ok(())
                    })
                    .await
                    .unwrap();
            }
        });
    }
    while let Some(task) = tasks.join_next().await {
        task?;
    }
    let n: i64 = store
        .read(|db| -> Result<i64> {
            Ok(db.query_row("SELECT n FROM counter", [], |row| row.get(0))?)
        })
        .await?;
    assert_eq!(n, 200);
    store.close().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn foreground_writes_overtake_queued_background_writes() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let (entered, running) = std::sync::mpsc::channel::<()>();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let blocker = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .write(move |_| -> Result<()> {
                    entered.send(()).unwrap();
                    gate.recv().unwrap();
                    Ok(())
                })
                .await
        }
    });
    tokio::task::spawn_blocking(move || running.recv().unwrap()).await?;
    // Queue order: three background writes, then one foreground write.
    let mut queued = Vec::new();
    for (priority, body) in [
        (Priority::Background, "import 1"),
        (Priority::Background, "import 2"),
        (Priority::Background, "import 3"),
        (Priority::Foreground, "edit"),
    ] {
        let store = store.clone();
        queued.push(tokio::spawn(async move {
            store
                .write_with(priority, move |tx| -> Result<()> {
                    tx.execute("INSERT INTO notes (body) VALUES (?1)", [body])?;
                    Ok(())
                })
                .await
        }));
        // Let each write reach its lane before the next one is queued.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    release.send(()).unwrap();
    blocker.await??;
    for write in queued {
        write.await??;
    }
    let order: Vec<String> = store
        .read(|db| -> Result<Vec<String>> {
            let mut rows = db.prepare("SELECT body FROM notes ORDER BY id")?;
            Ok(rows
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    assert_eq!(order, ["edit", "import 1", "import 2", "import 3"]);
    store.close().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_sees_one_snapshot_while_writes_commit() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    add(&store, "before").await?;
    let (first_done, first) = std::sync::mpsc::channel::<()>();
    let (resume, resumed) = std::sync::mpsc::channel::<()>();
    let reading = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .read(move |db| -> Result<(i64, i64)> {
                    let count = |db: &Connection| {
                        db.query_row("SELECT count(*) FROM notes", [], |row| row.get(0))
                    };
                    let before = count(db)?;
                    first_done.send(()).unwrap();
                    resumed.recv().unwrap();
                    Ok((before, count(db)?))
                })
                .await
        }
    });
    tokio::task::spawn_blocking(move || first.recv().unwrap()).await?;
    add(&store, "during").await?;
    resume.send(()).unwrap();
    assert_eq!(reading.await??, (1, 1));
    assert_eq!(count(&store).await, 2);
    store.close().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_read_is_interrupted_and_its_connection_stays_usable() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let (started, running) = std::sync::mpsc::channel::<()>();
    let (finished, outcome) = std::sync::mpsc::channel::<bool>();
    let read = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .read(move |db| -> Result<()> {
                    started.send(()).unwrap();
                    // Runs for minutes unless SQLite is interrupted.
                    let result: rusqlite::Result<i64> = db.query_row(
                        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n \
                         WHERE i < 4000000000) SELECT count(*) FROM n",
                        [],
                        |row| row.get(0),
                    );
                    let interrupted = matches!(
                        &result,
                        Err(rusqlite::Error::SqliteFailure(error, _))
                            if error.code == rusqlite::ErrorCode::OperationInterrupted
                    );
                    finished.send(interrupted).unwrap();
                    result?;
                    Ok(())
                })
                .await
        }
    });
    tokio::task::spawn_blocking(move || running.recv().unwrap()).await?;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let cancelled = Instant::now();
    read.abort();
    assert!(read.await.unwrap_err().is_cancelled());
    let interrupted =
        tokio::task::spawn_blocking(move || outcome.recv_timeout(Duration::from_secs(10)).unwrap())
            .await?;
    assert!(interrupted, "the running query must be interrupted");
    assert!(cancelled.elapsed() < Duration::from_secs(10));
    // Every pooled connection is back in autocommit and answers queries.
    for _ in 0..READ_POOL_SIZE * 2 {
        assert_eq!(count(&store).await, 0);
    }
    add(&store, "after").await?;
    store.close().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_cancelled_while_queued_never_runs() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let (entered, running) = std::sync::mpsc::channel::<()>();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let blocker = tokio::spawn({
        let store = store.clone();
        async move {
            store
                .write(move |_| -> Result<()> {
                    entered.send(()).unwrap();
                    gate.recv().unwrap();
                    Ok(())
                })
                .await
        }
    });
    tokio::task::spawn_blocking(move || running.recv().unwrap()).await?;
    let queued = tokio::spawn({
        let store = store.clone();
        async move { add(&store, "abandoned").await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    queued.abort();
    assert!(queued.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();
    blocker.await??;
    add(&store, "kept").await?;
    let bodies: Vec<String> = store
        .read(|db| -> Result<Vec<String>> {
            let mut rows = db.prepare("SELECT body FROM notes ORDER BY id")?;
            Ok(rows
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    assert_eq!(bodies, ["kept"]);
    store.close().await
}

#[tokio::test]
async fn a_write_keeps_one_start_time() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let before = Utc::now();
    let (first, second) = store
        .write(|tx| -> Result<_> {
            let first = tx.now();
            std::thread::sleep(Duration::from_millis(5));
            Ok((first, tx.now()))
        })
        .await?;
    assert_eq!(first, second);
    assert!(first >= before && first <= Utc::now());
    store.close().await
}

#[tokio::test]
async fn close_finishes_queued_writes_and_rejects_later_calls() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let pending: Vec<_> = (0..20)
        .map(|_| {
            let store = store.clone();
            tokio::spawn(async move { add(&store, "queued").await })
        })
        .collect();
    tokio::task::yield_now().await;
    store.close().await?;
    let committed = futures_count(pending).await;
    let closed = add(&store, "late").await.unwrap_err();
    assert_eq!(closed.to_string(), "The library is closed");
    assert!(
        store
            .read(|_| -> Result<()> { Ok(()) })
            .await
            .unwrap_err()
            .to_string()
            .contains("closed")
    );
    // The file is complete without its WAL and holds exactly the acknowledged writes.
    assert_eq!(wal_len(&f.path), 0);
    let db = Connection::open(&f.path)?;
    let stored: i64 = db.query_row("SELECT count(*) FROM notes", [], |row| row.get(0))?;
    assert_eq!(stored, committed);
    assert_eq!(
        db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?,
        "ok"
    );
    Ok(())
}

async fn futures_count(pending: Vec<tokio::task::JoinHandle<Result<i64>>>) -> i64 {
    let mut committed = 0;
    for write in pending {
        if write.await.unwrap().is_ok() {
            committed += 1;
        }
    }
    committed
}

#[tokio::test]
async fn passive_checkpoints_keep_the_wal_bounded() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    let payload = "x".repeat(8_000);
    for _ in 0..CHECKPOINT_COMMIT_INTERVAL * 3 {
        let payload = payload.clone();
        store
            .write(move |tx| -> Result<()> {
                tx.execute("INSERT INTO notes (body) VALUES (?1)", [payload])?;
                Ok(())
            })
            .await?;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while store.checkpoints() == 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(store.checkpoints() > 0, "no passive checkpoint ran");
    // Far below the ~3 MiB the inserts wrote: the WAL was reused after checkpoints.
    assert!(wal_len(&f.path) < 3 * CHECKPOINT_WAL_BYTES);
    store.close().await
}

#[tokio::test]
async fn dropping_the_last_handle_stops_the_writer_and_closes_the_file() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &V1).await?;
    add(&store, "kept").await?;
    let queue = Arc::downgrade(&store.current().queue);
    drop(store);
    // The writer thread holds the last reference to the queue until it exits.
    let deadline = Instant::now() + Duration::from_secs(10);
    while queue.strong_count() > 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        queue.strong_count(),
        0,
        "the writer thread is still running"
    );
    assert_eq!(wal_len(&f.path), 0);
    let store = Store::open(f.path.clone(), &V1).await?;
    assert_eq!(count(&store).await, 1);
    store.close().await
}

fn folded(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE players (
             name TEXT NOT NULL,
             name_key TEXT GENERATED ALWAYS AS (nd_lower(name)) STORED
         ) STRICT;
         CREATE UNIQUE INDEX players_name ON players (nd_lower(name));",
    )?;
    Ok(())
}

static FOLDED: Schema = Schema {
    application_id: APP,
    steps: &[folded],
    functions: functions::register,
    latest_unreleased: false,
};

#[tokio::test]
async fn schema_functions_back_indexes_and_generated_columns_on_every_connection() -> Result<()> {
    let f = fixture();
    let store = Store::open(f.path.clone(), &FOLDED).await?;
    let insert = |name: &'static str| {
        let store = store.clone();
        async move {
            store
                .write(move |tx| -> Result<()> {
                    tx.execute("INSERT INTO players (name) VALUES (?1)", [name])?;
                    Ok(())
                })
                .await
        }
    };
    insert("Jörg MÜLLER").await?;
    // SQLite's own lower() only folds ASCII and would accept this duplicate.
    assert!(insert("jörg müller").await.is_err());
    insert("Jorg Muller").await?;
    let (key, uses_index) = store
        .read(|db| -> Result<(String, bool)> {
            let key = db.query_row(
                "SELECT name_key FROM players WHERE nd_lower(name)=nd_lower(?1)",
                ["JÖRG müller"],
                |row| row.get(0),
            )?;
            let plan: String = db.query_row(
                "EXPLAIN QUERY PLAN SELECT name FROM players WHERE nd_lower(name)=?1",
                ["x"],
                |row| row.get(3),
            )?;
            Ok((key, plan.contains("players_name")))
        })
        .await?;
    assert_eq!(key, "jörg müller");
    assert!(
        uses_index,
        "the folded lookup must use the expression index"
    );
    store.close().await?;

    // A connection without the functions cannot write through the index.
    let plain = Connection::open(&f.path)?;
    assert!(
        plain
            .execute("INSERT INTO players (name) VALUES ('Ada')", [])
            .is_err()
    );
    Ok(())
}

#[test]
fn reports_the_linked_sqlite_version() {
    assert_eq!(sqlite_version(), "3.51.3");
    ensure_supported_sqlite().unwrap();
}

mod scheduling;
