use super::{APP_ID, SCHEMA_VERSION, identity};
use anyhow::{Context, Result, ensure};
use rusqlite::{
    Connection,
    backup::{Backup, StepResult},
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use tempfile::{NamedTempFile, TempDir};
use uuid::Uuid;

pub(super) struct Session {
    root: PathBuf,
    _lock: File,
    publication: Mutex<()>,
}

impl Session {
    pub(super) fn open(root: PathBuf) -> Result<(Self, PathBuf)> {
        let root = fs::canonicalize(parent(&root))?.join(
            root.file_name()
                .context("Choose a standalone library file")?,
        );
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(sibling(&root, ".lock"))?;
        lock.try_lock()
            .context("This standalone library is already open")?;
        let selected = selected_path(&root)?;
        Ok((
            Self {
                root,
                _lock: lock,
                publication: Mutex::new(()),
            },
            selected,
        ))
    }

    pub(super) fn stage(&self, source: &Path) -> Result<Staged> {
        ensure!(source.is_file(), "Choose a standalone SQLite backup file");
        let from = snapshot(source)?;
        ensure!(
            from.pragma_query_value(None, "journal_mode", |r| r.get::<_, String>(0))? == "delete",
            "Choose a portable standalone backup file"
        );
        validate_schema(&from)?;
        let generations = sibling(&self.root, ".generations");
        if !generations.is_dir() {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(&generations)?;
            sync_directory(parent(&self.root))?;
        }
        let id = Uuid::new_v4().to_string();
        let directory = tempfile::Builder::new()
            .prefix(&id)
            .rand_bytes(0)
            .tempdir_in(&generations)?;
        let staged = Staged { directory, id };
        let path = staged.path();
        copy_snapshot(from, &path, true)?;
        let db = super::writer(&path)?;
        let busy: i32 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        ensure!(busy == 0, "Could not checkpoint the staged library");
        db.close().map_err(|(_, error)| error)?;
        File::open(&path)?.sync_all()?;
        sync_directory(staged.directory.path())?;
        sync_directory(&generations)?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "staged");
        Ok(staged)
    }

    pub(super) fn activate(&self, staged: Staged, previous: &Path) -> Result<()> {
        let _publication = self
            .publication
            .lock()
            .map_err(|_| anyhow::anyhow!("Standalone library publication failed"))?;
        ensure!(
            selected_path(&self.root)? == previous,
            "The active library changed during restore"
        );
        let root_dir = parent(&self.root);
        let mut selector = NamedTempFile::new_in(root_dir)?;
        selector.write_all(staged.id.as_bytes())?;

        selector.as_file().sync_all()?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "before-publish");
        selector.persist(sibling(&self.root, ".current"))?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "after-publish");
        // After publication the selector owns this generation. Keep it even if a directory
        // sync reports an error, since the current process and selector must agree.
        let _ = staged.directory.keep();
        match sync_directory(root_dir) {
            Ok(()) => {
                tracing::debug!(target: "neondojo::decision_library::restore", phase = "synced")
            }
            Err(error) => {
                tracing::warn!(%error, "Could not sync the standalone library selector directory")
            }
        }
        Ok(())
    }
}

pub(super) struct Staged {
    directory: TempDir,
    id: String,
}

impl Staged {
    pub(super) fn path(&self) -> PathBuf {
        self.directory.path().join("library.sqlite3")
    }
}

pub(super) fn export(source: &Path, destination: &Path) -> Result<()> {
    ensure!(
        !destination.exists(),
        "A file already exists at the backup destination"
    );
    let staged = NamedTempFile::new_in(parent(destination))?;
    let from = snapshot(source)?;
    let matches: i64 = from.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?;
    tracing::info!(matches, "SQLite backup snapshot pinned");
    copy_snapshot(from, staged.path(), false)?;
    staged.as_file().sync_all()?;
    staged.persist_noclobber(destination)?;
    sync_directory(parent(destination))?;
    Ok(())
}

fn snapshot(path: &Path) -> Result<Connection> {
    let db = crate::untrusted_sqlite::open(path)?;
    db.execute_batch("BEGIN; SELECT name FROM sqlite_schema LIMIT 1;")?;
    Ok(db)
}

fn copy_snapshot(from: Connection, path: &Path, restoring: bool) -> Result<()> {
    let mut to = Connection::open(path)?;
    to.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA fullfsync=ON;")?;
    {
        let backup = Backup::new(&from, &mut to)?;
        let mut complete = false;
        if restoring {
            match backup.step(128)? {
                StepResult::More => tracing::debug!(
                    target: "neondojo::decision_library::restore", phase = "copying",
                    remaining_pages = backup.progress().remaining,
                ),
                StepResult::Done => complete = true,
                _ => anyhow::bail!("Could not start copying the pinned SQLite snapshot"),
            }
        }
        ensure!(
            complete || backup.step(-1)? == StepResult::Done,
            "Could not copy the pinned SQLite snapshot"
        );
    }
    drop(from);
    let mode: String = to.query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))?;
    ensure!(
        mode == "delete",
        "Could not make a self-contained SQLite backup"
    );
    validate_schema(&to)?;
    let check: String = to.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(
        check == "ok",
        "SQLite backup integrity check failed: {check}"
    );
    let mut foreign_keys = to.prepare("PRAGMA foreign_key_check")?;
    ensure!(
        foreign_keys.query([])?.next()?.is_none(),
        "SQLite backup contains invalid references"
    );
    Ok(())
}

fn validate_schema(db: &Connection) -> Result<()> {
    let (app, version, _) = identity(db)?;
    ensure!(
        app == APP_ID
            && (1..=SCHEMA_VERSION).contains(&version)
            && db.pragma_query_value(None, "page_size", |row| row.get::<_, i32>(0))? == 4096,
        "This file is not a supported standalone backup"
    );
    let expected = Connection::open_in_memory()?;
    expected.execute_batch(include_str!("../schema.sql"))?;
    if version >= 2 {
        expected.execute_batch(include_str!("../catalogs.sql"))?;
    }
    if version >= 3 {
        expected.execute_batch(include_str!("../cube_review.sql"))?;
    }
    if version >= 4 {
        expected.execute_batch(include_str!("../library_search.sql"))?;
    }
    let schema = |db: &Connection| -> rusqlite::Result<Vec<_>> {
        db.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY type,name")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect()
    };
    ensure!(
        schema(db)? == schema(&expected)?,
        "Unexpected standalone backup schema"
    );
    Ok(())
}

fn selected_path(root: &Path) -> Result<PathBuf> {
    match File::open(sibling(root, ".current")) {
        Ok(file) => {
            let mut value = String::new();
            file.take(37).read_to_string(&mut value)?;
            let id = Uuid::parse_str(&value).context("Invalid standalone library selector")?;
            let path = sibling(root, ".generations")
                .join(id.to_string())
                .join("library.sqlite3");
            ensure!(path.is_file(), "The selected library generation is missing");
            Ok(path)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(root.into()),
        Err(error) => Err(error.into()),
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or(path.as_os_str()).to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn sync_directory(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision_library::{DecisionLibrary, sqlite::Library};
    use std::sync::Arc;

    #[tokio::test]
    async fn restore_keeps_previous_generation_and_both_notes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let archive = directory.path().join("notes.neondojo-sqlite");
        let invalid = directory.path().join("invalid.neondojo-sqlite");
        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(root.clone()).await?));
        assert!(Library::open(root.clone()).await.is_err());
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
        let checker = library.import(fixture).await?;
        library.save(&checker, "Checker note".into()).await?;
        let cube = library
            .event(checker.neighbors.next_cube.context("Cube fixture")?)
            .await?;
        library.save(&cube, "Cube note".into()).await?;
        library.backup(archive.clone()).await?;
        assert!(library.backup(archive.clone()).await.is_err());
        let wrong_schema = Connection::open(&invalid)?;
        wrong_schema.pragma_update(None, "application_id", APP_ID)?;
        wrong_schema.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        wrong_schema.execute_batch("CREATE TABLE unrelated(a INTEGER)")?;
        drop(wrong_schema);
        assert!(library.restore(invalid).await.is_err());
        assert_eq!(selected_path(&root)?, root);
        let current = library.event(cube.played.id).await?;
        library.save(&current, "Newer cube note".into()).await?;
        let (restored, decision) = library.restore(archive).await?;
        assert_eq!(decision.context("Restored note")?.comment, "Cube note");
        assert_eq!(
            library.event(cube.played.id).await?.comment,
            "Newer cube note"
        );
        assert_ne!(selected_path(&root)?, root);
        drop(restored);
        drop(library);

        let reopened = DecisionLibrary::Sqlite(Library::open(root.clone()).await?);
        assert_eq!(
            reopened.reopen().await?.context("Reopened note")?.comment,
            "Cube note"
        );
        assert_eq!(
            reopened.event(checker.played.id).await?.comment,
            "Checker note"
        );
        assert!(root.is_file());
        Ok(())
    }
}
