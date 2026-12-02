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

pub(super) struct Selection {
    pub(super) current: PathBuf,
    pub(super) previous: Option<PathBuf>,
}

impl Session {
    pub(super) fn open(root: PathBuf) -> Result<(Self, Selection)> {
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
        let selected = read_selection(&root)?;
        let session = Self {
            root,
            _lock: lock,
            publication: Mutex::new(()),
        };
        if let Err(error) = session.clean_staging(&selected) {
            tracing::warn!(%error, "Could not finish standalone restore staging cleanup");
        }
        Ok((session, selected))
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
        create_private_directory(&generations)?;
        let markers = generations.join(".staging");
        create_private_directory(&markers)?;
        let id = Uuid::new_v4().to_string();

        ensure!(
            matches!(
                fs::symlink_metadata(generations.join(&id)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound
            ),
            "Restore generation path is already in use"
        );
        // Persist ownership before creating the directory the restore will write to.
        File::create_new(markers.join(&id))?.sync_all()?;
        sync_directory(&markers)?;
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
        let _publication = self.lock_publication()?;
        let selection = read_selection(&self.root)?;
        ensure!(
            selection.current == previous,
            "The active library changed during restore"
        );
        self.retain_selection(&selection)?;
        self.publish(&staged.path(), previous, staged.directory.path())?;

        // The selector owns this generation after publication.
        let _ = staged.directory.keep();
        let finish = || -> Result<()> {
            self.sync_selector()?;
            remove_marker(
                &sibling(&self.root, ".generations").join(".staging"),
                &staged.id,
            )
        };
        if let Err(error) = finish() {
            tracing::warn!(%error, "Could not finish publishing the standalone library selector");
        }
        Ok(())
    }

    pub(super) fn switch_previous(&self, from: &Path, to: &Path) -> Result<()> {
        let _publication = self.lock_publication()?;
        let selection = read_selection(&self.root)?;
        ensure!(
            selection.current == from && selection.previous.as_deref() == Some(to) && to.is_file(),
            "The previous library is no longer available"
        );
        self.retain_selection(&selection)?;
        self.publish(to, from, parent(&self.root))?;
        if let Err(error) = self.sync_selector() {
            tracing::warn!(%error, "Could not finish syncing the standalone library selector");
        }
        Ok(())
    }

    fn lock_publication(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.publication
            .lock()
            .map_err(|_| anyhow::anyhow!("Standalone library publication failed"))
    }

    fn retain_selection(&self, selection: &Selection) -> Result<()> {
        let generations = sibling(&self.root, ".generations");
        let markers = generations.join(".staging");
        if !is_directory(&generations)? || !is_directory(&markers)? {
            return Ok(());
        }
        for library in std::iter::once(&selection.current).chain(selection.previous.iter()) {
            if let Some(id) = generation_id(library, &generations) {
                self.retire_selected_marker(&markers, id)?;
            }
        }
        Ok(())
    }

    fn publish(&self, current: &Path, previous: &Path, directory: &Path) -> Result<()> {
        let generations = sibling(&self.root, ".generations");
        let token = |library: &Path| -> Result<String> {
            if library == self.root {
                Ok("root".into())
            } else {
                generation_id(library, &generations)
                    .map(str::to_owned)
                    .context("Invalid standalone library location")
            }
        };
        let mut selector = NamedTempFile::new_in(directory)?;
        writeln!(selector, "{}\n{}", token(current)?, token(previous)?)?;
        selector.as_file().sync_all()?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "before-publish");
        selector.persist(sibling(&self.root, ".current"))?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "after-publish");
        Ok(())
    }

    fn sync_selector(&self) -> Result<()> {
        sync_directory(parent(&self.root))?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "synced");
        Ok(())
    }

    fn clean_staging(&self, selected: &Selection) -> Result<()> {
        let generations = sibling(&self.root, ".generations");
        let markers = generations.join(".staging");
        if !is_directory(&generations)? || !is_directory(&markers)? {
            return Ok(());
        }
        let mut protected = Vec::new();
        for path in std::iter::once(&selected.current).chain(selected.previous.iter()) {
            protected.push(path.clone());
            match fs::canonicalize(path) {
                Ok(path) => protected.push(path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        for entry in fs::read_dir(&markers)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|name| canonical_uuid(name)) else {
                continue;
            };
            if !entry.file_type()?.is_file() {
                continue;
            }
            let candidate = generations.join(id);
            if protected.iter().any(|path| path.starts_with(&candidate)) {
                self.retire_selected_marker(&markers, id)?;
            } else {
                // Keep the marker until removal finishes, so an interrupted cleanup is
                // retried. is_directory uses symlink_metadata to leave links untouched.
                if is_directory(&candidate)? {
                    fs::remove_dir_all(&candidate)?;
                }
                sync_directory(&generations)?;
                remove_marker(&markers, id)?;
            }
        }
        Ok(())
    }

    fn retire_selected_marker(&self, markers: &Path, id: &str) -> Result<()> {
        sync_directory(parent(&self.root))?;
        remove_marker(markers, id)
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
    if version >= 5 {
        expected.execute_batch(include_str!("../saved_positions.sql"))?;
    }
    if version >= 6 {
        expected.execute_batch(include_str!("../match_details.sql"))?;
    }
    if version >= 7 {
        expected.execute_batch(include_str!("../match_retention.sql"))?;
    }
    if version >= 8 {
        expected.execute_batch(include_str!("../error_search.sql"))?;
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

fn canonical_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value)
}

fn generation_id<'a>(library: &'a Path, generations: &Path) -> Option<&'a str> {
    let directory = library
        .parent()
        .filter(|dir| dir.parent() == Some(generations))?;
    directory
        .file_name()?
        .to_str()
        .filter(|value| canonical_uuid(value))
}

fn is_directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn create_private_directory(path: &Path) -> Result<()> {
    if is_directory(path)? {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    sync_directory(parent(path))
}

fn remove_marker(markers: &Path, id: &str) -> Result<()> {
    match fs::remove_file(markers.join(id)) {
        Ok(()) => sync_directory(markers),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => sync_directory(markers),
        Err(error) => Err(error.into()),
    }
}

fn read_selection(root: &Path) -> Result<Selection> {
    let file = match File::open(sibling(root, ".current")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Selection {
                current: root.into(),
                previous: None,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut value = String::new();
    // Two canonical UUIDs and two newlines fit in 74 bytes.
    file.take(75).read_to_string(&mut value)?;
    let mut locations = value.lines();
    let path = |token: &str| {
        if token == "root" {
            return Ok(root.into());
        }
        let id = Uuid::parse_str(token).context("Invalid standalone library selector")?;
        Ok::<_, anyhow::Error>(
            sibling(root, ".generations")
                .join(id.to_string())
                .join("library.sqlite3"),
        )
    };
    let current = path(
        locations
            .next()
            .context("Empty standalone library selector")?,
    )?;
    let previous = locations.next().map(path).transpose()?;
    ensure!(
        value.len() < 75 && locations.next().is_none() && previous.as_ref() != Some(&current),
        "Invalid standalone library selector"
    );
    ensure!(
        current.is_file(),
        "The selected library generation is missing"
    );
    Ok(Selection { current, previous })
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

    #[test]
    fn startup_reaps_only_marked_inactive_generations_under_the_lock() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let (session, _) = Session::open(root.clone())?;
        let generations = sibling(&root, ".generations");
        let markers = generations.join(".staging");
        fs::create_dir_all(&markers)?;
        let make_generation = |data: &str| -> Result<_> {
            let id = Uuid::new_v4().to_string();
            let path = generations.join(&id);
            fs::create_dir(&path)?;
            fs::write(path.join("library.sqlite3"), data)?;
            Ok((id, path))
        };
        let (active, active_dir) = make_generation("active")?;
        let (previous, previous_dir) = make_generation("previous library")?;
        let (_, older_dir) = make_generation("older library")?;
        let (abandoned, abandoned_dir) = make_generation("partial copy")?;
        fs::write(
            sibling(&root, ".current"),
            format!("{active}\n{previous}\n"),
        )?;
        let dangling = Uuid::new_v4().to_string();
        for id in [&active, &previous, &abandoned, &dangling] {
            File::create_new(markers.join(id))?;
        }
        #[cfg(unix)]
        {
            let link = Uuid::new_v4().to_string();
            std::os::unix::fs::symlink(&previous_dir, generations.join(&link))?;
            File::create_new(markers.join(link))?;
        }

        assert!(Session::open(root.clone()).is_err());
        assert!(abandoned_dir.is_dir());
        drop(session);

        let (_session, selected) = Session::open(root)?;
        assert_eq!(fs::read_to_string(selected.current)?, "active");
        assert_eq!(
            fs::read_to_string(previous_dir.join("library.sqlite3"))?,
            "previous library"
        );
        assert_eq!(
            fs::read_to_string(older_dir.join("library.sqlite3"))?,
            "older library"
        );
        assert!(active_dir.is_dir());
        assert!(!abandoned_dir.exists());
        assert!(fs::read_dir(markers)?.next().is_none());
        Ok(())
    }

    #[test]
    fn invalid_selector_leaves_staging_intact() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let generations = sibling(&root, ".generations");
        let markers = generations.join(".staging");
        let id = Uuid::new_v4().to_string();
        let candidate = generations.join(&id);
        fs::create_dir_all(&markers)?;
        fs::create_dir(&candidate)?;
        File::create_new(markers.join(&id))?;
        fs::write(sibling(&root, ".current"), "invalid")?;

        assert!(Session::open(root).is_err());
        assert!(candidate.is_dir());
        assert!(markers.join(id).is_file());
        Ok(())
    }

    #[tokio::test]
    async fn restore_keeps_previous_generation_and_both_notes() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let archive = directory.path().join("notes.neondojo-sqlite");
        let invalid = directory.path().join("invalid.neondojo-sqlite");
        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(root.clone()).await?));
        assert!(!library.can_switch_previous());
        assert!(library.switch_previous().await.is_err());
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
        assert_eq!(read_selection(&root)?.current, root);
        let current = library.event(cube.played.id).await?;
        library.save(&current, "Newer cube note".into()).await?;
        let (restored, decision) = library.restore(archive).await?;
        assert_eq!(decision.context("Restored note")?.comment, "Cube note");
        assert_eq!(
            library.event(cube.played.id).await?.comment,
            "Newer cube note"
        );
        assert_ne!(read_selection(&root)?.current, root);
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
        assert!(reopened.can_switch_previous());
        let (previous, decision) = reopened.switch_previous().await?;
        assert_eq!(
            decision.context("Previous cube note")?.comment,
            "Newer cube note"
        );
        assert_eq!(
            previous.event(checker.played.id).await?.comment,
            "Checker note"
        );
        assert_eq!(read_selection(&root)?.current, root);
        let (snapshot, decision) = previous.switch_previous().await?;
        assert_eq!(decision.context("Snapshot cube note")?.comment, "Cube note");
        assert_eq!(
            snapshot.event(checker.played.id).await?.comment,
            "Checker note"
        );
        assert_eq!(
            read_selection(&root)?.previous.as_deref(),
            Some(root.as_path())
        );
        assert!(root.is_file());
        Ok(())
    }
}
