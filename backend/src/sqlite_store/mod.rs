//! Embedded SQLite store for the main NeonDojo library.
//!
//! One dedicated thread owns the only read-write connection. Every write is a
//! closure that runs inside `BEGIN IMMEDIATE` on that thread and commits when
//! it returns `Ok`. Reads run on a bounded pool of read-only connections, each
//! inside its own snapshot. Nothing holds a transaction across an `.await`.

pub mod codec;
pub mod functions;
pub(crate) mod lock;
pub(crate) mod sql;
mod timing;

use anyhow::{Context, Result, anyhow, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, InterruptHandle, OpenFlags, Transaction, TransactionBehavior};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::Deref,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{SyncSender, TrySendError, sync_channel},
    },
    thread::JoinHandle,
};
use timing::Timing;
use tokio::sync::{Semaphore, oneshot};

const BUSY_TIMEOUT_MS: u32 = 5_000;
const READ_POOL_SIZE: u32 = 4;
/// Fallback only. The passive checkpoint below normally keeps the WAL shorter,
/// so the writer's own commit rarely pays for a checkpoint with `fullfsync`.
const WAL_AUTOCHECKPOINT_PAGES: u32 = 2_000;
const CHECKPOINT_COMMIT_INTERVAL: u32 = 128;
/// 1,024 WAL frames of one 4 KiB page and its 24-byte header.
const CHECKPOINT_WAL_BYTES: u64 = 1_024 * (4_096 + 24);
/// SQLite 3.51.3 fixed the WAL-reset bug. Shipped builds must link it or newer.
const MIN_SQLITE_VERSION: i32 = 3_051_003;

/// One schema version: runs inside the upgrade transaction.
pub type SchemaStep = fn(&Transaction<'_>) -> Result<()>;

/// Identity and version history of a library file. `steps[n]` upgrades a
/// library from `user_version` n to n+1. Released steps are immutable.
pub struct Schema {
    pub application_id: i32,
    pub steps: &'static [SchemaStep],
    /// Registers the SQL functions the schema uses in indexes, generated
    /// columns, triggers and queries. Runs on every connection before any
    /// statement touches the schema. See [`functions::register`].
    pub functions: fn(&Connection) -> rusqlite::Result<()>,
    /// The last step is a draft that may still change without a new version.
    /// A file at the latest version must then hold exactly the objects the
    /// steps build now; a file from an earlier draft is refused at open
    /// instead of failing on the first query that needs a changed object.
    pub latest_unreleased: bool,
}

/// Which lane a write waits in. Foreground writes overtake queued background
/// writes, so an edit never waits behind a backlog of import or worker commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Foreground,
    Background,
}

/// The open write transaction handed to a [`Store::write`] closure.
pub struct WriteTx<'c> {
    tx: Transaction<'c>,
    started: DateTime<Utc>,
    after_commit: Vec<Box<dyn FnOnce() + Send>>,
}

impl WriteTx<'_> {
    /// Transaction start time, constant for the whole write like PostgreSQL's `now()`.
    pub fn now(&self) -> DateTime<Utc> {
        self.started
    }

    /// Run `hook` on the writer thread once this transaction has committed.
    /// Use it to publish events, so no subscriber sees an uncommitted change.
    pub fn after_commit(&mut self, hook: impl FnOnce() + Send + 'static) {
        self.after_commit.push(Box::new(hook));
    }
}

impl<'c> Deref for WriteTx<'c> {
    type Target = Transaction<'c>;

    fn deref(&self) -> &Self::Target {
        &self.tx
    }
}

type Job = Box<dyn FnOnce(&mut Connection) -> bool + Send>;

#[derive(Default)]
struct Lanes {
    foreground: VecDeque<Job>,
    background: VecDeque<Job>,
    closed: bool,
}

/// Shared by the handles and the writer thread. The thread owns no reference
/// to [`Inner`], so dropping the last [`Store`] stops it.
#[derive(Default)]
struct Queue {
    lanes: Mutex<Lanes>,
    ready: Condvar,
    checkpoints: AtomicU64,
}

impl Queue {
    fn close(&self) {
        lock(&self.lanes).closed = true;
        self.ready.notify_all();
    }
}

struct Readers {
    path: PathBuf,
    schema: &'static Schema,
    permits: Arc<Semaphore>,
    idle: Mutex<Vec<Connection>>,
    closed: AtomicBool,
}

struct Inner {
    path: PathBuf,
    queue: Arc<Queue>,
    writer: Mutex<Option<JoinHandle<()>>>,
    readers: Readers,
}

/// Handle to an open library. Cheap to clone. Call [`Store::close`] before
/// replacing or deleting the file directly, or [`Store::replace`] to switch
/// every clone atomically onto a replacement file.
#[derive(Clone)]
pub struct Store {
    /// Serializes Anki snapshot reads through recording their note modification times.
    pub(crate) anki_export_order: Arc<tokio::sync::Mutex<()>>,
    inner: Arc<RwLock<Arc<Inner>>>,
}

/// Outcome of validating a standalone backup snapshot against a [`Schema`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SnapshotSchema {
    Compatible,
    Incompatible(String),
    Foreign(String),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why a library file could not be opened, for callers that explain it in
/// the user's language. The English text is the error's display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// The file or its enclosing volume is unavailable.
    Missing {
        path: PathBuf,
    },
    /// A new library must never replace an existing file.
    AlreadyExists {
        path: PathBuf,
    },
    /// Another window or process holds the library's lock.
    AlreadyOpen {
        path: PathBuf,
    },
    /// The library's folder is on a network volume.
    NetworkVolume {
        folder: PathBuf,
    },
    /// The file belongs to another application.
    NotALibrary,
    /// The caller needs explicit consent before changing the library format.
    UpgradeRequired {
        found: i32,
        supported: i32,
    },
    /// A newer NeonDojo wrote the file.
    Newer {
        found: i32,
        supported: i32,
    },
    /// The file carries NeonDojo's id but no schema version.
    Unsupported,
    /// Another development build created the file with a different draft of
    /// the unreleased schema.
    OtherDraft {
        differences: String,
    },
    SchemaMismatch {
        differences: String,
    },
    /// The volume cannot hold a write-ahead log.
    NoWal,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing { path } => {
                write!(f, "The library file {} could not be found", path.display())
            }
            Self::AlreadyOpen { path } => write!(
                f,
                "The library {} is already open in another NeonDojo window or process",
                path.display()
            ),
            Self::NetworkVolume { folder } => write!(
                f,
                "{} is on a network volume. Keep the library on a local disk.",
                folder.display()
            ),
            Self::AlreadyExists { path } => write!(f, "{} already exists", path.display()),
            Self::NotALibrary => f.write_str("This file is not a NeonDojo library"),
            Self::UpgradeRequired { found, supported } => write!(
                f,
                "Upgrading library schema {found} to {supported} requires confirmation"
            ),
            Self::Newer { found, supported } => write!(
                f,
                "This library was written by a newer NeonDojo (schema {found}, supported up to \
                 {supported})"
            ),
            Self::Unsupported => f.write_str("Unsupported NeonDojo library"),
            Self::OtherDraft { differences } => write!(
                f,
                "This library was created by another development build of NeonDojo, and its \
                 schema differs from this build's ({differences}). Open a compatible backup or create a new library file."
            ),
            Self::SchemaMismatch { differences } => write!(
                f,
                "The library schema is incomplete or invalid ({differences}). Restore a compatible backup."
            ),
            Self::NoWal => f.write_str("The library volume does not support SQLite WAL"),
        }
    }
}

impl std::error::Error for OpenError {}

impl OpenError {
    pub(crate) fn missing_if_not_found(path: &Path, error: anyhow::Error) -> anyhow::Error {
        if error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        {
            Self::Missing {
                path: path.to_path_buf(),
            }
            .into()
        } else {
            error
        }
    }
}

pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}

/// Shipped entry points call this before opening a library.
pub fn ensure_supported_sqlite() -> Result<()> {
    ensure!(
        rusqlite::version_number() >= MIN_SQLITE_VERSION,
        "NeonDojo requires SQLite 3.51.3 or later (linked SQLite {})",
        sqlite_version()
    );
    Ok(())
}

fn identity(db: &Connection) -> rusqlite::Result<(i32, i32, i64)> {
    db.query_row(
        "SELECT application_id,user_version,(SELECT count(*) FROM sqlite_schema)
         FROM pragma_application_id,pragma_user_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
}

pub(crate) fn open_writer(path: &Path, schema: &Schema) -> Result<Connection> {
    writer_for_open(path, schema, true, None)
}

pub(crate) type BeforeUpgrade = Box<dyn FnOnce(i32, i32) -> Result<()> + Send>;

/// Apply the same compatibility rules to a read-only preview and the locked writer.
pub(crate) fn validated_identity(
    db: &Connection,
    schema: &Schema,
    initialize: bool,
) -> Result<(i32, i32, i64)> {
    let latest = i32::try_from(schema.steps.len())?;
    // Decide before any pragma that would rewrite a foreign or newer file.
    let found = identity(db).map_err(|err| match err.sqlite_error_code() {
        // Any file that is not SQLite at all.
        Some(rusqlite::ErrorCode::NotADatabase) => OpenError::NotALibrary.into(),
        _ => anyhow::Error::from(err),
    })?;
    if !initialize || found != (0, 0, 0) {
        if found.0 != schema.application_id {
            return Err(OpenError::NotALibrary.into());
        }
        if found.1 > latest {
            return Err(OpenError::Newer {
                found: found.1,
                supported: latest,
            }
            .into());
        }
        if found.1 < 1 {
            return Err(OpenError::Unsupported.into());
        }
        // Pre-release builds used user_version 1 for several incompatible drafts.
        // Compare that version even after release, including before an upgrade.
        if found.1 == 1
            || schema.application_id == crate::library::APPLICATION_ID
            || (schema.latest_unreleased && found.1 == latest)
        {
            ensure_schema_objects(db, schema, found.1 as usize)?;
        }
    }
    Ok(found)
}

fn writer_for_open(
    path: &Path,
    schema: &Schema,
    initialize: bool,
    before_upgrade: Option<BeforeUpgrade>,
) -> Result<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    if initialize {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let mut db = Connection::open_with_flags(path, flags).map_err(|error| {
        if !initialize
            && error.sqlite_error_code() == Some(rusqlite::ErrorCode::CannotOpen)
            && matches!(path.try_exists(), Ok(false))
        {
            OpenError::Missing {
                path: path.to_path_buf(),
            }
            .into()
        } else {
            anyhow::Error::from(error)
        }
    })?;
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; PRAGMA trusted_schema=OFF;"
    ))?;
    (schema.functions)(&db)?;
    let latest = i32::try_from(schema.steps.len())?;
    let found = validated_identity(&db, schema, initialize)?;
    if (1..latest).contains(&found.1)
        && let Some(before_upgrade) = before_upgrade
    {
        before_upgrade(found.1, latest)?;
    }
    db.execute_batch("PRAGMA page_size=4096; PRAGMA foreign_keys=ON;")?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    if mode != "wal" {
        return Err(OpenError::NoWal.into());
    }
    db.execute_batch(&format!(
        "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA cache_size=-16384; \
         PRAGMA temp_store=MEMORY; PRAGMA wal_autocheckpoint={WAL_AUTOCHECKPOINT_PAGES};"
    ))?;
    if found.1 < latest {
        // One transaction: an interrupted upgrade leaves the previous version intact.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = identity(&tx)?;
        ensure!(
            current == found,
            "The library changed while it was being opened"
        );
        if current == (0, 0, 0) {
            tx.pragma_update(None, "application_id", schema.application_id)?;
        }
        for (index, step) in schema.steps.iter().enumerate().skip(current.1 as usize) {
            step(&tx).with_context(|| format!("Library schema step {}", index + 1))?;
        }
        if current.1 > 0
            && (schema.latest_unreleased || schema.application_id == crate::library::APPLICATION_ID)
        {
            // Validate the upgraded objects before committing the new version.
            ensure_schema_objects(&tx, schema, latest as usize)?;
        }
        tx.pragma_update(None, "user_version", latest)?;
        tx.commit()?;
    }
    Ok(db)
}

type SchemaObjects = BTreeMap<(String, String), Option<String>>;

/// The objects a schema defines, keyed by type and name, with their SQL.
/// SQLite's own objects (autoindexes, `sqlite_sequence`, `sqlite_stat1`)
/// follow from these or from use, so they are left out.
fn schema_objects(db: &Connection) -> rusqlite::Result<SchemaObjects> {
    db.prepare(
        r"SELECT type, name, sql FROM sqlite_schema
          WHERE name NOT LIKE 'sqlite\_%' ESCAPE '\'",
    )?
    .query_map([], |row| Ok(((row.get(0)?, row.get(1)?), row.get(2)?)))?
    .collect()
}

/// Check whether a read-only backup snapshot matches `schema` (application id,
/// schema version, 4 KiB page size, and exact object set while unreleased).
pub(crate) fn validate_snapshot(db: &Connection, schema: &Schema) -> Result<SnapshotSchema> {
    let latest = i32::try_from(schema.steps.len())?;
    let found = identity(db)?;
    if found.0 != schema.application_id {
        return Ok(SnapshotSchema::Foreign(
            "This file is not a NeonDojo library".into(),
        ));
    }
    if found.1 < 1 {
        return Ok(SnapshotSchema::Incompatible(
            "Unsupported NeonDojo library".into(),
        ));
    }
    if found.1 > latest {
        return Ok(SnapshotSchema::Incompatible(format!(
            "This library was written by a newer NeonDojo (schema {}, supported up to {latest})",
            found.1
        )));
    }
    let page_size: i32 = db.pragma_query_value(None, "page_size", |row| row.get(0))?;
    if page_size != 4096 {
        return Ok(SnapshotSchema::Incompatible(format!(
            "Unsupported SQLite page size ({page_size})"
        )));
    }
    if (found.1 == 1
        || schema.latest_unreleased
        || schema.application_id == crate::library::APPLICATION_ID)
        && let Err(error) = ensure_schema_objects(db, schema, found.1 as usize)
    {
        return Ok(SnapshotSchema::Incompatible(error.to_string()));
    }
    Ok(SnapshotSchema::Compatible)
}

/// Refuse a file whose objects differ from what the steps of `schema` build
/// in a new, empty database.
fn ensure_schema_objects(db: &Connection, schema: &Schema, version: usize) -> Result<()> {
    let mut draft = Connection::open_in_memory()?;
    draft.execute_batch("PRAGMA trusted_schema=OFF;")?;
    (schema.functions)(&draft)?;
    let expected = {
        let tx = draft.transaction()?;
        for (index, step) in schema.steps[..version].iter().enumerate() {
            step(&tx).with_context(|| format!("Library schema step {}", index + 1))?;
        }
        let objects = schema_objects(&tx)?;
        tx.commit()?;
        objects
    };
    let found = schema_objects(db)?;
    if found == expected {
        return Ok(());
    }
    // The early Anki preview installed exactly the source-model tables under v1.
    if version == 1
        && schema.application_id == crate::library::APPLICATION_ID
        && schema.steps.len() > 1
    {
        draft.execute_batch(include_str!("../library/schema_v2.sql"))?;
        if found == schema_objects(&draft)? {
            return Ok(());
        }
    }
    let mut differences = Vec::new();
    for (key, sql) in &expected {
        match found.get(key) {
            None => differences.push(format!("{} {} is missing", key.0, key.1)),
            Some(stored) if stored != sql => {
                differences.push(format!("{} {} differs", key.0, key.1));
            }
            Some(_) => {}
        }
    }
    for key in found.keys().filter(|key| !expected.contains_key(*key)) {
        differences.push(format!("{} {} is not in this build", key.0, key.1));
    }
    let count = differences.len();
    differences.truncate(5);
    let more = if count > 5 {
        format!(", and {} more", count - 5)
    } else {
        String::new()
    };
    let differences = format!("{}{more}", differences.join(", "));
    Err(
        if version == 1 || (schema.latest_unreleased && version == schema.steps.len()) {
            OpenError::OtherDraft { differences }
        } else {
            OpenError::SchemaMismatch { differences }
        }
        .into(),
    )
}

pub(crate) fn open_reader(path: &Path, schema: &Schema) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    (schema.functions)(&db)?;
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; PRAGMA trusted_schema=OFF; \
         PRAGMA query_only=ON; PRAGMA cache_size=-8192; PRAGMA temp_store=MEMORY;"
    ))?;
    Ok(db)
}

fn wal_len(path: &Path) -> u64 {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    std::fs::metadata(wal).map_or(0, |meta| meta.len())
}

/// Passive checkpoints run on their own connection and thread. They never
/// block the writer; a checkpoint that finds readers in the way copies what it
/// can and the next one continues.
fn spawn_checkpointer(queue: Arc<Queue>, path: PathBuf) -> Result<SyncSender<()>> {
    let (request, requests) = sync_channel::<()>(1);
    std::thread::Builder::new()
        .name("neondojo-sqlite-checkpoint".into())
        .spawn(move || {
            let mut db = None;
            while requests.recv().is_ok() {
                if db.is_none() {
                    db = Connection::open(&path)
                        .and_then(|db| {
                            db.execute_batch(&format!(
                                "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; PRAGMA fullfsync=ON;"
                            ))?;
                            Ok(db)
                        })
                        .inspect_err(
                            |error| tracing::warn!(%error, "SQLite checkpoint connection failed"),
                        )
                        .ok();
                }
                let Some(connection) = db.as_ref() else {
                    continue;
                };
                match connection.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())) {
                    Ok(()) => {
                        queue.checkpoints.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(error) => tracing::warn!(%error, "SQLite passive checkpoint failed"),
                }
            }
        })?;
    Ok(request)
}

fn run_writer(queue: Arc<Queue>, writer_path: PathBuf, mut db: Connection) {
    let checkpoint = spawn_checkpointer(queue.clone(), writer_path.clone())
        .inspect_err(|error| tracing::warn!(%error, "SQLite checkpoint thread failed to start"))
        .ok();
    let mut commits = 0u32;
    let mut wal_floor = wal_len(&writer_path);
    loop {
        let job = {
            let mut lanes = lock(&queue.lanes);
            loop {
                if let Some(job) = lanes.foreground.pop_front() {
                    break Some(job);
                }
                if let Some(job) = lanes.background.pop_front() {
                    break Some(job);
                }
                if lanes.closed {
                    break None;
                }
                lanes = queue
                    .ready
                    .wait(lanes)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        };
        let Some(job) = job else { break };
        let committed = catch_unwind(AssertUnwindSafe(|| job(&mut db))).unwrap_or_else(|_| {
            tracing::error!("A SQLite write panicked; its transaction was rolled back");
            false
        });
        if !db.is_autocommit() {
            let _ = db.execute_batch("ROLLBACK");
        }
        if !committed {
            continue;
        }
        commits += 1;
        let wal = wal_len(&writer_path);
        wal_floor = wal_floor.min(wal);
        if commits >= CHECKPOINT_COMMIT_INTERVAL || wal - wal_floor >= CHECKPOINT_WAL_BYTES {
            commits = 0;
            wal_floor = wal;
            if let Some(checkpoint) = &checkpoint
                && let Err(TrySendError::Disconnected(())) = checkpoint.try_send(())
            {
                tracing::warn!("SQLite checkpoint thread stopped");
            }
        }
    }
    // Closing the last read-write connection checkpoints and removes the WAL.
    drop(checkpoint);
    drop(db);
}

/// Interrupts the query of a read whose caller stopped waiting. The handle is
/// only present while that read owns its connection.
struct ReadCancel(Arc<Mutex<Option<InterruptHandle>>>);

impl Drop for ReadCancel {
    fn drop(&mut self) {
        if let Some(handle) = lock(&self.0).as_ref() {
            handle.interrupt();
        }
    }
}

impl Inner {
    async fn open(
        path: PathBuf,
        schema: &'static Schema,
        initialize: bool,
        before_upgrade: Option<BeforeUpgrade>,
    ) -> Result<Arc<Self>> {
        let writer_path = path.clone();
        let db = tokio::task::spawn_blocking(move || {
            writer_for_open(&writer_path, schema, initialize, before_upgrade)
        })
        .await??;
        let inner = Arc::new(Self {
            path: path.clone(),
            queue: Arc::default(),
            writer: Mutex::new(None),
            readers: Readers {
                path: path.clone(),
                schema,
                permits: Arc::new(Semaphore::new(READ_POOL_SIZE as usize)),
                idle: Mutex::new(Vec::with_capacity(READ_POOL_SIZE as usize)),
                closed: AtomicBool::new(false),
            },
        });
        let queue = inner.queue.clone();
        let thread = std::thread::Builder::new()
            .name("neondojo-sqlite-writer".into())
            .spawn(move || run_writer(queue, path, db))?;
        *lock(&inner.writer) = Some(thread);
        Ok(inner)
    }

    async fn close(self: Arc<Self>) -> Result<()> {
        // Wait for running reads before the connections go away.
        let drained = self.readers.permits.acquire_many(READ_POOL_SIZE).await.ok();
        self.readers.closed.store(true, Ordering::Release);
        self.readers.permits.close();
        drop(drained);
        tokio::task::spawn_blocking(move || {
            drop(std::mem::take(&mut *lock(&self.readers.idle)));
            self.queue.close();
            let thread = lock(&self.writer).take();
            match thread {
                Some(thread) => thread
                    .join()
                    .map_err(|_| anyhow!("The SQLite writer thread panicked")),
                None => Ok(()),
            }
        })
        .await?
    }
}

impl Store {
    fn current(&self) -> Arc<Inner> {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Open or create the library at `path` and bring it to the latest schema version.
    pub async fn open(path: PathBuf, schema: &'static Schema) -> Result<Self> {
        Self::open_with(path, schema, true, None).await
    }

    pub(crate) async fn open_with(
        path: PathBuf,
        schema: &'static Schema,
        initialize: bool,
        before_upgrade: Option<BeforeUpgrade>,
    ) -> Result<Self> {
        let inner = Inner::open(path, schema, initialize, before_upgrade).await?;
        Ok(Self {
            inner: Arc::new(RwLock::new(inner)),
            anki_export_order: Default::default(),
        })
    }

    /// Switch every clone of this handle onto a replacement file at `path`,
    /// closing the previous writer and read connections after the swap.
    /// Callers must drain active operations before replacing.
    pub async fn replace(&self, path: PathBuf, schema: &'static Schema) -> Result<()> {
        let next = Inner::open(path, schema, false, None).await?;
        let previous = {
            let mut slot = self
                .inner
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::replace(&mut *slot, next)
        };
        previous.close().await
    }

    pub fn path(&self) -> PathBuf {
        self.current().path.clone()
    }

    /// Run `f` in one foreground write transaction. See [`Store::write_with`].
    ///
    /// Boxed, as in [`Store::read`], so callers do not hold several copies of
    /// what `f` captures in their own futures.
    pub fn write<T, E>(
        &self,
        f: impl FnOnce(&mut WriteTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> impl Future<Output = Result<T, E>> + Send
    where
        T: Send + 'static,
        E: From<anyhow::Error> + Send + 'static,
    {
        Box::pin(self.write_with(Priority::Foreground, f))
    }

    /// Queue import, derived-index and worker writes behind interactive edits.
    /// Keep lease renewal, cancellation and shutdown on the foreground lane.
    pub(crate) fn write_background<T, E>(
        &self,
        f: impl FnOnce(&mut WriteTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> impl Future<Output = Result<T, E>> + Send
    where
        T: Send + 'static,
        E: From<anyhow::Error> + Send + 'static,
    {
        Box::pin(self.write_with(Priority::Background, f))
    }

    /// Run `f` inside `BEGIN IMMEDIATE` on the writer thread. `Ok` commits,
    /// `Err` and a panic roll back. A write whose caller stopped waiting before
    /// the commit is rolled back or never started.
    ///
    /// Read every precondition inside `f`: the transaction already holds the
    /// write lock, so nothing can change between the check and the write.
    pub async fn write_with<T, E>(
        &self,
        priority: Priority,
        f: impl FnOnce(&mut WriteTx<'_>) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<anyhow::Error> + Send + 'static,
    {
        let timing = Timing::queued(
            &f,
            match priority {
                Priority::Foreground => "Foreground",
                Priority::Background => "Background",
            },
        );
        let (reply, response) = oneshot::channel::<Result<T, E>>();
        let job: Job = Box::new(move |db| {
            if reply.is_closed() {
                return false;
            }
            let mut committed = false;
            let result = (|| {
                let timing = timing.map(Timing::begin);
                let tx = db
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(anyhow::Error::from)?;
                let mut write = WriteTx {
                    tx,
                    started: Utc::now(),
                    after_commit: Vec::new(),
                };
                let value = f(&mut write)?;
                if reply.is_closed() {
                    return Err(anyhow!("SQLite write cancelled before commit").into());
                }
                let WriteTx {
                    tx, after_commit, ..
                } = write;
                tx.commit().map_err(anyhow::Error::from)?;
                committed = true;
                if let Some(timing) = timing {
                    timing.success();
                }
                for hook in after_commit {
                    // The commit is durable: a failing subscriber must not
                    // turn it into an error for the caller.
                    if catch_unwind(AssertUnwindSafe(hook)).is_err() {
                        tracing::error!("A SQLite post-commit hook panicked");
                    }
                }
                Ok(value)
            })();
            let _ = reply.send(result);
            committed
        });
        let inner = self.current();
        {
            let mut lanes = lock(&inner.queue.lanes);
            if lanes.closed {
                return Err(anyhow!("The library is closed").into());
            }
            match priority {
                Priority::Foreground => lanes.foreground.push_back(job),
                Priority::Background => lanes.background.push_back(job),
            }
        }
        inner.queue.ready.notify_one();
        response
            .await
            .unwrap_or_else(|_| Err(anyhow!("The SQLite write was aborted").into()))
    }

    /// Run `f` on a read-only connection inside one snapshot, so every query in
    /// `f` sees the same committed state. Dropping the returned future
    /// interrupts a running query.
    pub fn read<T, E>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, E> + Send + 'static,
    ) -> impl Future<Output = Result<T, E>> + Send
    where
        T: Send + 'static,
        E: From<anyhow::Error> + Send + 'static,
    {
        Box::pin(self.read_snapshot(f))
    }

    async fn read_snapshot<T, E>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T, E> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<anyhow::Error> + Send + 'static,
    {
        let timing = Timing::queued(&f, "Read");
        let closed = || anyhow!("The library is closed");
        let inner = self.current();
        let permit = inner
            .readers
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| closed())?;
        let interrupt = Arc::new(Mutex::new(None));
        let cancel = ReadCancel(interrupt.clone());
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let readers = &inner.readers;
            if readers.closed.load(Ordering::Acquire) {
                return Err(closed().into());
            }
            let db = match lock(&readers.idle).pop() {
                Some(db) => db,
                None => open_reader(&readers.path, readers.schema)?,
            };
            {
                let mut slot = lock(&interrupt);
                // The caller may already be gone; `Arc::strong_count` drops to
                // one when its `ReadCancel` has run.
                if Arc::strong_count(&interrupt) == 1 {
                    drop(slot);
                    lock(&readers.idle).push(db);
                    return Err(anyhow!("SQLite read cancelled").into());
                }
                *slot = Some(db.get_interrupt_handle());
            }
            let timing = timing.map(Timing::begin);
            let result = db
                .execute_batch("BEGIN")
                .map_err(|error| anyhow::Error::from(error).into())
                .and_then(|()| f(&db));
            // From here on an interrupt would hit the next borrower.
            *lock(&interrupt) = None;
            let reusable = db.is_autocommit() || db.execute_batch("ROLLBACK").is_ok();
            if let Some(timing) = timing
                && result.is_ok()
                && reusable
            {
                timing.success();
            }
            if reusable && !readers.closed.load(Ordering::Acquire) {
                lock(&readers.idle).push(db);
            }
            result
        });
        let result = task
            .await
            .unwrap_or_else(|error| Err(anyhow!("SQLite read failed: {error}").into()));
        drop(cancel);
        result
    }

    /// Number of passive checkpoints completed since the library was opened.
    pub fn checkpoints(&self) -> u64 {
        self.current().queue.checkpoints.load(Ordering::Relaxed)
    }

    /// Finish queued writes, wait for running reads, and close every
    /// connection. Later calls on any clone fail with "The library is closed".
    pub async fn close(&self) -> Result<()> {
        self.current().close().await
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Without `close`, the writer still finishes queued work and exits.
        self.queue.close();
    }
}

#[cfg(test)]
mod tests;
