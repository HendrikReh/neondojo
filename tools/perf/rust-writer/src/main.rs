//! One idle and one paced block of the storage screen. The Python runner owns the fixture.
mod load;

use sqlx::{
    Connection, PgConnection, SqliteConnection,
    postgres::PgConnectOptions,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous},
};
use std::{
    error::Error,
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
const SAMPLES: i32 = 120;

enum Db {
    Pg(PgConnection),
    Lite(SqliteConnection),
}

impl Db {
    async fn open(root: &Path, variant: &str, reader: bool) -> Result<Self> {
        Self::open_named(
            root,
            variant,
            reader,
            if variant == "postgres" {
                "postgres"
            } else {
                variant
            },
        )
        .await
    }

    async fn open_named(root: &Path, variant: &str, reader: bool, name: &str) -> Result<Self> {
        if variant == "postgres" {
            let options = PgConnectOptions::new()
                .socket(root)
                .port(5432)
                .username("probe")
                .database(name);
            let mut db = PgConnection::connect_with(&options).await?;
            sqlx::query("SET jit=off").execute(&mut db).await?;
            let config: (String,String,String,String) = sqlx::query_as(
                "SELECT version(),current_setting('fsync'),current_setting('synchronous_commit'),current_setting('wal_sync_method')"
            ).fetch_one(&mut db).await?;
            assert!(config.0.contains("PostgreSQL 17.12"));
            assert_eq!(
                (&config.1[..], &config.2[..], &config.3[..]),
                ("on", "on", "fsync_writethrough")
            );
            return Ok(Self::Pg(db));
        }
        let options = SqliteConnectOptions::new()
            .filename(root.join(format!("{name}.sqlite")))
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .busy_timeout(Duration::from_secs(5))
            .foreign_keys(true)
            .pragma("fullfsync", "ON");
        let mut db = SqliteConnection::connect_with(&options).await?;
        if reader {
            sqlx::query("PRAGMA query_only=ON").execute(&mut db).await?;
        }
        let config: (String,String,i32,i32,i32) = sqlx::query_as(
            "SELECT sqlite_version(), journal_mode, synchronous, fullfsync, query_only FROM pragma_journal_mode,pragma_synchronous,pragma_fullfsync,pragma_query_only"
        ).fetch_one(&mut db).await?;
        assert_eq!(
            config,
            ("3.51.3".into(), "wal".into(), 2, 1, i32::from(reader))
        );
        Ok(Self::Lite(db))
    }

    async fn lookup(&mut self, board: &str, context: &str) -> Result<i32> {
        const SQL: &str = "SELECT id FROM occurrence WHERE board=$1 AND context=$2";
        macro_rules! lookup {
            ($db:expr) => {
                sqlx::query_scalar(SQL)
                    .bind(board)
                    .bind(context)
                    .fetch_one($db)
                    .await?
            };
        }
        Ok(match self {
            Self::Pg(db) => lookup!(db),
            Self::Lite(db) => lookup!(db),
        })
    }

    async fn search(&mut self, term: &str) -> Result<i64> {
        Ok(match self {
            Self::Pg(db) => {
                sqlx::query_scalar("SELECT count(*) FROM occurrence WHERE strpos(folded,$1)>0")
                    .bind(term)
                    .fetch_one(db)
                    .await?
            }
            Self::Lite(db) => {
                sqlx::query_scalar("SELECT count(*) FROM occurrence WHERE instr(folded,$1)>0")
                    .bind(term)
                    .fetch_one(db)
                    .await?
            }
        })
    }

    async fn write(&mut self, op: Mutation) -> Result<(Instant, Instant, Instant)> {
        macro_rules! transaction {
            ($db:expr,$begin:literal) => {{
                let mut tx = $db.begin_with($begin).await?;
                let began = Instant::now();
                match op {
                    Mutation::Note(expected) => {
                        let revision: i32 = sqlx::query_scalar(
                            "UPDATE note SET revision=revision+1 WHERE id=1 RETURNING revision",
                        )
                        .fetch_one(&mut *tx)
                        .await?;
                        assert_eq!(revision, expected);
                    }
                    Mutation::Save(expected) => {
                        let revision: i32 = sqlx::query_scalar(
                            "UPDATE note SET revision=revision+1, body=$1 WHERE id=1 AND revision=$2 RETURNING revision",
                        )
                        .bind(format!("Study note {expected}"))
                        .bind(expected - 1)
                        .fetch_one(&mut *tx)
                        .await?;
                        assert_eq!(revision, expected);
                    }
                    Mutation::Event(block, seq) => {
                        let result = sqlx::query("INSERT INTO event VALUES ($1,$2)")
                            .bind(block)
                            .bind(seq)
                            .execute(&mut *tx)
                            .await?;
                        assert_eq!(result.rows_affected(), 1);
                    }
                }
                let executed = Instant::now();
                tx.commit().await?;
                (began, executed, Instant::now())
            }};
        }
        Ok(match self {
            Self::Pg(db) => transaction!(db, "BEGIN"),
            Self::Lite(db) => transaction!(db, "BEGIN IMMEDIATE"),
        })
    }
}

enum Mutation {
    Note(i32),
    Save(i32),
    Event(i32, i32),
}
type Writer = Arc<Mutex<Db>>;

#[derive(Default)]
struct Sample {
    op: &'static str,
    seq: i32,
    total: Duration,
    // Empty fields for operations without a transaction.
    phases: Option<[Duration; 4]>,
}

async fn mutation(writer: &Writer, op: Mutation, seq: i32) -> Result<Sample> {
    Ok(timed_mutation(writer, op, seq).await?.0)
}

async fn timed_mutation(
    writer: &Writer,
    op: Mutation,
    seq: i32,
) -> Result<(Sample, Instant, Instant)> {
    let name = match op {
        Mutation::Note(_) | Mutation::Save(_) => "note",
        Mutation::Event(..) => "event",
    };
    let submitted = Instant::now();
    let mut conn = writer.lock().await;
    let admitted = Instant::now();
    let (began, executed, committed) = conn.write(op).await?;
    drop(conn);
    Ok((
        Sample {
            op: name,
            seq,
            total: committed - submitted,
            phases: Some([
                admitted - submitted,
                began - admitted,
                executed - began,
                committed - executed,
            ]),
        },
        submitted,
        committed,
    ))
}

async fn pace(epoch: Instant, seq: i32) -> Instant {
    let scheduled = epoch + Duration::from_millis(seq as u64 * 10);
    tokio::time::sleep_until(scheduled.into()).await;
    scheduled
}

async fn block(root: &Path, variant: &str, b: i32, mixed: bool) -> Result<Vec<Sample>> {
    let mut reader = Db::open(root, variant, true).await?;
    let notes = Arc::new(Mutex::new(Db::open(root, variant, false).await?));
    let events = if mixed && variant != "sqlite-single" {
        Arc::new(Mutex::new(Db::open(root, variant, false).await?))
    } else {
        Arc::clone(&notes)
    };
    let epoch = Instant::now() + Duration::from_millis(10);
    let background = mixed.then(|| {
        tokio::spawn(async move {
            let mut samples = Vec::new();
            for seq in 0..SAMPLES {
                pace(epoch, seq).await;
                samples.push(mutation(&events, Mutation::Event(b, seq), seq).await?);
            }
            Ok::<_, Box<dyn Error + Send + Sync>>(samples)
        })
    });
    let mut samples = Vec::new();
    for seq in 0..SAMPLES {
        let scheduled = if mixed {
            Some(pace(epoch, seq).await)
        } else {
            None
        };
        let idx = (seq * 313 + b * 659) % 20_000;
        let board = format!("B{}", idx % 401);
        let context = format!("C{}", idx / 401);
        let start = Instant::now();
        assert_eq!(reader.lookup(&board, &context).await?, idx);
        samples.push(Sample {
            op: "lookup",
            seq,
            total: start.elapsed(),
            ..Default::default()
        });
        let term = ["mü", "ß", "üb", "xyz"][seq as usize % 4];
        let start = Instant::now();
        assert_eq!(
            reader.search(term).await?,
            if term == "xyz" { 0 } else { 4000 }
        );
        samples.push(Sample {
            op: "substring",
            seq,
            total: start.elapsed(),
            ..Default::default()
        });
        // Fixture starts at revision 1 after the cancellation/reconnect check.
        let expected = 2 + (2 * b + i32::from(mixed)) * SAMPLES + seq;
        samples.push(mutation(&notes, Mutation::Note(expected), seq).await?);
        if let Some(at) = scheduled {
            samples.push(Sample {
                op: "tick_response",
                seq,
                total: at.elapsed(),
                ..Default::default()
            });
        }
    }
    if let Some(task) = background {
        samples.extend(task.await??);
    }
    Ok(samples)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "load") {
        return load::run(&args[1..]).await;
    }
    if args.len() != 3
        || !matches!(
            args[1].as_str(),
            "sqlite-single" | "sqlite-direct" | "postgres"
        )
    {
        return Err("expected ROOT VARIANT BLOCK".into());
    }
    let b: i32 = args[2].parse()?;
    assert!((0..6).contains(&b));
    for mixed in [false, true] {
        let samples = block(Path::new(&args[0]), &args[1], b, mixed).await?;
        let mut out = io::BufWriter::new(io::stdout().lock());
        let mode = if mixed { "mixed" } else { "idle" };
        for s in samples {
            write!(
                out,
                "{},{b},{mode},{},{},{}",
                args[1],
                s.op,
                s.seq,
                s.total.as_nanos()
            )?;
            if let Some(parts) = s.phases {
                for d in parts {
                    write!(out, ",{}", d.as_nanos())?;
                }
            } else {
                write!(out, ",,,,")?;
            }
            writeln!(out)?;
        }
        out.flush()?;
    }
    Ok(())
}
