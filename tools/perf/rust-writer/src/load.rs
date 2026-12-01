//! Foreground storage latency while replaying parsed SGFs and snapshotting a live database.
use super::{Db, Mutation, Result, Writer, mutation};
use serde_json::value::RawValue;
use sqlx::Connection;
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, mpsc, oneshot, watch};

type Match = (i32, String, Box<RawValue>);

async fn insert_match(db: &mut Db, (id, sgf, positions): Match) -> Result<()> {
    macro_rules! insert {
        ($db:expr, $begin:literal, $rows:literal) => {{
            let mut tx = $db.begin_with($begin).await?;
            sqlx::query("INSERT INTO match_record VALUES ($1,$2)")
                .bind(id)
                .bind(sgf)
                .execute(&mut *tx)
                .await?;
            let result = sqlx::query($rows)
                .bind(id)
                .bind(positions.get())
                .execute(&mut *tx)
                .await?;
            assert_eq!(result.rows_affected(), 460);
            tx.commit().await?;
        }};
    }
    match db {
        Db::Pg(db) => insert!(
            db,
            "BEGIN",
            "INSERT INTO decision SELECT $1,(v->>0)::int,v->>3,v->>4,v::text FROM json_array_elements($2::text::json) v"
        ),
        Db::Lite(db) => insert!(
            db,
            "BEGIN IMMEDIATE",
            "INSERT INTO decision SELECT $1,json_extract(value,'$[0]'),json_extract(value,'$[3]'),json_extract(value,'$[4]'),value FROM json_each($2)"
        ),
    }
    Ok(())
}

async fn import(
    writer: Writer,
    fixture: PathBuf,
    first: i32,
    count: i32,
    mut snapshot_after: Option<(i32, oneshot::Sender<()>)>,
) -> Result<()> {
    let (send, mut recv) = mpsc::channel(2);
    let parser = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut child = Command::new(fixture)
            .args([first.to_string(), count.to_string()])
            .stdout(Stdio::piped())
            .spawn()?;
        let result = (|| -> Result<()> {
            for line in BufReader::new(child.stdout.take().unwrap()).lines() {
                send.blocking_send(serde_json::from_str::<Match>(&line?)?)?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        result?;
        if !status.success() {
            return Err("fixture parser failed".into());
        }
        Ok(())
    });
    let mut next = first;
    while let Some(record) = recv.recv().await {
        assert_eq!(record.0, next);
        insert_match(&mut *writer.lock().await, record).await?;
        next += 1;
        if snapshot_after
            .as_ref()
            .is_some_and(|(threshold, _)| next - first == *threshold)
            && let Some((_, signal)) = snapshot_after.take()
        {
            let _ = signal.send(());
        }
    }
    parser.await??;
    assert_eq!(next, first + count);
    Ok(())
}

async fn page(db: &mut Db, seq: i32, seed: i32) -> Result<()> {
    let key = 1 + seq.wrapping_mul(37) % seed;
    let offset = seq.wrapping_mul(19) % 436;
    const SQL: &str = "SELECT ordinal, board, context FROM decision WHERE match_key=$1 AND ordinal >= $2 ORDER BY ordinal LIMIT 25";
    macro_rules! fetch {
        ($db:expr) => {
            sqlx::query_as::<_, (i32, String, String)>(SQL)
                .bind(key)
                .bind(offset)
                .fetch_all($db)
                .await?
        };
    }
    let rows = match db {
        Db::Pg(db) => fetch!(db),
        Db::Lite(db) => fetch!(db),
    };
    assert_eq!(rows.len(), 25);
    for (i, (ord, board, context)) in rows.iter().enumerate() {
        assert_eq!(*ord, offset + i as i32);
        assert!(!board.is_empty() && !context.is_empty());
    }
    Ok(())
}

async fn backup(root: PathBuf, pg: bool, bin: PathBuf) -> Result<(Instant, Instant)> {
    if pg {
        let Db::Pg(mut conn) = Db::open_named(&root, "postgres", true, "trial").await? else {
            unreachable!()
        };
        let mut snapshot = conn
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?;
        let id: String = sqlx::query_scalar("SELECT pg_export_snapshot()")
            .fetch_one(&mut *snapshot)
            .await?;
        let start = Instant::now();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let status = Command::new(bin.join("pg_dump"))
                .arg("-h")
                .arg(&root)
                .args([
                    "-p",
                    "5432",
                    "-U",
                    "probe",
                    "-d",
                    "trial",
                    "-Fc",
                    "-Z0",
                    "--snapshot",
                    &id,
                    "-f",
                ])
                .arg(root.join("snapshot.dump"))
                .status()?;
            if !status.success() {
                return Err("pg_dump failed".into());
            }
            Ok(())
        })
        .await??;
        snapshot.commit().await?;
        Ok((start, Instant::now()))
    } else {
        tokio::task::spawn_blocking(move || -> Result<_> {
            let from = rusqlite::Connection::open_with_flags(
                root.join("trial.sqlite"),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            from.execute_batch("BEGIN; SELECT id FROM note")?;
            let start = Instant::now();
            let mut to = rusqlite::Connection::open(root.join("snapshot.sqlite"))?;
            to.execute_batch("PRAGMA synchronous=FULL; PRAGMA fullfsync=ON")?;
            {
                let copy = rusqlite::backup::Backup::new(&from, &mut to)?;
                assert_eq!(copy.step(-1)?, rusqlite::backup::StepResult::Done);
            }
            to.close().map_err(|(_, e)| e)?;
            from.execute_batch("COMMIT")?;
            Ok((start, Instant::now()))
        })
        .await?
    }
}

struct Row {
    op: &'static str,
    start: Instant,
    end: Instant,
    phases: Option<[Duration; 4]>,
}

pub(super) async fn run(args: &[String]) -> Result<()> {
    let [root, engine, mode, fixture, bin, seed, count] = args else {
        return Err("load ROOT ENGINE MODE FIXTURE PG_BIN SEED COUNT".into());
    };
    let root = Path::new(root);
    let seed: i32 = seed.parse()?;
    let count: i32 = count.parse()?;
    let combined = matches!(mode.as_str(), "both" | "midpoint");
    let snapshot_after = if mode == "midpoint" { count / 2 } else { 1 };
    let pg = engine == "postgres";
    let name = if mode == "seed" { "seed" } else { "trial" };
    let writer = Arc::new(Mutex::new(Db::open_named(root, engine, false, name).await?));
    if mode == "seed" {
        return import(writer, fixture.into(), 1, seed, None).await;
    }
    let importer = if pg {
        Arc::new(Mutex::new(Db::open_named(root, engine, false, name).await?))
    } else {
        writer.clone()
    };
    let mut reader = Db::open_named(root, engine, true, name).await?;
    let epoch = Instant::now();
    let (stop, done) = watch::channel(false);
    let notes_done = done.clone();
    let browse = tokio::spawn(async move {
        let mut rows = Vec::new();
        let mut timer = tokio::time::interval(Duration::from_millis(5));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while !*done.borrow() {
            timer.tick().await;
            let start = Instant::now();
            page(&mut reader, rows.len() as i32, seed).await?;
            rows.push(Row {
                op: "browse",
                start,
                end: Instant::now(),
                phases: None,
            });
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(rows)
    });
    let notes = tokio::spawn(async move {
        let mut rows = Vec::new();
        let mut timer = tokio::time::interval(Duration::from_millis(10));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while !*notes_done.borrow() {
            timer.tick().await;
            let seq = rows.len() as i32 + 1;
            let start = Instant::now();
            let sample = mutation(&writer, Mutation::Save(seq), seq).await?;
            rows.push(Row {
                op: "save",
                start,
                end: Instant::now(),
                phases: sample.phases,
            });
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(rows)
    });
    tokio::time::sleep(Duration::from_millis(250)).await;
    let mut rows = Vec::new();
    let (signal, ready) = oneshot::channel();
    let importing = (mode == "import" || combined).then(|| {
        let fixture = PathBuf::from(fixture);
        tokio::spawn(async move {
            let start = Instant::now();
            import(
                importer,
                fixture,
                seed + 1,
                count,
                Some((snapshot_after, signal)),
            )
            .await?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Row {
                op: "import",
                start,
                end: Instant::now(),
                phases: None,
            })
        })
    });
    if combined {
        ready.await?;
    }
    if mode == "backup" || combined {
        let (start, end) = backup(root.to_owned(), pg, bin.into()).await?;
        rows.push(Row {
            op: "backup",
            start,
            end,
            phases: None,
        });
    }
    if let Some(task) = importing {
        rows.push(task.await??);
    }
    if mode == "idle" {
        let start = Instant::now();
        tokio::time::sleep(Duration::from_secs(2)).await;
        rows.push(Row {
            op: "idle",
            start,
            end: Instant::now(),
            phases: None,
        });
    }
    stop.send(true)?;
    rows.extend(browse.await??);
    rows.extend(notes.await??);
    for row in rows {
        let p = row
            .phases
            .map(|p| p.map(|d| d.as_nanos().to_string()).join(","))
            .unwrap_or_else(|| ",,,".to_owned());
        println!(
            "{},{},{},{}",
            row.op,
            (row.start - epoch).as_nanos(),
            (row.end - epoch).as_nanos(),
            p
        );
    }
    Ok(())
}
