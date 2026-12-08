//! Import a NeonDojo Standalone SQLite library (`NDJ1`, schema version 9) into
//! the main SQLite library (`NDJ2`).
//!
//! Carries over:
//! - Full XG matches from their original bytes (`collection_only = 0`), running
//!   the main library's full match import pipeline (positions, games, move
//!   catalog, imported analyses, player catalog, played-record fingerprints,
//!   and analysis revisions).
//! - Retained saved-position hosts from deleted Standalone matches
//!   (`collection_only = 1`) into the `Saved positions` system collection.
//! - Match details (`display_name`, `played_on`, `tournament`).
//! - Checker notes (`decisions.comment`) and cube notes (`cube_notes.comment`),
//!   preserving existing main-library notes on conflict.
//! - Saved checker positions (`saved_positions`), together with their game
//!   plans and imported-analysis projections.
//! - Standalone practice history (`practice_attempts` →
//!   `mistake_practice_attempts`), deduplicated by attempt UUID.
//!
//! Re-running on the same Standalone library is idempotent: existing matches,
//! retained hosts, notes, saved positions, and practice attempts are skipped
//! without duplicating data or overwriting edits already made in the main
//! library.

use super::derived;
use crate::{
    backgammon::ids::{Field, MatchId},
    domain_error::DomainError,
    import::{convert_xg, parse_sgf},
    model::Position,
    move_catalog::StoredMove,
    play::PAUSED_MATCHES_DATABASE_ID,
    position_retention::COLLECTION_DATABASE_ID,
    sqlite_store::{
        Priority, Store, WriteTx,
        codec::{Board, Flag, Id, Json, Micros},
    },
    store::{
        MatchImport,
        matches_sqlite::{OwnedImport, default_database_id, full_match_by_source, write_import},
    },
    untrusted_sqlite,
};
use anyhow::{Context, Result, anyhow, ensure};
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
use uuid::Uuid;

/// `NDJ1` application ID owned by NeonDojo Standalone (`decision_library`).
const STANDALONE_APP_ID: i32 = 0x4e44_4a31;
const STANDALONE_SCHEMA_VERSION: i32 = 9;
const BUSY_TIMEOUT_MS: u32 = 5_000;
const MAX_STANDALONE_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const STANDALONE_SOURCE_NAME: &str = "NeonDojo Standalone";

/// Summary of what importing a Standalone SQLite library added or skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StandaloneImportReport {
    pub matches_imported: u64,
    pub matches_skipped: u64,
    pub retained_hosts_imported: u64,
    pub retained_hosts_skipped: u64,
    pub match_details_applied: u64,
    pub notes_imported: u64,
    pub notes_skipped: u64,
    pub saved_positions_imported: u64,
    pub saved_positions_skipped: u64,
    pub skipped_cube_bookmarks: u64,
    pub practice_attempts_imported: u64,
    pub practice_attempts_skipped: u64,
}

impl StandaloneImportReport {
    /// Returns `true` when the import wrote at least one match, retained host,
    /// match-details update, note, saved position, or practice attempt.
    pub fn imported_any(&self) -> bool {
        self.matches_imported > 0
            || self.retained_hosts_imported > 0
            || self.match_details_applied > 0
            || self.notes_imported > 0
            || self.saved_positions_imported > 0
            || self.practice_attempts_imported > 0
    }
}

#[derive(Debug, Clone)]
struct StandaloneDetails {
    display_name: String,
    played_on: Option<String>,
    tournament: Option<String>,
}

struct FullStandaloneMatch {
    filename: String,
    original: Vec<u8>,
    details: Option<StandaloneDetails>,
    checker_notes: Vec<((i32, i32), String)>,
    cube_notes: Vec<((i32, i32), String)>,
    saved_checkers: Vec<(i32, i32)>,
    skipped_cube_bookmarks: u64,
}

struct RetainedStandaloneDecision {
    id: Uuid,
    ordinal: i32,
    position: Position,
    comment: String,
}

struct RetainedStandaloneAnalysis {
    source_ordinal: i32,
    game_no: i32,
    source_move_no: i32,
    position_uuid: Option<Uuid>,
    kind: String,
    data: String,
}

struct RetainedStandaloneHost {
    id: Uuid,
    filename: String,
    white: String,
    black: String,
    details: Option<StandaloneDetails>,
    decisions: Vec<RetainedStandaloneDecision>,
    moves: Vec<StoredMove>,
    analyses: Vec<RetainedStandaloneAnalysis>,
    cube_notes: Vec<((i32, i32), String)>,
    saved_decision_ids: BTreeSet<Uuid>,
    skipped_cube_bookmarks: u64,
}

struct StandalonePracticeAttempt {
    id: Uuid,
    day: NaiveDate,
    player: String,
    answer: String,
    best: bool,
    equity_loss: f64,
}

struct StandaloneSnapshot {
    full_matches: Vec<FullStandaloneMatch>,
    retained_hosts: Vec<RetainedStandaloneHost>,
    practice_attempts: Vec<StandalonePracticeAttempt>,
}

/// Import a Standalone SQLite library file (either a live `library.sqlite3` or
/// an exported `.neondojo-sqlite` backup) into `target_library`.
///
/// Full matches go into `database_id` (or the library's default collection when
/// `None`); retained saved positions from deleted Standalone matches go into
/// the `Saved positions` system collection.
pub async fn import_standalone_library(
    target_library: &Store,
    source_path: &Path,
    database_id: Option<Uuid>,
) -> Result<StandaloneImportReport, DomainError> {
    let target_db = resolve_target_database(target_library, database_id).await?;

    let source = source_path.to_path_buf();
    let snapshot = tokio::task::spawn_blocking(move || read_standalone_snapshot(&source))
        .await
        .map_err(anyhow::Error::from)??;

    let mut report = StandaloneImportReport::default();

    // 1. Full XG matches: convert and prepare off-thread, then commit one match per write.
    for item in snapshot.full_matches {
        report.skipped_cube_bookmarks += item.skipped_cube_bookmarks;
        let filename = item.filename;
        let original = item.original;
        let filename_for_err = filename.clone();
        let (original, sgf, imported, warnings) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let converted = convert_xg(&original)?;
                let imported = parse_sgf(&converted.sgf)?;
                Ok((original, converted.sgf, imported, converted.warnings))
            })
            .await
            .map_err(anyhow::Error::from)?
            .map_err(|error| {
                DomainError::invalid(format!(
                    "Could not parse Standalone match {filename_for_err}: {error}"
                ))
            })?;

        let prepared = MatchImport::prepare(&filename, "xg", &original, &sgf, &imported)
            .await
            .map_err(|error| {
                DomainError::invalid(format!(
                    "Could not prepare Standalone match {filename}: {error}"
                ))
            })?
            .with_warnings(warnings);
        let insert = OwnedImport::from(prepared);
        let details = item.details;
        let checker_notes = item.checker_notes;
        let cube_notes = item.cube_notes;
        let saved_checkers = item.saved_checkers;

        let delta: StandaloneImportReport = target_library
            .write_with(Priority::Background, move |tx| -> Result<_> {
                let mut delta = StandaloneImportReport::default();
                let existing = full_match_by_source(tx, insert.source_hash(), target_db)?;
                let (match_id, newly_imported) = if let Some(existing) = existing {
                    (existing.id, false)
                } else {
                    let response = write_import(tx, target_db, insert)?;
                    (response.r#match.id, !response.duplicate)
                };
                if newly_imported {
                    delta.matches_imported += 1;
                } else {
                    delta.matches_skipped += 1;
                }
                if let Some(details) = details
                    && apply_match_details(tx, match_id, &details, newly_imported)?
                {
                    delta.match_details_applied += 1;
                }
                apply_full_match_annotations_and_bookmarks(
                    tx,
                    match_id,
                    &checker_notes,
                    &cube_notes,
                    &saved_checkers,
                    &mut delta,
                )?;
                Ok(delta)
            })
            .await?;
        merge_report(&mut report, &delta);
    }

    // 2. Retained saved-position hosts from deleted Standalone matches.
    for host in snapshot.retained_hosts {
        report.skipped_cube_bookmarks += host.skipped_cube_bookmarks;
        if host.decisions.is_empty() && host.moves.is_empty() {
            continue;
        }
        let delta: StandaloneImportReport = target_library
            .write_with(Priority::Background, move |tx| -> Result<_> {
                import_retained_host(tx, host)
            })
            .await?;
        merge_report(&mut report, &delta);
    }

    // 3. Standalone practice attempts.
    if !snapshot.practice_attempts.is_empty() {
        let attempts = snapshot.practice_attempts;
        let (imported, skipped) = target_library
            .write_with(Priority::Background, move |tx| -> Result<(u64, u64)> {
                import_practice_attempts(tx, &attempts)
            })
            .await?;
        report.practice_attempts_imported += imported;
        report.practice_attempts_skipped += skipped;
    }

    Ok(report)
}

async fn resolve_target_database(
    library: &Store,
    database_id: Option<Uuid>,
) -> Result<Uuid, DomainError> {
    library
        .read(move |db| -> Result<Uuid, DomainError> {
            match database_id {
                Some(id) => {
                    let exists = db
                        .query_row(
                            "SELECT 1 FROM databases
                             WHERE id = ?1 AND NOT collection_only AND id <> ?2",
                            params![Id(id), Id(PAUSED_MATCHES_DATABASE_ID)],
                            |_| Ok(()),
                        )
                        .optional()?;
                    if exists.is_none() {
                        return Err(DomainError::missing());
                    }
                    Ok(id)
                }
                None => Ok(default_database_id(db)?),
            }
        })
        .await
}

fn open_standalone_source(path: &Path) -> io::Result<File> {
    // Refuse to block on paths such as FIFOs before checking the opened file.
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}

fn copy_standalone_file(
    file: &File,
    metadata: &Metadata,
    destination: &Path,
) -> Result<(), DomainError> {
    if !metadata.is_file() {
        return Err(DomainError::invalid(
            "Select a NeonDojo Standalone SQLite library file",
        ));
    }
    let too_large = || {
        DomainError::payload_too_large("Standalone library or WAL exceeds the 16 GiB file limit")
    };
    if metadata.len() > MAX_STANDALONE_BYTES {
        return Err(too_large());
    }
    let mut copy = File::create(destination).context("Creating a private Standalone snapshot")?;
    let copied = io::copy(&mut file.take(MAX_STANDALONE_BYTES + 1), &mut copy)
        .context("Copying the Standalone snapshot")?;
    if copied > MAX_STANDALONE_BYTES {
        return Err(too_large());
    }
    if copied != metadata.len() {
        return Err(standalone_source_changed());
    }
    Ok(())
}

fn file_version(metadata: &Metadata) -> (u64, u64, u64, i64, i64, i64, i64) {
    (
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.ctime(),
        metadata.ctime_nsec(),
    )
}

fn standalone_source_changed() -> DomainError {
    DomainError::invalid(
        "The Standalone library changed during import. Try again or export a Standalone backup.",
    )
}

fn read_standalone_snapshot(path: &Path) -> Result<StandaloneSnapshot, DomainError> {
    let source_path = crate::decision_library::selected_library_path(path).map_err(|error| {
        DomainError::invalid(format!("Cannot select Standalone library: {error}"))
    })?;
    let source_error =
        |error: io::Error| DomainError::invalid(format!("Cannot read Standalone library: {error}"));
    let source_open_error = |error: io::Error| {
        if error.kind() == io::ErrorKind::NotFound {
            DomainError::missing()
        } else {
            source_error(error)
        }
    };
    // SQLite resolves symlinks before deriving the database's sidecar paths.
    let source_path = fs::canonicalize(source_path).map_err(source_open_error)?;
    let source = open_standalone_source(&source_path).map_err(source_open_error)?;
    let source_metadata = source.metadata().map_err(source_error)?;
    let mut wal_name = source_path.as_os_str().to_os_string();
    wal_name.push("-wal");
    let wal_path = Path::new(&wal_name);
    let wal = match open_standalone_source(wal_path) {
        Ok(wal) => Some(wal),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(source_error(error)),
    };
    let wal_metadata = wal
        .as_ref()
        .map(File::metadata)
        .transpose()
        .map_err(source_error)?;

    // A selected Standalone library can have committed changes in the WAL.
    // Rebuild its WAL index privately and reject a copy made across a source change.
    let directory =
        tempfile::tempdir().context("Creating a private Standalone snapshot directory")?;
    let snapshot_path = directory.path().join("library.sqlite3");
    copy_standalone_file(&source, &source_metadata, &snapshot_path)?;
    if let Some((wal, metadata)) = wal.as_ref().zip(wal_metadata.as_ref()) {
        copy_standalone_file(wal, metadata, &directory.path().join("library.sqlite3-wal"))?;
    }
    let current_wal = match fs::metadata(wal_path) {
        Ok(metadata) => Some(file_version(&metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(source_error(error)),
    };
    if fs::metadata(&source_path)
        .map(|metadata| file_version(&metadata))
        .ok()
        != Some(file_version(&source_metadata))
        || current_wal != wal_metadata.as_ref().map(file_version)
    {
        return Err(standalone_source_changed());
    }

    let db = untrusted_sqlite::open_with_wal(&snapshot_path)
        .map_err(|_| DomainError::invalid("Select a NeonDojo Standalone SQLite library file"))?;
    db.execute_batch(&format!(
        "PRAGMA busy_timeout={BUSY_TIMEOUT_MS}; BEGIN; SELECT name FROM sqlite_schema LIMIT 1;"
    ))
    .map_err(|_| DomainError::invalid("Select a NeonDojo Standalone SQLite library file"))?;

    let (app_id, version): (i32, i32) = db
        .query_row(
            "SELECT application_id, user_version FROM pragma_application_id, pragma_user_version",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(|_| DomainError::invalid("Select a NeonDojo Standalone SQLite library file"))?;
    if app_id != STANDALONE_APP_ID {
        return Err(DomainError::invalid(
            "Select a NeonDojo Standalone SQLite library file",
        ));
    }
    if version != STANDALONE_SCHEMA_VERSION {
        return Err(DomainError::invalid(format!(
            "Unsupported Standalone library schema version {version} (expected {STANDALONE_SCHEMA_VERSION})"
        )));
    }
    for required in [
        "matches",
        "decisions",
        "match_moves",
        "imported_analyses",
        "cube_notes",
        "saved_positions",
        "match_details",
        "practice_attempts",
    ] {
        // Note: `match_moves` uses a `VIRTUAL` generated column, so check the
        // `CREATE TABLE` prefix directly rather than substring-matching `VIRTUAL`.
        let is_table: bool = db
            .query_row(
                "SELECT EXISTS (
                     SELECT 1 FROM sqlite_schema
                     WHERE type = 'table' AND name = ?1
                       AND upper(ltrim(sql)) LIKE 'CREATE TABLE %'
                 )",
                [required],
                |row| row.get(0),
            )
            .unwrap_or(false);
        if !is_table {
            return Err(DomainError::invalid(
                "This file is not a valid NeonDojo Standalone library",
            ));
        }
    }

    let details_by_match = load_standalone_details(&db)?;
    let mut full_matches = Vec::new();
    let mut retained_hosts = Vec::new();

    let mut stmt = db.prepare(
        "SELECT id, filename, original, white, black, collection_only
         FROM matches ORDER BY rowid",
    )?;
    let match_rows: Vec<(Uuid, String, Vec<u8>, String, String, bool)> = stmt
        .query_map([], |row| {
            let id_bytes: [u8; 16] = row.get(0)?;
            Ok((
                Uuid::from_bytes(id_bytes),
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get::<_, i64>(5)? != 0,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;

    for (match_id, filename, original, white, black, collection_only) in match_rows {
        let details = details_by_match.get(&match_id).cloned();
        if !collection_only {
            let (checker_notes, cube_notes, saved_checkers, skipped_cube_bookmarks) =
                load_full_match_extras(&db, match_id)?;
            full_matches.push(FullStandaloneMatch {
                filename,
                original,
                details,
                checker_notes,
                cube_notes,
                saved_checkers,
                skipped_cube_bookmarks,
            });
        } else {
            let host = load_retained_host(&db, match_id, filename, white, black, details)?;
            retained_hosts.push(host);
        }
    }

    let practice_attempts = load_practice_attempts(&db)?;
    Ok(StandaloneSnapshot {
        full_matches,
        retained_hosts,
        practice_attempts,
    })
}

fn load_standalone_details(db: &Connection) -> Result<HashMap<Uuid, StandaloneDetails>> {
    let mut stmt =
        db.prepare("SELECT match_id, display_name, played_on, tournament FROM match_details")?;
    let rows = stmt
        .query_map([], |row| {
            let id_bytes: [u8; 16] = row.get(0)?;
            Ok((
                Uuid::from_bytes(id_bytes),
                StandaloneDetails {
                    display_name: row.get(1)?,
                    played_on: row.get(2)?,
                    tournament: row.get(3)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(rows)
}

type FullMatchExtras = (
    Vec<((i32, i32), String)>,
    Vec<((i32, i32), String)>,
    Vec<(i32, i32)>,
    u64,
);

fn load_full_match_extras(db: &Connection, match_id: Uuid) -> Result<FullMatchExtras> {
    let mut checker_notes = Vec::new();
    {
        let mut stmt = db.prepare(
            "SELECT position, comment FROM decisions
             WHERE match_id = ?1 AND comment <> '' ORDER BY ordinal",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (pos_json, comment) = row?;
            let pos: Position = serde_json::from_str(&pos_json)
                .context("Invalid decision JSON in Standalone library")?;
            checker_notes.push(((pos.game_no, pos.ply), comment));
        }
    }

    let mut cube_notes = Vec::new();
    {
        let mut stmt = db.prepare(
            "SELECT m.game_no, m.move_no, c.comment
             FROM cube_notes c
             JOIN match_moves m ON m.id = c.move_id
             WHERE m.match_uuid = ?1 AND c.comment <> ''
             ORDER BY m.game_no, m.move_no",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| {
            Ok(((row.get::<_, i32>(0)?, row.get::<_, i32>(1)?), row.get(2)?))
        })?;
        for row in rows {
            cube_notes.push(row?);
        }
    }

    let mut saved_checkers = Vec::new();
    let mut skipped_cube_bookmarks = 0u64;
    {
        let mut stmt = db.prepare(
            "SELECT d.position
             FROM saved_positions s
             JOIN match_moves m ON m.id = s.move_id
             LEFT JOIN decisions d ON d.id = m.position_uuid
             WHERE m.match_uuid = ?1
             ORDER BY s.sequence",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| row.get::<_, Option<String>>(0))?;
        for row in rows {
            match row? {
                Some(pos_json) => {
                    let pos: Position = serde_json::from_str(&pos_json)
                        .context("Invalid saved decision JSON in Standalone library")?;
                    saved_checkers.push((pos.game_no, pos.ply));
                }
                None => {
                    skipped_cube_bookmarks += 1;
                }
            }
        }
    }

    Ok((
        checker_notes,
        cube_notes,
        saved_checkers,
        skipped_cube_bookmarks,
    ))
}

fn load_retained_host(
    db: &Connection,
    match_id: Uuid,
    filename: String,
    white: String,
    black: String,
    details: Option<StandaloneDetails>,
) -> Result<RetainedStandaloneHost> {
    let mut decisions = Vec::new();
    {
        let mut stmt = db.prepare(
            "SELECT id, ordinal, position, comment FROM decisions
             WHERE match_id = ?1 ORDER BY ordinal",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| {
            let id_bytes: [u8; 16] = row.get(0)?;
            Ok((
                Uuid::from_bytes(id_bytes),
                row.get::<_, i32>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (id, ordinal, pos_json, comment) = row?;
            let position: Position = serde_json::from_str(&pos_json)
                .context("Invalid retained decision JSON in Standalone library")?;
            decisions.push(RetainedStandaloneDecision {
                id,
                ordinal,
                position,
                comment,
            });
        }
    }

    let mut moves = Vec::new();
    {
        let mut stmt = db.prepare(
            "SELECT data FROM match_moves WHERE match_uuid = ?1 ORDER BY game_no, move_no",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| row.get::<_, String>(0))?;
        for row in rows {
            let stored: StoredMove = serde_json::from_str(&row?)
                .context("Invalid retained move JSON in Standalone library")?;
            moves.push(stored);
        }
    }

    let mut analyses = Vec::new();
    {
        let mut stmt = db.prepare(
            "SELECT source_ordinal, game_no, source_move_no, position_uuid, data
             FROM imported_analyses WHERE match_uuid = ?1 ORDER BY source_ordinal",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| {
            let pos_bytes: Option<[u8; 16]> = row.get(3)?;
            Ok((
                row.get::<_, i32>(0)?,
                row.get::<_, i32>(1)?,
                row.get::<_, i32>(2)?,
                pos_bytes.map(Uuid::from_bytes),
                row.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (source_ordinal, game_no, source_move_no, position_uuid, data) = row?;
            let parsed: serde_json::Value = serde_json::from_str(&data)
                .context("Invalid retained imported analysis JSON in Standalone library")?;
            let kind = parsed
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("checker")
                .to_owned();
            analyses.push(RetainedStandaloneAnalysis {
                source_ordinal,
                game_no,
                source_move_no,
                position_uuid,
                kind,
                data,
            });
        }
    }

    let mut cube_notes = Vec::new();
    {
        let mut stmt = db.prepare(
            "SELECT m.game_no, m.move_no, c.comment
             FROM cube_notes c
             JOIN match_moves m ON m.id = c.move_id
             WHERE m.match_uuid = ?1 AND c.comment <> ''
             ORDER BY m.game_no, m.move_no",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| {
            Ok(((row.get::<_, i32>(0)?, row.get::<_, i32>(1)?), row.get(2)?))
        })?;
        for row in rows {
            cube_notes.push(row?);
        }
    }

    let mut saved_decision_ids = BTreeSet::new();
    let mut skipped_cube_bookmarks = 0u64;
    {
        let mut stmt = db.prepare(
            "SELECT m.position_uuid
             FROM saved_positions s
             JOIN match_moves m ON m.id = s.move_id
             WHERE m.match_uuid = ?1",
        )?;
        let rows = stmt.query_map([match_id.as_bytes()], |row| {
            let pos: Option<[u8; 16]> = row.get(0)?;
            Ok(pos.map(Uuid::from_bytes))
        })?;
        for row in rows {
            match row? {
                Some(id) => {
                    saved_decision_ids.insert(id);
                }
                None => {
                    skipped_cube_bookmarks += 1;
                }
            }
        }
    }

    Ok(RetainedStandaloneHost {
        id: match_id,
        filename,
        white,
        black,
        details,
        decisions,
        moves,
        analyses,
        cube_notes,
        saved_decision_ids,
        skipped_cube_bookmarks,
    })
}

fn load_practice_attempts(db: &Connection) -> Result<Vec<StandalonePracticeAttempt>> {
    let mut stmt = db.prepare(
        "SELECT id, day, player, answer, best, equity_loss
         FROM practice_attempts ORDER BY day, rowid",
    )?;
    let rows = stmt.query_map([], |row| {
        let id_bytes: [u8; 16] = row.get(0)?;
        Ok((
            Uuid::from_bytes(id_bytes),
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)? != 0,
            row.get::<_, f64>(5)?,
        ))
    })?;
    let mut attempts = Vec::new();
    for row in rows {
        let (id, day_raw, player, answer, best, equity_loss) = row?;
        let day = NaiveDate::parse_from_str(&day_raw, "%Y-%m-%d")
            .with_context(|| format!("Invalid practice attempt date {day_raw}"))?;
        ensure!(
            equity_loss.is_finite() && equity_loss >= 0.0,
            "Invalid practice attempt equity loss"
        );
        attempts.push(StandalonePracticeAttempt {
            id,
            day,
            player,
            answer,
            best,
            equity_loss,
        });
    }
    Ok(attempts)
}

fn apply_match_details(
    tx: &WriteTx<'_>,
    match_id: Uuid,
    details: &StandaloneDetails,
    newly_imported: bool,
) -> Result<bool> {
    let (cur_display, cur_played, cur_tournament, cur_place): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = tx.query_row(
        "SELECT display_name, played_on, tournament, place FROM matches WHERE id = ?1",
        [Id(match_id)],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;

    let desired_display = truncate_chars(details.display_name.trim(), 240);
    let desired_played = details
        .played_on
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty() && NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok())
        .map(str::to_owned);
    let desired_tournament = details
        .tournament
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| truncate_chars(value, 240));

    // On newly imported matches, apply Standalone's edits directly. On already-existing
    // main matches, only fill fields that are still blank so existing edits are preserved.
    let next_display = if newly_imported || cur_display.is_empty() {
        desired_display
    } else {
        cur_display.clone()
    };
    let next_played = if newly_imported {
        desired_played
    } else {
        cur_played.clone().or(desired_played)
    };
    let next_tournament = if newly_imported {
        desired_tournament
    } else {
        cur_tournament.clone().or(desired_tournament)
    };

    if next_display == cur_display && next_played == cur_played && next_tournament == cur_tournament
    {
        return Ok(false);
    }

    let next_platform = derived::player_platform(cur_place.as_deref(), next_tournament.as_deref());
    tx.execute(
        "UPDATE matches
         SET display_name = ?2,
             played_on = ?3,
             tournament = ?4,
             player_source_platform = ?5,
             metadata_version = metadata_version + 1
         WHERE id = ?1",
        params![
            Id(match_id),
            next_display,
            next_played,
            next_tournament,
            next_platform,
        ],
    )?;
    if next_played != cur_played {
        derived::forget_decision_index_match(tx, match_id)?;
    }
    if next_tournament != cur_tournament {
        derived::catalog_match_players(tx, match_id)?;
    }
    Ok(true)
}

fn apply_full_match_annotations_and_bookmarks(
    tx: &WriteTx<'_>,
    match_id: Uuid,
    checker_notes: &[((i32, i32), String)],
    cube_notes: &[((i32, i32), String)],
    saved_checkers: &[(i32, i32)],
    delta: &mut StandaloneImportReport,
) -> Result<()> {
    let now = Micros(tx.now());

    // Checker notes: look up main position_uuid by (match_uuid, game_no, ply).
    for ((game_no, ply), comment) in checker_notes {
        let Some(Id(position_id)) = tx
            .query_row(
                "SELECT id FROM positions WHERE match_uuid = ?1 AND game_no = ?2 AND ply = ?3",
                params![Id(match_id), game_no, ply],
                |row| row.get::<_, Id>(0),
            )
            .optional()?
        else {
            continue;
        };
        if insert_annotation_if_absent(tx, Some(position_id), None, comment, now)? {
            delta.notes_imported += 1;
        } else {
            delta.notes_skipped += 1;
        }
    }

    // Cube notes: look up main move_uuid by (match_uuid, game_no, move_no).
    for ((game_no, move_no), comment) in cube_notes {
        let Some(Id(move_id)) = tx
            .query_row(
                "SELECT id FROM match_moves
                 WHERE match_uuid = ?1 AND game_no = ?2 AND move_no = ?3 AND kind = 'cube'",
                params![Id(match_id), game_no, move_no],
                |row| row.get::<_, Id>(0),
            )
            .optional()?
        else {
            continue;
        };
        if insert_annotation_if_absent(tx, None, Some(move_id), comment, now)? {
            delta.notes_imported += 1;
        } else {
            delta.notes_skipped += 1;
        }
    }

    // Saved checker positions.
    for (game_no, ply) in saved_checkers {
        let Some(Id(position_id)) = tx
            .query_row(
                "SELECT id FROM positions WHERE match_uuid = ?1 AND game_no = ?2 AND ply = ?3",
                params![Id(match_id), game_no, ply],
                |row| row.get::<_, Id>(0),
            )
            .optional()?
        else {
            continue;
        };
        if insert_saved_position_if_absent(tx, position_id, now)? {
            delta.saved_positions_imported += 1;
        } else {
            delta.saved_positions_skipped += 1;
        }
    }

    Ok(())
}

fn import_retained_host(
    tx: &WriteTx<'_>,
    host: RetainedStandaloneHost,
) -> Result<StandaloneImportReport> {
    let mut delta = StandaloneImportReport::default();
    let host_sha = format!("standalone:{}", host.id);
    let existing: Option<Uuid> = tx
        .query_row(
            "SELECT id FROM matches WHERE database_id = ?1 AND sha256 = ?2",
            params![Id(COLLECTION_DATABASE_ID), host_sha],
            |row| Ok(row.get::<_, Id>(0)?.0),
        )
        .optional()?;
    if existing.is_some() {
        delta.retained_hosts_skipped += 1;
        return Ok(delta);
    }

    let now = Micros(tx.now());
    let host_match_id = Uuid::new_v4();
    let match_no: i64 = tx.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no' RETURNING value",
        [],
        |row| row.get(0),
    )?;

    // Decode match_length and per-game header fields from retained decisions' Match IDs.
    let mut match_length = 0i32;
    let mut games: BTreeMap<i32, (i32, i32, i32, bool, Option<bool>)> = BTreeMap::new();
    for decision in &host.decisions {
        let decoded = MatchId::decode(&decision.position.gnubg_match_id);
        if let Some(ref id) = decoded
            && match_length == 0
        {
            match_length = id.get(Field::LENGTH);
        }
        let entry = games.entry(decision.position.game_no).or_insert_with(|| {
            let (ws, bs, crawford) = match decoded {
                Some(ref id) => (
                    id.get(Field::SCORE_0),
                    id.get(Field::SCORE_1),
                    id.get(Field::CRAWFORD) != 0,
                ),
                None => (0, 0, false),
            };
            (0, ws, bs, crawford, decision.position.cube_enabled)
        });
        entry.0 += 1;
    }
    // Also ensure any game referenced by retained cube moves exists in match_games.
    for mv in &host.moves {
        let decoded = MatchId::decode(&mv.gnubg_match_id);
        if match_length == 0
            && let Some(id) = &decoded
        {
            match_length = id.get(Field::LENGTH);
        }
        games.entry(mv.game_no).or_insert_with(|| {
            let (ws, bs, crawford) = match decoded {
                Some(ref id) => (
                    id.get(Field::SCORE_0),
                    id.get(Field::SCORE_1),
                    id.get(Field::CRAWFORD) != 0,
                ),
                None => (0, 0, false),
            };
            (0, ws, bs, crawford, None)
        });
    }

    let display_name = host
        .details
        .as_ref()
        .map(|d| truncate_chars(d.display_name.trim(), 240))
        .unwrap_or_default();
    let played_on = host
        .details
        .as_ref()
        .and_then(|d| d.played_on.as_deref())
        .map(str::trim)
        .filter(|v| !v.is_empty() && NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok())
        .map(str::to_owned);
    let tournament = host
        .details
        .as_ref()
        .and_then(|d| d.tournament.as_deref())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| truncate_chars(v, 240));
    let platform = derived::player_platform(None, tournament.as_deref());

    tx.execute(
        "INSERT INTO matches (
             id, filename, format, sha256, white, black, match_length, position_count,
             original, sgf, created_at, database_id, display_name, played_on, tournament,
             collection_only, source_match_id, source_match_no, source_database_id,
             source_database_name, match_no, player_source_platform
         ) VALUES (
             ?1, ?2, 'xg', ?3, ?4, ?5, ?6, ?7,
             x'', '', ?8, ?9, ?10, ?11, ?12,
             1, ?13, ?14, ?9,
             ?15, ?14, ?16
         )",
        params![
            Id(host_match_id),
            host.filename,
            host_sha,
            host.white,
            host.black,
            match_length.max(0),
            host.decisions.len() as i64,
            now,
            Id(COLLECTION_DATABASE_ID),
            display_name,
            played_on,
            tournament,
            Id(host.id),
            match_no,
            STANDALONE_SOURCE_NAME,
            platform,
        ],
    )?;
    delta.retained_hosts_imported += 1;
    if host.details.is_some() {
        delta.match_details_applied += 1;
    }

    for (game_no, (pos_count, ws, bs, crawford, cube_enabled)) in games {
        tx.execute(
            "INSERT INTO match_games (
                 id, match_uuid, game_no, position_count, white_score, black_score,
                 crawford, cube_enabled
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                Id(Uuid::new_v4()),
                Id(host_match_id),
                game_no,
                pos_count,
                ws.max(0),
                bs.max(0),
                Flag(crawford),
                cube_enabled.map(Flag),
            ],
        )?;
    }

    // Insert retained checker positions and map old Standalone decision UUID -> new main position UUID.
    let mut pos_id_map: HashMap<Uuid, Uuid> = HashMap::with_capacity(host.decisions.len());
    for decision in &host.decisions {
        let new_pos_id = Uuid::new_v4();
        let board = Board::from_points(&decision.position.board).map_err(anyhow::Error::msg)?;
        let die1 = decision.position.dice.first().copied().unwrap_or(0);
        let die2 = decision.position.dice.get(1).copied().unwrap_or(0);
        tx.execute(
            "INSERT INTO positions (
                 id, match_uuid, ordinal, game_no, ply, player, die1, die2, board,
                 position_id, gnubg_match_id, notation
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                Id(new_pos_id),
                Id(host_match_id),
                decision.ordinal,
                decision.position.game_no,
                decision.position.ply,
                decision.position.player,
                die1,
                die2,
                board,
                decision.position.position_id,
                decision.position.gnubg_match_id,
                decision.position.notation,
            ],
        )?;
        pos_id_map.insert(decision.id, new_pos_id);

        if !decision.comment.is_empty()
            && insert_annotation_if_absent(tx, Some(new_pos_id), None, &decision.comment, now)?
        {
            delta.notes_imported += 1;
        }
    }

    // Insert retained match_moves and keep (game_no, move_no) -> new move UUID for cube notes.
    let mut move_id_map: HashMap<(i32, i32), Uuid> = HashMap::with_capacity(host.moves.len());
    for mv in &host.moves {
        let new_move_id = Uuid::new_v4();
        let mapped_pos = mv
            .position_uuid
            .and_then(|old_id| pos_id_map.get(&old_id).copied());
        let board = Board::from_points(&mv.board).map_err(anyhow::Error::msg)?;
        let die1 = mv.dice.first().copied().unwrap_or(0);
        let die2 = mv.dice.get(1).copied().unwrap_or(0);
        tx.execute(
            "INSERT INTO match_moves (
                 id, match_uuid, game_no, move_no, kind, player, notation,
                 position_uuid, board, die1, die2, position_id, gnubg_match_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                Id(new_move_id),
                Id(host_match_id),
                mv.game_no,
                mv.move_no,
                mv.kind,
                mv.player,
                mv.notation,
                mapped_pos.map(Id),
                board,
                die1,
                die2,
                mv.position_id,
                mv.gnubg_match_id,
            ],
        )?;
        move_id_map.insert((mv.game_no, mv.move_no), new_move_id);
    }

    for ((game_no, move_no), comment) in &host.cube_notes {
        if let Some(&new_move_id) = move_id_map.get(&(*game_no, *move_no))
            && insert_annotation_if_absent(tx, None, Some(new_move_id), comment, now)?
        {
            delta.notes_imported += 1;
        }
    }

    // Insert retained imported_analyses and mark revision.
    let mut inserted_analyses = 0usize;
    for analysis in &host.analyses {
        let mapped_pos = analysis
            .position_uuid
            .and_then(|old_id| pos_id_map.get(&old_id).copied());
        tx.execute(
            "INSERT INTO imported_analyses (
                 id, match_uuid, position_uuid, source_ordinal, game_no,
                 source_move_no, kind, data
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                Id(Uuid::new_v4()),
                Id(host_match_id),
                mapped_pos.map(Id),
                analysis.source_ordinal,
                analysis.game_no,
                analysis.source_move_no,
                analysis.kind,
                analysis.data,
            ],
        )?;
        inserted_analyses += 1;
    }
    if inserted_analyses > 0 {
        derived::mark_imported_analysis_rows(tx, &[host_match_id])?;
    }

    // Bookmark every retained checker position (all decisions in a retained host
    // came from saved_positions, or specifically those in saved_decision_ids).
    for decision in &host.decisions {
        if (host.saved_decision_ids.is_empty() || host.saved_decision_ids.contains(&decision.id))
            && let Some(&new_pos_id) = pos_id_map.get(&decision.id)
        {
            if insert_saved_position_if_absent(tx, new_pos_id, now)? {
                delta.saved_positions_imported += 1;
            } else {
                delta.saved_positions_skipped += 1;
            }
        }
    }

    Ok(delta)
}

fn insert_annotation_if_absent(
    tx: &WriteTx<'_>,
    position_uuid: Option<Uuid>,
    move_uuid: Option<Uuid>,
    raw_comment: &str,
    now: Micros,
) -> Result<bool> {
    let comment = truncate_chars(raw_comment, 20_000);
    if comment.is_empty() {
        return Ok(false);
    }
    let tags = Json(&Vec::<String>::new());
    let sql = format!(
        "INSERT INTO annotations (
             id, match_uuid, position_uuid, game_uuid, move_uuid,
             tags, comment, version, updated_at, search_text
         ) VALUES (?1, NULL, ?2, NULL, ?3, ?4, ?5, 1, ?6, {})
         ON CONFLICT (target_kind, target_id) DO NOTHING",
        derived::annotation_search_text("?5", "?4")
    );
    let inserted = tx.execute(
        &sql,
        params![
            Id(Uuid::new_v4()),
            position_uuid.map(Id),
            move_uuid.map(Id),
            tags,
            comment,
            now,
        ],
    )?;
    Ok(inserted > 0)
}

fn insert_saved_position_if_absent(
    tx: &WriteTx<'_>,
    position_id: Uuid,
    now: Micros,
) -> Result<bool> {
    let inserted = tx.execute(
        "INSERT INTO saved_positions (position_uuid, saved_at) VALUES (?1, ?2)
         ON CONFLICT (position_uuid) DO NOTHING",
        params![Id(position_id), now],
    )?;
    if inserted > 0 {
        crate::position_game_plans::sqlite::refresh(tx, Some(position_id))?;
        crate::imported_analysis::projections::sqlite::refresh(tx, Some(position_id))?;
        Ok(true)
    } else {
        Ok(false)
    }
}

fn import_practice_attempts(
    tx: &WriteTx<'_>,
    attempts: &[StandalonePracticeAttempt],
) -> Result<(u64, u64)> {
    let mut imported = 0u64;
    let mut skipped = 0u64;
    let mut stmt = tx.prepare_cached(
        "INSERT INTO mistake_practice_attempts (
             id, attempted_at, player, game_plan, mistake_kind, verdict, equity_loss
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO NOTHING",
    )?;
    for attempt in attempts {
        let noon = NaiveTime::from_hms_opt(12, 0, 0).ok_or_else(|| anyhow!("Invalid noon time"))?;
        let attempted_at =
            DateTime::<Utc>::from_naive_utc_and_offset(NaiveDateTime::new(attempt.day, noon), Utc);
        let mistake_kind = if is_cube_answer(&attempt.answer) {
            "unclassified_cube"
        } else {
            "checker"
        };
        let verdict = if attempt.answer == crate::practice::evaluation::FORCED_PASS_ANSWER {
            "forced"
        } else if attempt.best {
            "best"
        } else if attempt.equity_loss < crate::configuration::ErrorThresholds::default().error {
            "playable"
        } else {
            "error"
        };
        let rows = stmt.execute(params![
            Id(attempt.id),
            Micros(attempted_at),
            attempt.player,
            "Standalone",
            mistake_kind,
            verdict,
            attempt.equity_loss,
        ])?;
        if rows > 0 {
            imported += 1;
        } else {
            skipped += 1;
        }
    }
    Ok((imported, skipped))
}

fn is_cube_answer(answer: &str) -> bool {
    matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "double" | "no double" | "no_double" | "roll" | "take" | "drop" | "pass" | "beaver"
    )
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

fn merge_report(total: &mut StandaloneImportReport, delta: &StandaloneImportReport) {
    total.matches_imported += delta.matches_imported;
    total.matches_skipped += delta.matches_skipped;
    total.retained_hosts_imported += delta.retained_hosts_imported;
    total.retained_hosts_skipped += delta.retained_hosts_skipped;
    total.match_details_applied += delta.match_details_applied;
    total.notes_imported += delta.notes_imported;
    total.notes_skipped += delta.notes_skipped;
    total.saved_positions_imported += delta.saved_positions_imported;
    total.saved_positions_skipped += delta.saved_positions_skipped;
    total.skipped_cube_bookmarks += delta.skipped_cube_bookmarks;
    total.practice_attempts_imported += delta.practice_attempts_imported;
    total.practice_attempts_skipped += delta.practice_attempts_skipped;
}
