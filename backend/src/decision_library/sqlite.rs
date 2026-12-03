mod backup;
mod deletion;
mod lock;

use super::{
    Decision, LibraryMatch, MatchDetails, NEIGHBORS, Neighbors, PAGE_SIZE, ReviewTarget,
    SavedPosition,
    catalog::{self, Catalog},
    error_search::{self, ErrorProjection},
    practice::{PracticeAttempt, PracticeHistoryDay},
};
use crate::{
    annotations::AnnotationUpdate,
    databases::source_metadata,
    domain_error::DomainError,
    import::{convert_xg, parse_sgf},
    model::Position,
};
use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
use tokio::sync::{Semaphore, mpsc, oneshot};
use uuid::Uuid;

struct Match {
    id: Uuid,
    filename: String,
    hash: Vec<u8>,
    original: Vec<u8>,
    sgf: String,
    players: [String; 2],
    games: String,
    catalog: Catalog,
    errors: Vec<ErrorProjection>,
    rows: Vec<([u8; 16], String)>,
}

impl Match {
    fn prepare(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Choose a regular XG file");
        let mut original = Vec::new();
        const LIMIT: u64 = 32 * 1024 * 1024;
        file.take(LIMIT + 1).read_to_end(&mut original)?;
        ensure!(original.len() as u64 <= LIMIT, "XG file exceeds 32 MiB");
        let converted = convert_xg(&original)?;
        let parsed = parse_sgf(&converted.sgf)?;
        ensure!(
            !parsed.positions.is_empty(),
            "This XG contains no checker decisions"
        );
        let id = Uuid::new_v4();
        let mut rows = Vec::with_capacity(parsed.positions.len());
        let mut occurrences = std::collections::HashMap::with_capacity(parsed.positions.len());
        for (i, p) in parsed.positions.into_iter().enumerate() {
            let position = Position {
                id: Uuid::new_v4(),
                match_uuid: id,
                ordinal: i.try_into()?,
                game_no: p.game_no,
                ply: p.ply,
                cube_enabled: Some(p.cube_enabled),
                player: p.player,
                dice: p.dice.to_vec(),
                board: p.board,
                position_id: p.position_id,
                gnubg_match_id: p.match_id,
                notation: p.notation,
            };
            occurrences.insert((p.game_no, p.ply), position.id);
            rows.push((*position.id.as_bytes(), serde_json::to_string(&position)?));
        }
        let catalog = Catalog::prepare(&converted.sgf, id, &occurrences)?;
        let errors = catalog.error_projections(&parsed.games)?;
        Ok(Self {
            id,
            filename: path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Invalid filename")?
                .into(),
            hash: Sha256::digest(&original).to_vec(),
            original,
            catalog,
            errors,
            sgf: converted.sgf,
            players: parsed.players,
            games: serde_json::to_string(&parsed.games)?,
            rows,
        })
    }

    fn insert(&self, tx: &Transaction<'_>) -> Result<Uuid> {
        if let Some(id) = tx
            .query_row("SELECT id FROM matches WHERE hash=?1", [&self.hash], |r| {
                r.get::<_, [u8; 16]>(0)
            })
            .optional()?
        {
            return Ok(Uuid::from_bytes(id));
        }
        let id = self.id.as_bytes();
        tx.execute(
            "INSERT INTO matches(id,filename,hash,original,sgf,white,black,games,decision_count)
            VALUES(?,?,?,?,?,?,?,?,?)",
            params![
                id,
                self.filename,
                self.hash,
                self.original,
                self.sgf,
                self.players[0],
                self.players[1],
                self.games,
                self.rows.len()
            ],
        )?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO decisions(id,match_id,ordinal,position) VALUES(?,?,?,?)",
        )?;
        for (i, (target, position)) in self.rows.iter().enumerate() {
            insert.execute(params![target, id, i, position])?;
        }
        self.catalog.insert(tx, self.id)?;
        Ok(self.id)
    }
}

type Import = (Match, oneshot::Sender<Result<(Uuid, bool)>>);
enum Edit {
    Note(Uuid, AnnotationUpdate, oneshot::Sender<Result<i64>>),
    SavedPosition(Uuid, bool, oneshot::Sender<Result<()>>),
    MatchDetails(Uuid, MatchDetails, oneshot::Sender<Result<MatchDetails>>),
    DeleteMatch(Uuid, oneshot::Sender<Result<()>>),
    PracticeAttempt(PracticeAttempt, oneshot::Sender<Result<bool>>),
}

struct WriterChannels {
    imports: mpsc::Sender<Import>,
    edits: mpsc::Sender<Edit>,
}

struct Lifecycle {
    channels: Option<WriterChannels>,
    writer: Option<JoinHandle<()>>,
}

struct ReadPoolState {
    closed: bool,
    in_flight: usize,
    idle: Vec<Connection>,
}

#[derive(Clone)]
struct ReadPool {
    path: PathBuf,
    permits: Arc<Semaphore>,
    state: Arc<(Mutex<ReadPoolState>, Condvar)>,
    #[cfg(test)]
    opened_connections: Arc<AtomicUsize>,
}

impl ReadPool {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            permits: Arc::new(Semaphore::new(READ_POOL_SIZE)),
            state: Arc::new((
                Mutex::new(ReadPoolState {
                    closed: false,
                    in_flight: 0,
                    idle: Vec::with_capacity(READ_POOL_SIZE),
                }),
                Condvar::new(),
            )),
            #[cfg(test)]
            opened_connections: Arc::new(AtomicUsize::new(0)),
        }
    }

    async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow!("SQLite reader pool closed"))?;
        let path = self.path.clone();
        let state = self.state.clone();
        #[cfg(test)]
        let opened_connections = self.opened_connections.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let (lock, cvar) = &*state;
            let existing = {
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if guard.closed {
                    return Err(anyhow!("SQLite reader pool closed"));
                }
                guard.in_flight += 1;
                guard.idle.pop()
            };

            struct InFlightGuard {
                conn: Option<Connection>,
                state: Arc<(Mutex<ReadPoolState>, Condvar)>,
            }

            impl Drop for InFlightGuard {
                fn drop(&mut self) {
                    // Close any unreturned SQLite connection BEFORE signalling in_flight == 0.
                    drop(self.conn.take());
                    let (lock, cvar) = &*self.state;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    guard.in_flight -= 1;
                    if guard.in_flight == 0 {
                        cvar.notify_all();
                    }
                }
            }

            let mut guard = InFlightGuard {
                conn: existing,
                state: state.clone(),
            };
            if guard.conn.is_none() {
                guard.conn = Some(open_reader(&path)?);
                #[cfg(test)]
                opened_connections.fetch_add(1, Ordering::Relaxed);
            }
            let result = f(guard.conn.as_ref().expect("reader connection initialized"));
            if let Some(conn) = guard.conn.as_ref()
                && !conn.is_autocommit()
            {
                let _ = conn.execute_batch("ROLLBACK");
            }
            let to_drop = {
                let mut pool = lock.lock().unwrap_or_else(|e| e.into_inner());
                if !pool.closed
                    && pool.idle.len() < READ_POOL_SIZE
                    && guard.conn.as_ref().is_some_and(Connection::is_autocommit)
                {
                    pool.idle.push(guard.conn.take().unwrap());
                    None
                } else {
                    guard.conn.take()
                }
            };
            drop(to_drop);
            let _ = cvar;
            result
        })
        .await?
    }

    fn close_blocking(&self) {
        self.permits.close();
        let (lock, cvar) = &*self.state;
        let idle = {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.closed = true;
            std::mem::take(&mut guard.idle)
        };
        drop(idle);
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        while guard.in_flight > 0 {
            guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
        }
        let extra = std::mem::take(&mut guard.idle);
        drop(guard);
        drop(extra);
    }
}

pub struct Library {
    session: Arc<backup::Session>,
    path: PathBuf,
    previous: Option<PathBuf>,
    readers: ReadPool,
    lifecycle: Mutex<Lifecycle>,
    handoff: tokio::sync::Mutex<()>,
    #[cfg(test)]
    checkpoints_completed: Arc<AtomicU64>,
}

const APP_ID: i32 = 0x4e444a31;
const SCHEMA_VERSION: i32 = 9;
const BUSY_TIMEOUT_MS: u32 = 5_000;
const READ_POOL_SIZE: usize = 4;
const WAL_AUTOCHECKPOINT_PAGES: u32 = 2_000;
const CHECKPOINT_COMMIT_INTERVAL: u32 = 128;
const CHECKPOINT_MATCH_INTERVAL: u32 = 32;
// 1,024 4 KiB WAL frames (24-byte frame header + 4096-byte page).
const CHECKPOINT_WAL_BYTES: u64 = 1_024 * (4_096 + 24);

#[cfg(test)]
static ACTIVE_WRITER_THREADS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
static ACTIVE_CHECKPOINT_THREADS: AtomicUsize = AtomicUsize::new(0);

fn identity(db: &Connection) -> rusqlite::Result<(i32, i32, i32)> {
    db.query_row(
        "SELECT application_id,user_version,(SELECT count(*) FROM sqlite_schema)
         FROM pragma_application_id,pragma_user_version",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
}

pub(super) fn open_reader(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; \
         PRAGMA trusted_schema=OFF; \
         PRAGMA query_only=ON; \
         PRAGMA cache_size=-8192; \
         PRAGMA temp_store=MEMORY;"
    ))?;
    Ok(db)
}

fn writer(path: &Path) -> Result<Connection> {
    configure_writer(Connection::open(path)?, true)
}

fn configure_writer(mut db: Connection, initialize: bool) -> Result<Connection> {
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; PRAGMA trusted_schema=OFF;"
    ))?;
    let version = identity(&db)?;
    ensure!(
        (initialize && version == (0, 0, 0))
            || version.0 == APP_ID && (1..=SCHEMA_VERSION).contains(&version.1),
        "Unsupported decision library"
    );
    db.execute_batch("PRAGMA page_size=4096; PRAGMA foreign_keys=ON;")?;
    let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    let size: i32 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
    ensure!(
        mode == "wal" && size == 4096,
        "Decision library requires 4 KiB WAL pages"
    );
    db.execute_batch(&format!(
        "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA cache_size=-16384; PRAGMA wal_autocheckpoint={WAL_AUTOCHECKPOINT_PAGES}"
    ))?;
    if version.1 < SCHEMA_VERSION {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = identity(&tx)?;
        if initialize && current == (0, 0, 0) {
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.pragma_update(None, "application_id", APP_ID)?;
        } else {
            ensure!(
                current.0 == APP_ID && (1..=SCHEMA_VERSION).contains(&current.1),
                "Unsupported decision library"
            );
        }
        if current.1 < 2 {
            catalog::migrate(&tx)?;
        }
        if current.1 < 3 {
            tx.execute_batch(include_str!("cube_review.sql"))?;
        }
        if current.1 < 4 {
            tx.execute_batch(include_str!("library_search.sql"))?;
        }
        if current.1 < 5 {
            tx.execute_batch(include_str!("saved_positions.sql"))?;
        }
        if current.1 < 6 {
            tx.execute_batch(include_str!("match_details.sql"))?;
        }
        if current.1 < 7 {
            tx.execute_batch(include_str!("match_retention.sql"))?;
        }
        if current.1 < 8 {
            error_search::migrate(&tx)?;
        }
        if current.1 < 9 {
            tx.execute_batch(include_str!("practice_history.sql"))?;
        }
        tx.commit()?;
    }
    Ok(db)
}

impl Library {
    pub(super) async fn open(path: PathBuf) -> Result<Self> {
        let (session, selection, db) = tokio::task::spawn_blocking(move || {
            let (session, selection) = backup::Session::open(path)?;
            let db = writer(&selection.current)?;
            Ok::<_, anyhow::Error>((session, selection, db))
        })
        .await??;
        Self::start(Arc::new(session), selection.current, selection.previous, db)
    }

    fn start(
        session: Arc<backup::Session>,
        path: PathBuf,
        previous: Option<PathBuf>,
        mut db: Connection,
    ) -> Result<Self> {
        let (imports, mut work) = mpsc::channel::<Import>(1);
        let (edits, mut pending) = mpsc::channel::<Edit>(1);
        let handle = tokio::runtime::Handle::current();
        let checkpoint_path = path.clone();
        let wal_file = wal_path(&path);
        #[cfg(test)]
        let checkpoints_completed = Arc::new(AtomicU64::new(0));
        #[cfg(test)]
        let completed_counter = checkpoints_completed.clone();
        #[cfg(test)]
        ACTIVE_WRITER_THREADS.fetch_add(1, Ordering::AcqRel);
        let writer = std::thread::Builder::new()
            .name("neondojo-sqlite-writer".into())
            .spawn(move || {
                #[cfg(test)]
                struct WriterGuard;
                #[cfg(test)]
                impl Drop for WriterGuard {
                    fn drop(&mut self) {
                        ACTIVE_WRITER_THREADS.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                #[cfg(test)]
                let _writer_guard = WriterGuard;

                let mut matches_since_checkpoint: u32 = 0;
                let mut commits_since_checkpoint: u32 = 0;
                let mut last_wal_bytes = wal_file_len(&wal_file);
                let mut checkpoint: Option<(JoinHandle<()>, Arc<AtomicBool>)> = None;
                loop {
                    let (job, edit) = handle.block_on(async {
                        tokio::select! {
                            biased;
                            Some(job) = work.recv() => (Some(job), None),
                            Some(edit) = pending.recv() => (work.try_recv().ok(), Some(edit)),
                            else => (None, None),
                        }
                    });
                    if job.is_none() && edit.is_none() {
                        break;
                    }
                    match write_group(&mut db, job, edit, &mut pending) {
                        WriteOutcome::NoCommit => {}
                        WriteOutcome::EditCommitted => {
                            commits_since_checkpoint = commits_since_checkpoint.saturating_add(1);
                        }
                        WriteOutcome::MatchImported => {
                            commits_since_checkpoint = commits_since_checkpoint.saturating_add(1);
                            matches_since_checkpoint = matches_since_checkpoint.saturating_add(1);
                        }
                    }
                    if checkpoint
                        .as_ref()
                        .is_some_and(|(_, done)| done.load(Ordering::Acquire))
                        && let Some((task, _)) = checkpoint.take()
                    {
                        let _ = task.join();
                    }
                    if commits_since_checkpoint > 0 && checkpoint.is_none() {
                        let wal_bytes = wal_file_len(&wal_file);
                        if wal_bytes < last_wal_bytes {
                            last_wal_bytes = wal_bytes;
                        }
                        let should_checkpoint = commits_since_checkpoint
                            >= CHECKPOINT_COMMIT_INTERVAL
                            || matches_since_checkpoint >= CHECKPOINT_MATCH_INTERVAL
                            || wal_bytes.saturating_sub(last_wal_bytes) >= CHECKPOINT_WAL_BYTES;
                        if should_checkpoint {
                            commits_since_checkpoint = 0;
                            matches_since_checkpoint = 0;
                            last_wal_bytes = wal_bytes;
                            checkpoint = spawn_passive_checkpoint(
                                checkpoint_path.clone(),
                                #[cfg(test)]
                                completed_counter.clone(),
                            );
                        }
                    }
                }
                if let Some((task, _)) = checkpoint.take() {
                    let _ = task.join();
                }
                drop(db);
            })
            .inspect_err(|_| {
                #[cfg(test)]
                ACTIVE_WRITER_THREADS.fetch_sub(1, Ordering::AcqRel);
            })?;
        let readers = ReadPool::new(path.clone());
        Ok(Self {
            session,
            path,
            previous,
            readers,
            lifecycle: Mutex::new(Lifecycle {
                channels: Some(WriterChannels { imports, edits }),
                writer: Some(writer),
            }),
            handoff: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            checkpoints_completed,
        })
    }

    fn is_closed(&self) -> bool {
        self.lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .channels
            .is_none()
    }

    fn import_sender(&self) -> Result<mpsc::Sender<Import>> {
        self.lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .channels
            .as_ref()
            .map(|channels| channels.imports.clone())
            .ok_or_else(|| anyhow!("SQLite writer stopped"))
    }

    fn edit_sender(&self) -> Result<mpsc::Sender<Edit>> {
        self.lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .channels
            .as_ref()
            .map(|channels| channels.edits.clone())
            .ok_or_else(|| anyhow!("SQLite writer stopped"))
    }

    pub(super) async fn close(&self) {
        let (channels, writer) = {
            let mut guard = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            (guard.channels.take(), guard.writer.take())
        };
        drop(channels);
        let readers = self.readers.clone();
        let _ = tokio::task::spawn_blocking(move || {
            readers.close_blocking();
            if let Some(writer) = writer {
                let _ = writer.join();
            }
        })
        .await;
    }

    fn close_blocking(&self) {
        let (channels, writer) = {
            let mut guard = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            (guard.channels.take(), guard.writer.take())
        };
        drop(channels);
        self.readers.close_blocking();
        if let Some(writer) = writer {
            let _ = writer.join();
        }
    }

    pub(super) async fn backup(&self, destination: PathBuf) -> Result<()> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || backup::export(&path, &destination)).await?
    }

    pub(super) async fn restore(&self, source: PathBuf) -> Result<(Self, Option<Decision>)> {
        let _handoff = self.handoff.lock().await;
        ensure!(!self.is_closed(), "This standalone library is closed");
        let session = self.session.clone();
        let staged = tokio::task::spawn_blocking(move || session.stage(&source)).await??;
        let (library, decision) = match self.open_replacement(staged.path()).await {
            Ok(replacement) => replacement,
            Err(error) => {
                let _ = tokio::task::spawn_blocking(move || drop(staged)).await;
                return Err(error);
            }
        };
        let session = self.session.clone();
        let previous = self.path.clone();
        let (staged, activation) = tokio::task::spawn_blocking(move || {
            let mut staged = staged;
            let result = session.activate(&mut staged, &previous);
            (staged, result)
        })
        .await?;
        if let Err(error) = activation {
            // Explicitly close and join replacement writer, checkpoints, and readers
            // BEFORE dropping `staged` (`TempDir`) so `.generations/<uuid>` is never
            // unlinked while open.
            library.close().await;
            let _ = tokio::task::spawn_blocking(move || drop(staged)).await;
            return Err(error);
        }
        self.close().await;
        Ok((library, decision))
    }

    pub(super) fn can_switch_previous(&self) -> bool {
        self.previous.is_some()
    }

    pub(super) async fn switch_previous(&self) -> Result<(Self, Option<Decision>)> {
        let _handoff = self.handoff.lock().await;
        ensure!(!self.is_closed(), "This standalone library is closed");
        let target = self
            .previous
            .clone()
            .context("No previous standalone library is recorded")?;
        let (library, decision) = self.open_replacement(target.clone()).await?;
        let session = self.session.clone();
        let current = self.path.clone();
        let switched =
            tokio::task::spawn_blocking(move || session.switch_previous(&current, &target)).await?;
        if let Err(error) = switched {
            library.close().await;
            return Err(error);
        }
        self.close().await;
        Ok((library, decision))
    }

    async fn open_replacement(&self, path: PathBuf) -> Result<(Self, Option<Decision>)> {
        let db_path = path.clone();
        let db = tokio::task::spawn_blocking(move || {
            let db = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            configure_writer(db, false)
        })
        .await??;
        let library = Self::start(self.session.clone(), path, Some(self.path.clone()), db)?;
        let decision = match library.reopen().await {
            Ok(Some(id)) => match library.event(id).await {
                Ok(decision) => Some(decision),
                Err(error) => {
                    library.close().await;
                    return Err(error);
                }
            },
            Ok(None) => None,
            Err(error) => {
                library.close().await;
                return Err(error);
            }
        };
        Ok((library, decision))
    }

    pub(super) async fn import(&self, path: PathBuf) -> Result<(Uuid, bool)> {
        let data = tokio::task::spawn_blocking(move || Match::prepare(&path)).await??;
        let (reply, result) = oneshot::channel();
        self.import_sender()?
            .send((data, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn save(&self, id: Uuid, update: AnnotationUpdate) -> Result<i64> {
        let (reply, result) = oneshot::channel();
        self.edit_sender()?
            .send(Edit::Note(id, update, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn set_saved(&self, id: Uuid, saved: bool) -> Result<()> {
        let (reply, result) = oneshot::channel();
        self.edit_sender()?
            .send(Edit::SavedPosition(id, saved, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn delete_match(&self, id: Uuid) -> Result<()> {
        let (reply, result) = oneshot::channel();
        self.edit_sender()?
            .send(Edit::DeleteMatch(id, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn record_practice_attempt(&self, attempt: PracticeAttempt) -> Result<bool> {
        let (reply, result) = oneshot::channel();
        self.edit_sender()?
            .send(Edit::PracticeAttempt(attempt, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn practice_history(&self) -> Result<Vec<PracticeHistoryDay>> {
        self.read(|db| {
            let mut statement = db.prepare(
                "SELECT day,player,count(*),sum(best),avg(equity_loss)
                 FROM practice_attempts GROUP BY day,player ORDER BY day DESC,player LIMIT 500",
            )?;
            let mut rows = statement.query([])?;
            let mut days = Vec::new();
            while let Some(row) = rows.next()? {
                days.push(PracticeHistoryDay {
                    day: row.get::<_, String>(0)?.parse()?,
                    player: row.get(1)?,
                    attempts: row.get(2)?,
                    best: row.get(3)?,
                    average_equity_loss: row.get(4)?,
                });
            }
            Ok(days)
        })
        .await
    }

    pub(super) async fn match_details(&self, id: Uuid) -> Result<MatchDetails> {
        self.read(move |db| {
            let (display_name, played_on, tournament, version, original) = db
                .query_row(
                    "SELECT coalesce(nullif(d.display_name,''),m.filename),d.played_on,d.tournament,
                            coalesce(d.version,0),CASE WHEN d.version IS NULL THEN m.sgf END
                     FROM matches m LEFT JOIN match_details d ON d.match_id=m.id
                     WHERE m.id=? AND m.collection_only=0",
                    [id.as_bytes()],
                    |row| Ok((row.get(0)?, row.get::<_, Option<String>>(1)?, row.get(2)?,
                              row.get(3)?, row.get::<_, Option<String>>(4)?)),
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            let (played_on, tournament) = if let Some(sgf) = original {
                let source = source_metadata(&sgf);
                (source.played_on, source.tournament)
            } else {
                (played_on.map(|day| day.parse()).transpose()?, tournament)
            };
            Ok(MatchDetails {
                display_name,
                played_on,
                tournament,
                version,
            })
        })
        .await
    }

    pub(super) async fn update_match_details(
        &self,
        id: Uuid,
        edit: MatchDetails,
    ) -> Result<MatchDetails> {
        let (reply, result) = oneshot::channel();
        self.edit_sender()?
            .send(Edit::MatchDetails(id, edit, reply))
            .await
            .map_err(|_| anyhow!("SQLite writer stopped"))?;
        result.await?
    }

    pub(super) async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.readers.read(f).await
    }

    pub(super) async fn matches(
        &self,
        query: String,
        before: Option<i64>,
    ) -> Result<Vec<LibraryMatch>> {
        self.read(move |db| {
            let from = if query.is_empty() {
                "FROM matches m LEFT JOIN match_details d ON d.match_id=m.id WHERE m.rowid<?1"
            } else {
                "FROM match_search JOIN matches m ON m.id=match_search.match_id
                 LEFT JOIN match_details d ON d.match_id=m.id
                 WHERE m.rowid<?1 AND match_search MATCH ?3"
            };
            let mut statement = db.prepare(&format!(
                "SELECT m.id,m.filename,m.white,m.black,m.decision_count,m.rowid,
                        coalesce(nullif(d.display_name,''),m.filename)
                 {from} AND m.collection_only=0 ORDER BY m.rowid DESC LIMIT ?2"
            ))?;
            statement.raw_bind_parameter(1, before.unwrap_or(i64::MAX))?;
            statement.raw_bind_parameter(2, PAGE_SIZE + 1)?;
            if !query.is_empty() {
                // A quoted FTS phrase treats punctuation and operator names as text.
                statement.raw_bind_parameter(3, fts_phrase(&query))?;
            }
            let mut rows = statement.raw_query();
            let mut items = Vec::new();
            while let Some(row) = rows.next()? {
                items.push(LibraryMatch {
                    id: Uuid::from_bytes(row.get(0)?),
                    filename: row.get(1)?,
                    display_name: row.get(6)?,
                    white: row.get(2)?,
                    black: row.get(3)?,
                    position_count: row.get(4)?,
                    sequence: row.get(5)?,
                });
            }
            Ok(items)
        })
        .await
    }

    pub(super) async fn saved_positions(
        &self,
        query: String,
        before: Option<i64>,
    ) -> Result<Vec<SavedPosition>> {
        self.read(move |db| {
            let from = if query.is_empty() {
                ""
            } else {
                "JOIN match_search ON match_search.match_id=m.id AND match_search MATCH ?3"
            };
            let mut statement = db.prepare(&format!(
                "SELECT e.id,m.filename,m.white,m.black,e.game_no,e.move_no,
                        json_extract(d.position,'$.ply'),json_extract(e.data,'$.notation'),s.sequence
                 FROM saved_positions s JOIN match_moves e ON e.id=s.move_id
                 JOIN matches m ON m.id=e.match_uuid LEFT JOIN decisions d ON d.id=e.position_uuid
                 {from} WHERE s.sequence<?1 ORDER BY s.sequence DESC LIMIT ?2"
            ))?;
            statement.raw_bind_parameter(1, before.unwrap_or(i64::MAX))?;
            statement.raw_bind_parameter(2, PAGE_SIZE + 1)?;
            if !query.is_empty() {
                statement.raw_bind_parameter(3, fts_phrase(&query))?;
            }
            let mut rows = statement.raw_query();
            let mut items = Vec::new();
            while let Some(row) = rows.next()? {
                items.push(SavedPosition {
                    event_id: Uuid::from_bytes(row.get(0)?),
                    filename: row.get(1)?,
                    players: [row.get(2)?,row.get(3)?],
                    game_no: row.get(4)?,
                    source_event: row.get(5)?,
                    checker_ply: row.get(6)?,
                    notation: row.get(7)?,
                    sequence: row.get(8)?,
                });
            }
            Ok(items)
        }).await
    }

    pub(super) async fn reopen(&self) -> Result<Option<Uuid>> {
        self.read(|db| {
            let id: Option<[u8; 16]> = db.query_row(
                "SELECT coalesce(
                    (SELECT r.move_id FROM resume r
                     JOIN match_moves e ON e.id=r.move_id
                     JOIN matches m ON m.id=e.match_uuid
                     WHERE r.slot=1 AND m.collection_only=0),
                    (SELECT e.id FROM matches m JOIN decisions d ON d.match_id=m.id AND d.ordinal=0
                     JOIN match_moves e ON e.position_uuid=d.id WHERE m.collection_only=0
                     ORDER BY m.rowid DESC LIMIT 1))",
                [],
                |r| r.get(0),
            )?;
            Ok(id.map(Uuid::from_bytes))
        })
        .await
    }

    pub(super) async fn checker_event(&self, id: Uuid, ordinal: i32) -> Result<Uuid> {
        self.read(move |db| {
            let event_id = db.query_row(
                "SELECT e.id FROM decisions d JOIN match_moves e ON e.position_uuid=d.id
                 JOIN matches m ON m.id=d.match_id WHERE d.match_id=? AND d.ordinal=? AND m.collection_only=0",
                params![id.as_bytes(), ordinal],
                |r| r.get(0),
            )?;
            Ok(Uuid::from_bytes(event_id))
        }).await
    }

    pub(super) async fn event(&self, id: Uuid) -> Result<Decision> {
        self.read(move |db| {
            let snapshot = db.unchecked_transaction()?;
            let (filename, source_available, white, black, count, data, position, comment, version, saved) = snapshot.query_row(
                "SELECT m.filename,m.collection_only=0,m.white,m.black,m.decision_count,e.data,d.position,
                        coalesce(d.comment,n.comment,''),coalesce(d.version,n.version,0),
                        EXISTS(SELECT 1 FROM saved_positions WHERE move_id=e.id)
                 FROM match_moves e JOIN matches m ON m.id=e.match_uuid
                 LEFT JOIN decisions d ON d.id=e.position_uuid LEFT JOIN cube_notes n ON n.move_id=e.id
                 WHERE e.id=? AND e.kind IN ('checker','cube')",
                [id.as_bytes()],
                |r| Ok((
                    r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,
                    r.get::<_, String>(5)?, r.get::<_, Option<String>>(6)?, r.get(7)?, r.get(8)?, r.get(9)?,
                )),
            )?;
            let played: crate::move_catalog::StoredMove = serde_json::from_str(&data)?;
            let coords = params![played.match_uuid.as_bytes(), played.game_no, played.move_no];
            let neighbors = snapshot.query_row(NEIGHBORS, coords, |row| {
                let key = |i| Ok::<_, rusqlite::Error>(row.get::<_, Option<[u8; 16]>>(i)?.map(Uuid::from_bytes));
                Ok(Neighbors {
                    previous_checker: key(0)?, next_checker: key(1)?,
                    previous_cube: key(2)?, next_cube: key(3)?,
                })
            })?;
            Ok(Decision {
                filename, target: ReviewTarget::Played(id), source_available, players: [white, black], count, neighbors,
                analysis: catalog::event_analysis(&snapshot, &played)?,
                played, checker: position.as_deref().map(serde_json::from_str).transpose()?,
                comment, version, saved, tags: vec![],
            })
        }).await
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.close_blocking();
    }
}

fn fts_phrase(query: &str) -> String {
    format!("\"{}\"", query.replace('"', "\"\""))
}

fn wal_path(path: &Path) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push("-wal");
    PathBuf::from(name)
}

fn wal_file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn spawn_passive_checkpoint(
    path: PathBuf,
    #[cfg(test)] completed: Arc<AtomicU64>,
) -> Option<(JoinHandle<()>, Arc<AtomicBool>)> {
    let done = Arc::new(AtomicBool::new(false));
    let done_flag = done.clone();
    #[cfg(test)]
    ACTIVE_CHECKPOINT_THREADS.fetch_add(1, Ordering::AcqRel);
    match std::thread::Builder::new()
        .name("neondojo-sqlite-checkpoint".into())
        .spawn(move || {
            struct DoneGuard {
                done: Arc<AtomicBool>,
            }
            impl Drop for DoneGuard {
                fn drop(&mut self) {
                    self.done.store(true, Ordering::Release);
                    #[cfg(test)]
                    ACTIVE_CHECKPOINT_THREADS.fetch_sub(1, Ordering::AcqRel);
                }
            }
            let _guard = DoneGuard { done: done_flag };
            match passive_checkpoint(&path) {
                Ok(()) => {
                    #[cfg(test)]
                    completed.fetch_add(1, Ordering::AcqRel);
                }
                Err(error) => {
                    eprintln!("SQLite passive checkpoint failed: {error}");
                }
            }
        }) {
        Ok(handle) => Some((handle, done)),
        Err(error) => {
            #[cfg(test)]
            ACTIVE_CHECKPOINT_THREADS.fetch_sub(1, Ordering::AcqRel);
            tracing::warn!(%error, "Could not spawn SQLite passive checkpoint thread");
            None
        }
    }
}

fn passive_checkpoint(path: &Path) -> Result<()> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; \
         PRAGMA trusted_schema=OFF; \
         PRAGMA synchronous=FULL; \
         PRAGMA fullfsync=ON;"
    ))?;
    let _ = db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
        Ok((
            row.get::<_, i32>(0)?,
            row.get::<_, i32>(1)?,
            row.get::<_, i32>(2)?,
        ))
    })?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteOutcome {
    NoCommit,
    EditCommitted,
    MatchImported,
}

fn write_match_details(
    tx: &Transaction<'_>,
    id: Uuid,
    edit: &MatchDetails,
) -> Result<Result<MatchDetails, DomainError>> {
    let target = id.as_bytes();
    let row: Option<(String, i64)> = tx
        .query_row(
            "SELECT m.filename,coalesce(d.version,0) FROM matches m
             LEFT JOIN match_details d ON d.match_id=m.id WHERE m.id=? AND m.collection_only=0",
            [target],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((filename, version)) = row else {
        return Ok(Err(DomainError::missing()));
    };
    if version != edit.version {
        return Ok(Err(DomainError::conflict(
            "Metadata changed; reload before saving",
        )));
    }
    let version = version + 1;
    tx.execute(
        "INSERT INTO match_details(match_id,display_name,played_on,tournament,version) VALUES(?,?,?,?,?)
         ON CONFLICT(match_id) DO UPDATE SET display_name=excluded.display_name,
             played_on=excluded.played_on,tournament=excluded.tournament,version=excluded.version",
        params![target,edit.display_name,edit.played_on.map(|day| day.to_string()),edit.tournament,version],
    )?;
    let mut saved = edit.clone();
    saved.version = version;
    if saved.display_name.is_empty() {
        saved.display_name = filename;
    }
    Ok(Ok(saved))
}

fn write_group(
    db: &mut Connection,
    job: Option<Import>,
    mut edit: Option<Edit>,
    pending: &mut mpsc::Receiver<Edit>,
) -> WriteOutcome {
    let mut imported = None;
    let mut saved = None;
    let mut details = None;
    let mut deleted = false;
    let mut practice_saved = false;
    let result: Result<()> = (|| {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some((data, _)) = &job {
            let id = data.insert(&tx)?;
            if id == data.id {
                error_search::insert(&tx, &data.errors, &data.players, &data.hash)?;
                tx.execute(
                    "INSERT INTO match_search(match_id,search_text)
                     SELECT id,white || ' ' || black || ' ' || filename FROM matches WHERE id=?",
                    [id.as_bytes()],
                )?;
            }
            imported = Some(id);
            if edit.is_none() {
                edit = pending.try_recv().ok();
            }
        }
        if let Some(Edit::Note(id, update, _)) = &edit {
            let target = id.as_bytes();
            let checker = tx.query_row("SELECT position_uuid FROM match_moves WHERE id=? AND kind IN ('checker','cube')",
                [target], |row|row.get::<_, Option<[u8;16]>>(0)).optional()?;
            let changed = match checker {
                Some(Some(position)) => tx.execute(
                    "UPDATE decisions SET comment=?,version=version+1 WHERE id=? AND version=?",
                    params![update.comment, position, update.expected_version])?,
                Some(None) if update.expected_version==0 => tx.execute(
                    "INSERT INTO cube_notes(move_id,comment,version) VALUES(?,?,1) ON CONFLICT(move_id) DO NOTHING",
                    params![target,update.comment])?,
                Some(None) => tx.execute("UPDATE cube_notes SET comment=?,version=version+1 WHERE move_id=? AND version=?",
                    params![update.comment,target,update.expected_version])?,
                None => 0,
            };
            if changed == 1 {
                tx.execute("INSERT INTO resume VALUES(1,?) ON CONFLICT(slot) DO UPDATE SET move_id=excluded.move_id", [target])?;
                saved = Some(update.expected_version + 1);
            }
        }
        if let Some(Edit::SavedPosition(id, wanted, _)) = &edit {
            if *wanted {
                tx.execute(
                    "INSERT INTO saved_positions(move_id) VALUES(?) ON CONFLICT(move_id) DO NOTHING",
                    [id.as_bytes()],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM saved_positions WHERE move_id=?",
                    [id.as_bytes()],
                )?;
            }
        }
        if let Some(Edit::MatchDetails(id, edit, _)) = &edit {
            details = Some(write_match_details(&tx, *id, edit)?);
        }
        if let Some(Edit::DeleteMatch(id, _)) = &edit {
            deleted = deletion::delete_match(&tx, *id)?;
        }
        if let Some(Edit::PracticeAttempt(attempt, _)) = &edit {
            let inserted = tx.execute(
                "INSERT INTO practice_attempts(id,day,player,answer,best,equity_loss)
                 VALUES(?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING",
                params![
                    attempt.id.as_bytes(),
                    attempt.day.to_string(),
                    attempt.player,
                    attempt.answer,
                    attempt.best,
                    attempt.equity_loss,
                ],
            )?;
            practice_saved = inserted == 1
                || tx.query_row(
                    "SELECT player=?2 AND answer=?3 AND best=?4 AND equity_loss=?5
                     FROM practice_attempts WHERE id=?1",
                    params![
                        attempt.id.as_bytes(),
                        attempt.player,
                        attempt.answer,
                        attempt.best,
                        attempt.equity_loss,
                    ],
                    |row| row.get::<_, bool>(0),
                )?;
        }
        tx.commit()?;
        Ok(())
    })();
    let new_match = job
        .as_ref()
        .is_some_and(|(data, _)| Some(data.id) == imported);
    let committed = || result.as_ref().map_err(|e| anyhow!("{e:#}"));
    if let Some((_, reply)) = job {
        let _ = reply.send(committed().and_then(|_| {
            imported
                .map(|id| (id, !new_match))
                .context("Match import failed")
        }));
    }
    let had_edit = edit.is_some();
    match edit {
        Some(Edit::Note(_, _, reply)) => {
            let _ = reply.send(
                committed().and_then(|_| saved.context("Annotation changed; reload before saving")),
            );
        }
        Some(Edit::SavedPosition(_, _, reply)) => {
            let _ = reply.send(committed().map(|_| ()));
        }
        Some(Edit::PracticeAttempt(_, reply)) => {
            let _ = reply.send(committed().map(|_| practice_saved));
        }
        Some(Edit::MatchDetails(_, _, reply)) => {
            let _ = reply.send(
                committed().and_then(|_| Ok(details.context("Match details were not saved")??)),
            );
        }
        Some(Edit::DeleteMatch(_, reply)) => {
            let _ = reply.send(committed().and_then(|_| {
                if deleted {
                    Ok(())
                } else {
                    Err(DomainError::missing().into())
                }
            }));
        }
        None => {}
    }
    if result.is_err() {
        WriteOutcome::NoCommit
    } else if new_match {
        WriteOutcome::MatchImported
    } else if had_edit {
        WriteOutcome::EditCommitted
    } else {
        WriteOutcome::NoCommit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision_library::DecisionLibrary;

    fn wc2014() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg")
    }

    #[test]
    fn version_eight_library_gains_an_empty_practice_history() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite3");
        let db = writer(&path)?;
        db.execute_batch("DROP TABLE IF EXISTS practice_attempts; PRAGMA user_version=8;")?;
        drop(db);

        let db = writer(&path)?;
        assert_eq!(identity(&db)?.1, 9);
        let attempts: i64 = db.query_row("SELECT count(*) FROM practice_attempts", [], |row| {
            row.get(0)
        })?;
        assert_eq!(attempts, 0);
        Ok(())
    }

    #[tokio::test]
    async fn review_list_paginates_and_opens_played_and_pre_roll_decisions() -> Result<()> {
        use crate::decision_library::{ReviewFilter, ReviewKind, ReviewTarget};
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);
        let first = library.import(wc2014()).await?;
        let id = first.played.match_uuid;
        library.save(&first, "Opening roll".into()).await?;
        let db = writer(&path)?;
        db.execute(
            "DELETE FROM imported_analyses WHERE match_uuid=?1 AND game_no=1 AND source_move_no=1",
            [id.as_bytes()],
        )?;
        drop(db);

        let mut rows = Vec::new();
        let mut cursor = None;
        loop {
            let page = library
                .review_page(id, ReviewFilter::default(), cursor)
                .await?;
            rows.extend(page.items);
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(
            rows.iter()
                .filter(|row| row.kind == ReviewKind::Checker)
                .count(),
            460
        );
        assert_eq!(
            rows.iter()
                .filter(|row| row.kind == ReviewKind::Cube
                    && matches!(row.target, ReviewTarget::Played(_)))
                .count(),
            24
        );
        assert!(rows.windows(2).all(|pair| {
            (pair[0].game_no, pair[0].move_no, pair[0].kind)
                < (pair[1].game_no, pair[1].move_no, pair[1].kind)
        }));
        assert!(rows[0].equity_loss.is_none() && rows[0].severity.is_none());
        assert_eq!(
            library.open_review_target(rows[0].target).await?.comment,
            "Opening roll"
        );
        let preview = rows
            .iter()
            .find(|r| matches!(r.target, ReviewTarget::BeforeRoll(_)))
            .unwrap();
        let ReviewTarget::BeforeRoll(event) = preview.target else {
            unreachable!()
        };
        let played = library.event(event).await?;
        let opened = library.open_review_target(preview.target).await?;
        assert_eq!(opened.played.position_id, played.played.position_id);
        assert_ne!(opened.played.gnubg_match_id, played.played.gnubg_match_id);
        assert_eq!(opened.played.dice, [0, 0]);
        assert!(opened.analysis.iter().all(|record| record.kind == "cube"));
        assert!(
            library
                .save(&opened, "Wrong decision".into())
                .await
                .is_err()
        );

        let filter = ReviewFilter {
            kind: Some(ReviewKind::Cube),
            player: Some(1),
            errors_only: true,
        };
        let page = library.review_page(id, filter, None).await?;
        let errors = rows.iter().filter(|row| {
            row.kind == ReviewKind::Cube
                && row.player == 1
                && row
                    .severity
                    .is_some_and(|grade| grade != crate::model::MoveSeverity::None)
        });
        assert!(!page.items.is_empty());
        assert!(
            page.items
                .iter()
                .map(|r| r.target)
                .eq(errors.take(page.items.len()).map(|r| r.target))
        );
        Ok(())
    }

    #[tokio::test]
    async fn library_error_search_pages_by_loss_and_excludes_deleted_sources() -> Result<()> {
        use crate::decision_library::{ReviewKind, ReviewTarget};

        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite3");
        let library = DecisionLibrary::Sqlite(Library::open(path).await?);
        let checker = library.import(wc2014()).await?;
        let mut cursor = None;
        let mut losses = Vec::new();
        loop {
            let page = library
                .search_errors(
                    "  DOUGLAS MAYFIELD  ".into(),
                    Some(ReviewKind::Cube),
                    cursor,
                )
                .await?;
            for hit in page.items {
                assert_eq!(hit.player, "Douglas Mayfield");
                assert_eq!(hit.row.kind, ReviewKind::Cube);
                assert_eq!(
                    hit.row.severity,
                    Some(
                        crate::configuration::ErrorThresholds::default()
                            .classify(hit.row.equity_loss.unwrap())
                    )
                );
                let decision = library.open_review_target(hit.row.target).await?;
                assert_eq!(decision.played.move_no, hit.row.move_no);
                assert_eq!(decision.played.kind, "cube");
                assert!(!decision.analysis.is_empty());
                if matches!(hit.row.target, ReviewTarget::BeforeRoll(_)) {
                    assert_eq!(decision.played.dice, [0, 0]);
                }
                losses.push(hit.row.equity_loss.unwrap());
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert!(!losses.is_empty());
        assert!(losses.windows(2).all(|pair| pair[0] >= pair[1]));
        let checkers = library
            .search_errors("Douglas Mayfield".into(), Some(ReviewKind::Checker), None)
            .await?;
        assert_eq!(checkers.items.len(), 15);
        assert!(checkers.next.is_some());
        assert!(
            checkers
                .items
                .iter()
                .all(|hit| hit.row.kind == ReviewKind::Checker)
        );
        library.set_saved(&checker, true).await?;
        library.delete_match(checker.played.match_uuid).await?;
        assert!(
            library
                .search_errors("Douglas Mayfield".into(), None, None)
                .await?
                .items
                .is_empty()
        );
        Ok(())
    }

    #[tokio::test]
    async fn xg_practice_scores_covered_checker_answer_and_reports_uncovered_move() -> Result<()> {
        use crate::{
            backgammon::{checker_paths, checker_turn_from_path},
            decision_library::ReviewKind,
            play::PlayStep,
            practice::evaluation::{PracticeAnswer, PracticeVerdict},
        };

        let directory = tempfile::tempdir()?;
        let db =
            DecisionLibrary::Sqlite(Library::open(directory.path().join("library.sqlite3")).await?);
        db.import(wc2014()).await?;
        let errors = db
            .search_errors("Douglas Mayfield".into(), Some(ReviewKind::Checker), None)
            .await?;
        let mut saw_uncovered = false;
        let mut saw_comparable_error = false;
        for hit in errors.items {
            let question = db
                .practice_question(hit.row.target)
                .await?
                .context("Eligible checker question")?;
            assert_eq!(question.kind, "checker");
            assert!(question.position.notation.is_empty());
            let p = &question.position;
            let best_board = crate::move_assessments::after_play(p, &question.original.best)
                .context("Legal best play")?;
            let paths = checker_paths(
                p.board.as_slice().try_into()?,
                p.player,
                p.dice.as_slice().try_into()?,
            )?;
            let mut saw_best = false;
            for path in paths {
                let steps = checker_turn_from_path(&path, p.player)
                    .steps
                    .into_iter()
                    .map(|(from, to)| PlayStep { from, to })
                    .collect();
                let answer = PracticeAnswer::Checker { steps };
                let result = question.check(&answer)?;
                if path.board == best_board {
                    let result = result.context("Best play is covered")?;
                    assert_eq!(result.verdict, PracticeVerdict::Best);
                    assert_eq!(result.equity_loss, 0.0);
                    saw_best = true;
                } else if let Some(result) = result {
                    saw_comparable_error |= result.equity_loss > 0.0;
                } else {
                    assert!(
                        db.check_practice_answer(&question, &answer)
                            .await?
                            .is_none()
                    );
                    saw_uncovered = true;
                }
            }
            assert!(saw_best);
        }
        assert!(saw_uncovered && saw_comparable_error);
        assert!(db.practice_history().await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn scored_practice_attempts_commit_once_and_survive_restore() -> Result<()> {
        use crate::decision_library::ReviewKind;
        use crate::practice::evaluation::{CubeOfferAction, PracticeAnswer};

        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite3");
        let archive = directory.path().join("practice.neondojo-sqlite");
        let library = Arc::new(DecisionLibrary::sqlite_unchecked(path.clone()).await?);
        let checker = library.import(wc2014()).await?;
        let cube = library
            .event(checker.neighbors.next_cube.context("WC2014 cube action")?)
            .await?;
        library.save(&checker, "Checker note".into()).await?;
        library.save(&cube, "Cube note".into()).await?;
        assert!(library.practice_history().await?.is_empty());

        let page = library
            .search_errors("Douglas Mayfield".into(), Some(ReviewKind::Cube), None)
            .await?;
        let hit = page
            .items
            .iter()
            .find(|hit| hit.row.target.is_before_roll() && hit.row.game_no == 6)
            .context("WC2014 missed double")?;
        let question = library
            .practice_question(hit.row.target)
            .await?
            .context("Cube question")?;
        let answer = PracticeAnswer::CubeOffer {
            action: CubeOfferAction::NoDouble,
        };
        let start_day = chrono::Local::now().date_naive();
        let (first, retry) = tokio::join!(
            library.check_practice_answer(&question, &answer),
            library.check_practice_answer(&question, &answer),
        );
        let loss = first?.context("Scored no-double")?.equity_loss;
        assert_eq!(retry?.context("Scored retry")?.equity_loss, loss);
        let best = PracticeAnswer::CubeOffer {
            action: CubeOfferAction::Double,
        };
        let conflict = library
            .check_practice_answer(&question, &best)
            .await
            .expect_err("A different answer cannot reuse a committed attempt");
        assert_eq!(conflict.kind, crate::domain_error::ErrorKind::Conflict);
        let history = library.practice_history().await?;
        assert_eq!(history.len(), 1);
        assert!((start_day..=chrono::Local::now().date_naive()).contains(&history[0].day));
        assert_eq!(history[0].player, "Douglas Mayfield");
        assert_eq!((history[0].attempts, history[0].best), (1, 0));
        assert_eq!(history[0].average_equity_loss, loss);
        library.backup(archive.clone()).await?;

        let again = library
            .practice_question(hit.row.target)
            .await?
            .context("New question")?;
        assert_eq!(
            library
                .check_practice_answer(&again, &best)
                .await?
                .context("Scored double")?
                .equity_loss,
            0.0
        );
        assert_eq!(
            library
                .practice_history()
                .await?
                .iter()
                .map(|day| day.attempts)
                .sum::<i64>(),
            2
        );
        let (restored, _) = library.restore(archive).await?;
        assert!(library.practice_history().await.is_err());
        assert_eq!(restored.practice_history().await?, history);
        let (previous, _) = restored.switch_previous().await?;
        assert_eq!(
            previous
                .practice_history()
                .await?
                .iter()
                .map(|day| day.attempts)
                .sum::<i64>(),
            2
        );
        let (snapshot, _) = previous.switch_previous().await?;
        assert_eq!(snapshot.practice_history().await?, history);
        drop((library, restored, previous, snapshot));

        let reopened = DecisionLibrary::sqlite_unchecked(path).await?;
        assert_eq!(reopened.practice_history().await?, history);
        for (original, note) in [(checker, "Checker note"), (cube, "Cube note")] {
            let actual = reopened.event(original.played.id).await?;
            assert_eq!(actual.comment, note);
            assert_eq!(
                serde_json::to_value(actual.analysis)?,
                serde_json::to_value(original.analysis)?
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn deleted_match_reopens_its_bookmarked_checker_and_cube_after_restart() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite");
        let archive = directory.path().join("retained.neondojo-sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);
        let checker = library.import(wc2014()).await?;
        let id = checker.played.match_uuid;
        let cube = library.event(checker.neighbors.next_cube.unwrap()).await?;
        let unsaved = library.decision(id, 1).await?;
        library
            .save(&unsaved, "Delete with the match".into())
            .await?;
        // Annotate the saved decisions LAST so `resume` points to a retained
        // move when `delete_match` runs.
        for (decision, note) in [(&checker, "Retain checker"), (&cube, "Retain cube")] {
            assert!(!decision.analysis.is_empty());
            library.save(decision, note.into()).await?;
            library.set_saved(decision, true).await?;
        }
        library.delete_match(id).await?;
        assert!(library.reopen().await?.is_none());
        assert!(library.event(unsaved.played.id).await.is_err());
        assert!(library.decision(id, 0).await.is_err());
        assert!(library.match_details(id).await.is_err());
        library.backup(archive.clone()).await?;
        drop(library);

        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(path.clone()).await?));
        assert_retained_decisions(&library, &checker, &cube).await?;
        let (original, sgf, decisions, events, decision_count): (usize, usize, i64, i64, i32) =
            library_storage_counts(&path, id)?;
        assert_eq!(
            (original, sgf, decisions, events, decision_count),
            (0, 0, 1, 2, 1)
        );
        let replacement = library.import(wc2014()).await?;
        assert_ne!(replacement.played.match_uuid, id);
        assert!(!replacement.saved);
        library.delete_match(replacement.played.match_uuid).await?;
        assert!(library.event(replacement.played.id).await.is_err());

        // Distinguish the restored snapshot from the previous library on reopen.
        let current_cube = library.event(cube.played.id).await?;
        let edited = "Edited after backup";
        library.save(&current_cube, edited.into()).await?;
        assert_eq!(library.event(cube.played.id).await?.comment, edited);
        let (restored, _) = library.restore(archive).await?;
        drop((restored, library));
        let reopened = DecisionLibrary::Sqlite(Library::open(path).await?);
        assert_retained_decisions(&reopened, &checker, &cube).await
    }

    async fn assert_retained_decisions(
        library: &DecisionLibrary,
        checker: &Decision,
        cube: &Decision,
    ) -> Result<()> {
        assert!(
            library
                .matches("WC2014".into(), None)
                .await?
                .items
                .is_empty()
        );
        assert!(library.reopen().await?.is_none());
        let saved = library.saved_positions("Mayfield".into(), None).await?;
        assert_eq!(
            saved
                .items
                .iter()
                .map(|item| item.event_id)
                .collect::<Vec<_>>(),
            [cube.played.id, checker.played.id]
        );
        for (decision, note) in [(checker, "Retain checker"), (cube, "Retain cube")] {
            let reopened = library.event(decision.played.id).await?;
            assert!(reopened.saved && !reopened.source_available);
            assert_eq!(reopened.count, 1);
            assert_eq!(reopened.played.position_id, decision.played.position_id);
            assert_eq!(
                reopened.played.gnubg_match_id,
                decision.played.gnubg_match_id
            );
            assert_eq!(reopened.comment, note);
            assert_eq!(reopened.version, 1);
            assert_eq!(
                serde_json::to_value(reopened.analysis)?,
                serde_json::to_value(&decision.analysis)?
            );
        }
        Ok(())
    }

    fn library_storage_counts(
        path: &Path,
        match_id: Uuid,
    ) -> Result<(usize, usize, i64, i64, i32)> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(db.query_row(
            "SELECT length(original),length(sgf),
                 (SELECT count(*) FROM decisions WHERE match_id=?1),
                 (SELECT count(*) FROM match_moves WHERE match_uuid=?1),
                 decision_count
             FROM matches WHERE id=?1",
            [match_id.as_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?)
    }

    #[tokio::test]
    async fn match_details_are_versioned_and_survive_restore_with_saved_decisions() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite");
        let archive = directory.path().join("edited.neondojo-sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);
        let checker = library.import(wc2014()).await?;
        let id = checker.played.match_uuid;
        let cube = library.event(checker.neighbors.next_cube.unwrap()).await?;
        for (decision, note) in [(&checker, "Checker note"), (&cube, "Cube note")] {
            library.save(decision, note.into()).await?;
            library.set_saved(decision, true).await?;
        }

        let mut edit = library.match_details(id).await?;
        assert_eq!((edit.display_name.as_str(), edit.version), ("WC2014.xg", 0));
        edit.display_name = "  WC2014 final  ".into();
        edit.played_on = chrono::NaiveDate::from_ymd_opt(2014, 8, 3);
        edit.tournament = Some("World Championship".into());
        let stale = edit.clone();
        let saved = library.update_match_details(id, edit).await?;
        assert_eq!(
            (saved.display_name.as_str(), saved.version),
            ("WC2014 final", 1)
        );
        let error = library.update_match_details(id, stale).await.unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<crate::domain_error::DomainError>()
                .unwrap()
                .kind,
            crate::domain_error::ErrorKind::Conflict
        );
        assert_eq!(library.import(wc2014()).await?.played.id, checker.played.id);
        let matches = library.matches("WC2014.xg".into(), None).await?;
        assert_eq!(matches.items[0].display_name, "WC2014 final");
        library.backup(archive.clone()).await?;
        drop(library);

        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(path).await?));
        assert_eq!(library.match_details(id).await?, saved);
        let mut cleared = saved.clone();
        cleared.display_name.clear();
        cleared.played_on = None;
        cleared.tournament = None;
        let cleared = library.update_match_details(id, cleared).await?;
        assert_eq!(cleared.display_name, "WC2014.xg");
        assert!(cleared.played_on.is_none() && cleared.tournament.is_none());
        let (restored, _) = library.restore(archive).await?;
        assert_eq!(restored.match_details(id).await?, saved);
        let checker = restored.event(checker.played.id).await?;
        let cube = restored.event(cube.played.id).await?;
        assert!(checker.saved && cube.saved);
        assert_eq!(
            (checker.comment.as_str(), cube.comment.as_str()),
            ("Checker note", "Cube note")
        );
        assert_eq!(cube.analysis[0].source_move_no, 9);
        Ok(())
    }

    #[tokio::test]
    async fn search_pages_without_skipping_matches_and_treats_punctuation_literally() -> Result<()>
    {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite");
        let mut db = Connection::open(&path)?;
        db.pragma_update(None, "application_id", APP_ID)?;
        db.execute_batch(include_str!("schema.sql"))?;
        db.execute_batch(include_str!("catalogs.sql"))?;
        db.execute_batch(include_str!("cube_review.sql"))?;
        let tx = db.transaction()?;
        for index in 0..27 {
            tx.execute(
                "INSERT INTO matches(id,filename,hash,original,sgf,white,black,games,decision_count)
                 VALUES(randomblob(16),?,randomblob(32),x'','', 'Müller','Mayfield','[]',1)",
                [format!("Round {index:02} \"100%\".xg")],
            )?;
        }
        tx.commit()?;
        drop(db);
        let library = DecisionLibrary::Sqlite(Library::open(path).await?);
        for query in ["", "MÜLLER", "100%", "\"100%\""] {
            let first = library.matches(query.into(), None).await?;
            assert_eq!(first.items.len(), 25);
            assert!(first.items[0].filename.starts_with("Round 26"));
            let second = library.matches(query.into(), first.next).await?;
            assert_eq!(second.items.len(), 2);
            assert!(second.items[0].filename.starts_with("Round 01"));
            assert!(second.next.is_none());
        }
        assert!(library.matches("___".into(), None).await?.items.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn saved_positions_preserve_event_identity_through_backup_and_restart() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("library.sqlite");
        let archive = directory.path().join("bookmarks.neondojo-sqlite");
        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(path.clone()).await?));
        let first = library.import(wc2014()).await?;
        let cube = library
            .event(first.neighbors.next_cube.context("First cube action")?)
            .await?;
        let response = library
            .event(cube.neighbors.next_cube.context("Cube response")?)
            .await?;
        assert_eq!(cube.played.position_id, response.played.position_id);
        for ordinal in 0..25 {
            let checker = library.decision(first.played.match_uuid, ordinal).await?;
            library.set_saved(&checker, true).await?;
        }
        library.set_saved(&cube, true).await?;
        library.set_saved(&cube, true).await?;
        library.set_saved(&response, true).await?;
        let first_page = library.saved_positions("mayfield".into(), None).await?;
        assert_eq!(first_page.items.len(), 25);
        assert_eq!(first_page.items[0].event_id, response.played.id);
        assert_eq!(first_page.items[1].event_id, cube.played.id);
        let last_page = library
            .saved_positions("mayfield".into(), first_page.next)
            .await?;
        assert_eq!(last_page.items.len(), 2);
        assert_eq!(last_page.items[1].event_id, first.played.id);
        assert!(last_page.next.is_none());
        assert!(
            library
                .saved_positions("unknown opponent".into(), None)
                .await?
                .items
                .is_empty()
        );
        library.save(&first, "Keep this note".into()).await?;
        library.backup(archive.clone()).await?;
        drop(library);

        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(path).await?));
        let reopened = library.event(cube.played.id).await?;
        assert!(reopened.saved);
        assert_eq!(reopened.analysis[0].source_move_no, 9);
        let annotated = library.event(first.played.id).await?;
        assert!(annotated.saved);
        assert_eq!(annotated.comment, "Keep this note");
        library.set_saved(&annotated, false).await?;
        library.set_saved(&cube, false).await?;
        assert!(!library.event(cube.played.id).await?.saved);
        assert!(library.event(response.played.id).await?.saved);
        assert_eq!(
            library.event(first.played.id).await?.comment,
            "Keep this note"
        );

        let (restored, decision) = library.restore(archive).await?;
        let decision = decision.context("Restored note")?;
        assert!(decision.saved);
        assert_eq!(decision.played.id, first.played.id);
        assert_eq!(decision.comment, "Keep this note");
        assert!(restored.event(cube.played.id).await?.saved);
        Ok(())
    }

    #[tokio::test]
    async fn stale_save_and_duplicate_import_preserve_late_note_after_reopen() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);
        let first = library.import(wc2014()).await?;
        assert_eq!(first.count, 460);
        let late = library.decision(first.played.match_uuid, 459).await?;
        assert_eq!(
            (late.played.game_no, late.checker.as_ref().unwrap().ply),
            (10, 65)
        );
        assert_eq!(library.save(&late, "Study bearoff".into()).await?, 1);
        assert!(library.save(&late, "Stale draft".into()).await.is_err());
        assert_eq!(library.import(wc2014()).await?.played.id, first.played.id);
        drop(library);
        let reopened = DecisionLibrary::Sqlite(Library::open(path).await?)
            .reopen()
            .await?
            .unwrap();
        assert_eq!(reopened.played.id, late.played.id);
        assert_eq!(reopened.played.position_id, "FAAAGAAAAAAAAA");
        assert_eq!(reopened.played.gnubg_match_id, "EQFuAZAASAAE");
        assert_eq!(
            (reopened.comment.as_str(), reopened.version),
            ("Study bearoff", 1)
        );
        Ok(())
    }

    #[tokio::test]
    async fn cube_notes_distinguish_offer_from_response_and_recover_after_restart() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("cube.sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);
        let first = library.import(wc2014()).await?;
        let offer = library.event(first.neighbors.next_cube.unwrap()).await?;
        let response = library.event(offer.neighbors.next_cube.unwrap()).await?;
        assert_eq!(offer.played.position_id, response.played.position_id);
        assert_ne!(offer.played.gnubg_match_id, response.played.gnubg_match_id);
        assert_eq!(response.neighbors.previous_cube, Some(offer.played.id));
        assert!(offer.neighbors.previous_cube.is_none());
        assert_eq!(offer.analysis[0].source_move_no, 9);
        assert_eq!(response.analysis[0].source_move_no, 10);
        let next_checker = library
            .event(response.neighbors.next_checker.unwrap())
            .await?;
        assert_eq!(next_checker.played.game_no, 2);
        assert_eq!(library.save(&offer, "Double".into()).await?, 1);
        assert_eq!(library.save(&response, "Drop".into()).await?, 1);
        assert!(library.save(&offer, "Stale".into()).await.is_err());
        let current = library.event(offer.played.id).await?;
        assert_eq!(current.comment, "Double");
        assert_eq!(library.save(&current, "Updated double".into()).await?, 2);
        drop(library);
        let library = DecisionLibrary::Sqlite(Library::open(path).await?);
        let recovered = library.reopen().await?.unwrap();
        assert_eq!(recovered.played.id, offer.played.id);
        assert_eq!(
            (recovered.version, recovered.comment.as_str()),
            (2, "Updated double")
        );
        assert_eq!(library.event(response.played.id).await?.comment, "Drop");
        Ok(())
    }

    #[test]
    fn existing_libraries_preserve_saved_occurrences_and_roll_back_on_error() -> Result<()> {
        for (prior, damaged) in [
            (1, false),
            (1, true),
            (2, false),
            (4, false),
            (5, false),
            (6, false),
        ] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("library.sqlite");
            let mut db = Connection::open(&path)?;
            db.pragma_update(None, "application_id", 0x4e444a31)?;
            db.execute_batch(include_str!("schema.sql"))?;
            db.execute_batch(include_str!("catalogs.sql"))?;
            db.pragma_update(None, "user_version", 2)?;
            let data = Match::prepare(&wc2014())?;
            let target = data.rows.last().unwrap().0;
            let tx = db.transaction()?;
            data.insert(&tx)?;
            tx.execute(
                "UPDATE decisions SET comment='Bearoff note',version=1 WHERE id=?",
                [target],
            )?;
            tx.execute("INSERT INTO resume VALUES(1,?)", [target])?;
            // Recreate the prior schema with its existing saved note and occurrence IDs.
            if prior == 1 {
                tx.execute_batch(
                    "DROP TABLE imported_analyses; DROP TABLE match_moves; PRAGMA user_version=1",
                )?;
            }
            if prior >= 4 {
                tx.execute_batch(include_str!("cube_review.sql"))?;
                tx.execute_batch(include_str!("library_search.sql"))?;
            }
            if prior >= 5 {
                tx.execute_batch(include_str!("saved_positions.sql"))?;
            }
            if prior >= 6 {
                tx.execute_batch(include_str!("match_details.sql"))?;
                tx.execute("INSERT INTO match_details(match_id,display_name,version) VALUES(?,'WC2014 final',1)", [data.id.as_bytes()])?;
            }
            if damaged {
                tx.execute("UPDATE matches SET sgf='invalid'", [])?;
            }
            tx.commit()?;
            drop(db);
            let opened = writer(&path);
            assert_eq!(opened.is_err(), damaged);
            let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let version: i32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            assert_eq!(version, if damaged { 1 } else { SCHEMA_VERSION });
            if prior >= 6 {
                let (name, retained): (String, bool) = db.query_row(
                    "SELECT d.display_name,m.collection_only FROM match_details d JOIN matches m ON m.id=d.match_id WHERE m.id=?",
                    [data.id.as_bytes()],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                assert_eq!((name.as_str(), retained), ("WC2014 final", false));
            }
            let (id, note, revision): ([u8;16],String,i32) = db.query_row(
                if damaged { "SELECT d.id,d.comment,d.version FROM resume r JOIN decisions d ON d.id=r.decision_id" } else { "SELECT d.id,d.comment,d.version FROM resume r JOIN match_moves e ON e.id=r.move_id JOIN decisions d ON d.id=e.position_uuid" },
                [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)))?;
            assert_eq!((id, note.as_str(), revision), (target, "Bearoff note", 1));
            if damaged {
                let tables:i32 = db.query_row("SELECT count(*) FROM sqlite_schema WHERE name IN ('match_moves','imported_analyses')",[], |r|r.get(0))?;
                assert_eq!(tables, 0);
            } else {
                let data: String = db.query_row(
                    "SELECT data FROM match_moves WHERE position_uuid=?",
                    [target],
                    |row| row.get(0),
                )?;
                let records = catalog::event_analysis(&db, &serde_json::from_str(&data)?)?;
                assert_eq!(records.len(), 1);
                assert_eq!(records[0].source_move_no, 67);
                assert_eq!(records[0].candidates[0].equity, Some(1.0));
            }
        }
        Ok(())
    }

    #[test]
    fn pending_note_and_match_share_the_commit_outcome() -> Result<()> {
        for fail_commit in [false, true] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("library.sqlite");
            let mut db = writer(&path)?;
            if fail_commit {
                db.execute_batch("CREATE TABLE failure(target TEXT REFERENCES decisions(id) DEFERRABLE INITIALLY DEFERRED);
                    CREATE TRIGGER reject_group AFTER INSERT ON resume BEGIN INSERT INTO failure VALUES('missing'); END;")?;
            }
            let data = Match::prepare(&wc2014())?;
            let target = data.catalog.first_checker_event_id();
            let (send_note, mut queued) = mpsc::channel(1);
            let (note_reply, mut saved) = oneshot::channel();
            send_note
                .try_send(Edit::Note(
                    target,
                    AnnotationUpdate {
                        expected_version: 0,
                        comment: "Late note".into(),
                        tags: vec![],
                    },
                    note_reply,
                ))
                .unwrap();
            let (import_reply, mut imported) = oneshot::channel();
            write_group(&mut db, Some((data, import_reply)), None, &mut queued);
            assert_eq!(imported.try_recv()?.is_err(), fail_commit);
            assert_eq!(saved.try_recv()?.is_err(), fail_commit);
            let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let counts: (i32,i32,i32,i32,i32) = reader.query_row(
                "SELECT (SELECT count(*) FROM matches),count(*),coalesce(sum(version),0),
                 (SELECT count(*) FROM match_moves),(SELECT count(*) FROM imported_analyses) FROM decisions",
                [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
            )?;
            assert_eq!(
                counts,
                if fail_commit {
                    (0, 0, 0, 0, 0)
                } else {
                    (1, 460, 1, 487, 738)
                }
            );
        }
        Ok(())
    }

    fn xg_rollout() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xg-rollout.xg")
    }

    #[tokio::test]
    async fn read_pool_reuses_bounded_connections_with_hardened_pragmas() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pool.sqlite");
        let library = Arc::new(Library::open(path.clone()).await?);
        let (match_id, _) = library.import(wc2014()).await?;
        let first_event = library.checker_event(match_id, 0).await?;

        let mut tasks = tokio::task::JoinSet::new();
        for _ in 0..24 {
            let library = library.clone();
            tasks.spawn(async move {
                library
                    .read(|db| {
                        let busy: i64 = db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
                        let trusted: i64 =
                            db.query_row("PRAGMA trusted_schema", [], |r| r.get(0))?;
                        let query_only: i64 =
                            db.query_row("PRAGMA query_only", [], |r| r.get(0))?;
                        let cache: i64 = db.query_row("PRAGMA cache_size", [], |r| r.get(0))?;
                        Ok((busy, trusted, query_only, cache))
                    })
                    .await
            });
        }
        while let Some(result) = tasks.join_next().await {
            let (busy, trusted, query_only, cache) = result??;
            assert_eq!(busy, i64::from(BUSY_TIMEOUT_MS));
            assert_eq!(trusted, 0);
            assert_eq!(query_only, 1);
            assert_eq!(cache, -8192);
        }
        let opened = library.readers.opened_connections.load(Ordering::Relaxed);
        assert!(
            (1..=READ_POOL_SIZE).contains(&opened),
            "expected 1..={READ_POOL_SIZE} pooled reader opens, got {opened}"
        );
        assert_eq!(
            library.event(first_event).await?.played.match_uuid,
            match_id
        );
        library.close().await;
        assert!(library.event(first_event).await.is_err());

        // Verify writer connection pragmas as well.
        let writer_db = writer(&path)?;
        let busy: i64 = writer_db.query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        let trusted: i64 = writer_db.query_row("PRAGMA trusted_schema", [], |r| r.get(0))?;
        assert_eq!(busy, i64::from(BUSY_TIMEOUT_MS));
        assert_eq!(trusted, 0);
        Ok(())
    }

    #[tokio::test]
    async fn non_import_edits_trigger_background_passive_checkpoints_and_bound_wal() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("edits.sqlite");
        let library = Library::open(path.clone()).await?;
        let (match_id, _) = library.import(wc2014()).await?;
        let event_id = library.checker_event(match_id, 0).await?;
        // Close and reopen so the WAL starts empty before the 500 non-import edits.
        library.close().await;
        drop(library);

        let library = Library::open(path.clone()).await?;
        let wal = wal_path(&path);
        // 500 edits with a ~12 KiB comment (~4 pages per commit = ~8+ MiB uncheckpointed)
        // must both trigger background PASSIVE checkpoints and keep the WAL bounded.
        let payload = "x".repeat(12_000);
        let mut version = 0;
        for step in 0..500 {
            version = library
                .save(
                    event_id,
                    AnnotationUpdate {
                        expected_version: version,
                        comment: format!("edit-{step:03}-{payload}"),
                        tags: vec![],
                    },
                )
                .await?;
        }
        // Measure WAL size while the library is still open (before close truncates it).
        let wal_after_edits = wal_file_len(&wal);
        // Wait for any final in-flight background checkpoint thread to finish.
        library.close().await;
        let checkpoints = library.checkpoints_completed.load(Ordering::Acquire);
        assert!(
            checkpoints >= 2,
            "expected at least 2 background passive checkpoints across 500 non-import edits, got {checkpoints}"
        );
        // WAL must remain bounded near the 2,000-page ceiling even under zero-gap writes.
        let max_expected_wal = u64::from(WAL_AUTOCHECKPOINT_PAGES + 128) * (4_096 + 24);
        assert!(
            wal_after_edits <= max_expected_wal,
            "WAL size grew unboundedly: {wal_after_edits} bytes (limit {max_expected_wal})"
        );
        Ok(())
    }

    #[tokio::test]
    async fn delete_match_clears_resume_for_saved_decisions_and_handles_cube_only_retention()
    -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("delete_resume.sqlite");
        let library = DecisionLibrary::Sqlite(Library::open(path.clone()).await?);

        // Two active matches: annotate a saved decision on the newer match last,
        // then delete that match and assert reopen() falls back to the surviving match.
        let survivor = library.import(xg_rollout()).await?;
        let doomed = library.import(wc2014()).await?;
        let doomed_id = doomed.played.match_uuid;
        let saved_checker_0 = doomed;
        let saved_checker_1 = library.decision(doomed_id, 1).await?;
        library.set_saved(&saved_checker_0, true).await?;
        library.set_saved(&saved_checker_1, true).await?;
        library
            .save(&saved_checker_1, "Annotated saved checker last".into())
            .await?;

        library.delete_match(doomed_id).await?;
        let reopened = library
            .reopen()
            .await?
            .context("Surviving active match should reopen")?;
        assert_eq!(reopened.played.match_uuid, survivor.played.match_uuid);
        assert_eq!(reopened.played.id, survivor.played.id);
        let (_, _, decisions, events, decision_count) = library_storage_counts(&path, doomed_id)?;
        assert_eq!((decisions, events, decision_count), (2, 2, 2));
        assert_eq!(library.event(saved_checker_0.played.id).await?.count, 2);

        // Delete the surviving match with ONLY a cube decision saved (0 checker
        // decisions retained) and annotated last.
        let survivor_id = survivor.played.match_uuid;
        let survivor_cube = library
            .event(
                survivor
                    .neighbors
                    .next_cube
                    .context("Cube decision in xg-rollout fixture")?,
            )
            .await?;
        library.set_saved(&survivor_cube, true).await?;
        library
            .save(&survivor_cube, "Annotated saved cube last".into())
            .await?;
        library.delete_match(survivor_id).await?;
        assert!(library.reopen().await?.is_none());
        let retained_cube = library.event(survivor_cube.played.id).await?;
        assert!(retained_cube.saved && !retained_cube.source_available);
        assert_eq!(retained_cube.comment, "Annotated saved cube last");
        let (_, _, decisions, events, decision_count) = library_storage_counts(&path, survivor_id)?;
        assert_eq!((decisions, events, decision_count), (0, 1, 1));

        // Even if a pre-existing database has a stale `resume` row pointing at a
        // `collection_only = 1` match, `reopen()` must ignore it.
        drop(library);
        let db = writer(&path)?;
        db.execute(
            "INSERT INTO resume(slot,move_id) VALUES(1,?1)
             ON CONFLICT(slot) DO UPDATE SET move_id=excluded.move_id",
            [saved_checker_1.played.id.as_bytes()],
        )?;
        drop(db);
        let reopened_lib = DecisionLibrary::Sqlite(Library::open(path).await?);
        assert!(reopened_lib.reopen().await?.is_none());
        Ok(())
    }
}
