//! Foreground storage latency while replaying parsed SGFs and snapshotting a live database.
use super::{Db, Mutation, Result, Writer, mutation};
use serde_json::value::RawValue;
use sqlx::{Connection, QueryBuilder, Sqlite};
use std::{
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, mpsc, oneshot, watch};

type Match = (i32, String, Box<RawValue>);

enum Decisions {
    Json(Box<RawValue>),
    Bound(QueryBuilder<Sqlite>),
}

fn prepare_decisions(id: i32, positions: Box<RawValue>, bind: bool) -> Result<Decisions> {
    if !bind {
        return Ok(Decisions::Json(positions));
    }
    let raw: Vec<&RawValue> = serde_json::from_str(positions.get())?;
    let mut keys = Vec::with_capacity(raw.len());
    for record in raw {
        // The entire occurrence remains the payload. Decode just the columns used by the indexes.
        let fields: Vec<&RawValue> = serde_json::from_str(record.get())?;
        let [ordinal, _, _, board, context, _, _, _] = fields.as_slice() else {
            return Err("invalid decision field count".into());
        };
        keys.push((
            serde_json::from_str::<i32>(ordinal.get())?,
            serde_json::from_str::<String>(board.get())?,
            serde_json::from_str::<String>(context.get())?,
            record.get(),
        ));
    }
    let mut query = QueryBuilder::new("INSERT INTO decision ");
    query.push_values(keys, |mut row, (ordinal, board, context, payload)| {
        row.push_bind(id)
            .push_bind(ordinal)
            .push_bind(board)
            .push_bind(context)
            .push_bind(payload);
    });
    Ok(Decisions::Bound(query))
}

async fn insert_match(
    db: &mut Db,
    id: i32,
    sgf: String,
    positions: Decisions,
) -> Result<(Instant, Instant)> {
    macro_rules! insert {
        ($db:expr, $begin:literal, $statement:expr) => {{
            let mut tx = $db.begin_with($begin).await?;
            let began = Instant::now();
            sqlx::query("INSERT INTO match_record VALUES ($1,$2)")
                .bind(id)
                .bind(sgf)
                .execute(&mut *tx)
                .await?;
            let result = $statement.execute(&mut *tx).await?;
            if result.rows_affected() != 460 {
                return Err("incomplete imported match".into());
            }
            let executed = Instant::now();
            tx.commit().await?;
            (began, executed)
        }};
    }
    Ok(match (db, positions) {
        (Db::Pg(db), Decisions::Json(rows)) => insert!(db, "BEGIN",
            sqlx::query("INSERT INTO decision SELECT $1,(v->>0)::int,v->>3,v->>4,v::text FROM json_array_elements($2::text::json) v").bind(id).bind(rows.get())),
        (Db::Lite(db), Decisions::Json(rows)) => insert!(db, "BEGIN IMMEDIATE",
            sqlx::query("INSERT INTO decision SELECT $1,json_extract(value,'$[0]'),json_extract(value,'$[3]'),json_extract(value,'$[4]'),value FROM json_each($2)").bind(id).bind(rows.get())),
        (Db::Lite(db), Decisions::Bound(mut rows)) => insert!(db, "BEGIN IMMEDIATE", rows.build()),
        _ => return Err("bound SQLite import requires SQLite".into()),
    })
}

// A passive checkpoint uses SQLite's checkpoint lock. Only the import/note connection
// changes library rows. Coalesce kicks so a pinned backup cannot build a maintenance queue.
fn checkpoint_worker(path: PathBuf) -> (mpsc::Sender<()>, tokio::task::JoinHandle<Result<()>>) {
    let (send, mut recv) = mpsc::channel(1);
    let task = tokio::task::spawn_blocking(move || -> Result<()> {
        let db = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        db.execute_batch("PRAGMA synchronous=FULL; PRAGMA fullfsync=ON")?;
        let wal = path.with_extension("sqlite-wal");
        let checkpoint = |sql| -> Result<_> {
            let bytes = std::fs::metadata(&wal)?.len();
            let start = Instant::now();
            let (busy, frames, copied): (i32, i32, i32) =
                db.query_one(sql, [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok((
                bytes,
                busy,
                frames,
                copied,
                start.elapsed().as_micros() as u64,
            ))
        };
        let mut passes = Vec::new();
        while recv.blocking_recv().is_some() {
            passes.push(checkpoint("PRAGMA wal_checkpoint(PASSIVE)")?);
        }
        let final_pass = checkpoint("PRAGMA wal_checkpoint(FULL)")?;
        if final_pass.1 != 0 || final_pass.2 != final_pass.3 {
            return Err("final import checkpoint incomplete".into());
        }
        std::fs::write(
            path.with_extension("checkpoints.json"),
            serde_json::to_vec(&serde_json::json!({"passive":passes,"final":final_pass}))?,
        )?;
        Ok(())
    });
    (send, task)
}

async fn import(
    writer: Writer,
    fixture: PathBuf,
    first: i32,
    count: i32,
    checkpoint_path: Option<PathBuf>,
    mut snapshot_after: Option<(i32, oneshot::Sender<()>)>,
) -> Result<Vec<Row>> {
    let bind = checkpoint_path.is_some();
    let checkpoint = checkpoint_path.map(checkpoint_worker);
    let (send, mut recv) = mpsc::channel(2);
    let parser = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut child = Command::new(fixture)
            .args([first.to_string(), count.to_string()])
            .stdout(Stdio::piped())
            .spawn()?;
        let result = (|| -> Result<()> {
            for line in BufReader::new(child.stdout.take().unwrap()).lines() {
                let (id, sgf, positions) = serde_json::from_str::<Match>(&line?)?;
                send.blocking_send((id, sgf, prepare_decisions(id, positions, bind)?))?;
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
    let mut samples = Vec::with_capacity(count as usize);
    while let Some((id, sgf, positions)) = recv.recv().await {
        assert_eq!(id, next);
        let submitted = Instant::now();
        let mut connection = writer.lock().await;
        let admitted = Instant::now();
        let (began, executed) = insert_match(&mut connection, id, sgf, positions).await?;
        let committed = Instant::now();
        drop(connection);
        samples.push(Row {
            op: "match",
            start: admitted,
            end: committed,
            phases: Some([
                admitted - submitted,
                began - admitted,
                executed - began,
                committed - executed,
            ]),
        });
        next += 1;
        if let Some((send, _)) = &checkpoint
            && (next - first) % 32 == 0
        {
            // A full channel already has a checkpoint pending.
            let _ = send.try_send(());
        }
        if snapshot_after
            .as_ref()
            .is_some_and(|(threshold, _)| next - first == *threshold)
            && let Some((_, signal)) = snapshot_after.take()
        {
            let _ = signal.send(());
        }
    }
    parser.await??;
    if let Some((send, task)) = checkpoint {
        drop(send);
        task.await??;
    }
    assert_eq!(next, first + count);
    Ok(samples)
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
    let bind = engine == "sqlite-prepared";
    if bind && let Db::Lite(db) = &mut *writer.lock().await {
        sqlx::query("PRAGMA cache_size=-16384")
            .execute(&mut *db)
            .await?;
        sqlx::query("PRAGMA wal_autocheckpoint=32768")
            .execute(db)
            .await?;
    }
    let checkpoint_path = bind.then(|| root.join(format!("{name}.sqlite")));
    if mode == "seed" {
        import(writer, fixture.into(), 1, seed, checkpoint_path, None).await?;
        return Ok(());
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
            let mut matches = import(
                importer,
                fixture,
                seed + 1,
                count,
                checkpoint_path,
                Some((snapshot_after, signal)),
            )
            .await?;
            matches.push(Row {
                op: "import",
                start,
                end: Instant::now(),
                phases: None,
            });
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(matches)
        })
    });
    if combined && ready.await.is_err() {
        // Surface the import error that prevented the snapshot trigger.
        importing.ok_or("missing import task")?.await??;
        return Err("import ended before snapshot trigger".into());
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
        rows.extend(task.await??);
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

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqliteConnection;

    #[tokio::test]
    async fn malformed_last_decision_rolls_back_the_match_and_allows_retry() -> Result<()> {
        let mut connection = SqliteConnection::connect("sqlite::memory:").await?;
        sqlx::raw_sql(
            "CREATE TABLE match_record(id INTEGER PRIMARY KEY, sgf TEXT);
             CREATE TABLE decision(match_key INTEGER REFERENCES match_record(id), ordinal INTEGER,
                 board TEXT, context TEXT, payload TEXT, PRIMARY KEY(match_key,ordinal));",
        )
        .execute(&mut connection)
        .await?;
        let mut db = Db::Lite(connection);
        for duplicate in [true, false] {
            let rows: Vec<_> = (0..460)
                .map(|i| {
                    let key = if duplicate && i == 459 { 0 } else { i };
                    serde_json::json!([key, 1, 1, "board", "context", "", [], []])
                })
                .collect();
            let raw = serde_json::value::to_raw_value(&rows)?;
            let decisions = prepare_decisions(1, raw, true)?;
            let result = insert_match(&mut db, 1, "SGF".into(), decisions).await;
            if duplicate {
                assert!(
                    result
                        .unwrap_err()
                        .downcast_ref::<sqlx::Error>()
                        .and_then(sqlx::Error::as_database_error)
                        .is_some_and(|e| e.is_unique_violation())
                );
            } else {
                result?;
            }
            let Db::Lite(conn) = &mut db else {
                unreachable!()
            };
            let (matches, decisions): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM match_record), (SELECT count(*) FROM decision)",
            )
            .fetch_one(conn)
            .await?;
            assert_eq!(
                (matches, decisions),
                if duplicate { (0, 0) } else { (1, 460) }
            );
        }
        Ok(())
    }
}
