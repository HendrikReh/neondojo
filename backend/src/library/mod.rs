//! The main NeonDojo library file.
//!
//! [`SCHEMA`] is the SQLite form of the PostgreSQL schema: one table per
//! PostgreSQL table, in the encodings of [`crate::sqlite_store::codec`].
//! [`transfer`] carries an existing PostgreSQL library over into a new file.
//! The backend areas move onto this schema one by one; see
//! `docs/superpowers/plans/2026-12-03-sqlite-main-port.md`.

pub mod functions;
pub mod transfer;

#[cfg(test)]
pub(crate) mod parity;
#[cfg(test)]
mod tests;

use crate::sqlite_store::{Schema, Store};
use anyhow::{Context, Result, bail};
use chrono::Utc;
use rusqlite::Transaction;
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
    sync::Arc,
};

/// `NDJ2`. The Standalone library uses `NDJ1`, so neither app opens the
/// other's file by mistake.
pub const APPLICATION_ID: i32 = 0x4e44_4a32;

pub static SCHEMA: Schema = Schema {
    application_id: APPLICATION_ID,
    steps: &[version_1],
    functions: functions::register,
};

/// Rows every library starts with: the built-in match collections, the
/// study preferences and the NeonGammon installation slot. `?1` is now.
const SEED: [&str; 2] = [
    "INSERT INTO databases
         (id, name, description, version, is_default, collection_only, created_at, updated_at)
     VALUES
         (x'00000000000000000000000000000001', 'My matches', '', 2, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000002', 'Saved positions',
          'Internal storage for independent saved occurrences', 1, 0, 1, ?1, ?1),
         (x'00000000000000000000000000000003', 'Bot Matches', '', 1, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000004', 'Paused Matches', '', 1, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000005', 'Engine Duels', '', 1, 0, 0, ?1, ?1),
         (x'81a18d0f38c14db881c0a743adbc4480', 'Unsorted',
          'Matches ohne konkrete Zuordnung', 3, 1, 0, ?1, ?1)",
    "INSERT INTO learning_preferences (id, updated_at) VALUES (1, ?1)",
];

fn version_1(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v1.sql"))?;
    let now = Utc::now().timestamp_micros();
    for statement in SEED {
        tx.execute(statement, [now])?;
    }
    tx.execute(
        "INSERT INTO engine_installations (engine_id) VALUES ('bgsage')",
        [],
    )?;
    Ok(())
}

/// Open the library at `path`, creating it when the file does not exist.
///
/// This checks neither the volume nor other processes. The running app opens
/// its library through [`Library::open`].
pub async fn open(path: PathBuf) -> Result<Store> {
    Store::open(path, &SCHEMA).await
}

/// The library of a running app, owned by this process.
///
/// One writer thread orders all writes and publishes their notifications
/// inside this process, so a second process on the same file would bypass
/// both. A lock on the sibling file `<name>.lock` keeps it out until
/// [`Library::close`] or until the last clone is dropped.
#[derive(Clone)]
pub struct Library {
    store: Store,
    lock: Arc<File>,
}

impl Library {
    /// Open the library at `path` for this process alone, creating the file
    /// when it does not exist. Its folder must exist on a local disk.
    pub async fn open(path: PathBuf) -> Result<Self> {
        let (path, lock) = tokio::task::spawn_blocking(move || claim(&path)).await??;
        // A failed open drops the lock file and with it the lock.
        let store = open(path).await?;
        Ok(Self {
            store,
            lock: Arc::new(lock),
        })
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Finish queued writes, close every connection, and let another process
    /// open the library.
    pub async fn close(&self) -> Result<()> {
        let closed = self.store.close().await;
        let unlocked = self.lock.unlock().context("Release the library lock");
        closed.and(unlocked)
    }
}

/// Resolve `path`, check its volume, and take the library lock.
fn claim(path: &Path) -> Result<(PathBuf, File)> {
    let name = path.file_name().context("Choose a library file")?;
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    let folder = fs::canonicalize(folder)
        .with_context(|| format!("Open the library folder {}", folder.display()))?;
    ensure_local_volume(&folder)?;
    let path = folder.join(name);
    let mut lock_name = name.to_owned();
    lock_name.push(".lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join(lock_name))
        .context("Create the library lock file")?;
    match lock.try_lock() {
        Ok(()) => Ok((path, lock)),
        Err(TryLockError::WouldBlock) => bail!(
            "The library {} is already open in another NeonDojo window or process",
            path.display()
        ),
        Err(TryLockError::Error(error)) => Err(error).context("Lock the library"),
    }
}

/// SQLite's locks and the shared WAL index are only reliable on a local file
/// system, so a library on a network volume is refused.
#[cfg(target_os = "macos")]
fn ensure_local_volume(folder: &Path) -> Result<()> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};

    let name = CString::new(folder.as_os_str().as_bytes()).context("Invalid library path")?;
    let mut volume = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `name` is a NUL-terminated path and `volume` is writable memory
    // for one `statfs`, which the call fills in when it returns 0.
    let volume = unsafe {
        if libc::statfs(name.as_ptr(), volume.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error()).context("Inspect the library volume");
        }
        volume.assume_init()
    };
    if volume.f_flags & libc::MNT_LOCAL as u32 == 0 {
        bail!(
            "{} is on a network volume. Keep the library on a local disk.",
            folder.display()
        );
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn ensure_local_volume(_folder: &Path) -> Result<()> {
    Ok(())
}
