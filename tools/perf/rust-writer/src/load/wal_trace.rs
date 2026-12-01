//! One traced writer per benchmark process. All intervals use the driver's monotonic epoch.
use super::Result;
use rusqlite::ffi;
use sqlx::SqliteConnection;
use std::{
    ffi::{c_char, c_int, c_void},
    path::Path,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

struct Trace {
    epoch: Instant,
    threshold: i32,
    before_commit: AtomicU64,
    commits: Mutex<Vec<Commit>>,
    maintenance: Mutex<Vec<Pass>>,
}

struct Commit {
    before: u64,
    wal: u64,
    exit: u64,
    frames: i32,
    checkpoint_rc: Option<i32>,
}

struct Pass {
    start: Instant,
    end: Instant,
    kind: &'static str,
}

static TRACE: OnceLock<Trace> = OnceLock::new();

impl Trace {
    fn ns(&self, t: Instant) -> u64 {
        (t - self.epoch).as_nanos() as u64
    }
}

unsafe extern "C" fn wal_callback(
    _: *mut c_void,
    db: *mut ffi::sqlite3,
    name: *const c_char,
    frames: c_int,
) -> c_int {
    let Some(t) = TRACE.get() else {
        return ffi::SQLITE_OK;
    };
    let wal = t.ns(Instant::now());
    // Reproduce sqlite3WalDefaultHook for the actual configured threshold.
    // SQLite supplies the live connection and schema name and permits checkpointing
    // inside this post-commit hook. Like the stock hook, record and ignore a busy/error return.
    let checkpoint_rc = (t.threshold > 0 && frames >= t.threshold)
        .then(|| unsafe { ffi::sqlite3_wal_checkpoint(db, name) });
    let exit = t.ns(Instant::now());
    t.commits
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(Commit {
            before: t.before_commit.load(Ordering::Relaxed),
            wal,
            exit,
            frames,
            checkpoint_rc,
        });
    ffi::SQLITE_OK
}

pub(super) async fn install(db: &mut SqliteConnection, epoch: Instant) -> Result<()> {
    let threshold: i32 = sqlx::query_scalar("PRAGMA wal_autocheckpoint")
        .fetch_one(&mut *db)
        .await?;
    TRACE
        .set(Trace {
            epoch,
            threshold,
            before_commit: AtomicU64::new(0),
            commits: Mutex::new(Vec::new()),
            maintenance: Mutex::new(Vec::new()),
        })
        .map_err(|_| "second traced writer in the same process")?;
    let t = TRACE.get().unwrap();
    let mut handle = db.lock_handle().await?;
    handle.set_commit_hook(move || {
        t.before_commit
            .store(t.ns(Instant::now()), Ordering::Relaxed);
        true
    });
    // The SQLx handle is locked for registration. The callback has process-lifetime
    // state, and both bindings link the same bundled libsqlite3-sys.
    unsafe {
        ffi::sqlite3_wal_hook(
            handle.as_raw_handle().as_ptr(),
            Some(wal_callback),
            std::ptr::null_mut(),
        );
    }
    Ok(())
}

pub(super) fn maintenance(start: Instant, end: Instant, kind: &'static str) {
    if let Some(t) = TRACE.get() {
        t.maintenance
            .lock()
            .unwrap()
            .push(Pass { start, end, kind });
    }
}

pub(super) fn save(root: &Path) -> Result<()> {
    if let Some(t) = TRACE.get() {
        let commits: Vec<_> = t
            .commits
            .lock()
            .unwrap()
            .iter()
            .map(|c| {
                serde_json::json!({
                    "before_commit_ns":c.before,"wal_hook_ns":c.wal,"hook_exit_ns":c.exit,
                    "frames":c.frames,"inline_checkpoint_rc":c.checkpoint_rc,
                })
            })
            .collect();
        let passes: Vec<_> = t
            .maintenance
            .lock()
            .unwrap()
            .iter()
            .map(|p| {
                serde_json::json!({
                    "start_ns":t.ns(p.start),"end_ns":t.ns(p.end),"kind":p.kind,
                })
            })
            .collect();
        std::fs::write(
            root.join("wal-trace.json"),
            serde_json::to_vec(&serde_json::json!({
                "autocheckpoint_frames":t.threshold, "commits":commits, "checkpoints":passes
            }))?,
        )?;
    }
    Ok(())
}
