//! Portable, data-only backups of the application's PostgreSQL tables.
#[cfg(any(test, feature = "postgres-reference"))]
mod archive;
#[cfg(any(test, feature = "postgres-reference"))]
mod restore;

#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ApiResult;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
use crate::api::{ApiError, AppState};
use crate::domain_error::DomainError;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Query};
#[cfg(any(test, feature = "postgres-reference"))]
use anyhow::Context;
use anyhow::Result;
use axum::http::StatusCode;
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderMap, header},
    response::IntoResponse,
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
#[cfg(any(test, feature = "postgres-reference"))]
use serde::Deserialize;
use serde::Serialize;
#[cfg(any(test, feature = "postgres-reference"))]
use sha2::Digest;
#[cfg(any(test, feature = "postgres-reference"))]
use sha2::Sha256;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{PgConnection, PgPool};
use std::{
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{OwnedRwLockReadGuard, RwLock, Semaphore, watch};
#[cfg(any(test, feature = "postgres-reference"))]
use tokio::{fs::File, sync::OwnedSemaphorePermit};
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{
    IntoParams, OpenApi, PartialSchema, ToSchema,
    openapi::{KnownFormat, Object, RefOr, Schema, SchemaFormat, Type},
};

#[cfg(any(test, feature = "postgres-reference"))]
const MEDIA_TYPE: &str = "application/vnd.neondojo.backup";
#[cfg(any(test, feature = "postgres-reference"))]
const MAX_ARCHIVE_BYTES: u64 = 16 * 1024 * 1024 * 1024;
#[cfg(any(test, feature = "postgres-reference"))]
const MAX_DATA_BYTES: u64 = 64 * 1024 * 1024 * 1024;

/// UTC export timestamp in a standard SQLite or PostgreSQL backup filename.
pub fn parse_backup_filename_timestamp(filename: &str) -> Option<DateTime<Utc>> {
    let basename = filename.strip_prefix("neondojo-")?;
    let rest = basename
        .strip_suffix(".neondojo-sqlite")
        .or_else(|| basename.strip_suffix(".neondojo-backup"))?;
    let (date_part, time_part) = rest.rsplit_once('-')?;
    if date_part.len() != 10
        || time_part.len() != 6
        || !time_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let date = NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()?;
    let h: u32 = time_part[0..2].parse().ok()?;
    let m: u32 = time_part[2..4].parse().ok()?;
    let s: u32 = time_part[4..6].parse().ok()?;
    let time = NaiveTime::from_hms_opt(h, m, s)?;
    Some(DateTime::from_naive_utc_and_offset(
        NaiveDateTime::new(date, time),
        Utc,
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Derived read models and temporary progress. A restore clears them with the
/// data they describe; they are never written to an archive.
const DERIVED_TABLES: &[&str] = &[
    "decision_index",
    "decision_index_matches",
    "native_analysis_revisions",
    "imported_analysis_revisions",
    "review_hits",
    "review_hit_sets",
    "engine_match_progress",
];

// Parent tables precede their children so foreign keys remain enforced. Host
// installations and the benchmark machine identity belong to the destination.
#[cfg(any(test, feature = "postgres-reference"))]
const TABLES: &[&str] = &[
    "app_settings",
    "opening_book_settings",
    "configuration_profiles",
    "configuration_state",
    "databases",
    "player_profiles",
    "player_aliases",
    "virtual_player_profiles",
    "virtual_player_members",
    "matches",
    "analysis_selections",
    "match_players",
    "match_games",
    "positions",
    "match_moves",
    "annotations",
    "position_game_plans",
    "saved_positions",
    "position_filters",
    "imported_analyses",
    "imported_analysis_projections",
    "decks",
    "learning_preferences",
    "mistake_practice_attempts",
    "learning_cards",
    "anki_media",
    "anki_card_faces",
    "anki_source_decks",
    "learning_card_game_plans",
    "deck_cards",
    "learning_card_exports",
    "score_practice_profiles",
    "review_sessions",
    "card_reviews",
    "anki_received_reviews",
    "anki_review_exports",
    "anki_auto_sync",
    "anki_sync_history",
    "card_practice_rounds",
    "card_practice_items",
    "card_topics",
    "transfer_practice_seen",
    "benchmark_runs",
    "jobs",
    "job_events",
    "match_analysis_games",
    "move_analyses",
    "match_analysis_timing",
    "play_sessions",
    "study_report_snapshots",
    "match_assessments",
    "similar_practice_summaries",
    "engine_match_runs",
    "engine_match_results",
    "engine_match_game_checkpoints",
];

/// How long a restore waits for background work it cannot stop (see
/// [`BackgroundWork`]) to finish before it answers that the database is busy.
/// It only covers work between two short polls; no API request waits for it.
const RESTORE_PREFLIGHT: Duration = Duration::from_secs(2);
/// How long a restore waits for running requests and the analysis jobs it
/// stopped to release the database. New API requests get `503` meanwhile.
const RESTORE_DRAIN: Duration = Duration::from_secs(30);

/// Long-running background work that holds database access and that a restore
/// does not stop. A restore refuses to start while any of it runs, instead of
/// blocking every API request until it finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackgroundWork {
    Benchmark,
    EngineDuel,
    AiAssessment,
    AnkiSync,
    #[cfg(any(test, feature = "postgres-reference"))]
    BrowseIndexes,
}

impl BackgroundWork {
    fn label(self) -> &'static str {
        match self {
            Self::Benchmark => "benchmark",
            Self::EngineDuel => "engine duel",
            Self::AiAssessment => "AI assessment",
            Self::AnkiSync => "Anki sync",
            #[cfg(any(test, feature = "postgres-reference"))]
            Self::BrowseIndexes => "browse index maintenance",
        }
    }
}

pub(crate) struct Access {
    /// Shared so background tasks can hold an owned read guard while they run.
    pub(crate) requests: Arc<RwLock<()>>,
    transfer: Arc<Semaphore>,
    background: Arc<Background>,
    /// Monotonic counter incremented when a restore starts draining/replacing
    /// so long-lived streams (such as job-event SSE/facade streams) exit promptly.
    restore_started: watch::Sender<u64>,
    preflight: Duration,
    drain: Duration,
}

/// Admission of background work and analysis jobs. The same mutex closes it
/// for a restore and registers new holders, so no holder starts unseen.
#[derive(Default)]
struct Background {
    state: std::sync::Mutex<BackgroundState>,
    released: tokio::sync::Notify,
}

#[derive(Default)]
struct BackgroundState {
    restoring: bool,
    active: Vec<BackgroundWork>,
}

impl Background {
    fn lock(&self) -> std::sync::MutexGuard<'_, BackgroundState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Database access of one piece of [`BackgroundWork`] while it runs.
pub(crate) struct BackgroundAccess {
    _access: OwnedRwLockReadGuard<()>,
    work: BackgroundWork,
    background: Arc<Background>,
}

impl Drop for BackgroundAccess {
    fn drop(&mut self) {
        let mut state = self.background.lock();
        if let Some(index) = state.active.iter().position(|&work| work == self.work) {
            state.active.swap_remove(index);
        }
        drop(state);
        self.background.released.notify_waiters();
    }
}

/// Keeps new background work and analysis jobs out until a restore finishes
/// or fails.
struct RestoreAdmission(Arc<Background>);

impl Drop for RestoreAdmission {
    fn drop(&mut self) {
        self.0.lock().restoring = false;
    }
}

impl Default for Access {
    fn default() -> Self {
        Self::with_waits(RESTORE_PREFLIGHT, RESTORE_DRAIN)
    }
}

impl Access {
    pub(crate) fn with_waits(preflight: Duration, drain: Duration) -> Self {
        let (restore_started, _) = watch::channel(0u64);
        Self {
            requests: Arc::new(RwLock::new(())),
            transfer: Arc::new(Semaphore::new(1)),
            background: Arc::default(),
            restore_started,
            preflight,
            drain,
        }
    }

    /// Subscribes to restore-start notifications. Receivers observe a change as
    /// soon as a database restore begins draining and replacing tables.
    pub(crate) fn subscribe_restore(&self) -> watch::Receiver<u64> {
        self.restore_started.subscribe()
    }

    /// Signals open long-lived streams (e.g. `watch_job_events`) to terminate
    /// before the restore takes exclusive database locks.
    pub(crate) fn notify_restore_started(&self) {
        self.restore_started
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }

    /// Database access for background work, or `None` while the database is
    /// being restored or prepared for a restore.
    pub(crate) fn try_background(&self, work: BackgroundWork) -> Option<BackgroundAccess> {
        let mut state = self.background.lock();
        if state.restoring {
            return None;
        }
        let access = self.requests.clone().try_read_owned().ok()?;
        state.active.push(work);
        Some(BackgroundAccess {
            _access: access,
            work,
            background: self.background.clone(),
        })
    }

    /// Database access for an analysis job, which a restore stops, or `None`
    /// while the database is being restored or prepared for a restore.
    pub(crate) fn try_job(&self) -> Option<OwnedRwLockReadGuard<()>> {
        let state = self.background.lock();
        if state.restoring {
            return None;
        }
        self.requests.clone().try_read_owned().ok()
    }

    /// Close admission for a restore once no background work runs. Work that
    /// is still running after the preflight wait is returned as the blocker.
    async fn close_for_restore(&self) -> Result<RestoreAdmission, Vec<BackgroundWork>> {
        self.background.lock().restoring = true;
        let admission = RestoreAdmission(self.background.clone());
        let deadline = tokio::time::Instant::now() + self.preflight;
        loop {
            let released = self.background.released.notified();
            let mut released = std::pin::pin!(released);
            released.as_mut().enable();
            let active = self.background.lock().active.clone();
            if active.is_empty() {
                return Ok(admission);
            }
            if tokio::time::timeout_at(deadline, released).await.is_err() {
                let mut blockers = self.background.lock().active.clone();
                if blockers.is_empty() {
                    return Ok(admission);
                }
                blockers.sort_by_key(|work| work.label());
                blockers.dedup();
                return Err(blockers);
            }
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    schema: String,
    sequences: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created_at: Option<DateTime<Utc>>,
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
struct Sequence {
    name: String,
    table_name: String,
    column_name: String,
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn schema(connection: &mut PgConnection) -> Result<String> {
    let migrations: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT version, checksum FROM public._sqlx_migrations WHERE success ORDER BY version",
    )
    .fetch_all(connection)
    .await?;
    let mut digest = Sha256::new();
    for (version, checksum) in migrations {
        digest.update(version.to_be_bytes());
        digest.update(checksum);
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(any(test, feature = "postgres-reference"))]
fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(any(test, feature = "postgres-reference"))]
fn relation(name: &str) -> String {
    format!("public.{}", identifier(name))
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn columns(connection: &mut PgConnection, table: &str) -> Result<String> {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT attname::text FROM pg_attribute
         WHERE attrelid=$1::regclass AND attnum>0 AND NOT attisdropped AND attgenerated=''
         ORDER BY attnum",
    )
    .bind(relation(table))
    .fetch_all(connection)
    .await?;
    anyhow::ensure!(!columns.is_empty(), "Backup table has no columns");
    Ok(columns
        .iter()
        .map(|name| identifier(name))
        .collect::<Vec<_>>()
        .join(","))
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn sequences(connection: &mut PgConnection) -> Result<Vec<Sequence>> {
    Ok(sqlx::query_as(
        "SELECT s.relname::text AS name, t.relname::text AS table_name, a.attname::text AS column_name
         FROM pg_depend d
         JOIN pg_class s ON s.oid=d.objid AND s.relkind='S'
         JOIN pg_class t ON t.oid=d.refobjid
         JOIN pg_namespace n ON n.oid=t.relnamespace AND n.nspname='public' AND n.oid=s.relnamespace
         JOIN pg_attribute a ON a.attrelid=t.oid AND a.attnum=d.refobjsubid
         WHERE d.classid='pg_class'::regclass AND d.refclassid='pg_class'::regclass
           AND d.deptype IN ('a','i') AND t.relname::text=ANY($1)
         ORDER BY s.relname::text COLLATE \"C\"",
    )
    .bind(TABLES)
    .fetch_all(connection)
    .await?)
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn transfer_settings(connection: &mut PgConnection) -> Result<()> {
    for statement in [
        "SET LOCAL DateStyle TO 'ISO, YMD'",
        "SET LOCAL IntervalStyle TO postgres",
        "SET LOCAL TimeZone TO 'UTC'",
        "SET LOCAL bytea_output TO hex",
        "SET LOCAL extra_float_digits TO 3",
        "SET LOCAL search_path TO pg_catalog, public",
    ] {
        sqlx::query(statement).execute(&mut *connection).await?;
    }
    Ok(())
}

fn busy() -> ApiError {
    ApiError(
        StatusCode::CONFLICT,
        "Database backup or restore is already in progress".into(),
    )
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/database-backup", get(export).post(import))
        .route("/api/database-backup/events", get(restore_events))
        .route("/api/database-backup/check", post(check))
}

// The archive is the raw request/response body.
#[cfg(any(test, feature = "postgres-reference"))]
struct BackupFile;
#[cfg(any(test, feature = "postgres-reference"))]
impl PartialSchema for BackupFile {
    fn schema() -> RefOr<Schema> {
        Object::builder()
            .schema_type(Type::String)
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}
#[cfg(any(test, feature = "postgres-reference"))]
impl ToSchema for BackupFile {}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/database-backup", operation_id="export_database_backup", responses(
    (status=200, body=inline(BackupFile), content_type="application/vnd.neondojo.backup"),
    (status=409, body=ErrorBody), (status=500, body=ErrorBody)
), tag="Database backup")]
async fn export(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let created_at = Utc::now();
    let (file, length) = archive::export(state.reference_pool(), created_at).await?;
    let filename = format!(
        "neondojo-{}.neondojo-backup",
        created_at.format("%Y-%m-%d-%H%M%S")
    );
    let content = tokio_util::io::ReaderStream::with_capacity(file, 128 * 1024);
    let content =
        futures_util::stream::unfold((content, permit), |(mut stream, permit)| async move {
            use futures_util::StreamExt;
            stream.next().await.map(|chunk| (chunk, (stream, permit)))
        });
    Ok((
        [
            (header::CONTENT_TYPE, MEDIA_TYPE.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
            (header::CONTENT_LENGTH, length.to_string()),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        Body::from_stream(content),
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
fn schema_mismatch() -> ApiError {
    ApiError::invalid("Backup schema differs from this NeonDojo installation")
}

#[cfg(any(test, feature = "postgres-reference"))]
fn validate_sequences(manifest: &Manifest, count: usize) -> ApiResult<()> {
    if manifest.sequences.len() != count
        || manifest
            .sequences
            .iter()
            .any(|&value| !(1..i64::MAX).contains(&value))
    {
        return Err(ApiError::invalid(
            "Backup contains data that cannot be restored",
        ));
    }
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn receive_backup(
    state: &AppState,
    headers: &HeaderMap,
    body: Body,
) -> ApiResult<(File, Arc<OwnedSemaphorePermit>)> {
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some(MEDIA_TYPE)
    {
        return Err(ApiError(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Select a NeonDojo backup file".into(),
        ));
    }
    let permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let file = archive::receive(headers, body).await?;
    Ok((file, Arc::new(permit)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BackupCompatibility {
    Compatible,
    IncompatibleSchema,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BackupCheck {
    pub status: BackupCompatibility,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contents: Option<BackupContents>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BackupContents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    pub matches: u64,
    pub saved_positions: u64,
    pub learning_cards: u64,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct BackupTargetCounts {
    pub matches: i64,
    pub saved_positions: i64,
    pub learning_cards: i64,
}

pub(crate) async fn read_target_counts_in(
    state: &AppState,
) -> Result<BackupTargetCounts, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            crate::library::backup::read_target_counts(library).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => read_target_counts(pool).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn read_target_counts(pool: &PgPool) -> Result<BackupTargetCounts, DomainError> {
    // One statement keeps all three counts on the same PostgreSQL snapshot.
    let counts: BackupTargetCounts = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM matches WHERE NOT collection_only) AS matches,
            (SELECT count(*) FROM saved_positions) AS saved_positions,
            (SELECT count(*) FROM learning_cards) AS learning_cards",
    )
    .fetch_one(pool)
    .await
    .context("Counting backup destination contents")?;
    Ok(counts)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/database-backup/target-counts", operation_id="database_backup_target_counts",
    responses((status=200, body=BackupTargetCounts), (status=503, body=ErrorBody),
              (status=500, body=ErrorBody)),
    tag="Database backup"
)]
pub(crate) async fn target_counts(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let counts = read_target_counts_in(&state).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(counts)))
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn open_backup_path(path: &FsPath) -> Result<File, DomainError> {
    let file = File::open(path).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            DomainError::missing()
        } else {
            DomainError::invalid(format!("Cannot open backup file: {error}"))
        }
    })?;
    let metadata = file
        .metadata()
        .await
        .map_err(|error| DomainError::invalid(format!("Cannot read backup file: {error}")))?;
    if !metadata.is_file() {
        return Err(DomainError::invalid("Select a NeonDojo backup file"));
    }
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(DomainError::payload_too_large(
            "Backup exceeds the 16 GiB file limit",
        ));
    }
    Ok(file)
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn check_backup_file(
    state: &AppState,
    file: File,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<BackupCheck, DomainError> {
    let mut connection = state
        .reference_pool()
        .acquire()
        .await
        .context("Accessing backup schema")?;
    let fingerprint = schema(&mut connection).await?;
    let sequence_count = sequences(&mut connection).await?.len();
    drop(connection);
    let checked = archive::check(file, fingerprint, permit).await?;
    let status = if checked.compatible {
        validate_sequences(&checked.manifest, sequence_count)?;
        BackupCompatibility::Compatible
    } else {
        BackupCompatibility::IncompatibleSchema
    };
    Ok(BackupCheck {
        status,
        contents: checked.contents,
    })
}

async fn drain_and_replace<F, Fut>(state: &AppState, replace: F) -> Result<(), DomainError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), DomainError>>,
{
    // Benchmarks, engine duels, AI assessments and Anki syncs are not stopped.
    // Refuse at once while one runs: waiting for the write lock below would
    // turn every API request away with 503 until the work finished.
    let admission = state.backup.close_for_restore().await.map_err(|blockers| {
        let running = blockers
            .iter()
            .map(|work| work.label())
            .collect::<Vec<_>>()
            .join(", ");
        DomainError::conflict(format!(
            "Database is busy; retry the restore when current work finishes ({running} running)"
        ))
    })?;
    // Terminate long-lived job-event streams so they release database activity
    // before exclusive locks or generation replacement take effect.
    state.backup.notify_restore_started();
    // Analysis jobs can hold their read access for hours, and the restore
    // replaces their data anyway: stop them instead of waiting. The drain also
    // stops a job claimed just before admission closed once it registers.
    let drain = state
        .running_jobs
        .drain(crate::jobs::RESTORE_INTERRUPTED_ERROR);
    if drain.interrupted > 0 {
        tracing::info!(
            interrupted = drain.interrupted,
            "Database restore stops running analysis jobs"
        );
    }
    // Drain requests already using the destination and reject new ones until
    // the replacement finishes.
    let maintenance = tokio::time::timeout(state.backup.drain, state.backup.requests.write())
        .await
        .map_err(|_| {
            DomainError::conflict("Database is busy; retry the restore when current work finishes")
        })?;
    replace().await?;
    drop(maintenance);
    drop(admission);
    drop(drain);
    state.notify_database_restored();
    state.wake_browse_full();
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn restore_backup_file(
    state: &AppState,
    file: File,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<(), DomainError> {
    let mut connection = state
        .reference_pool()
        .acquire()
        .await
        .context("Accessing backup schema")?;
    let fingerprint = schema(&mut connection).await?;
    drop(connection);
    let input = archive::prepare(file, fingerprint, permit.clone()).await?;
    drain_and_replace(state, || async {
        restore::replace(state, input).await?;
        Ok(())
    })
    .await
}

pub(crate) async fn export_to_path(
    state: &AppState,
    destination: &FsPath,
) -> Result<PathBuf, DomainError> {
    let _permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::from(busy()))?;
    let created_at = Utc::now();
    match &state.storage {
        crate::api::OwnedStorage::Library(library) => {
            let filename = format!(
                "neondojo-{}.neondojo-sqlite",
                created_at.format("%Y-%m-%d-%H%M%S")
            );
            let target = if tokio::fs::metadata(destination)
                .await
                .is_ok_and(|metadata| metadata.is_dir())
            {
                destination.join(filename)
            } else {
                destination.to_path_buf()
            };
            let library = library.clone();
            let target_for_task = target.clone();
            tokio::task::spawn_blocking(move || {
                crate::library::backup::export_snapshot(&library, &target_for_task)
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(target)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::OwnedStorage::Postgres(pool) => {
            let (file, _length) = archive::export(pool, created_at).await?;
            let filename = format!(
                "neondojo-{}.neondojo-backup",
                created_at.format("%Y-%m-%d-%H%M%S")
            );
            let target = if tokio::fs::metadata(destination)
                .await
                .is_ok_and(|metadata| metadata.is_dir())
            {
                destination.join(filename)
            } else {
                destination.to_path_buf()
            };
            crate::export_file::write(&target, file.into_std().await, "backup file").await?;
            Ok(target)
        }
    }
}

pub(crate) async fn check_path(
    state: &AppState,
    path: &FsPath,
) -> Result<BackupCheck, DomainError> {
    let permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::from(busy()))?;
    match &state.storage {
        crate::api::OwnedStorage::Library(_) => {
            let path = path.to_path_buf();
            let _permit = permit;
            tokio::task::spawn_blocking(move || crate::library::backup::check_snapshot(&path))
                .await
                .map_err(anyhow::Error::from)?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::OwnedStorage::Postgres(_) => {
            let file = open_backup_path(path).await?;
            check_backup_file(state, file, Arc::new(permit)).await
        }
    }
}

pub(crate) async fn restore_path(
    state: &AppState,
    path: &FsPath,
    replace: bool,
) -> Result<(), DomainError> {
    if !replace {
        return Err(DomainError::invalid(
            "Replacing the target database must be confirmed",
        ));
    }
    let permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::from(busy()))?;
    match &state.storage {
        crate::api::OwnedStorage::Library(library) => {
            let mut staged = library
                .stage_restore(path.to_path_buf(), state.engine.binary().to_owned())
                .await?;
            let default_gnubg = state.engine.binary().to_owned();
            let library = library.clone();
            let state = state.clone();
            // Once activation starts, the maintenance guard and staged generation
            // must outlive a caller that stops waiting for its result.
            tokio::spawn(async move {
                let _permit = permit;
                drain_and_replace(&state, || async {
                    library
                        .activate_restore(&mut staged, &default_gnubg)
                        .await
                        .map_err(DomainError::from)
                })
                .await
            })
            .await
            .map_err(anyhow::Error::from)?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::OwnedStorage::Postgres(_) => {
            let file = open_backup_path(path).await?;
            restore_backup_file(state, file, Arc::new(permit)).await
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/database-backup/check", operation_id="check_database_backup",
    request_body(content=inline(BackupFile), content_type="application/vnd.neondojo.backup"),
    responses((status=200, body=BackupCheck), (status=408, body=ErrorBody), (status=409, body=ErrorBody),
              (status=413, body=ErrorBody), (status=415, body=ErrorBody),
              (status=422, body=ErrorBody), (status=500, body=ErrorBody)),
    tag="Database backup"
)]
async fn check(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<Json<BackupCheck>> {
    let (file, permit) = receive_backup(&state, &headers, body).await?;
    Ok(Json(check_backup_file(&state, file, permit).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in=Query))]
struct RestoreQuery {
    /// Explicitly replace the target database's application data.
    replace: bool,
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/database-backup", operation_id="restore_database_backup", params(RestoreQuery),
    request_body(content=inline(BackupFile), content_type="application/vnd.neondojo.backup"),
    responses((status=204), (status=408, body=ErrorBody), (status=409, body=ErrorBody), (status=413, body=ErrorBody),
              (status=415, body=ErrorBody), (status=422, body=ErrorBody), (status=500, body=ErrorBody)),
    tag="Database backup"
)]
async fn import(
    State(state): State<AppState>,
    Query(query): Query<RestoreQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<StatusCode> {
    if !query.replace {
        return Err(ApiError::invalid(
            "Replacing the target database must be confirmed",
        ));
    }
    let (file, permit) = receive_backup(&state, &headers, body).await?;
    restore_backup_file(&state, file, permit).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/database-backup/events", responses((status=200, body=String, content_type="text/event-stream", description="Library refresh hints on connection, reconnection and committed database replacement.")), tag="Database backup")]
async fn restore_events(State(state): State<AppState>) -> impl IntoResponse {
    use axum::response::{
        Sse,
        sse::{Event, KeepAlive},
    };
    let mut restores = state.subscribe_database_restores();
    let stream = async_stream::stream! {
        loop {
            yield Ok::<_, std::convert::Infallible>(Event::default().data("refresh"));
            tokio::select! {
                _ = state.shutdown.cancelled() => break,
                changed = restores.changed() => if changed.is_err() { break },
            }
        }
    };
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(paths(export, check, import, target_counts, restore_events))]
pub(crate) struct BackupDoc;

#[cfg(test)]
mod tests {
    use super::TABLES;

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn restore_refuses_at_once_while_unstoppable_work_runs(pool: sqlx::PgPool) {
        use super::BackgroundWork;
        use crate::api::AppState;
        use axum::{
            body::{Body, to_bytes},
            http::{Request, StatusCode, header},
        };
        use std::time::{Duration, Instant};
        use tower::ServiceExt;
        let state = AppState::new(pool, crate::engine::Engine::new("/unused".into()))
            .with_restore_waits(Duration::from_millis(300), Duration::from_secs(60));
        let app = crate::api::router(state.clone());
        let archive = app
            .clone()
            .oneshot(
                Request::get("/api/database-backup")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(archive.status(), StatusCode::OK);
        let archive = to_bytes(archive.into_body(), 16 * 1024 * 1024)
            .await
            .unwrap();
        let restore = |archive: axum::body::Bytes| {
            app.clone().oneshot(
                Request::post("/api/database-backup?replace=true")
                    .header(header::CONTENT_TYPE, "application/vnd.neondojo.backup")
                    .body(Body::from(archive))
                    .unwrap(),
            )
        };
        let duel = state
            .backup
            .try_background(BackgroundWork::EngineDuel)
            .expect("database access");
        // A polling worker that releases its access during the preflight wait
        // does not block the restore's decision.
        let poll = state
            .backup
            .try_background(BackgroundWork::AiAssessment)
            .expect("database access");
        let started = Instant::now();
        let pending = tokio::spawn(restore(archive.clone()));
        tokio::time::timeout(Duration::from_secs(5), async {
            while !state.backup.background.lock().restoring {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the restore must close admission");
        drop(poll);
        // Neither new background work nor analysis jobs start meanwhile, but
        // API requests are still served.
        assert!(
            state
                .backup
                .try_background(BackgroundWork::Benchmark)
                .is_none()
        );
        assert!(state.backup.try_job().is_none());
        let version = app
            .clone()
            .oneshot(Request::get("/api/version").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(version.status(), StatusCode::OK);
        let response = tokio::time::timeout(Duration::from_secs(5), pending)
            .await
            .expect("the restore must not wait for the running duel")
            .unwrap()
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(
            body["error"],
            "Database is busy; retry the restore when current work finishes (engine duel running)"
        );
        // The refused restore reopens admission and leaves the API available.
        let benchmark = state
            .backup
            .try_background(BackgroundWork::Benchmark)
            .expect("admission reopens after the refused restore");
        drop((duel, benchmark));
        let response = restore(archive).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }

    #[test]
    fn every_migrated_table_has_an_explicit_backup_policy() {
        let migrator = sqlx::migrate!("./tests/fixtures/postgres/migrations");
        let table_name =
            regex::Regex::new(r"(?im)^CREATE TABLE (?:public\.)?([a-z_]+)\s*\(").unwrap();
        let actual = migrator
            .iter()
            .flat_map(|migration| table_name.captures_iter(&migration.sql))
            .map(|capture| capture[1].to_owned())
            .collect::<std::collections::BTreeSet<_>>();
        let mut covered = TABLES
            .iter()
            .map(|table| (*table).to_owned())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(covered.len(), TABLES.len());
        // `engine_installations` held the retired Python NeonGammon's host
        // path; it was never archived and migration 0113 drops it.
        covered.extend(["engine_installations".into(), "benchmark_machine".into()]);
        covered.extend(
            super::DERIVED_TABLES
                .iter()
                .map(|table| (*table).to_owned()),
        );
        assert_eq!(actual, covered);
    }

    #[tokio::test]
    async fn restore_signal_wakes_open_subscribers_and_stays_reusable() {
        let access = super::Access::default();
        let mut rx = access.subscribe_restore();
        assert!(!rx.has_changed().unwrap());

        access.notify_restore_started();
        assert!(rx.has_changed().unwrap());
        rx.changed().await.unwrap();
        assert_eq!(*rx.borrow(), 1);

        // Subscribers created after a restore do not see prior notifications as pending.
        let later = access.subscribe_restore();
        assert!(!later.has_changed().unwrap());
    }
}
