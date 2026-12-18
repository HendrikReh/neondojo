//! Library operations that run before a backend exists.
use super::{Library, OpenError, OpenMode, SCHEMA, backup, claim, library_root};
use crate::{
    sqlite_store::{self, lock::FileLock},
    untrusted_sqlite,
};
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryPreview {
    pub version: i32,
    /// Kernel-reported PID, including this process when switching libraries.
    pub owner: Option<u32>,
}

fn read_snapshot(root: &Path) -> Result<(Connection, i32)> {
    sqlite_store::ensure_supported_sqlite()?;
    let active = backup::read_selection(root)?.current;
    let metadata = fs::metadata(&active)
        .map_err(|error| OpenError::missing_if_not_found(&active, error.into()))?;
    ensure!(metadata.is_file(), "Choose a regular library file");
    let db = untrusted_sqlite::open_with_wal(&active)?;
    (SCHEMA.functions)(&db)?;
    db.execute_batch("BEGIN")?;
    let (_, version, _) = sqlite_store::validated_identity(&db, &SCHEMA, false)?;
    Ok((db, version))
}

impl Library {
    pub fn schema_version() -> i32 {
        SCHEMA.steps.len() as i32
    }

    /// Preview the active generation without claiming, migrating or pruning it.
    pub async fn inspect(path: PathBuf) -> Result<LibraryPreview> {
        tokio::task::spawn_blocking(move || {
            let root = library_root(&path)?;
            let owner = FileLock::owner(&backup::sibling(&root, ".lock"))?;
            let (_, version) = read_snapshot(&root)?;
            Ok(LibraryPreview { version, owner })
        })
        .await?
    }

    /// Consent applies only to the version shown in the dialog. The writer
    /// checks it under the library lock immediately before taking a backup.
    pub async fn open_selected(path: PathBuf, upgrade_from: Option<i32>) -> Result<Self> {
        Self::open_with(path, OpenMode::Selected(upgrade_from)).await
    }

    /// A consistent, private SQLite copy, including committed WAL frames.
    /// The caller can upgrade the copy independently after publication.
    pub async fn copy_for_open(source: PathBuf, destination: PathBuf) -> Result<()> {
        tokio::task::spawn_blocking(move || {
            let root = library_root(&source)?;
            ensure!(
                !backup::is_library_destination(&root, &destination)?,
                "Choose a copy outside the source library and its managed files"
            );
            let (target, _lock) = claim(&destination)?;
            for suffix in ["", ".current", ".generations", "-wal", "-shm", "-journal"] {
                if backup::sibling(&target, suffix).try_exists()? {
                    return Err(OpenError::AlreadyExists { path: destination }.into());
                }
            }
            let directory = target.parent().context("Choose a copy destination")?;
            let temp = NamedTempFile::new_in(directory)?;
            let (snapshot, _) = read_snapshot(&root)?;
            backup::copy_and_verify_snapshot(snapshot, temp.path())?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&target)?;
            backup::sync_directory(directory)
        })
        .await?
    }
}
