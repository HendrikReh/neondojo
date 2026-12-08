//! Self-contained `.neondojo-sqlite` backup, inspection, staged restore, and
//! generation management for the main NeonDojo SQLite library (`NDJ2`).
//!
//! Layout around the canonical library root `<root>`:
//! - `<root>.lock`: POSIX record lock owned by [`super::Library`]
//! - `<root>.current`: 2-line selector naming `(current, previous)` generation
//!   tokens (`"root"` or a canonical UUID)
//! - `<root>.generations/<uuid>/library.sqlite3`: staged/activated generations
//! - `<root>.generations/.staging/<uuid>`: ownership marker persisted before
//!   creating the generation directory and removed only after the selector is
//!   durable on disk

use super::{OpenError, SCHEMA, derived, functions};
use crate::{
    api::ErrorBody,
    database_backup::{
        BackupCheck, BackupCompatibility, BackupContents, BackupTargetCounts,
        parse_backup_filename_timestamp,
    },
    domain_error::{DomainError, ErrorKind},
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    jobs::RESTORE_INTERRUPTED_ERROR,
    play::{BOT_DATABASE_ID, PAUSED_MATCHES_DATABASE_ID},
    position_retention::COLLECTION_DATABASE_ID,
    sqlite_store::{
        self, SnapshotSchema, Store,
        codec::{Id, Micros},
    },
    untrusted_sqlite,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{
    Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior,
    backup::{Backup, StepResult},
    params,
};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use tempfile::{NamedTempFile, TempDir};
use uuid::Uuid;

/// Maximum number of inactive generations retained in `.generations/` beyond
/// `(current, previous)`.
const MAX_OLDER_GENERATIONS: usize = 2;
const MAX_BACKUP_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const BUSY_TIMEOUT_MS: u32 = 5_000;

/// Active and previous generation file paths resolved from `<root>.current`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) current: PathBuf,
    pub(crate) previous: Option<PathBuf>,
}

/// A validated, sanitized generation staged inside `<root>.generations/<id>/`,
/// ready to be published atomically once active work has drained.
///
/// Dropping an un-kept [`StagedRestore`] removes the temporary generation
/// directory automatically.
pub(crate) struct StagedRestore {
    directory: Option<TempDir>,
    id: String,
    root: PathBuf,
}

impl StagedRestore {
    pub(crate) fn path(&self) -> PathBuf {
        self.directory_path().join("library.sqlite3")
    }

    pub(crate) fn directory_path(&self) -> &Path {
        self.directory
            .as_ref()
            .expect("staged restore generation directory must be active")
            .path()
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn keep(&mut self) {
        if let Some(directory) = self.directory.take() {
            let _ = directory.keep();
        }
    }
}

impl Drop for StagedRestore {
    fn drop(&mut self) {
        if let Some(directory) = self.directory.take() {
            let _ = directory.close();
            let markers = sibling(&self.root, ".generations").join(".staging");
            let _ = remove_marker(&markers, &self.id);
        }
    }
}

/// Count destination matches, saved positions, and learning cards on one read
/// snapshot (matching PostgreSQL's `read_target_counts`).
pub(crate) async fn read_target_counts(store: &Store) -> Result<BackupTargetCounts, DomainError> {
    store
        .read(|db| -> Result<BackupTargetCounts> {
            db.query_row(
                "SELECT
                     (SELECT count(*) FROM matches WHERE NOT collection_only),
                     (SELECT count(*) FROM saved_positions),
                     (SELECT count(*) FROM learning_cards)",
                [],
                |row| {
                    Ok(BackupTargetCounts {
                        matches: row.get(0)?,
                        saved_positions: row.get(1)?,
                        learning_cards: row.get(2)?,
                    })
                },
            )
            .context("Counting backup destination contents")
        })
        .await
        .map_err(DomainError::from)
}

/// The library lock is held and the writer has validated the source identity.
pub(super) fn snapshot_before_upgrade(
    root: &Path,
    active: &Path,
    from: i32,
    to: i32,
) -> Result<()> {
    let dir = parent(root);
    let destination = dir.join(format!(
        "NeonDojo-before-v{from}-to-v{to}-{}.neondojo-sqlite",
        Uuid::new_v4()
    ));
    let temp = NamedTempFile::new_in(dir).context("Creating pre-upgrade backup")?;
    let source = open_pinned_snapshot(active)?;
    copy_and_verify_snapshot(source, temp.path()).context("Copying pre-upgrade backup")?;
    temp.as_file()
        .sync_all()
        .context("Syncing pre-upgrade backup")?;
    temp.persist_noclobber(&destination)
        .with_context(|| format!("Writing pre-upgrade backup {}", destination.display()))?;
    sync_directory(dir).context("Syncing pre-upgrade backup folder")?;
    tracing::info!(path = %destination.display(), from, to, "Saved pre-upgrade library backup");
    Ok(())
}

/// Export a consistent, self-contained snapshot of the active generation.
pub(crate) fn export_snapshot(
    library: &super::Library,
    destination: &Path,
) -> Result<(), DomainError> {
    export_snapshot_with_limit(library, destination, MAX_BACKUP_BYTES)
}

pub(super) fn export_snapshot_with_limit(
    library: &super::Library,
    destination: &Path,
    max_bytes: u64,
) -> Result<(), DomainError> {
    if is_library_destination(library, destination).map_err(|error| {
        DomainError::invalid(format!("Cannot check backup destination: {error}"))
    })? {
        return Err(DomainError::invalid(
            "Choose a backup destination outside the library's managed files",
        ));
    }
    let dest_parent = parent(destination);
    let existing_mode = check_writable_destination(destination)?;
    let temp = NamedTempFile::new_in(dest_parent)
        .map_err(|error| DomainError::invalid(format!("Cannot write backup file: {error}")))?;
    if let Some(mode) = existing_mode {
        set_private_mode(temp.as_file(), mode)?;
    }

    let from = open_pinned_snapshot(&library.active_path())?;
    copy_and_verify_snapshot(from, temp.path())
        .map_err(|error| DomainError::from(error.context("Exporting SQLite library backup")))?;
    validate_backup_size(
        temp.as_file()
            .metadata()
            .map_err(anyhow::Error::from)?
            .len(),
        max_bytes,
    )?;
    temp.as_file()
        .sync_all()
        .map_err(|error| DomainError::invalid(format!("Cannot sync backup file: {error}")))?;
    temp.persist(destination)
        .map_err(|error| DomainError::invalid(format!("Cannot write backup file: {error}")))?;
    sync_directory(dest_parent)
        .map_err(|error| DomainError::invalid(format!("Cannot sync backup folder: {error}")))?;
    Ok(())
}

// Use stat rather than opening a protected file: closing another descriptor
// for the lock file would release this process's POSIX record lock.
fn file_identity(path: &Path) -> std::io::Result<Option<(u64, u64)>> {
    use std::os::unix::fs::MetadataExt;
    match fs::metadata(path) {
        Ok(meta) => Ok(Some((meta.dev(), meta.ino()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_library_destination(library: &super::Library, destination: &Path) -> Result<bool> {
    use std::os::unix::ffi::OsStrExt;

    let folder = fs::canonicalize(parent(destination))?;
    let name = destination.file_name().context("Choose a backup file")?;
    let target = folder.join(name);
    let root = library.root();
    let generations = sibling(root, ".generations");
    if let Some(tree) = file_identity(&generations)? {
        for ancestor in folder.ancestors() {
            if file_identity(ancestor)? == Some(tree) {
                return Ok(true);
            }
        }
    }

    // Reserve sidecar names even before SQLite or a restore creates them.
    // Looking up the basename lets the volume resolve case and Unicode aliases.
    const SUFFIXES: [&str; 6] = [
        ".lock",
        ".current",
        ".generations",
        "-wal",
        "-shm",
        "-journal",
    ];
    let bytes = name.as_bytes();
    let stem = SUFFIXES.iter().find_map(|suffix| {
        let split = bytes.len().checked_sub(suffix.len())?;
        (split > 0 && bytes[split..].eq_ignore_ascii_case(suffix.as_bytes()))
            .then(|| folder.join(std::ffi::OsStr::from_bytes(&bytes[..split])))
    });
    let target_id = file_identity(&target)?;
    let stem_id = stem.as_deref().map(file_identity).transpose()?.flatten();
    let selection = read_selection(root)?;
    for db in std::iter::once(root).chain(protected_paths(&selection)?.iter().map(PathBuf::as_path))
    {
        let db_id = file_identity(db)?;
        if target == db
            || stem.as_deref() == Some(db)
            || db_id.is_some() && (target_id == db_id || stem_id == db_id)
        {
            return Ok(true);
        }
        if target_id.is_some() {
            for suffix in SUFFIXES {
                if file_identity(&sibling(db, suffix))? == target_id {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// Inspect a candidate `.neondojo-sqlite` backup file without modifying it.
pub(crate) fn check_snapshot(path: &Path) -> Result<BackupCheck, DomainError> {
    validate_backup_file_metadata(path)?;
    let db = open_untrusted_main_snapshot(path)?;

    let journal_mode: String = db
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(|_| DomainError::invalid("Select a NeonDojo backup file"))?;
    if journal_mode != "delete" {
        return Err(DomainError::invalid(
            "Select a portable NeonDojo SQLite backup file",
        ));
    }

    match sqlite_store::validate_snapshot(&db, &SCHEMA)? {
        SnapshotSchema::Foreign(_) => Err(DomainError::invalid("Select a NeonDojo backup file")),
        SnapshotSchema::Incompatible(_) => Ok(BackupCheck {
            status: BackupCompatibility::IncompatibleSchema,
            contents: read_contents_if_available(&db, path),
        }),
        SnapshotSchema::Compatible => {
            verify_integrity_and_required_rows(&db).map_err(|error| {
                error
                    .downcast::<DomainError>()
                    .unwrap_or_else(|_| DomainError::invalid("Select a NeonDojo backup file"))
            })?;
            let contents = read_contents(&db, path)?;
            Ok(BackupCheck {
                status: BackupCompatibility::Compatible,
                contents: Some(contents),
            })
        }
    }
}

/// Validate `source`, copy it into a new generation under
/// `<root>.generations/<uuid>/library.sqlite3`, sanitize host settings and
/// source-side running work, and checkpoint/fsync it before live drain begins.
pub(crate) fn stage_restore(
    root: &Path,
    active_host_path: &Path,
    source: &Path,
    default_gnubg: &str,
) -> Result<StagedRestore, DomainError> {
    validate_backup_file_metadata(source)?;
    let from = open_untrusted_main_snapshot(source)?;
    let journal_mode: String = from
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(|_| DomainError::invalid("Select a NeonDojo backup file"))?;
    if journal_mode != "delete" {
        return Err(DomainError::invalid(
            "Select a portable NeonDojo SQLite backup file",
        ));
    }
    match sqlite_store::validate_snapshot(&from, &SCHEMA)? {
        SnapshotSchema::Foreign(_) => {
            return Err(DomainError::invalid("Select a NeonDojo backup file"));
        }
        SnapshotSchema::Incompatible(reason) => {
            return Err(DomainError::invalid(format!(
                "Backup schema does not match this installation: {reason}"
            )));
        }
        SnapshotSchema::Compatible => {}
    }

    // Pin a read snapshot before copying so the backup cannot change underneath.
    from.execute_batch("BEGIN; SELECT name FROM sqlite_schema LIMIT 1;")
        .map_err(|_| DomainError::invalid("Select a NeonDojo backup file"))?;

    stage_generation(root, active_host_path, from, default_gnubg).map_err(restore_staging_error)
}

fn stage_generation(
    root: &Path,
    active_host_path: &Path,
    from: Connection,
    default_gnubg: &str,
) -> Result<StagedRestore> {
    let generations = sibling(root, ".generations");
    create_private_directory(&generations)?;
    let markers = generations.join(".staging");
    create_private_directory(&markers)?;
    let id = Uuid::new_v4().to_string();

    if !matches!(
        fs::symlink_metadata(generations.join(&id)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    ) {
        bail!("Restore generation path is already in use");
    }
    File::create_new(markers.join(&id)).and_then(|file| file.sync_all())?;
    sync_directory(&markers)?;

    let directory = tempfile::Builder::new()
        .prefix(&id)
        .rand_bytes(0)
        .tempdir_in(&generations)?;
    let staged = StagedRestore {
        directory: Some(directory),
        id,
        root: root.to_path_buf(),
    };
    let staged_path = staged.path();

    copy_and_verify_snapshot(from, &staged_path)
        .context("Copying the SQLite backup to its staged generation")?;

    let mut db = sqlite_store::open_writer(&staged_path, &SCHEMA)?;
    verify_integrity_and_required_rows(&db)?;
    sanitize_staged_restore(&mut db, active_host_path, default_gnubg)?;
    verify_integrity_and_required_rows(&db)?;
    let busy: i32 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    ensure!(busy == 0, "Could not checkpoint the staged library");
    db.close().map_err(|(_, error)| anyhow!(error))?;

    File::open(&staged_path).and_then(|file| file.sync_all())?;
    sync_directory(staged.directory_path())?;
    sync_directory(&generations)?;
    Ok(staged)
}

/// Re-apply destination host settings and benchmark machine identity onto an
/// already-staged generation right before atomic activation (while the caller
/// holds the exclusive restore maintenance lock).
pub(crate) fn refresh_host_settings(
    staged_path: &Path,
    active_host_path: &Path,
    default_gnubg: &str,
) -> Result<()> {
    let mut db = sqlite_store::open_writer(staged_path, &SCHEMA)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    preserve_host_settings(&tx, active_host_path, default_gnubg)?;
    tx.commit()?;
    let busy: i32 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    ensure!(busy == 0, "Could not checkpoint the staged library");
    db.close().map_err(|(_, error)| anyhow!(error))?;
    File::open(staged_path)?.sync_all()?;
    Ok(())
}

/// Read the active `(current, previous)` library paths from `<root>.current`.
/// Returns `(root, None)` when no selector file exists yet.
pub(crate) fn read_selection(root: &Path) -> Result<Selection> {
    let file = match File::open(sibling(root, ".current")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Selection {
                current: root.to_path_buf(),
                previous: None,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let mut value = String::new();
    // Two canonical UUIDs and two newlines fit in 74 bytes.
    file.take(75).read_to_string(&mut value)?;
    let mut locations = value.lines();
    let current_token = locations
        .next()
        .context("Invalid library generation selector")?;
    let previous_token = locations
        .next()
        .context("Invalid library generation selector")?;
    ensure!(
        locations.next().is_none() && current_token != previous_token,
        "Invalid library generation selector"
    );
    let current = resolve_token(root, current_token)?;
    let previous = resolve_token(root, previous_token)?;
    let current_file = fs::metadata(&current)
        .context("Inspect the selected library generation")
        .map_err(|error| OpenError::missing_if_not_found(&current, error))?;
    ensure!(
        current_file.is_file(),
        "The selected library generation is not a file"
    );
    Ok(Selection {
        current,
        previous: previous.is_file().then_some(previous),
    })
}

/// Persist `<root>.current` atomically pointing at `(current, previous)`.
pub(crate) fn publish_selection(
    root: &Path,
    current: &Path,
    previous: &Path,
    temp_dir: &Path,
) -> Result<()> {
    let current_token = format_token(root, current)?;
    let previous_token = format_token(root, previous)?;
    ensure!(
        current_token != previous_token,
        "Current and previous library generations must differ"
    );
    let mut selector = NamedTempFile::new_in(temp_dir)?;
    writeln!(selector, "{current_token}\n{previous_token}")?;
    selector.as_file().sync_all()?;
    selector.persist(sibling(root, ".current"))?;
    Ok(())
}

pub(crate) fn sync_selector(root: &Path) -> Result<()> {
    sync_directory(parent(root))
}

pub(crate) fn retain_selection(root: &Path, selection: &Selection) -> Result<()> {
    let generations = sibling(root, ".generations");
    let markers = generations.join(".staging");
    if !is_directory(&generations)? || !is_directory(&markers)? {
        return Ok(());
    }
    for library in std::iter::once(&selection.current).chain(selection.previous.iter()) {
        if let Some(id) = generation_id(library, &generations) {
            retire_selected_marker(root, &markers, id)?;
        }
    }
    Ok(())
}

pub(crate) fn retire_staging_marker(root: &Path, id: &str) -> Result<()> {
    let markers = sibling(root, ".generations").join(".staging");
    remove_marker(&markers, id)
}

/// Reap abandoned staging directories left behind by an interrupted restore.
pub(crate) fn clean_staging(root: &Path, selected: &Selection) -> Result<()> {
    let generations = sibling(root, ".generations");
    let markers = generations.join(".staging");
    if !is_directory(&generations)? || !is_directory(&markers)? {
        return Ok(());
    }
    let protected = protected_paths(selected)?;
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
            retire_selected_marker(root, &markers, id)?;
        } else {
            if is_directory(&candidate)? {
                fs::remove_dir_all(&candidate)?;
            }
            sync_directory(&generations)?;
            remove_marker(&markers, id)?;
        }
    }
    Ok(())
}

/// Remove inactive generations older than the newest [`MAX_OLDER_GENERATIONS`]
/// while keeping `selected.current`, `selected.previous`, and active staging
/// directories untouched.
pub(crate) fn prune_generations(root: &Path, selected: &Selection) -> Result<()> {
    let generations = sibling(root, ".generations");
    if !is_directory(&generations)? {
        return Ok(());
    }
    let markers = generations.join(".staging");
    let protected = protected_paths(selected)?;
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
        if protected.iter().any(|path| path.starts_with(&candidate)) || markers.join(id).exists() {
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

fn open_pinned_snapshot(path: &Path) -> Result<Connection, DomainError> {
    let db = untrusted_sqlite::open(path)
        .with_context(|| format!("Opening SQLite library {}", path.display()))?;
    functions::register(&db).context("Registering SQLite library functions")?;
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; BEGIN; SELECT name FROM sqlite_schema LIMIT 1;"
    ))
    .context("Pinning SQLite library snapshot")?;
    Ok(db)
}

fn open_untrusted_main_snapshot(path: &Path) -> Result<Connection, DomainError> {
    let db = untrusted_sqlite::open(path)
        .map_err(|_| DomainError::invalid("Select a NeonDojo backup file"))?;
    functions::register(&db).context("Registering SQLite library functions")?;
    db.execute_batch(&format!("PRAGMA busy_timeout={BUSY_TIMEOUT_MS};"))
        .map_err(|_| DomainError::invalid("Select a NeonDojo backup file"))?;
    Ok(db)
}

fn copy_and_verify_snapshot(from: Connection, dest: &Path) -> Result<()> {
    let mut to = Connection::open(dest)?;
    functions::register(&to)?;
    to.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; PRAGMA trusted_schema=OFF; \
         PRAGMA synchronous=FULL; PRAGMA fullfsync=ON;"
    ))?;
    {
        let backup = Backup::new(&from, &mut to)?;
        ensure!(
            backup.step(-1)? == StepResult::Done,
            "Could not copy the pinned SQLite snapshot"
        );
    }
    drop(from);
    let mode: String = to.query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))?;
    ensure!(
        mode == "delete",
        "Could not make a self-contained SQLite backup"
    );
    match sqlite_store::validate_snapshot(&to, &SCHEMA)? {
        SnapshotSchema::Compatible => {}
        SnapshotSchema::Incompatible(reason) | SnapshotSchema::Foreign(reason) => {
            return Err(DomainError::invalid(reason).into());
        }
    }
    verify_snapshot_integrity(&to)?;
    to.close().map_err(|(_, error)| anyhow!(error))?;
    Ok(())
}

fn restore_staging_error(error: anyhow::Error) -> DomainError {
    let error = match error.downcast::<DomainError>() {
        Ok(error) => return error,
        Err(error) => error,
    };
    let sqlite = error
        .downcast_ref::<rusqlite::Error>()
        .and_then(rusqlite::Error::sqlite_error_code);
    let io = error.downcast_ref::<io::Error>().map(io::Error::kind);
    let (code, message) = match (sqlite, io) {
        (Some(ErrorCode::DiskFull), _)
        | (_, Some(io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)) => (
            "restore_storage_full",
            "The library volume is full. Free up space and retry the restore.",
        ),
        (Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied), _)
        | (_, Some(io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem)) => (
            "restore_storage_permission",
            "NeonDojo cannot write to the library volume. Check its permissions and retry the restore.",
        ),
        (Some(ErrorCode::SystemIoFailure | ErrorCode::CannotOpen), _) | (_, Some(_)) => (
            "restore_storage_io",
            "NeonDojo could not access the library files while preparing the restore. Check the library volume and retry.",
        ),
        (Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase), _) => {
            return DomainError::invalid("Backup contains data that cannot be restored");
        }
        _ => return error.into(),
    };
    tracing::error!(?error, "Storage error while preparing a library restore");
    DomainError::new(
        ErrorKind::Internal,
        ErrorBody {
            error: message.into(),
            code: Some(code.into()),
            issues: None,
        },
    )
}

fn validate_backup_file_metadata(path: &Path) -> Result<(), DomainError> {
    let metadata = fs::metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            DomainError::missing()
        } else {
            DomainError::invalid(format!("Cannot read backup file: {error}"))
        }
    })?;
    if !metadata.is_file() {
        return Err(DomainError::invalid("Select a NeonDojo backup file"));
    }
    validate_backup_size(metadata.len(), MAX_BACKUP_BYTES)
}

fn validate_backup_size(bytes: u64, max_bytes: u64) -> Result<(), DomainError> {
    if bytes > max_bytes {
        return Err(DomainError::payload_too_large(
            "Backup exceeds the 16 GiB file limit",
        ));
    }
    Ok(())
}

fn verify_integrity_and_required_rows(db: &Connection) -> Result<()> {
    verify_snapshot_integrity(db)?;
    check_required_databases(db)
}

fn verify_snapshot_integrity(db: &Connection) -> Result<()> {
    let check: String = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if check != "ok" {
        return Err(DomainError::invalid(format!("Backup file is corrupted: {check}")).into());
    }
    let mut foreign_keys = db.prepare("PRAGMA foreign_key_check")?;
    if foreign_keys.query([])?.next()?.is_some() {
        return Err(DomainError::invalid("Backup contains data that cannot be restored").into());
    }
    Ok(())
}

fn check_required_databases(db: &Connection) -> Result<()> {
    let default_count: i64 = db.query_row(
        "SELECT count(*) FROM databases WHERE is_default = 1",
        [],
        |row| row.get(0),
    )?;
    let system_count: i64 = db.query_row(
        "SELECT count(*) FROM databases WHERE id IN (?1, ?2, ?3, ?4)",
        params![
            Id(COLLECTION_DATABASE_ID),
            Id(BOT_DATABASE_ID),
            Id(PAUSED_MATCHES_DATABASE_ID),
            Id(ENGINE_DUELS_DATABASE_ID),
        ],
        |row| row.get(0),
    )?;
    if default_count != 1 || system_count != 4 {
        return Err(DomainError::invalid("Backup contains data that cannot be restored").into());
    }
    Ok(())
}

fn read_contents(db: &Connection, path: &Path) -> Result<BackupContents, DomainError> {
    let (matches, saved_positions, learning_cards): (i64, i64, i64) = db
        .query_row(
            "SELECT
                 (SELECT count(*) FROM matches WHERE NOT collection_only),
                 (SELECT count(*) FROM saved_positions),
                 (SELECT count(*) FROM learning_cards)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .map_err(|_| DomainError::invalid("Backup contains data that cannot be restored"))?;
    Ok(BackupContents {
        created_at: backup_created_at(path),
        matches: u64::try_from(matches.max(0)).unwrap_or(0),
        saved_positions: u64::try_from(saved_positions.max(0)).unwrap_or(0),
        learning_cards: u64::try_from(learning_cards.max(0)).unwrap_or(0),
    })
}

fn read_contents_if_available(db: &Connection, path: &Path) -> Option<BackupContents> {
    let regular = |name: &str| untrusted_sqlite::is_regular_table(db, name).unwrap_or(false);
    if !(regular("matches") && regular("saved_positions") && regular("learning_cards")) {
        return None;
    }
    read_contents(db, path).ok()
}

fn backup_created_at(path: &Path) -> Option<DateTime<Utc>> {
    if let Some(name) = path.file_name().and_then(|s| s.to_str())
        && let Some(ts) = parse_backup_filename_timestamp(name)
    {
        return Some(ts);
    }
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    Some(DateTime::<Utc>::from(modified))
}

struct HostAppSettings {
    gnubg_path: String,
    gnubg_version: Option<String>,
    gnubg_threads: Option<i64>,
    neongammon_threads: Option<i64>,
    gnubg_play_threads: Option<i64>,
    neongammon_play_threads: Option<i64>,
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
    benchmark_machine_id: Option<Uuid>,
}

fn load_host_settings(host_path: &Path) -> Result<HostSettings> {
    if !host_path.is_file() {
        return Ok(HostSettings::default());
    }
    let host = sqlite_store::open_reader(host_path, &SCHEMA)?;
    let app = host
        .query_row(
            "SELECT gnubg_path, gnubg_version, gnubg_threads, neongammon_threads,
                    gnubg_play_threads, neongammon_play_threads, parallel_analysis_jobs
             FROM app_settings LIMIT 1",
            [],
            |row| {
                Ok(HostAppSettings {
                    gnubg_path: row.get(0)?,
                    gnubg_version: row.get(1)?,
                    gnubg_threads: row.get(2)?,
                    neongammon_threads: row.get(3)?,
                    gnubg_play_threads: row.get(4)?,
                    neongammon_play_threads: row.get(5)?,
                    parallel_analysis_jobs: row.get(6)?,
                })
            },
        )
        .optional()?;
    let book = host
        .query_row(
            "SELECT path, xg_path FROM opening_book_settings LIMIT 1",
            [],
            |row| {
                Ok(HostBookSettings {
                    path: row.get(0)?,
                    xg_path: row.get(1)?,
                })
            },
        )
        .optional()?;
    let benchmark_machine_id = host
        .query_row("SELECT id FROM benchmark_machine LIMIT 1", [], |row| {
            Ok(row.get::<_, Id>(0)?.0)
        })
        .optional()?;
    Ok(HostSettings {
        app,
        book,
        benchmark_machine_id,
    })
}

fn sanitize_staged_restore(
    db: &mut Connection,
    host_path: &Path,
    default_gnubg: &str,
) -> Result<()> {
    let now = Utc::now();
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    preserve_host_settings(&tx, host_path, default_gnubg)?;
    reset_derived_tables(&tx)?;
    retire_source_work(&tx, now)?;
    tx.commit()?;
    Ok(())
}

/// Preserve destination host-local paths, thread counts, and benchmark machine
/// identity on a staged restore (matching PostgreSQL `preserve_host_settings`).
fn preserve_host_settings(
    tx: &Transaction<'_>,
    host_path: &Path,
    default_gnubg: &str,
) -> Result<()> {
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

    if let Some(app) = &host.app {
        tx.execute(
            "INSERT INTO app_settings(singleton, gnubg_path) VALUES (1, ?1) ON CONFLICT DO NOTHING",
            [&app.gnubg_path],
        )?;
        tx.execute(
            "UPDATE app_settings SET
                 gnubg_path = ?1,
                 gnubg_version = ?2,
                 gnubg_threads = ?3,
                 neongammon_threads = ?4,
                 gnubg_play_threads = ?5,
                 neongammon_play_threads = ?6,
                 parallel_analysis_jobs = ?7",
            params![
                app.gnubg_path,
                app.gnubg_version,
                app.gnubg_threads,
                app.neongammon_threads,
                app.gnubg_play_threads,
                app.neongammon_play_threads,
                app.parallel_analysis_jobs,
            ],
        )?;
    } else {
        tx.execute(
            "UPDATE app_settings SET
                 gnubg_path = ?1,
                 gnubg_version = NULL,
                 gnubg_threads = NULL,
                 neongammon_threads = NULL,
                 gnubg_play_threads = NULL,
                 neongammon_play_threads = NULL,
                 parallel_analysis_jobs = NULL",
            [gnubg_path],
        )?;
    }

    if let Some(book) = &host.book {
        tx.execute(
            "INSERT INTO opening_book_settings(singleton, path, xg_path)
             VALUES (1, ?1, ?2) ON CONFLICT DO NOTHING",
            params![book.path, book.xg_path],
        )?;
    }
    tx.execute(
        "UPDATE opening_book_settings SET path = ?1, xg_path = ?2",
        params![book_path, xg_book_path],
    )?;

    // Host benchmark machine identity belongs to the destination, never the backup.
    tx.execute("DELETE FROM benchmark_machine", [])?;
    if let Some(machine_id) = host.benchmark_machine_id {
        tx.execute(
            "INSERT INTO benchmark_machine(singleton, id) VALUES (1, ?1)",
            [Id(machine_id)],
        )?;
    }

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

    // Bind executable paths in checkpoints to the destination host so a backup
    // can never select an arbitrary program to launch.
    tx.execute("UPDATE play_sessions SET gnubg_path = ?1", [gnubg_path])?;
    let puretd_home = crate::engines::puretd_home().unwrap_or_default();
    let bgblitz_home = crate::engines::bgblitz_home();
    for part in ["rules", "bot", "analysis"] {
        tx.execute(
            &format!(
                "UPDATE play_sessions
                 SET state = json_replace(
                     json_set(state, '$.engine_snapshots.{part}.gnubg_path', gnubg_path),
                     '$.engine_snapshots.{part}.puretd.puretd_home', ?1,
                     '$.engine_snapshots.{part}.tachiai.bgblitz_home', ?2
                 )
                 WHERE json_type(state, '$.engine_snapshots.{part}') = 'object'"
            ),
            params![
                puretd_home.to_string_lossy(),
                bgblitz_home.to_string_lossy()
            ],
        )?;
    }
    for side in ["a", "b"] {
        tx.execute(
            &format!(
                "UPDATE engine_match_runs
                 SET engines = json_set(engines, '$.{side}.gnubg_path', ?1)
                 WHERE json_type(engines, '$.{side}') = 'object'"
            ),
            [gnubg_path],
        )?;
    }
    Ok(())
}

/// Clear derived read-model tables and rebuild analysis revisions (matching
/// PostgreSQL restore's `DERIVED_TABLES` truncation + `rebuild_analysis_revisions`).
fn reset_derived_tables(tx: &Transaction<'_>) -> Result<()> {
    for table in [
        "decision_index",
        "decision_index_matches",
        "review_hits",
        "review_hit_sets",
        "engine_match_progress",
        "native_analysis_revisions",
        "imported_analysis_revisions",
    ] {
        tx.execute(&format!("DELETE FROM {table}"), [])?;
    }
    let job_ids: Vec<Uuid> = {
        let mut stmt = tx.prepare(
            "SELECT j.id FROM jobs j
             WHERE EXISTS (SELECT 1 FROM match_analysis_games g WHERE g.job_id = j.id)
                OR EXISTS (SELECT 1 FROM move_analyses a WHERE a.job_id = j.id)",
        )?;
        stmt.query_map([], |row| Ok(row.get::<_, Id>(0)?.0))?
            .collect::<rusqlite::Result<_>>()?
    };
    if !job_ids.is_empty() {
        derived::mark_native_analysis_rows(tx, &job_ids)?;
    }
    let match_ids: Vec<Uuid> = {
        let mut stmt = tx.prepare(
            "SELECT m.id FROM matches m
             WHERE EXISTS (SELECT 1 FROM imported_analyses a WHERE a.match_uuid = m.id)
             ORDER BY m.id",
        )?;
        stmt.query_map([], |row| Ok(row.get::<_, Id>(0)?.0))?
            .collect::<rusqlite::Result<_>>()?
    };
    if !match_ids.is_empty() {
        derived::mark_imported_analysis_rows(tx, &match_ids)?;
    }
    Ok(())
}

/// Retire in-flight background work and Anki auto-sync opt-ins from the source
/// backup (matching PostgreSQL `retire_source_work`, using UTC microsecond
/// timestamps).
fn retire_source_work(tx: &Transaction<'_>, now: DateTime<Utc>) -> Result<()> {
    let now_ts = Micros(now);
    // A restored deck requires a fresh opt-in for the active Anki collection.
    tx.execute("DELETE FROM anki_auto_sync", [])?;
    tx.execute("DELETE FROM score_practice_profiles", [])?;

    tx.execute(
        "INSERT INTO job_events(job_id, event, data, created_at)
         SELECT id, 'failed', json_object(
             'status', 'failed',
             'error', ?1,
             'progress', progress,
             'completed_games', completed_games,
             'total_games', total_games
         ), ?2
         FROM jobs WHERE status IN ('queued', 'running')",
        params![RESTORE_INTERRUPTED_ERROR, now_ts],
    )?;
    tx.execute(
        "UPDATE jobs
         SET status = 'failed',
             error = ?1,
             lease_token = NULL,
             lease_until = NULL,
             updated_at = ?2
         WHERE status IN ('queued', 'running')",
        params![RESTORE_INTERRUPTED_ERROR, now_ts],
    )?;
    tx.execute(
        "UPDATE match_analysis_timing
         SET active_started_at = NULL, active_elapsed_ms = 0
         WHERE active_started_at IS NOT NULL",
        [],
    )?;
    tx.execute(
        "UPDATE match_assessments
         SET status = 'failed',
             error_code = 'interrupted',
             lease_token = NULL,
             lease_until = NULL
         WHERE status IN ('queued', 'running')",
        [],
    )?;
    tx.execute(
        "UPDATE benchmark_runs
         SET status = 'failed',
             finished_at = ?2,
             error = ?1,
             worker_token = NULL,
             lease_until = NULL
         WHERE status IN ('queued', 'running')",
        params![RESTORE_INTERRUPTED_ERROR, now_ts],
    )?;
    tx.execute(
        "UPDATE engine_match_runs
         SET status = 'cancelled',
             error = ?1,
             lease_token = NULL,
             lease_until = NULL
         WHERE status IN ('queued', 'running')",
        params![RESTORE_INTERRUPTED_ERROR],
    )?;
    Ok(())
}

fn check_writable_destination(target: &Path) -> Result<Option<u32>, DomainError> {
    match fs::metadata(target) {
        Ok(metadata) => {
            let permissions = metadata.permissions();
            if permissions.readonly() {
                return Err(DomainError::invalid(
                    "Cannot write backup file: destination is read-only",
                ));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                Ok(Some(permissions.mode()))
            }
            #[cfg(not(unix))]
            {
                Ok(None)
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(DomainError::invalid(format!(
            "Cannot write backup file: {error}"
        ))),
    }
}

#[cfg(unix)]
fn set_private_mode(file: &File, existing_mode: u32) -> Result<(), DomainError> {
    use std::os::unix::fs::PermissionsExt;
    let current = file
        .metadata()
        .map_err(|error| DomainError::invalid(format!("Cannot write backup file: {error}")))?
        .permissions()
        .mode();
    file.set_permissions(fs::Permissions::from_mode(current & existing_mode & 0o600))
        .map_err(|error| DomainError::invalid(format!("Cannot write backup file: {error}")))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_private_mode(_file: &File, _existing_mode: u32) -> Result<(), DomainError> {
    Ok(())
}

fn canonical_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value)
}

fn resolve_token(root: &Path, token: &str) -> Result<PathBuf> {
    if token == "root" {
        return Ok(root.to_path_buf());
    }
    ensure!(canonical_uuid(token), "Invalid library generation selector");
    Ok(sibling(root, ".generations")
        .join(token)
        .join("library.sqlite3"))
}

fn format_token(root: &Path, library: &Path) -> Result<String> {
    if library == root {
        return Ok("root".into());
    }
    let generations = sibling(root, ".generations");
    generation_id(library, &generations)
        .map(str::to_owned)
        .context("Invalid library generation path")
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

fn protected_paths(selected: &Selection) -> Result<Vec<PathBuf>> {
    let mut protected = Vec::new();
    for path in std::iter::once(&selected.current).chain(selected.previous.iter()) {
        protected.push(path.clone());
        match fs::canonicalize(path) {
            Ok(canon) => protected.push(canon),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(protected)
}

fn retire_selected_marker(root: &Path, markers: &Path, id: &str) -> Result<()> {
    sync_directory(parent(root))?;
    remove_marker(markers, id)
}

fn remove_marker(markers: &Path, id: &str) -> Result<()> {
    match fs::remove_file(markers.join(id)) {
        Ok(()) => sync_directory(markers),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => sync_directory(markers),
        Err(error) => Err(error.into()),
    }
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

pub(crate) fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut value = OsString::from(path.as_os_str());
    value.push(suffix);
    value.into()
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn sync_directory(path: &Path) -> Result<()> {
    File::open(path)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_restore_destination_is_a_storage_error() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let source = Connection::open_in_memory()?;
        let error =
            restore_staging_error(copy_and_verify_snapshot(source, directory.path()).unwrap_err());
        assert_eq!(error.kind, ErrorKind::Internal);
        assert_eq!(error.body.code.as_deref(), Some("restore_storage_io"));
        Ok(())
    }

    #[test]
    fn restore_staging_distinguishes_storage_failures_from_bad_data() {
        for (error, code) in [
            (rusqlite::ffi::SQLITE_FULL, "restore_storage_full"),
            (rusqlite::ffi::SQLITE_READONLY, "restore_storage_permission"),
            (rusqlite::ffi::SQLITE_IOERR_WRITE, "restore_storage_io"),
        ] {
            let sqlite = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(error), None);
            let error = restore_staging_error(anyhow!(sqlite).context("copying snapshot"));
            assert_eq!(error.kind, ErrorKind::Internal);
            assert_eq!(error.body.code.as_deref(), Some(code));
        }
        for (error, code) in [
            (libc::ENOSPC, "restore_storage_full"),
            (libc::EDQUOT, "restore_storage_full"),
            (libc::EACCES, "restore_storage_permission"),
            (libc::EIO, "restore_storage_io"),
        ] {
            let error = restore_staging_error(io::Error::from_raw_os_error(error).into());
            assert_eq!(error.kind, ErrorKind::Internal);
            assert_eq!(error.body.code.as_deref(), Some(code));
        }
        let corrupt = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
            None,
        );
        let invalid = restore_staging_error(corrupt.into());
        assert_eq!(invalid.kind, ErrorKind::UnprocessableEntity);
        assert!(invalid.body.code.is_none());
    }
}
