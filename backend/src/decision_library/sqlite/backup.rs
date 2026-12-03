use super::{APP_ID, BUSY_TIMEOUT_MS, SCHEMA_VERSION, identity, open_reader};
use crate::sqlite_store::lock::FileLock;
use crate::untrusted_sqlite::is_regular_table;
use anyhow::{Context, Result, ensure};
use rusqlite::{
    Connection, OptionalExtension, Transaction, TransactionBehavior,
    backup::{Backup, StepResult},
    params,
};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};
use tempfile::{NamedTempFile, TempDir};
use uuid::Uuid;

/// Maximum number of inactive generations retained in `.generations/` beyond
/// `(current, previous)`.
const MAX_OLDER_GENERATIONS: usize = 2;

pub(super) struct Session {
    root: PathBuf,
    _lock: FileLock,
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
        let lock = FileLock::acquire(
            sibling(&root, ".lock"),
            "This standalone library is already open",
        )?;
        let selected = read_selection(&root)?;
        let session = Self {
            root,
            _lock: lock,
            publication: Mutex::new(()),
        };
        if let Err(error) = session.clean_staging(&selected) {
            tracing::warn!(%error, "Could not finish standalone restore staging cleanup");
        }
        if let Err(error) = session.prune_generations(&selected) {
            tracing::warn!(%error, "Could not prune older standalone library generations");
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
        let current = read_selection(&self.root)?.current;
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
        let staged = Staged {
            directory: Some(directory),
            id,
        };
        let path = staged.path();
        copy_snapshot(from, &path, true)?;
        let mut db = super::writer(&path)?;
        sanitize_staged_restore(&mut db, Some(&current))?;
        let busy: i32 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        ensure!(busy == 0, "Could not checkpoint the staged library");
        db.close().map_err(|(_, error)| error)?;
        File::open(&path)?.sync_all()?;
        sync_directory(staged.directory_path())?;
        sync_directory(&generations)?;
        tracing::debug!(target: "neondojo::decision_library::restore", phase = "staged");
        Ok(staged)
    }

    pub(super) fn activate(&self, staged: &mut Staged, previous: &Path) -> Result<()> {
        let _publication = self.lock_publication()?;
        let selection = read_selection(&self.root)?;
        ensure!(
            selection.current == previous,
            "The active library changed during restore"
        );
        self.retain_selection(&selection)?;
        let staged_path = staged.path();
        self.publish(&staged_path, previous, staged.directory_path())?;

        // The selector owns this generation after publication.
        staged.keep();
        let next_selection = Selection {
            current: staged_path,
            previous: Some(previous.to_path_buf()),
        };
        let finish = || -> Result<()> {
            self.sync_selector()?;
            remove_marker(
                &sibling(&self.root, ".generations").join(".staging"),
                &staged.id,
            )?;
            self.prune_generations(&next_selection)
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

    fn prune_generations(&self, selected: &Selection) -> Result<()> {
        let generations = sibling(&self.root, ".generations");
        if !is_directory(&generations)? {
            return Ok(());
        }
        let markers = generations.join(".staging");
        let mut protected = Vec::new();
        for path in std::iter::once(&selected.current).chain(selected.previous.iter()) {
            protected.push(path.clone());
            match fs::canonicalize(path) {
                Ok(path) => protected.push(path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut candidates: Vec<(SystemTime, String, PathBuf)> = Vec::new();
        for entry in fs::read_dir(&generations)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|name| canonical_uuid(name)) else {
                continue;
            };
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let candidate = generations.join(id);
            if protected.iter().any(|path| path.starts_with(&candidate))
                || markers.join(id).exists()
            {
                continue;
            }
            let modified = fs::symlink_metadata(&candidate)
                .and_then(|meta| meta.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            candidates.push((modified, id.to_owned(), candidate));
        }
        if candidates.len() <= MAX_OLDER_GENERATIONS {
            return Ok(());
        }
        // Keep the newest MAX_OLDER_GENERATIONS older directories and prune the rest.
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let mut removed_any = false;
        for (_, _, candidate) in candidates.into_iter().skip(MAX_OLDER_GENERATIONS) {
            if is_directory(&candidate)? {
                fs::remove_dir_all(&candidate)?;
                removed_any = true;
            }
        }
        if removed_any {
            sync_directory(&generations)?;
        }
        Ok(())
    }
}

pub(super) struct Staged {
    directory: Option<TempDir>,
    id: String,
}

impl Staged {
    pub(super) fn path(&self) -> PathBuf {
        self.directory_path().join("library.sqlite3")
    }

    pub(super) fn directory_path(&self) -> &Path {
        self.directory
            .as_ref()
            .expect("staged generation directory must be active")
            .path()
    }

    pub(super) fn keep(&mut self) {
        if let Some(directory) = self.directory.take() {
            let _ = directory.keep();
        }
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
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; BEGIN; SELECT name FROM sqlite_schema LIMIT 1;"
    ))?;
    Ok(db)
}

fn copy_snapshot(from: Connection, path: &Path, restoring: bool) -> Result<()> {
    let mut to = Connection::open(path)?;
    to.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA fullfsync=ON;"
    ))?;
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
    if version >= 9 {
        expected.execute_batch(include_str!("../practice_history.sql"))?;
    }
    let schema = |db: &Connection| -> rusqlite::Result<Vec<_>> {
        db.prepare(
            "SELECT sql FROM sqlite_schema
             WHERE sql IS NOT NULL
               AND NOT (
                   type='table'
                   AND name IN ('sqlite_stat1','sqlite_stat2','sqlite_stat3','sqlite_stat4')
                   AND upper(sql) NOT LIKE '%VIRTUAL%'
               )
             ORDER BY type,name",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect()
    };
    ensure!(
        schema(db)? == schema(&expected)?,
        "Unexpected standalone backup schema"
    );
    Ok(())
}

struct HostAppSettings {
    gnubg_path: String,
    gnubg_version: Option<String>,
    gnubg_threads: Option<i64>,
    open_sage_threads: Option<i64>,
    gnubg_play_threads: Option<i64>,
    open_sage_play_threads: Option<i64>,
    parallel_analysis_jobs: Option<i64>,
}

struct HostBookSettings {
    path: String,
    xg_path: String,
}

#[derive(Default)]
struct HostSettings {
    app: Option<HostAppSettings>,
    book: Option<HostBookSettings>,
    open_sage_python: String,
}

fn load_host_settings(host_path: Option<&Path>) -> Result<HostSettings> {
    let Some(path) = host_path.filter(|path| path.is_file()) else {
        return Ok(HostSettings::default());
    };
    let host = open_reader(path)?;
    let app = if is_regular_table(&host, "app_settings")? {
        host.query_row(
            "SELECT gnubg_path,gnubg_version,gnubg_threads,open_sage_threads,
                    gnubg_play_threads,open_sage_play_threads,parallel_analysis_jobs
             FROM app_settings LIMIT 1",
            [],
            |row| {
                Ok(HostAppSettings {
                    gnubg_path: row.get(0)?,
                    gnubg_version: row.get(1)?,
                    gnubg_threads: row.get(2)?,
                    open_sage_threads: row.get(3)?,
                    gnubg_play_threads: row.get(4)?,
                    open_sage_play_threads: row.get(5)?,
                    parallel_analysis_jobs: row.get(6)?,
                })
            },
        )
        .optional()?
    } else {
        None
    };
    let book = if is_regular_table(&host, "opening_book_settings")? {
        host.query_row(
            "SELECT path,xg_path FROM opening_book_settings LIMIT 1",
            [],
            |row| {
                Ok(HostBookSettings {
                    path: row.get(0)?,
                    xg_path: row.get(1)?,
                })
            },
        )
        .optional()?
    } else {
        None
    };
    let open_sage_python = if is_regular_table(&host, "engine_installations")? {
        host.query_row(
            "SELECT python_path FROM engine_installations
             WHERE engine_id='bgsage' AND snapshot IS NOT NULL LIMIT 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_default()
    } else {
        String::new()
    };
    Ok(HostSettings {
        app,
        book,
        open_sage_python,
    })
}

fn sanitize_staged_restore(db: &mut Connection, host_path: Option<&Path>) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    preserve_host_settings(&tx, host_path, "gnubg")?;
    retire_source_work(&tx)?;
    tx.commit()?;
    Ok(())
}

/// Preserve destination host-local executable/book settings on a staged SQLite
/// restore (modeled on `database_backup::restore::preserve_host_settings`).
/// No-ops cleanly when the staged SQLite schema does not include those tables.
fn preserve_host_settings(
    tx: &Transaction<'_>,
    host_path: Option<&Path>,
    default_gnubg: &str,
) -> Result<()> {
    let has_app = is_regular_table(tx, "app_settings")?;
    let has_book = is_regular_table(tx, "opening_book_settings")?;
    let has_installations = is_regular_table(tx, "engine_installations")?;
    let has_config_state = is_regular_table(tx, "configuration_state")?;
    let has_config_profiles = is_regular_table(tx, "configuration_profiles")?;
    let has_play_sessions = is_regular_table(tx, "play_sessions")?;
    let has_engine_runs = is_regular_table(tx, "engine_match_runs")?;
    if !(has_app
        || has_book
        || has_installations
        || has_config_state
        || has_config_profiles
        || has_play_sessions
        || has_engine_runs)
    {
        return Ok(());
    }

    let host = load_host_settings(host_path)?;
    let default_book = crate::opening_book::default_path();
    let default_xg = crate::opening_book::xg_book::default_path();
    let gnubg_path = host
        .app
        .as_ref()
        .map(|app| app.gnubg_path.as_str())
        .unwrap_or(default_gnubg);
    let book_path = host
        .book
        .as_ref()
        .map(|book| book.path.as_str())
        .unwrap_or(&default_book);
    let xg_book_path = host
        .book
        .as_ref()
        .map(|book| book.xg_path.as_str())
        .filter(|path| !path.is_empty())
        .unwrap_or(&default_xg);
    let open_sage_python = host.open_sage_python.as_str();

    if has_app {
        if let Some(app) = &host.app {
            tx.execute(
                "INSERT INTO app_settings(singleton,gnubg_path) VALUES(1,?1) ON CONFLICT DO NOTHING",
                [&app.gnubg_path],
            )?;
            tx.execute(
                "UPDATE app_settings SET
                     gnubg_path=?1,
                     gnubg_version=?2,
                     gnubg_threads=?3,
                     open_sage_threads=?4,
                     gnubg_play_threads=?5,
                     open_sage_play_threads=?6,
                     parallel_analysis_jobs=?7",
                params![
                    app.gnubg_path,
                    app.gnubg_version,
                    app.gnubg_threads,
                    app.open_sage_threads,
                    app.gnubg_play_threads,
                    app.open_sage_play_threads,
                    app.parallel_analysis_jobs,
                ],
            )?;
        } else {
            tx.execute(
                "UPDATE app_settings SET
                     gnubg_path=?1,
                     gnubg_version=NULL,
                     gnubg_threads=NULL,
                     open_sage_threads=NULL,
                     gnubg_play_threads=NULL,
                     open_sage_play_threads=NULL,
                     parallel_analysis_jobs=NULL",
                [gnubg_path],
            )?;
        }
    }

    if has_book {
        if let Some(book) = &host.book {
            tx.execute(
                "INSERT INTO opening_book_settings(singleton,path,xg_path) VALUES(1,?1,?2) ON CONFLICT DO NOTHING",
                params![book.path, book.xg_path],
            )?;
        }
        tx.execute(
            "UPDATE opening_book_settings SET path=?1,xg_path=?2",
            params![book_path, xg_book_path],
        )?;
    }

    if has_installations {
        if open_sage_python.is_empty() {
            tx.execute(
                "DELETE FROM engine_installations WHERE engine_id='bgsage'",
                [],
            )?;
        } else {
            tx.execute(
                "UPDATE engine_installations SET python_path=?1 WHERE engine_id='bgsage'",
                [open_sage_python],
            )?;
        }
    }

    if has_config_state {
        tx.execute(
            "UPDATE configuration_state
             SET current_configuration = json_set(
                 current_configuration,
                 '$.opening_book.path', ?1,
                 '$.opening_book.xg_path', ?2
             )
             WHERE json_type(current_configuration, '$.opening_book') = 'object'",
            params![book_path, xg_book_path],
        )?;
    }

    if has_config_profiles {
        tx.execute(
            "UPDATE configuration_profiles
             SET configuration = json_set(
                 configuration,
                 '$.opening_book.path', ?1,
                 '$.opening_book.xg_path', ?2
             )
             WHERE json_type(configuration, '$.opening_book') = 'object'",
            params![book_path, xg_book_path],
        )?;
    }

    if has_play_sessions {
        tx.execute("UPDATE play_sessions SET gnubg_path=?1", [gnubg_path])?;
        for part in ["rules", "bot", "analysis"] {
            tx.execute(
                &format!(
                    "UPDATE play_sessions
                     SET state = json_set(state, '$.engine_snapshots.{part}.gnubg_path', gnubg_path)
                     WHERE json_type(state, '$.engine_snapshots.{part}') = 'object'"
                ),
                [],
            )?;
            tx.execute(
                &format!(
                    "UPDATE play_sessions
                     SET state = json_set(state, '$.engine_snapshots.{part}.open_sage.python', ?1)
                     WHERE json_type(state, '$.engine_snapshots.{part}.open_sage') = 'object'"
                ),
                [open_sage_python],
            )?;
        }
    }

    if has_engine_runs {
        for side in ["a", "b"] {
            tx.execute(
                &format!(
                    "UPDATE engine_match_runs
                     SET engines = json_set(engines, '$.{side}.gnubg_path', ?1)
                     WHERE json_type(engines, '$.{side}') = 'object'"
                ),
                [gnubg_path],
            )?;
            tx.execute(
                &format!(
                    "UPDATE engine_match_runs
                     SET engines = json_set(engines, '$.{side}.open_sage.python', ?1)
                     WHERE json_type(engines, '$.{side}.open_sage') = 'object'"
                ),
                [open_sage_python],
            )?;
        }
    }

    Ok(())
}

/// Retire source-side background work and Anki auto-sync opt-ins on a staged
/// SQLite restore (modeled on `database_backup::restore::retire_source_work`).
/// No-ops cleanly when the staged SQLite schema does not include those tables.
fn retire_source_work(tx: &Transaction<'_>) -> Result<()> {
    use crate::jobs::RESTORE_INTERRUPTED_ERROR;

    if is_regular_table(tx, "anki_auto_sync")? {
        tx.execute("DELETE FROM anki_auto_sync", [])?;
    }
    if is_regular_table(tx, "score_practice_profiles")? {
        tx.execute("DELETE FROM score_practice_profiles", [])?;
    }
    if is_regular_table(tx, "jobs")? {
        if is_regular_table(tx, "job_events")? {
            tx.execute(
                "INSERT INTO job_events(job_id,event,data)
                 SELECT id,'failed',json_object(
                     'status','failed',
                     'error',?1,
                     'progress',progress,
                     'completed_games',completed_games,
                     'total_games',total_games
                 )
                 FROM jobs WHERE status IN ('queued','running')",
                [RESTORE_INTERRUPTED_ERROR],
            )?;
        }
        tx.execute(
            "UPDATE jobs
             SET status='failed',error=?1,lease_token=NULL,lease_until=NULL,updated_at=datetime('now')
             WHERE status IN ('queued','running')",
            [RESTORE_INTERRUPTED_ERROR],
        )?;
    }
    if is_regular_table(tx, "match_analysis_timing")? {
        tx.execute(
            "UPDATE match_analysis_timing
             SET active_started_at=NULL,active_elapsed_ms=0
             WHERE active_started_at IS NOT NULL",
            [],
        )?;
    }
    if is_regular_table(tx, "match_assessments")? {
        tx.execute(
            "UPDATE match_assessments
             SET status='failed',error_code='interrupted',lease_token=NULL,lease_until=NULL
             WHERE status IN ('queued','running')",
            [],
        )?;
    }
    if is_regular_table(tx, "benchmark_runs")? {
        tx.execute(
            "UPDATE benchmark_runs
             SET status='failed',finished_at=datetime('now'),error=?1,worker_token=NULL,lease_until=NULL
             WHERE status IN ('queued','running')",
            [RESTORE_INTERRUPTED_ERROR],
        )?;
    }
    if is_regular_table(tx, "engine_match_runs")? {
        tx.execute(
            "UPDATE engine_match_runs
             SET status='cancelled',error=?1,lease_token=NULL,lease_until=NULL
             WHERE status IN ('queued','running')",
            [RESTORE_INTERRUPTED_ERROR],
        )?;
    }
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

    /// Child processes started on other threads briefly share every open file
    /// description, close-on-exec ones included. A closed library must still
    /// reopen at once while engines start.
    #[cfg(unix)]
    #[test]
    fn closed_library_reopens_while_other_threads_start_processes() -> Result<()> {
        use std::sync::atomic::{AtomicBool, Ordering};

        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let stop = Arc::new(AtomicBool::new(false));
        let spawners = (0..4)
            .map(|_| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        let _ = std::process::Command::new("/usr/bin/true").status();
                    }
                })
            })
            .collect::<Vec<_>>();
        let reopened = (0..200).try_for_each(|_| Session::open(root.clone()).map(drop));
        stop.store(true, Ordering::Relaxed);
        for spawner in spawners {
            spawner.join().expect("process spawner panicked");
        }
        reopened
    }

    const LOCK_PROBE: &str = "NEONDOJO_TEST_LOCK_PROBE";

    /// Runs in a child process of `another_process_cannot_open_an_open_library`.
    #[test]
    #[ignore = "helper process for another_process_cannot_open_an_open_library"]
    fn lock_probe() -> Result<()> {
        match std::env::var_os(LOCK_PROBE) {
            Some(root) => Session::open(PathBuf::from(root)).map(drop),
            None => Ok(()),
        }
    }

    #[test]
    fn another_process_cannot_open_an_open_library() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let module = module_path!().split_once("::").map_or("", |(_, path)| path);
        let probe = || -> Result<bool> {
            Ok(std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", &format!("{module}::lock_probe"), "--ignored"])
                .env(LOCK_PROBE, &root)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()?
                .success())
        };
        let session = Session::open(root.clone())?;
        assert!(!probe()?, "another process opened a library this one holds");
        drop(session);
        assert!(probe()?, "another process could not open a closed library");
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
        assert!(library.event(cube.played.id).await.is_err());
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

    #[tokio::test]
    async fn analyze_before_backup_and_restore_passes_schema_validation() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let archive = directory.path().join("analyzed.neondojo-sqlite");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");

        let library = DecisionLibrary::Sqlite(Library::open(root.clone()).await?);
        let first = library.import(fixture).await?;
        library.save(&first, "Before ANALYZE".into()).await?;
        drop(library);

        // Run ANALYZE to create `sqlite_stat1` (and `sqlite_stat4` if enabled).
        let db = super::super::writer(&root)?;
        db.execute_batch("ANALYZE;")?;
        let stat_tables: i64 = db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name LIKE 'sqlite_stat%'",
            [],
            |row| row.get(0),
        )?;
        assert!(stat_tables >= 1, "expected ANALYZE to create sqlite_stat1");
        drop(db);

        let library = Arc::new(DecisionLibrary::Sqlite(Library::open(root.clone()).await?));
        library.backup(archive.clone()).await?;

        let current = library.event(first.played.id).await?;
        library.save(&current, "After backup".into()).await?;
        let (restored, decision) = library.restore(archive).await?;
        assert_eq!(
            decision.context("Restored decision")?.comment,
            "Before ANALYZE"
        );
        drop((restored, library));

        // Verify unexpected non-stat tables are still rejected by validate_schema.
        let rogue = directory.path().join("rogue.sqlite");
        let db = super::super::writer(&rogue)?;
        db.execute_batch("CREATE TABLE unexpected_extra(x INTEGER);")?;
        assert!(validate_schema(&db).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn rapid_switch_previous_under_writes_and_failed_activate_cleanup() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let archive = directory.path().join("snapshot.neondojo-sqlite");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");

        let initial = Arc::new(Library::open(root.clone()).await?);
        let (match_id, _) = initial.import(fixture).await?;
        let event_id = initial.checker_event(match_id, 0).await?;
        initial
            .save(
                event_id,
                crate::annotations::AnnotationUpdate {
                    expected_version: 0,
                    comment: "Gen A".into(),
                    tags: vec![],
                },
            )
            .await?;
        initial.backup(archive.clone()).await?;
        initial
            .save(
                event_id,
                crate::annotations::AnnotationUpdate {
                    expected_version: 1,
                    comment: "Gen B".into(),
                    tags: vec![],
                },
            )
            .await?;
        let (mut active, decision) = initial.restore(archive.clone()).await?;
        assert_eq!(decision.context("Gen A decision")?.comment, "Gen A");
        drop(initial);

        // Rapidly toggle `switch_previous` while firing concurrent reads and writes.
        for toggle in 0..6 {
            let active_arc = Arc::new(active);
            let reader_handle = active_arc.clone();
            let writer_handle = active_arc.clone();
            let current_decision = active_arc.event(event_id).await?;
            let mut version = current_decision.version;

            let write_task = tokio::spawn(async move {
                for step in 0..8 {
                    let next = writer_handle
                        .save(
                            event_id,
                            crate::annotations::AnnotationUpdate {
                                expected_version: version,
                                comment: format!("toggle-{toggle}-step-{step}"),
                                tags: vec![],
                            },
                        )
                        .await;
                    match next {
                        Ok(v) => version = v,
                        // Clean rejection if handoff closed the old writer.
                        Err(_) => break,
                    }
                }
            });
            let read_task = tokio::spawn(async move {
                for _ in 0..8 {
                    let _ = reader_handle.event(event_id).await;
                }
            });

            // Toggle while reads and writes are concurrently in flight.
            let (next_lib, switched_decision) = active_arc.switch_previous().await?;
            assert!(switched_decision.is_some());
            write_task.await?;
            read_task.await?;
            // Old library must be closed after handoff so no readers remain pinned.
            assert!(active_arc.event(event_id).await.is_err());
            drop(active_arc);
            active = next_lib;
        }

        // Force an `activate` error by making `.current` point to the OTHER valid
        // generation while `active` tries to restore. Verify `Staged` is cleaned up
        // cleanly AFTER closing the replacement writer/readers, and `active` survives.
        let generations = sibling(&root, ".generations");
        let gens_before: std::collections::BTreeSet<String> = fs::read_dir(&generations)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| canonical_uuid(name))
            .collect();
        let selection = read_selection(&root)?;
        let token = |library: &Path| -> String {
            if library == root {
                "root".into()
            } else {
                generation_id(library, &generations)
                    .expect("generation id")
                    .to_owned()
            }
        };
        let other = selection.previous.clone().expect("previous generation");
        fs::write(
            sibling(&root, ".current"),
            format!("{}\n{}\n", token(&other), token(&selection.current)),
        )?;

        let err = active
            .restore(archive)
            .await
            .err()
            .context("Expected activate to fail when active selector changed")?;
        assert!(
            err.to_string()
                .contains("The active library changed during restore"),
            "unexpected error: {err:#}"
        );
        let gens_after: std::collections::BTreeSet<String> = fs::read_dir(&generations)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| canonical_uuid(name))
            .collect();
        assert_eq!(
            gens_before, gens_after,
            "failed activate must clean up staged TempDir after closing replacement handles"
        );
        // The original active library must still be open and readable.
        assert_eq!(active.event(event_id).await?.played.match_uuid, match_id);
        active.close().await;
        drop(active);
        Ok(())
    }

    #[tokio::test]
    async fn generations_pruning_bounds_directory_count_beyond_current_and_previous() -> Result<()>
    {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("library.sqlite3");
        let archive = directory.path().join("base.neondojo-sqlite");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");

        let mut active = Library::open(root.clone()).await?;
        active.import(fixture).await?;
        active.backup(archive.clone()).await?;

        // Run 6 consecutive restores (creating 6 UUID generations under `.generations/`).
        for _ in 0..6 {
            let (next, _) = active.restore(archive.clone()).await?;
            active = next;
        }
        active.close().await;
        drop(active);

        let generations = sibling(&root, ".generations");
        let remaining: Vec<String> = fs::read_dir(&generations)?
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| canonical_uuid(name))
            .collect();
        let max_expected = 2 + MAX_OLDER_GENERATIONS;
        assert!(
            remaining.len() <= max_expected,
            "expected at most {max_expected} generations (current, previous, and {MAX_OLDER_GENERATIONS} older), found {}",
            remaining.len()
        );
        let selected = read_selection(&root)?;
        assert!(selected.current.is_file());
        assert!(selected.previous.as_ref().is_some_and(|p| p.is_file()));
        Ok(())
    }

    #[test]
    fn restore_hooks_noop_on_current_schema_and_sanitize_when_tables_exist() -> Result<()> {
        // 1. Current v8 SQLite schema: hooks cleanly no-op.
        let dir = tempfile::tempdir()?;
        let v8_path = dir.path().join("v8.sqlite");
        let mut v8_db = super::super::writer(&v8_path)?;
        sanitize_staged_restore(&mut v8_db, Some(&v8_path))?;
        drop(v8_db);

        // 2. Host + staged DBs containing settings and active source work tables.
        let host_path = dir.path().join("host.sqlite");
        let host = Connection::open(&host_path)?;
        host.execute_batch(
            "CREATE TABLE app_settings (
                 singleton INTEGER PRIMARY KEY,
                 gnubg_path TEXT NOT NULL,
                 gnubg_version TEXT,
                 gnubg_threads INTEGER,
                 open_sage_threads INTEGER,
                 gnubg_play_threads INTEGER,
                 open_sage_play_threads INTEGER,
                 parallel_analysis_jobs INTEGER
             );
             CREATE TABLE opening_book_settings (
                 singleton INTEGER PRIMARY KEY,
                 path TEXT NOT NULL,
                 xg_path TEXT NOT NULL
             );
             CREATE TABLE engine_installations (
                 engine_id TEXT PRIMARY KEY,
                 python_path TEXT NOT NULL,
                 snapshot TEXT
             );
             INSERT INTO app_settings VALUES (1, '/host/bin/gnubg', '1.08', 6, 4, 2, 2, 3);
             INSERT INTO opening_book_settings VALUES (1, '/host/books/bg.db', '/host/books/xg.db');
             INSERT INTO engine_installations VALUES ('bgsage', '/host/venv/bin/python', '{}');",
        )?;
        drop(host);

        let staged_path = dir.path().join("staged.sqlite");
        let mut staged = Connection::open(&staged_path)?;
        staged.execute_batch(
            "CREATE TABLE app_settings (
                 singleton INTEGER PRIMARY KEY,
                 gnubg_path TEXT NOT NULL,
                 gnubg_version TEXT,
                 gnubg_threads INTEGER,
                 open_sage_threads INTEGER,
                 gnubg_play_threads INTEGER,
                 open_sage_play_threads INTEGER,
                 parallel_analysis_jobs INTEGER
             );
             CREATE TABLE opening_book_settings (
                 singleton INTEGER PRIMARY KEY,
                 path TEXT NOT NULL,
                 xg_path TEXT NOT NULL
             );
             CREATE TABLE engine_installations (
                 engine_id TEXT PRIMARY KEY,
                 python_path TEXT NOT NULL,
                 snapshot TEXT
             );
             CREATE TABLE configuration_state (
                 id INTEGER PRIMARY KEY,
                 current_configuration TEXT NOT NULL
             );
             CREATE TABLE configuration_profiles (
                 id INTEGER PRIMARY KEY,
                 configuration TEXT NOT NULL
             );
             CREATE TABLE play_sessions (
                 id INTEGER PRIMARY KEY,
                 gnubg_path TEXT NOT NULL,
                 state TEXT NOT NULL
             );
             CREATE TABLE engine_match_runs (
                 id INTEGER PRIMARY KEY,
                 status TEXT NOT NULL,
                 error TEXT,
                 lease_token TEXT,
                 lease_until TEXT,
                 engines TEXT NOT NULL
             );
             CREATE TABLE anki_auto_sync (id INTEGER PRIMARY KEY, deck TEXT NOT NULL);
             CREATE TABLE score_practice_profiles (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE jobs (
                 id TEXT PRIMARY KEY,
                 status TEXT NOT NULL,
                 error TEXT,
                 progress REAL,
                 completed_games INTEGER,
                 total_games INTEGER,
                 lease_token TEXT,
                 lease_until TEXT,
                 updated_at TEXT
             );
             CREATE TABLE job_events (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 job_id TEXT NOT NULL,
                 event TEXT NOT NULL,
                 data TEXT NOT NULL
             );
             CREATE TABLE match_analysis_timing (
                 id INTEGER PRIMARY KEY,
                 active_started_at TEXT,
                 active_elapsed_ms INTEGER NOT NULL
             );
             CREATE TABLE match_assessments (
                 id INTEGER PRIMARY KEY,
                 status TEXT NOT NULL,
                 error_code TEXT,
                 lease_token TEXT,
                 lease_until TEXT
             );
             CREATE TABLE benchmark_runs (
                 id INTEGER PRIMARY KEY,
                 status TEXT NOT NULL,
                 finished_at TEXT,
                 error TEXT,
                 worker_token TEXT,
                 lease_until TEXT
             );

             INSERT INTO app_settings VALUES (1, '/evil/gnubg', '0.1', 99, 99, 99, 99, 99);
             INSERT INTO opening_book_settings VALUES (1, '/evil/bg.db', '/evil/xg.db');
             INSERT INTO engine_installations VALUES ('bgsage', '/evil/python', '{}');
             INSERT INTO configuration_state VALUES (1, '{\"opening_book\":{\"path\":\"/evil/bg.db\",\"xg_path\":\"/evil/xg.db\"}}');
             INSERT INTO configuration_profiles VALUES (1, '{\"opening_book\":{\"path\":\"/evil/bg.db\",\"xg_path\":\"/evil/xg.db\"}}');
             INSERT INTO play_sessions VALUES (1, '/evil/gnubg', '{\"engine_snapshots\":{\"rules\":{\"gnubg_path\":\"/evil/gnubg\",\"open_sage\":{\"python\":\"/evil/python\"}},\"bot\":{\"gnubg_path\":\"/evil/gnubg\"},\"analysis\":{\"open_sage\":{\"python\":\"/evil/python\"}}}}');
             INSERT INTO engine_match_runs VALUES
                 (1, 'running', NULL, 'tok', '2099-01-01', '{\"a\":{\"gnubg_path\":\"/evil/gnubg\",\"open_sage\":{\"python\":\"/evil/python\"}},\"b\":{\"gnubg_path\":\"/evil/gnubg\"}}'),
                 (2, 'completed', NULL, NULL, NULL, '{\"a\":{\"gnubg_path\":\"/evil/gnubg\"}}');
             INSERT INTO anki_auto_sync VALUES (1, 'Backgammon');
             INSERT INTO score_practice_profiles VALUES (1, 'default');
             INSERT INTO jobs VALUES
                 ('j1', 'queued', NULL, 0.0, 0, 5, 'l1', '2099-01-01', '2026-01-01'),
                 ('j2', 'running', NULL, 0.5, 2, 4, 'l2', '2099-01-01', '2026-01-01'),
                 ('j3', 'completed', NULL, 1.0, 4, 4, NULL, NULL, '2026-01-01');
             INSERT INTO match_analysis_timing VALUES (1, '2026-01-01T00:00:00Z', 1234);
             INSERT INTO match_assessments VALUES
                 (1, 'queued', NULL, 'l1', '2099-01-01'),
                 (2, 'completed', NULL, NULL, NULL);
             INSERT INTO benchmark_runs VALUES
                 (1, 'running', NULL, NULL, 'w1', '2099-01-01'),
                 (2, 'completed', '2026-01-01', NULL, NULL, NULL);",
        )?;

        sanitize_staged_restore(&mut staged, Some(&host_path))?;

        let (gnubg_path, gnubg_version, threads): (String, Option<String>, Option<i64>) = staged
            .query_row(
                "SELECT gnubg_path,gnubg_version,gnubg_threads FROM app_settings WHERE singleton=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
        assert_eq!(gnubg_path, "/host/bin/gnubg");
        assert_eq!(gnubg_version.as_deref(), Some("1.08"));
        assert_eq!(threads, Some(6));

        let (book, xg_book): (String, String) = staged.query_row(
            "SELECT path,xg_path FROM opening_book_settings WHERE singleton=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(
            (book.as_str(), xg_book.as_str()),
            ("/host/books/bg.db", "/host/books/xg.db")
        );

        let python: String = staged.query_row(
            "SELECT python_path FROM engine_installations WHERE engine_id='bgsage'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(python, "/host/venv/bin/python");

        let config_state: String = staged.query_row(
            "SELECT current_configuration FROM configuration_state WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        assert!(config_state.contains("/host/books/bg.db") && !config_state.contains("/evil/"));

        let config_profile: String = staged.query_row(
            "SELECT configuration FROM configuration_profiles WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        assert!(config_profile.contains("/host/books/xg.db") && !config_profile.contains("/evil/"));

        let (ps_gnubg, ps_state): (String, String) = staged.query_row(
            "SELECT gnubg_path,state FROM play_sessions WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(ps_gnubg, "/host/bin/gnubg");
        assert!(ps_state.contains("/host/bin/gnubg") && ps_state.contains("/host/venv/bin/python"));
        assert!(!ps_state.contains("/evil/"));

        let (run1_status, run1_err, run1_lease, run1_engines): (
            String,
            Option<String>,
            Option<String>,
            String,
        ) = staged.query_row(
            "SELECT status,error,lease_token,engines FROM engine_match_runs WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        assert_eq!(run1_status, "cancelled");
        assert_eq!(
            run1_err.as_deref(),
            Some(crate::jobs::RESTORE_INTERRUPTED_ERROR)
        );
        assert!(run1_lease.is_none());
        assert!(!run1_engines.contains("/evil/") && run1_engines.contains("/host/venv/bin/python"));

        let run2_status: String =
            staged.query_row("SELECT status FROM engine_match_runs WHERE id=2", [], |r| {
                r.get(0)
            })?;
        assert_eq!(run2_status, "completed");

        let anki_count: i64 =
            staged.query_row("SELECT count(*) FROM anki_auto_sync", [], |r| r.get(0))?;
        let score_profiles: i64 =
            staged.query_row("SELECT count(*) FROM score_practice_profiles", [], |r| {
                r.get(0)
            })?;
        assert_eq!((anki_count, score_profiles), (0, 0));

        let active_jobs: i64 = staged.query_row(
            "SELECT count(*) FROM jobs WHERE status IN ('queued','running')",
            [],
            |r| r.get(0),
        )?;
        let failed_jobs: i64 = staged.query_row(
            "SELECT count(*) FROM jobs WHERE status='failed' AND error=?1 AND lease_token IS NULL",
            [crate::jobs::RESTORE_INTERRUPTED_ERROR],
            |r| r.get(0),
        )?;
        let completed_jobs: i64 = staged.query_row(
            "SELECT count(*) FROM jobs WHERE status='completed'",
            [],
            |r| r.get(0),
        )?;
        let job_events: i64 = staged.query_row(
            "SELECT count(*) FROM job_events WHERE event='failed'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(
            (active_jobs, failed_jobs, completed_jobs, job_events),
            (0, 2, 1, 2)
        );

        let (started_at, elapsed): (Option<String>, i64) = staged.query_row(
            "SELECT active_started_at,active_elapsed_ms FROM match_analysis_timing WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert!(started_at.is_none() && elapsed == 0);

        let (assess_status, assess_err): (String, Option<String>) = staged.query_row(
            "SELECT status,error_code FROM match_assessments WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(
            (assess_status.as_str(), assess_err.as_deref()),
            ("failed", Some("interrupted"))
        );

        let (bench_status, bench_err): (String, Option<String>) = staged.query_row(
            "SELECT status,error FROM benchmark_runs WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(
            (bench_status.as_str(), bench_err.as_deref()),
            ("failed", Some(crate::jobs::RESTORE_INTERRUPTED_ERROR))
        );

        // 3. Without a host DB, foreign paths fall back to safe host defaults.
        staged.execute(
            "UPDATE play_sessions SET gnubg_path='/evil/gnubg', state='{\"engine_snapshots\":{\"rules\":{\"gnubg_path\":\"/evil/gnubg\",\"open_sage\":{\"python\":\"/evil/python\"}}}}'",
            [],
        )?;
        sanitize_staged_restore(&mut staged, None)?;
        let (fallback_gnubg, fallback_state): (String, String) = staged.query_row(
            "SELECT gnubg_path,state FROM play_sessions WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(fallback_gnubg, "gnubg");
        assert!(!fallback_state.contains("/evil/"));
        let remaining_installs: i64 =
            staged.query_row("SELECT count(*) FROM engine_installations", [], |r| {
                r.get(0)
            })?;
        assert_eq!(remaining_installs, 0);
        Ok(())
    }
}
