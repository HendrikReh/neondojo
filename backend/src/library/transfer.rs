//! One-way transfer of a PostgreSQL library into a new SQLite library.
//!
//! The source is read inside one `REPEATABLE READ READ ONLY` transaction and
//! is never written. Rows go into a staging file next to the destination. The
//! staging file becomes the destination only after every table has the same
//! row count and content hash as the source, every foreign key resolves and
//! SQLite's integrity check passes. A failed transfer leaves no file behind.
//!
//! The column mapping is derived from both catalogs, so a PostgreSQL column
//! without a SQLite counterpart (or the reverse) stops the transfer before a
//! row is copied. The same comparison is the schema parity test.

use super::SCHEMA;
use crate::{schema_migrations::MIGRATOR, sqlite_store::codec::Board};
use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use rusqlite::{
    Connection, OpenFlags, params_from_iter,
    types::{Value, ValueRef},
};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Row, postgres::PgRow};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::runtime::Handle;
pub use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Rows fetched from PostgreSQL per round trip into the runtime.
const BATCH_ROWS: usize = 256;
/// Page cache of the loading connection, in KiB.
const LOAD_CACHE_KIB: i64 = 262_144;
/// Tables of the SQLite schema without a PostgreSQL table.
const TARGET_ONLY: &[&str] = &["counters"];

/// What a completed transfer copied.
#[derive(Clone, Debug)]
pub struct TransferReport {
    /// Latest migration of the source database.
    pub source_migration: i64,
    pub tables: Vec<TableReport>,
    /// Sequence positions carried over: `table.column` and the last number
    /// PostgreSQL handed out.
    pub counters: Vec<(String, i64)>,
    pub copy_time: Duration,
    pub verify_time: Duration,
    pub file_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct TableReport {
    pub name: String,
    pub rows: u64,
    /// Order-independent hash over all rows and columns, generated columns
    /// included. Equal on both sides, or the transfer fails.
    pub content_hash: String,
    pub copy_time: Duration,
}

/// How far a transfer has come.
#[derive(Clone, Debug)]
pub enum TransferProgress {
    /// `done` of `total` tables are copied; `table` is the last of them.
    Copied {
        table: TableReport,
        done: usize,
        total: usize,
    },
    /// Every table is copied, and the library is being checked.
    Verifying,
}

/// Why a transfer was refused or stopped, for callers that explain it in
/// the user's language. The English text is the error's display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    /// The caller cancelled the transfer.
    Cancelled,
    /// A file is already at the destination.
    DestinationExists { path: PathBuf },
    /// A PostgreSQL migration failed and was not repaired.
    UnfinishedMigration,
    /// The PostgreSQL library is at another migration than this build's.
    OtherMigration { found: i64, expected: i64 },
    /// The PostgreSQL and SQLite schemas differ.
    SchemaDiffers { differences: Vec<String> },
}

impl std::fmt::Display for TransferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("The transfer was cancelled"),
            Self::DestinationExists { path } => write!(f, "{} already exists", path.display()),
            Self::UnfinishedMigration => {
                f.write_str("The PostgreSQL library has an unfinished migration")
            }
            Self::OtherMigration { found, expected } => write!(
                f,
                "The PostgreSQL library is at migration {found}, and this build transfers \
                 migration {expected}. Open the library once with the matching NeonDojo build \
                 first."
            ),
            Self::SchemaDiffers { differences } => write!(
                f,
                "The SQLite schema does not match the PostgreSQL schema:\n  {}",
                differences.join("\n  ")
            ),
        }
    }
}

impl std::error::Error for TransferError {}

/// Connect to a legacy PostgreSQL library for the duration of a read-only transfer.
pub async fn transfer_url_with(
    database_url: &str,
    destination: &Path,
    progress: impl Fn(&TransferProgress) + Send + 'static,
    cancel: CancellationToken,
) -> Result<TransferReport> {
    crate::sqlite_store::ensure_supported_sqlite()?;
    let pool = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(TransferError::Cancelled.into()),
        pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(10))
            .connect(database_url) => pool.context("Could not connect to PostgreSQL")?,
    };
    let report = transfer_with(&pool, destination, progress, cancel).await;
    pool.close().await;
    report
}

/// Copy the library in `source` into a new SQLite library at `destination`.
///
/// `destination` must not exist. `progress` runs after each copied table.
pub async fn transfer(
    source: &PgPool,
    destination: &Path,
    progress: impl Fn(&TableReport) + Send + 'static,
) -> Result<TransferReport> {
    let progress = move |step: &TransferProgress| {
        if let TransferProgress::Copied { table, .. } = step {
            progress(table);
        }
    };
    transfer_with(source, destination, progress, CancellationToken::new()).await
}

/// [`transfer`], reporting each copied table and the verification, and
/// stopping with [`TransferError::Cancelled`] once `cancel` is cancelled. A
/// cancelled transfer leaves no file behind.
pub async fn transfer_with(
    source: &PgPool,
    destination: &Path,
    progress: impl Fn(&TransferProgress) + Send + 'static,
    cancel: CancellationToken,
) -> Result<TransferReport> {
    let runtime = Handle::current();
    let source = source.clone();
    let destination = destination.to_path_buf();
    tokio::task::spawn_blocking(move || run(&runtime, &source, &destination, &progress, &cancel))
        .await
        .context("The transfer stopped unexpectedly")?
}

/// Stop with [`TransferError::Cancelled`] once `cancel` is cancelled.
fn go_on(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(TransferError::Cancelled.into());
    }
    Ok(())
}

/// How a PostgreSQL column is carried into SQLite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Uuid,
    Text,
    Int2,
    Int4,
    Int8,
    Bool,
    Instant,
    Date,
    Json,
    Float,
    Bytes,
    Board,
    Dice,
    TextArray,
    IntArray,
}

impl Kind {
    fn of(pg_type: &str, column: &str) -> Option<Self> {
        Some(match (pg_type, column) {
            ("uuid", _) => Self::Uuid,
            ("text", _) => Self::Text,
            ("smallint", _) => Self::Int2,
            ("integer", _) => Self::Int4,
            ("bigint", _) => Self::Int8,
            ("boolean", _) => Self::Bool,
            ("timestamp with time zone", _) => Self::Instant,
            ("date", _) => Self::Date,
            ("jsonb", _) => Self::Json,
            ("double precision", _) => Self::Float,
            ("bytea", _) => Self::Bytes,
            ("integer[]", "board") => Self::Board,
            ("integer[]", "dice") => Self::Dice,
            ("integer[]", _) => Self::IntArray,
            ("text[]", _) => Self::TextArray,
            _ => return None,
        })
    }

    fn sqlite_type(self) -> &'static str {
        match self {
            Self::Uuid | Self::Bytes | Self::Board => "BLOB",
            Self::Text | Self::Date | Self::Json | Self::TextArray | Self::IntArray => "TEXT",
            Self::Int2 | Self::Int4 | Self::Int8 | Self::Bool | Self::Instant | Self::Dice => {
                "INTEGER"
            }
            Self::Float => "REAL",
        }
    }

    /// Expression that reads the column from PostgreSQL. JSON keeps the text
    /// PostgreSQL prints, so numbers are never reformatted.
    fn select(self, column: &str) -> String {
        match self {
            Self::Json => format!("\"{column}\"::text"),
            Self::Date => format!("to_char(\"{column}\", 'YYYY-MM-DD')"),
            _ => format!("\"{column}\""),
        }
    }

    /// SQLite columns that receive the value.
    fn targets(self, column: &str) -> Vec<String> {
        match self {
            Self::Dice => vec!["die1".into(), "die2".into()],
            _ => vec![column.into()],
        }
    }
}

#[derive(Clone, Debug)]
struct SourceColumn {
    table: String,
    name: String,
    pg_type: String,
    not_null: bool,
    generated: bool,
    /// Qualified name of the sequence that feeds the column.
    sequence: Option<String>,
}

#[derive(Clone, Debug)]
struct TargetColumn {
    name: String,
    sqlite_type: String,
    not_null: bool,
    generated: bool,
    /// `INTEGER PRIMARY KEY AUTOINCREMENT`.
    autoincrement: bool,
}

#[derive(Clone, Debug, Default)]
struct Target {
    tables: BTreeMap<String, Vec<TargetColumn>>,
    /// Names in the `counters` table.
    counters: BTreeSet<String>,
}

#[derive(Clone, Debug)]
struct Column {
    name: String,
    kind: Kind,
}

#[derive(Clone, Debug)]
struct Sequence {
    column: String,
    source: String,
    autoincrement: bool,
}

#[derive(Clone, Debug)]
struct TablePlan {
    name: String,
    stored: Vec<Column>,
    generated: Vec<Column>,
    sequences: Vec<Sequence>,
}

impl TablePlan {
    fn stored_targets(&self) -> Vec<String> {
        self.stored
            .iter()
            .flat_map(|column| column.kind.targets(&column.name))
            .collect()
    }

    fn select_sql(&self) -> String {
        let columns: Vec<String> = self
            .stored
            .iter()
            .chain(&self.generated)
            .map(|column| column.kind.select(&column.name))
            .collect();
        format!(
            "SELECT {} FROM public.\"{}\"",
            columns.join(", "),
            self.name
        )
    }

    fn insert_sql(&self) -> String {
        let targets = self.stored_targets();
        format!(
            "INSERT INTO \"{}\" ({}) VALUES ({})",
            self.name,
            quoted(&targets),
            vec!["?"; targets.len()].join(", ")
        )
    }

    fn read_back_sql(&self) -> String {
        let mut columns = self.stored_targets();
        columns.extend(self.generated.iter().map(|column| column.name.clone()));
        format!("SELECT {} FROM \"{}\"", quoted(&columns), self.name)
    }
}

fn quoted(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
    names.join(", ")
}

/// Pair every PostgreSQL column with its SQLite column, or list every
/// difference between the two schemas.
fn plan(source: &[SourceColumn], target: &Target) -> Result<Vec<TablePlan>> {
    let mut differences = Vec::new();
    let mut tables: BTreeMap<&str, Vec<&SourceColumn>> = BTreeMap::new();
    for column in source {
        tables.entry(&column.table).or_default().push(column);
    }
    for name in target.tables.keys() {
        if !tables.contains_key(name.as_str()) && !TARGET_ONLY.contains(&name.as_str()) {
            differences.push(format!("{name}: only in SQLite"));
        }
    }
    let mut counters = target.counters.clone();
    let mut plans = Vec::new();
    for (table, columns) in tables {
        let Some(target_columns) = target.tables.get(table) else {
            differences.push(format!("{table}: only in PostgreSQL"));
            continue;
        };
        let mut unmatched: BTreeMap<&str, &TargetColumn> = target_columns
            .iter()
            .map(|column| (column.name.as_str(), column))
            .collect();
        let mut plan = TablePlan {
            name: table.to_owned(),
            stored: Vec::new(),
            generated: Vec::new(),
            sequences: Vec::new(),
        };
        for column in columns {
            let name = format!("{table}.{}", column.name);
            let Some(kind) = Kind::of(&column.pg_type, &column.name) else {
                differences.push(format!("{name}: no SQLite form for {}", column.pg_type));
                continue;
            };
            let mut autoincrement = false;
            for target_name in kind.targets(&column.name) {
                let Some(found) = unmatched.remove(target_name.as_str()) else {
                    differences.push(format!("{name}: no SQLite column {target_name}"));
                    continue;
                };
                if found.sqlite_type != kind.sqlite_type() {
                    differences.push(format!(
                        "{name}: {} is stored as {}, expected {}",
                        column.pg_type,
                        found.sqlite_type,
                        kind.sqlite_type()
                    ));
                }
                if found.generated != column.generated {
                    differences.push(format!("{name}: generated on one side only"));
                }
                // SQLite reports a rowid alias as nullable.
                let nullability_known = !column.generated && !found.autoincrement;
                if nullability_known && found.not_null != column.not_null {
                    differences.push(format!("{name}: NOT NULL on one side only"));
                }
                autoincrement = found.autoincrement;
            }
            match &column.sequence {
                Some(sequence) if autoincrement || counters.remove(&name) => {
                    plan.sequences.push(Sequence {
                        column: column.name.clone(),
                        source: sequence.clone(),
                        autoincrement,
                    });
                }
                Some(_) => differences.push(format!("{name}: its sequence has no counter")),
                None if autoincrement => {
                    differences.push(format!("{name}: AUTOINCREMENT without a sequence"));
                }
                None => {}
            }
            let planned = Column {
                name: column.name.clone(),
                kind,
            };
            if column.generated {
                plan.generated.push(planned);
            } else {
                plan.stored.push(planned);
            }
        }
        for name in unmatched.keys() {
            differences.push(format!("{table}.{name}: only in SQLite"));
        }
        plans.push(plan);
    }
    for name in counters {
        differences.push(format!("counter {name}: no PostgreSQL sequence"));
    }
    if !differences.is_empty() {
        return Err(TransferError::SchemaDiffers { differences }.into());
    }
    Ok(plans)
}

async fn source_columns(source: &mut PgConnection) -> Result<Vec<SourceColumn>> {
    let rows = sqlx::query(
        "SELECT c.relname::text, a.attname::text, format_type(a.atttypid, a.atttypmod),
                a.attnotnull, a.attgenerated = 's',
                pg_get_serial_sequence(format('%I.%I', n.nspname, c.relname), a.attname)
         FROM pg_class c
         JOIN pg_namespace n ON n.oid = c.relnamespace
         JOIN pg_attribute a ON a.attrelid = c.oid
         WHERE n.nspname = 'public' AND c.relkind = 'r' AND a.attnum > 0
           AND NOT a.attisdropped AND c.relname <> '_sqlx_migrations'
         ORDER BY c.relname, a.attnum",
    )
    .fetch_all(source)
    .await
    .context("Reading the PostgreSQL catalog")?;
    rows.iter()
        .map(|row| {
            Ok(SourceColumn {
                table: row.try_get(0)?,
                name: row.try_get(1)?,
                pg_type: row.try_get(2)?,
                not_null: row.try_get(3)?,
                generated: row.try_get(4)?,
                sequence: row.try_get(5)?,
            })
        })
        .collect()
}

fn target_schema(target: &Connection) -> Result<Target> {
    let mut tables = BTreeMap::new();
    let mut names = target.prepare(
        "SELECT name, sql FROM sqlite_schema
         WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
    )?;
    let names = names
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut columns = target.prepare(
        "SELECT name, type, \"notnull\", pk, hidden FROM pragma_table_xinfo(?1) ORDER BY cid",
    )?;
    for (table, sql) in names {
        let autoincrement = sql.contains("AUTOINCREMENT");
        let columns = columns
            .query_map([&table], |row| {
                Ok(TargetColumn {
                    name: row.get(0)?,
                    sqlite_type: row.get(1)?,
                    not_null: row.get(2)?,
                    generated: row.get::<_, i64>(4)? != 0,
                    autoincrement: autoincrement && row.get::<_, i64>(3)? != 0,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tables.insert(table, columns);
    }
    let counters = target
        .prepare("SELECT name FROM counters")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Target { tables, counters })
}

/// The source must be at the migration this build knows: an older schema
/// would be missing columns, a newer one could carry data this build drops.
async fn source_migration(source: &mut PgConnection) -> Result<i64> {
    let expected = MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .max()
        .context("This build embeds no PostgreSQL migrations")?;
    let (applied, failed): (Option<i64>, i64) = sqlx::query_as(
        "SELECT max(version), count(*) FILTER (WHERE NOT success) FROM _sqlx_migrations",
    )
    .fetch_one(source)
    .await
    .context("The source is not a NeonDojo PostgreSQL library")?;
    if failed != 0 {
        return Err(TransferError::UnfinishedMigration.into());
    }
    if applied != Some(expected) {
        return Err(TransferError::OtherMigration {
            found: applied.unwrap_or(0),
            expected,
        }
        .into());
    }
    Ok(expected)
}

/// Append the SQLite values of one PostgreSQL column to `values`.
fn decode(row: &PgRow, index: usize, kind: Kind, values: &mut Vec<Value>) -> Result<()> {
    fn value<T>(source: Option<T>, convert: impl FnOnce(T) -> Value) -> Value {
        source.map_or(Value::Null, convert)
    }
    let json = |text: serde_json::Result<String>| text.map(Value::Text);
    let converted = match kind {
        Kind::Uuid => value(row.try_get::<Option<Uuid>, _>(index)?, |id| {
            Value::Blob(id.as_bytes().to_vec())
        }),
        Kind::Text | Kind::Date | Kind::Json => value(row.try_get(index)?, Value::Text),
        Kind::Int2 => value(row.try_get::<Option<i16>, _>(index)?, |n| {
            Value::Integer(n.into())
        }),
        Kind::Int4 => value(row.try_get::<Option<i32>, _>(index)?, |n| {
            Value::Integer(n.into())
        }),
        Kind::Int8 => value(row.try_get(index)?, Value::Integer),
        Kind::Bool => value(row.try_get::<Option<bool>, _>(index)?, |flag| {
            Value::Integer(flag.into())
        }),
        Kind::Instant => value(row.try_get::<Option<DateTime<Utc>>, _>(index)?, |instant| {
            Value::Integer(instant.timestamp_micros())
        }),
        Kind::Float => match row.try_get::<Option<f64>, _>(index)? {
            Some(number) if !number.is_finite() => bail!("{number} cannot be stored"),
            number => value(number, Value::Real),
        },
        Kind::Bytes => value(row.try_get(index)?, Value::Blob),
        Kind::Board => match row.try_get::<Option<Vec<i32>>, _>(index)? {
            Some(points) => {
                let board = Board::from_points(&points).map_err(|problem| anyhow!(problem))?;
                Value::Blob(board.0.iter().map(|count| *count as u8).collect())
            }
            None => Value::Null,
        },
        Kind::Dice => {
            let (first, second) = match row.try_get::<Option<Vec<i32>>, _>(index)?.as_deref() {
                Some(&[first, second]) => {
                    (Value::Integer(first.into()), Value::Integer(second.into()))
                }
                None => (Value::Null, Value::Null),
                Some(dice) => bail!("{} dice instead of two", dice.len()),
            };
            values.push(first);
            second
        }
        Kind::TextArray => match row.try_get::<Option<Vec<String>>, _>(index)? {
            Some(items) => json(serde_json::to_string(&items))?,
            None => Value::Null,
        },
        Kind::IntArray => match row.try_get::<Option<Vec<i32>>, _>(index)? {
            Some(items) => json(serde_json::to_string(&items))?,
            None => Value::Null,
        },
    };
    values.push(converted);
    Ok(())
}

/// Row count and order-independent content hashes of a table: the sum of
/// each row's truncated SHA-256, once over the stored columns and once with
/// the generated columns appended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sums {
    rows: u64,
    stored: u128,
    full: u128,
}

impl Sums {
    fn add<'a>(
        &mut self,
        stored: impl Iterator<Item = ValueRef<'a>>,
        generated: impl Iterator<Item = ValueRef<'a>>,
    ) {
        let mut hasher = Sha256::new();
        stored.for_each(|value| feed(&mut hasher, value));
        let stored = hasher.clone().finalize();
        generated.for_each(|value| feed(&mut hasher, value));
        let full = hasher.finalize();
        let truncated = |digest: &[u8]| {
            u128::from_le_bytes(digest[..16].try_into().expect("SHA-256 has 32 bytes"))
        };
        self.rows += 1;
        self.stored = self.stored.wrapping_add(truncated(&stored));
        self.full = self.full.wrapping_add(truncated(&full));
    }
}

fn feed(hasher: &mut Sha256, value: ValueRef<'_>) {
    let mut bytes = |tag: u8, bytes: &[u8]| {
        hasher.update([tag]);
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    match value {
        ValueRef::Null => bytes(0, &[]),
        ValueRef::Integer(number) => bytes(1, &number.to_le_bytes()),
        // SQLite stores -0.0 as 0.0.
        ValueRef::Real(number) => bytes(2, &(number + 0.0).to_bits().to_le_bytes()),
        ValueRef::Text(text) => bytes(3, text),
        ValueRef::Blob(blob) => bytes(4, blob),
    }
}

fn copy_table(
    runtime: &Handle,
    source: &mut PgConnection,
    target: &Connection,
    table: &TablePlan,
    cancel: &CancellationToken,
) -> Result<Sums> {
    let mut insert = target.prepare(&table.insert_sql())?;
    let select = table.select_sql();
    let mut rows = sqlx::query(&select).fetch(source);
    let mut sums = Sums::default();
    let mut stored = Vec::new();
    let mut generated = Vec::new();
    loop {
        go_on(cancel)?;
        let batch = runtime
            .block_on(async {
                let mut batch = Vec::with_capacity(BATCH_ROWS);
                while batch.len() < BATCH_ROWS {
                    match rows.try_next().await? {
                        Some(row) => batch.push(row),
                        None => break,
                    }
                }
                Ok::<_, sqlx::Error>(batch)
            })
            .with_context(|| format!("Reading {} from PostgreSQL", table.name))?;
        for row in &batch {
            stored.clear();
            generated.clear();
            let columns = table.stored.iter().chain(&table.generated);
            for (index, column) in columns.enumerate() {
                let values = if index < table.stored.len() {
                    &mut stored
                } else {
                    &mut generated
                };
                decode(row, index, column.kind, values)
                    .with_context(|| format!("Converting {}.{}", table.name, column.name))?;
            }
            sums.add(
                stored.iter().map(ValueRef::from),
                generated.iter().map(ValueRef::from),
            );
            insert
                .execute(params_from_iter(stored.iter()))
                .with_context(|| format!("Writing a row of {}", table.name))?;
        }
        if batch.len() < BATCH_ROWS {
            return Ok(sums);
        }
    }
}

fn read_back(target: &Connection, table: &TablePlan) -> Result<Sums> {
    let mut statement = target.prepare(&table.read_back_sql())?;
    let stored = table.stored_targets().len();
    let all = statement.column_count();
    let mut rows = statement.query([])?;
    let mut sums = Sums::default();
    while let Some(row) = rows.next()? {
        // Every index is below the statement's column count.
        let value = |index| row.get_ref_unwrap(index);
        sums.add((0..stored).map(value), (stored..all).map(value));
    }
    Ok(sums)
}

/// Continue PostgreSQL's sequences, so a number that was handed out once is
/// never handed out again, also when its row has been deleted since.
fn carry_sequences(
    runtime: &Handle,
    source: &mut PgConnection,
    target: &Connection,
    tables: &[TablePlan],
) -> Result<Vec<(String, i64)>> {
    let mut counters = Vec::new();
    for table in tables {
        for sequence in &table.sequences {
            let (last, called): (i64, bool) = runtime
                .block_on(
                    sqlx::query_as(&format!(
                        "SELECT last_value, is_called FROM {}",
                        sequence.source
                    ))
                    .fetch_one(&mut *source),
                )
                .with_context(|| format!("Reading sequence {}", sequence.source))?;
            let highest: Option<i64> = target.query_row(
                &format!(
                    "SELECT max(\"{}\") FROM \"{}\"",
                    sequence.column, table.name
                ),
                [],
                |row| row.get(0),
            )?;
            // An unused sequence reports the first value it will hand out.
            let issued = if called { last } else { last - 1 };
            let issued = issued.max(highest.unwrap_or(0)).max(0);
            let name = format!("{}.{}", table.name, sequence.column);
            if sequence.autoincrement {
                target.execute("DELETE FROM sqlite_sequence WHERE name = ?1", [&table.name])?;
                target.execute(
                    "INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)",
                    (&table.name, issued),
                )?;
            } else {
                let updated = target.execute(
                    "UPDATE counters SET value = ?2 WHERE name = ?1",
                    (&name, issued),
                )?;
                ensure!(updated == 1, "The library has no counter {name}");
            }
            counters.push((name, issued));
        }
    }
    Ok(counters)
}

fn set_journal_mode(target: &Connection, mode: &str) -> Result<()> {
    let active: String =
        target.pragma_update_and_check(None, "journal_mode", mode, |row| row.get(0))?;
    ensure!(
        active.eq_ignore_ascii_case(mode),
        "SQLite kept journal mode {active} instead of {mode}"
    );
    Ok(())
}

fn run(
    runtime: &Handle,
    source: &PgPool,
    destination: &Path,
    progress: &dyn Fn(&TransferProgress),
    cancel: &CancellationToken,
) -> Result<TransferReport> {
    let started = Instant::now();
    let destination_exists = || TransferError::DestinationExists {
        path: destination.to_owned(),
    };
    if destination.try_exists()? {
        return Err(destination_exists().into());
    }
    let directory = destination
        .parent()
        .context("Expected a destination file")?;
    let directory = if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    };
    let staging = tempfile::Builder::new()
        .prefix(".neondojo-transfer-")
        .tempdir_in(directory)?;
    let staged_file = staging.path().join("library.sqlite3");

    // The library creates its own file, so the result is what the app opens.
    let open_and_close =
        || runtime.block_on(async { super::open(staged_file.clone()).await?.close().await });
    open_and_close().context("Creating the SQLite library")?;
    let target = Connection::open_with_flags(
        &staged_file,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    (SCHEMA.functions)(&target)?;

    let mut snapshot = runtime
        .block_on(source.begin())
        .context("Connecting to PostgreSQL")?;
    runtime.block_on(
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *snapshot),
    )?;
    let source_migration = runtime.block_on(source_migration(&mut snapshot))?;
    let tables = plan(
        &runtime.block_on(source_columns(&mut snapshot))?,
        &target_schema(&target)?,
    )?;

    // The staging file is disposable until it is verified: load without a
    // journal or syncs, and check foreign keys once at the end.
    set_journal_mode(&target, "off")?;
    target.execute_batch(&format!(
        "PRAGMA synchronous = OFF; PRAGMA foreign_keys = OFF; PRAGMA cache_size = -{LOAD_CACHE_KIB};"
    ))?;
    target.execute_batch("BEGIN")?;
    // Rows arrive as PostgreSQL holds them, derived rows included, so no
    // trigger may guard or derive anything while they load.
    let triggers = target
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'trigger' ORDER BY name")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, _) in &triggers {
        target.execute(&format!("DROP TRIGGER \"{name}\""), [])?;
    }
    for table in &tables {
        // Rows a new library starts with come from the source instead.
        target.execute(&format!("DELETE FROM \"{}\"", table.name), [])?;
    }
    target.execute_batch("COMMIT")?;

    let mut copied = Vec::with_capacity(tables.len());
    let mut reports = Vec::with_capacity(tables.len());
    for table in &tables {
        go_on(cancel)?;
        let table_started = Instant::now();
        target.execute_batch("BEGIN")?;
        let sums = copy_table(runtime, &mut snapshot, &target, table, cancel)?;
        target.execute_batch("COMMIT")?;
        let counted: i64 = runtime.block_on(
            sqlx::query_scalar(&format!("SELECT count(*) FROM public.\"{}\"", table.name))
                .fetch_one(&mut *snapshot),
        )?;
        ensure!(
            u64::try_from(counted).ok() == Some(sums.rows),
            "{}: PostgreSQL counts {counted} rows and delivered {}",
            table.name,
            sums.rows
        );
        let report = TableReport {
            name: table.name.clone(),
            rows: sums.rows,
            content_hash: format!("{:032x}", sums.full),
            copy_time: table_started.elapsed(),
        };
        progress(&TransferProgress::Copied {
            table: report.clone(),
            done: reports.len() + 1,
            total: tables.len(),
        });
        reports.push(report);
        copied.push(sums);
    }
    target.execute_batch("BEGIN")?;
    let counters = carry_sequences(runtime, &mut snapshot, &target, &tables)?;
    for (_, sql) in &triggers {
        target.execute(sql, [])?;
    }
    target.execute_batch("COMMIT")?;
    runtime.block_on(snapshot.rollback())?;
    set_journal_mode(&target, "wal")?;
    target.execute_batch("PRAGMA synchronous = FULL")?;
    let copy_time = started.elapsed();

    // Reconcile what SQLite returns with what PostgreSQL delivered.
    go_on(cancel)?;
    progress(&TransferProgress::Verifying);
    let verify_started = Instant::now();
    for (table, copied) in tables.iter().zip(&copied) {
        go_on(cancel)?;
        let stored = read_back(&target, table)?;
        ensure!(
            stored.rows == copied.rows,
            "{}: {} rows arrived, {} are stored",
            table.name,
            copied.rows,
            stored.rows
        );
        ensure!(
            stored.stored == copied.stored,
            "{}: the stored rows differ from the PostgreSQL rows",
            table.name
        );
        ensure!(
            stored.full == copied.full,
            "{}: SQLite computes other generated columns than PostgreSQL",
            table.name
        );
    }
    let dangling = target
        .prepare("SELECT \"table\", count(*) FROM pragma_foreign_key_check GROUP BY 1 ORDER BY 1")?
        .query_map([], |row| {
            Ok(format!(
                "{} ({})",
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        dangling.is_empty(),
        "Rows refer to missing rows: {}",
        dangling.join(", ")
    );
    let integrity = target
        .prepare("PRAGMA integrity_check(20)")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        integrity == ["ok"],
        "The SQLite integrity check failed: {}",
        integrity.join("; ")
    );
    target.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
    target.close().map_err(|(_, problem)| problem)?;
    fs::File::open(&staged_file)?.sync_all()?;
    open_and_close().context("Opening the transferred library")?;
    let verify_time = verify_started.elapsed();

    for name in [
        "library.sqlite3-wal",
        "library.sqlite3-shm",
        "library.sqlite3-journal",
    ] {
        ensure!(
            !staging.path().join(name).try_exists()?,
            "{name} was left behind"
        );
    }
    go_on(cancel)?;
    let file_bytes = fs::metadata(&staged_file)?.len();
    // Publish only if the destination name is still unused.
    if let Err(failure) =
        tempfile::TempPath::try_from_path(staged_file)?.persist_noclobber(destination)
    {
        if failure.error.kind() == std::io::ErrorKind::AlreadyExists {
            return Err(destination_exists().into());
        }
        return Err(failure.error.into());
    }
    fs::File::open(directory)?.sync_all()?;
    Ok(TransferReport {
        source_migration,
        tables: reports,
        counters,
        copy_time,
        verify_time,
        file_bytes,
    })
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
