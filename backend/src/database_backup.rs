//! Portable, data-only backups of the application's PostgreSQL tables.
mod archive;
mod restore;

use crate::api::{ApiError, ApiResult, AppState, ErrorBody};
use crate::domain_error::DomainError;
use crate::json_errors::{Json, Query};
use anyhow::{Context, Result};
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};
use std::{
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    fs::File,
    sync::{OwnedRwLockReadGuard, OwnedSemaphorePermit, RwLock, Semaphore, watch},
};
use utoipa::{
    IntoParams, OpenApi, PartialSchema, ToSchema,
    openapi::{KnownFormat, Object, RefOr, Schema, SchemaFormat, Type},
};

const MEDIA_TYPE: &str = "application/vnd.neondojo.backup";
const MAX_ARCHIVE_BYTES: u64 = 16 * 1024 * 1024 * 1024;
const MAX_DATA_BYTES: u64 = 64 * 1024 * 1024 * 1024;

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
// These migrations leave the backed-up table layout and format compatible
// with earlier archives. They only affect derived data, notifications,
// indexes, views, triggers, how long job progress events are kept (0094) or
// legacy catalog labels (0097).
const ARCHIVE_COMPATIBLE_MIGRATIONS: &[i64] = &[89, 90, 91, 92, 93, 94, 96, 97, 98, 101, 102, 105];

// Parent tables precede their children so foreign keys remain enforced. Host
// installations and the benchmark machine identity belong to the destination.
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

// Explicit table list for archives written before migration 0099 added
// `engine_match_game_checkpoints`, independent of future table additions.
const TABLES_BEFORE_DUEL_GAME_CHECKPOINTS: &[&str] = &[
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
    BrowseIndexes,
}

impl BackgroundWork {
    fn label(self) -> &'static str {
        match self {
            Self::Benchmark => "benchmark",
            Self::EngineDuel => "engine duel",
            Self::AiAssessment => "AI assessment",
            Self::AnkiSync => "Anki sync",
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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    schema: String,
    sequences: Vec<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct Sequence {
    name: String,
    table_name: String,
    column_name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArchiveLayout {
    Current,
    AssessmentPreview,
    BeforeAssessmentProviders,
    BeforeRolloutRules,
    BeforeGamesCataloged,
    BeforeDuelGameCheckpoints,
    BeforeGameCubeRules,
}

impl ArchiveLayout {
    fn tables(self) -> &'static [&'static str] {
        match self {
            Self::Current
            | Self::AssessmentPreview
            | Self::BeforeAssessmentProviders
            | Self::BeforeRolloutRules
            | Self::BeforeGamesCataloged => TABLES,
            Self::BeforeDuelGameCheckpoints | Self::BeforeGameCubeRules => {
                TABLES_BEFORE_DUEL_GAME_CHECKPOINTS
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ArchiveSchema {
    current: String,
    current_layout: ArchiveLayout,
    assessment_preview: Option<String>,
    before_assessment_providers: Option<String>,
    before_rollout_rules: Option<String>,
    before_games_cataloged: Option<String>,
    before_rollouts: Option<String>,
    before_duel_game_checkpoints: Option<String>,
    before_game_cube_rules: Option<String>,
}

impl ArchiveSchema {
    fn layout(&self, fingerprint: &str) -> Option<ArchiveLayout> {
        if fingerprint == self.current {
            Some(self.current_layout)
        } else if self.assessment_preview.as_deref() == Some(fingerprint) {
            Some(ArchiveLayout::AssessmentPreview)
        } else if self.before_assessment_providers.as_deref() == Some(fingerprint) {
            Some(ArchiveLayout::BeforeAssessmentProviders)
        } else if self.before_rollout_rules.as_deref() == Some(fingerprint) {
            Some(ArchiveLayout::BeforeRolloutRules)
        } else if self.before_games_cataloged.as_deref() == Some(fingerprint)
            || self.before_rollouts.as_deref() == Some(fingerprint)
        {
            // Migration 0100 kept the pre-0103 COPY layout. Older applications
            // cannot accept the new rollout job kind.
            Some(ArchiveLayout::BeforeGamesCataloged)
        } else if self.before_duel_game_checkpoints.as_deref() == Some(fingerprint) {
            Some(ArchiveLayout::BeforeDuelGameCheckpoints)
        } else if self.before_game_cube_rules.as_deref() == Some(fingerprint) {
            Some(ArchiveLayout::BeforeGameCubeRules)
        } else {
            None
        }
    }
}

async fn schema(connection: &mut PgConnection) -> Result<ArchiveSchema> {
    let migrations: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT version, checksum FROM public._sqlx_migrations WHERE success ORDER BY version",
    )
    .fetch_all(connection)
    .await?;
    let mut digest = Sha256::new();
    let mut current_layout = ArchiveLayout::BeforeGameCubeRules;
    let provider = crate::schema_migrations::MIGRATOR
        .iter()
        .find(|m| m.version == 106);
    let mut assessment_preview = None;
    let mut before_assessment_providers = None;
    let mut before_rollout_rules = None;
    let mut before_games_cataloged = None;
    let mut before_rollouts = None;
    let mut before_game_cube_rules = None;
    let mut before_duel_game_checkpoints = None;
    for (version, checksum) in crate::schema_migrations::expanded_history(migrations) {
        if version == 101 && provider.is_some_and(|m| m.checksum.as_ref() == checksum) {
            digest.update(version.to_be_bytes());
            digest.update(checksum);
            current_layout = ArchiveLayout::AssessmentPreview;
            continue;
        }
        if ARCHIVE_COMPATIBLE_MIGRATIONS.contains(&version) {
            continue;
        }
        // Retain old formats only across explicitly supported migrations.
        let known = crate::schema_migrations::MIGRATOR
            .iter()
            .any(|m| m.version == version && m.checksum.as_ref() == checksum);
        match (version, known) {
            (95, true) => {
                before_game_cube_rules = Some(format!("{:x}", digest.clone().finalize()));
                current_layout = ArchiveLayout::BeforeDuelGameCheckpoints;
            }
            (99, true) => {
                before_duel_game_checkpoints = Some(format!("{:x}", digest.clone().finalize()));
                current_layout = ArchiveLayout::BeforeGamesCataloged;
            }
            (100, true) => {
                before_rollouts = Some(format!("{:x}", digest.clone().finalize()));
            }
            (103, true) => {
                // The preview branched after 0100 with only the provider column.
                if let Some(provider) = provider {
                    let mut preview = digest.clone();
                    preview.update(101_i64.to_be_bytes());
                    preview.update(&provider.checksum);
                    assessment_preview = Some(format!("{:x}", preview.finalize()));
                }
                before_games_cataloged = Some(format!("{:x}", digest.clone().finalize()));
                current_layout = ArchiveLayout::BeforeRolloutRules;
            }
            (104, true) => {
                before_rollout_rules = Some(format!("{:x}", digest.clone().finalize()));
                current_layout = ArchiveLayout::BeforeAssessmentProviders;
            }
            (106, true) => {
                before_assessment_providers = Some(format!("{:x}", digest.clone().finalize()));
                current_layout = ArchiveLayout::Current;
            }
            _ => {
                assessment_preview = None;
                before_assessment_providers = None;
                before_rollout_rules = None;
                before_games_cataloged = None;
                before_rollouts = None;
                before_game_cube_rules = None;
                before_duel_game_checkpoints = None;
            }
        }
        digest.update(version.to_be_bytes());
        digest.update(checksum);
    }
    Ok(ArchiveSchema {
        current: format!("{:x}", digest.finalize()),
        current_layout,
        assessment_preview: assessment_preview.filter(|_| before_assessment_providers.is_some()),
        before_assessment_providers,
        before_rollout_rules,
        before_games_cataloged,
        before_rollouts,
        before_duel_game_checkpoints,
        before_game_cube_rules,
    })
}

fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn relation(name: &str) -> String {
    format!("public.{}", identifier(name))
}

async fn columns(
    connection: &mut PgConnection,
    table: &str,
    layout: ArchiveLayout,
) -> Result<String> {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT attname::text FROM pg_attribute
         WHERE attrelid=$1::regclass AND attnum>0 AND NOT attisdropped AND attgenerated=''
         ORDER BY attnum",
    )
    .bind(relation(table))
    .fetch_all(connection)
    .await?;
    anyhow::ensure!(!columns.is_empty(), "Backup table has no columns");
    let omit_cube_enabled = layout == ArchiveLayout::BeforeGameCubeRules && table == "match_games";
    let omit_games_cataloged = table == "matches"
        && matches!(
            layout,
            ArchiveLayout::AssessmentPreview
                | ArchiveLayout::BeforeGamesCataloged
                | ArchiveLayout::BeforeDuelGameCheckpoints
                | ArchiveLayout::BeforeGameCubeRules
        );
    let omit_rollout_rules = table == "matches"
        && !matches!(
            layout,
            ArchiveLayout::Current | ArchiveLayout::BeforeAssessmentProviders
        );
    Ok(columns
        .iter()
        .filter(|name| {
            let name = name.as_str();
            !(omit_cube_enabled && name == "cube_enabled")
                && !(omit_games_cataloged && name == "games_cataloged")
                && !(omit_rollout_rules && matches!(name, "beaver_enabled" | "max_cube_value"))
                && !(table == "match_assessments"
                    && !matches!(
                        layout,
                        ArchiveLayout::Current | ArchiveLayout::AssessmentPreview
                    )
                    && name == "provider_base_url")
        })
        .map(|name| identifier(name))
        .collect::<Vec<_>>()
        .join(","))
}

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

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/database-backup", get(export).post(import))
        .route("/api/database-backup/events", get(restore_events))
        .route("/api/database-backup/check", post(check))
}

// The archive is the raw request/response body.
struct BackupFile;
impl PartialSchema for BackupFile {
    fn schema() -> RefOr<Schema> {
        Object::builder()
            .schema_type(Type::String)
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}
impl ToSchema for BackupFile {}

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
    let (file, length) = archive::export(&state.pool, created_at).await?;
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

fn schema_mismatch() -> ApiError {
    ApiError::invalid("Backup schema differs from this NeonDojo installation")
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum BackupCompatibility {
    Compatible,
    IncompatibleSchema,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BackupCheck {
    pub status: BackupCompatibility,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contents: Option<BackupContents>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BackupContents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    pub matches: u64,
    pub saved_positions: u64,
    pub learning_cards: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema, sqlx::FromRow)]
pub struct BackupTargetCounts {
    pub matches: i64,
    pub saved_positions: i64,
    pub learning_cards: i64,
}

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

#[utoipa::path(get, path="/api/database-backup/target-counts", operation_id="database_backup_target_counts",
    responses((status=200, body=BackupTargetCounts), (status=503, body=ErrorBody),
              (status=500, body=ErrorBody)),
    tag="Database backup"
)]
pub(crate) async fn target_counts(State(state): State<AppState>) -> ApiResult<impl IntoResponse> {
    let counts = read_target_counts(&state.pool).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(counts)))
}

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

async fn check_backup_file(
    state: &AppState,
    file: File,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<BackupCheck, DomainError> {
    let mut connection = state
        .pool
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

async fn restore_backup_file(
    state: &AppState,
    file: File,
    permit: Arc<OwnedSemaphorePermit>,
) -> Result<(), DomainError> {
    let mut connection = state
        .pool
        .acquire()
        .await
        .context("Accessing backup schema")?;
    let fingerprint = schema(&mut connection).await?;
    drop(connection);
    let input = archive::prepare(file, fingerprint, permit.clone()).await?;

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
    // before exclusive table locks are taken.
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
    // the transaction finishes. The table locks also cover other DB clients.
    let maintenance = tokio::time::timeout(state.backup.drain, state.backup.requests.write())
        .await
        .map_err(|_| {
            DomainError::conflict("Database is busy; retry the restore when current work finishes")
        })?;
    restore::replace(state, input).await?;
    // Release maintenance, admission, and job-drain guards before waking
    // background browse-index maintenance so it can acquire DB access at once.
    drop(maintenance);
    drop(admission);
    drop(drain);
    state.wake_browse_full();
    Ok(())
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
    let (mut file, _length) = archive::export(&state.pool, created_at).await?;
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
    write_backup_file_atomically(&mut file, &target).await?;
    Ok(target)
}

async fn write_backup_file_atomically(
    source: &mut File,
    target: &FsPath,
) -> Result<(), DomainError> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| FsPath::new("."));
    let temp = parent.join(format!(".neondojo-backup-{}.tmp", uuid::Uuid::new_v4()));
    let write_res: std::io::Result<()> = async {
        let mut output = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .await?;
        tokio::io::copy(source, &mut output).await?;
        output.sync_all().await?;
        drop(output);
        tokio::fs::rename(&temp, target).await?;
        Ok(())
    }
    .await;
    if let Err(error) = write_res {
        let _ = tokio::fs::remove_file(&temp).await;
        return Err(DomainError::invalid(format!(
            "Cannot write backup file: {error}"
        )));
    }
    Ok(())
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
    let file = open_backup_path(path).await?;
    check_backup_file(state, file, Arc::new(permit)).await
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
    let file = open_backup_path(path).await?;
    restore_backup_file(state, file, Arc::new(permit)).await
}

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

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
struct RestoreQuery {
    /// Explicitly replace the target database's application data.
    replace: bool,
}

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

#[derive(OpenApi)]
#[openapi(paths(export, check, import, target_counts, restore_events))]
pub(crate) struct BackupDoc;

#[cfg(test)]
mod tests {
    use super::TABLES;

    // Text COPY has no column headers. Include names and types in wire order
    // so that even a swap between two identically typed columns is detectable.
    async fn copy_layout(connection: &mut sqlx::PgConnection) -> Vec<(String, String, String)> {
        sqlx::query_as(
            "SELECT c.relname::text, a.attname::text, format_type(a.atttypid, a.atttypmod)
             FROM pg_class c JOIN pg_attribute a ON a.attrelid=c.oid
             WHERE c.relnamespace='public'::regnamespace AND c.relname::text=ANY($1)
               AND a.attnum>0 AND NOT a.attisdropped AND a.attgenerated=''
             ORDER BY c.relname, a.attnum",
        )
        .bind(TABLES)
        .fetch_all(connection)
        .await
        .unwrap()
    }

    #[sqlx::test(migrations = false)]
    async fn compatible_migrations_preserve_archive_layout_and_fingerprint(pool: sqlx::PgPool) {
        use sqlx::migrate::Migrate;

        let mut db = pool.acquire().await.unwrap();
        db.ensure_migrations_table().await.unwrap();
        let mut checked = 0;
        for migration in crate::schema_migrations::MIGRATOR.iter() {
            if !super::ARCHIVE_COMPATIBLE_MIGRATIONS.contains(&migration.version) {
                db.apply(migration).await.unwrap();
                continue;
            }
            let layout = copy_layout(&mut db).await;
            let sequence_layout = super::sequences(&mut db).await.unwrap();
            let fingerprint = super::schema(&mut db).await.unwrap();
            db.apply(migration).await.unwrap();
            assert_eq!(
                copy_layout(&mut db).await,
                layout,
                "COPY layout changed in migration {}",
                migration.version
            );
            assert_eq!(
                super::sequences(&mut db).await.unwrap(),
                sequence_layout,
                "owned sequences changed in migration {}",
                migration.version
            );
            assert_eq!(
                super::schema(&mut db).await.unwrap(),
                fingerprint,
                "archive fingerprint changed in migration {}",
                migration.version
            );
            checked += 1;
        }
        assert_eq!(checked, super::ARCHIVE_COMPATIBLE_MIGRATIONS.len());
    }

    #[sqlx::test(migrations = "./migrations")]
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
        let migrator = sqlx::migrate!("./migrations");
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
        covered.extend(["engine_installations".into(), "benchmark_machine".into()]);
        covered.extend(
            super::DERIVED_TABLES
                .iter()
                .map(|table| (*table).to_owned()),
        );
        assert_eq!(actual, covered);
    }

    #[test]
    fn archive_layout_tables_are_explicit_and_exact() {
        use super::{ArchiveLayout, TABLES, TABLES_BEFORE_DUEL_GAME_CHECKPOINTS};

        for current_tables_layout in [
            ArchiveLayout::Current,
            ArchiveLayout::BeforeAssessmentProviders,
            ArchiveLayout::BeforeRolloutRules,
            ArchiveLayout::BeforeGamesCataloged,
        ] {
            assert_eq!(current_tables_layout.tables(), TABLES);
            assert!(
                current_tables_layout
                    .tables()
                    .contains(&"engine_match_game_checkpoints")
            );
        }

        for legacy in [
            ArchiveLayout::BeforeDuelGameCheckpoints,
            ArchiveLayout::BeforeGameCubeRules,
        ] {
            let tables = legacy.tables();
            assert_eq!(tables, TABLES_BEFORE_DUEL_GAME_CHECKPOINTS);
            assert!(!tables.contains(&"engine_match_game_checkpoints"));
            assert_eq!(tables.len() + 1, TABLES.len());
            for table in tables {
                assert!(
                    TABLES.contains(table),
                    "legacy layout table {table} missing from current TABLES"
                );
            }
        }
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

    #[tokio::test]
    async fn atomic_backup_write_replaces_target_and_maps_unwritable_path() {
        let dir = tempfile::tempdir().unwrap();
        let src_path = dir.path().join("source.bin");
        tokio::fs::write(&src_path, b"backup-payload")
            .await
            .unwrap();
        let mut src = tokio::fs::File::open(&src_path).await.unwrap();
        let dest = dir.path().join("out.neondojo-backup");
        tokio::fs::write(&dest, b"stale").await.unwrap();

        super::write_backup_file_atomically(&mut src, &dest)
            .await
            .unwrap();
        assert_eq!(tokio::fs::read(&dest).await.unwrap(), b"backup-payload");

        // No leftover temp files in destination directory.
        let mut entries = tokio::fs::read_dir(dir.path()).await.unwrap();
        while let Some(entry) = entries.next_entry().await.unwrap() {
            let name = entry.file_name().to_string_lossy().to_string();
            assert!(!name.ends_with(".tmp"), "leftover temp file {name}");
        }

        // Missing parent directory maps to DomainError::Invalid.
        let mut src2 = tokio::fs::File::open(&src_path).await.unwrap();
        let bad_dest = dir
            .path()
            .join("nonexistent-dir")
            .join("out.neondojo-backup");
        let err = super::write_backup_file_atomically(&mut src2, &bad_dest)
            .await
            .unwrap_err();
        assert_eq!(
            err.kind,
            crate::domain_error::ErrorKind::UnprocessableEntity
        );
    }
}
