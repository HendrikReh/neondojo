//! The main NeonDojo library file.
//!
//! [`SCHEMA`] is the SQLite form of the PostgreSQL schema: one table per
//! PostgreSQL table, in the encodings of [`crate::sqlite_store::codec`].
//! [`transfer`] carries an existing PostgreSQL library over into a new file.
//! The backend areas move onto this schema one by one; see
//! `docs/superpowers/plans/2026-12-03-sqlite-main-port.md`.

pub(crate) mod derived;
pub mod functions;
pub mod transfer;

#[cfg(test)]
mod actions_tests;
#[cfg(test)]
mod anki_sync_tests;
#[cfg(test)]
mod anki_tests;
#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod cards_tests;
#[cfg(test)]
mod catalog_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod jobs_tests;
#[cfg(test)]
mod match_analysis_tests;
#[cfg(test)]
mod mistakes_tests;
#[cfg(test)]
mod notes_tests;
#[cfg(test)]
pub(crate) mod parity;
#[cfg(test)]
mod players_tests;
#[cfg(test)]
mod positions_tests;
#[cfg(test)]
mod reports_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod rounds_tests;
#[cfg(test)]
mod statistics_tests;
#[cfg(test)]
mod study_tests;
#[cfg(test)]
mod tests;

use crate::sqlite_store::{Schema, Store, lock::FileLock};
use anyhow::{Context, Result, bail};
use chrono::Utc;
use rusqlite::Transaction;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// `NDJ2`. The Standalone library uses `NDJ1`, so neither app opens the
/// other's file by mistake.
pub const APPLICATION_ID: i32 = 0x4e44_4a32;

pub static SCHEMA: Schema = Schema {
    application_id: APPLICATION_ID,
    steps: &[version_1],
    functions: functions::register,
    // Version 1 stays editable until the release that switches the main app
    // to SQLite; set this to false with that release.
    latest_unreleased: true,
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
/// both. A lock on the sibling file `<name>.lock` keeps it out, and keeps a
/// second open in this process out, until [`Library::close`] or until the
/// last clone is dropped.
#[derive(Clone)]
pub struct Library {
    store: Store,
    lock: Arc<Mutex<Option<FileLock>>>,
}

impl Library {
    /// Open the library at `path` for this process alone, creating the file
    /// when it does not exist. Its folder must exist on a local disk.
    pub async fn open(path: PathBuf) -> Result<Self> {
        let (path, lock) = tokio::task::spawn_blocking(move || claim(&path)).await??;
        // A failed open drops the lock.
        let store = open(path).await?;
        Ok(Self {
            store,
            lock: Arc::new(Mutex::new(Some(lock))),
        })
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Finish queued writes, close every connection, and let another process
    /// open the library.
    pub async fn close(&self) -> Result<()> {
        let closed = self.store.close().await;
        // Dropping the lock releases it.
        self.lock.lock().unwrap_or_else(|e| e.into_inner()).take();
        closed
    }
}

/// Resolve `path`, check its volume, and take the library lock.
fn claim(path: &Path) -> Result<(PathBuf, FileLock)> {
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
    let already_open = format!(
        "The library {} is already open in another NeonDojo window or process",
        path.display()
    );
    let lock = FileLock::acquire(folder.join(lock_name), &already_open)?;
    Ok((path, lock))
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
