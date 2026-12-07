//! Independent match databases, indexed library browsing and bounded bulk management.
use crate::annotations::normalize_tag;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
use crate::api::{ApiError, ApiResult, AppState};
use crate::engine_matches::ENGINE_DUELS_DATABASE_ID;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path, Query};
use crate::play::PAUSED_MATCHES_DATABASE_ID;
use crate::search::literal_pattern;
use axum::http::StatusCode;
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{
    Router,
    extract::State,
    http::header,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
};
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;

mod actions;
mod browse;
mod repo;
mod routes;
mod source_metadata;
pub(crate) mod sqlite;
#[cfg(any(test, feature = "postgres-reference"))]
pub use actions::explain_any_active;
use actions::*;
#[cfg(any(test, feature = "postgres-reference"))]
pub use browse::browse;
use browse::*;
pub(crate) use browse::{
    DATE_FIELDS, MATCH_TYPES, RESULT_STATES, library_matches, sort_spec, valid_match_points_range,
};
use repo::*;
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use repo::{
    database_matches, library_analysis_statuses, library_bulk_job_statuses,
    require_library_database, require_library_database_invalid, require_library_destination,
};
#[cfg(any(test, feature = "postgres-reference"))]
pub use routes::{DatabaseDoc, routes};
pub(crate) use routes::{
    apply_actions_service, clear_database_service, create_database_service,
    delete_database_service, export_to_path_service, get_metadata_service, list_databases_service,
    update_database_service, update_metadata_service,
};
pub use source_metadata::{SourceMetadata, source_metadata};
pub(crate) use sqlite::library_database_exists as library_database_exists_on_library;

/// [`browse`] on the store `state` runs on.
pub async fn browse_in(state: &AppState, query: LibraryQuery) -> ApiResult<LibraryPage> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => browse_library(library, query).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => browse(pool, query).await,
    }
}

/// [`unrated_match_ids`] on the store `state` runs on.
pub(crate) async fn unrated_match_ids_in(
    state: &AppState,
    player_id: Uuid,
    virtual_profile: bool,
) -> ApiResult<Vec<Uuid>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            unrated_match_ids_on_library(library, player_id, virtual_profile).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            unrated_match_ids(pool, player_id, virtual_profile).await
        }
    }
}

/// [`library_analysis_statuses`] on the store `state` runs on.
pub(crate) async fn library_analysis_statuses_in(
    state: &AppState,
    match_ids: &[Uuid],
    changed_job: Option<Uuid>,
) -> anyhow::Result<Vec<(Uuid, Option<String>)>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            library_analysis_statuses_on_library(library, match_ids.to_vec(), changed_job).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            library_analysis_statuses(pool, match_ids, changed_job).await
        }
    }
}

/// [`library_bulk_job_statuses`] on the store `state` runs on.
pub(crate) async fn library_bulk_job_statuses_in(
    state: &AppState,
    job_ids: &[Uuid],
) -> anyhow::Result<Vec<LibraryBulkJobStatus>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::bulk_job_statuses(library, job_ids.to_vec()).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => library_bulk_job_statuses(pool, job_ids).await,
    }
}

/// [`library_analysis_statuses_in`] and [`library_bulk_job_statuses_in`]
/// from one snapshot, so a commit between the reads cannot give a row and the
/// bulk panel different statuses.
pub(crate) async fn library_job_statuses_in(
    state: &AppState,
    match_ids: &[Uuid],
    changed_job: Option<Uuid>,
    job_ids: &[Uuid],
) -> anyhow::Result<(Vec<(Uuid, Option<String>)>, Vec<LibraryBulkJobStatus>)> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let (match_ids, job_ids) = (match_ids.to_vec(), job_ids.to_vec());
            library
                .read(move |db| {
                    Ok((
                        library_analysis_statuses_on_connection(db, &match_ids, changed_job)?,
                        sqlite::bulk_job_statuses_in(db, &job_ids)?,
                    ))
                })
                .await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
            let rows = library_analysis_statuses(&mut *tx, match_ids, changed_job).await?;
            let bulk = library_bulk_job_statuses(&mut *tx, job_ids).await?;
            tx.commit().await?;
            Ok((rows, bulk))
        }
    }
}

/// The library row of one match on the store `state` runs on.
async fn match_row(state: &AppState, id: Uuid) -> ApiResult<DatabaseMatch> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => library_match(library, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => database_match(pool, id).await,
    }
}

/// The collection that receives imports when the caller names none.
pub(crate) async fn default_collection(state: &AppState) -> anyhow::Result<Uuid> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            library
                .read(crate::store::matches_sqlite::default_database_id)
                .await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => Ok(default_database_id(pool).await?),
    }
}

/// [`require_library_destination`] on the store `state` runs on.
pub(crate) async fn require_destination(state: &AppState, id: Uuid) -> ApiResult<()> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            match library
                .read(move |db| Ok::<_, anyhow::Error>(sqlite::destination_refusal(db, id)?))
                .await?
            {
                Some(refusal) => Err(refusal),
                None => Ok(()),
            }
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => require_library_destination(pool, id).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn default_database_id(pool: &PgPool) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM databases WHERE is_default")
        .fetch_one(pool)
        .await
}
const MAX_ACTIONS: usize = 100;
const MAX_EXPORTS: usize = 50;
const MAX_EXPORT_BYTES: i64 = 64 * 1024 * 1024;
pub(crate) fn conflict(message: &str) -> ApiError {
    ApiError(StatusCode::CONFLICT, message.into())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct Database {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub version: i64,
    pub is_default: bool,
    pub is_system: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub match_count: i64,
}
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct DatabaseWrite {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: Option<i64>,
}
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub struct DatabaseDelete {
    pub version: i64,
    #[serde(default)]
    pub delete_matches: bool,
}
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub struct DatabaseVersion {
    pub version: i64,
}
/// Lightweight progress for a tracked whole-match job. A deleted or
/// review-restricted job has status `missing` and no disclosed progress.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
pub struct LibraryBulkJobStatus {
    pub id: Uuid,
    pub match_id: Option<Uuid>,
    pub status: String,
    pub progress: i32,
    pub completed_games: i32,
    pub total_games: i32,
}

impl From<&crate::model::Job> for LibraryBulkJobStatus {
    fn from(job: &crate::model::Job) -> Self {
        Self {
            id: job.id,
            match_id: job.match_uuid,
            status: job.status.clone(),
            progress: job.progress,
            completed_games: job.completed_games,
            total_games: job.total_games,
        }
    }
}

/// One stored occurrence of the searched checker position.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct LibraryOccurrence {
    pub id: Uuid,
    pub game_no: i32,
    pub move_no: i32,
    pub database_name: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct DatabaseMatch {
    /// Present in position-filtered results, where every stored occurrence is a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(skip))]
    pub occurrence: Option<LibraryOccurrence>,
    /// Sides belonging to the requested player profile, when filtered by player_id.
    /// 0 is White and 1 is Black. Both may belong to the same profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(skip))]
    pub player_sides: Option<Vec<i16>>,
    /// Profile of the other side, when filtered by player_id and that side
    /// belongs to a different catalogued player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(skip))]
    pub opponent_player_id: Option<Uuid>,
    pub id: Uuid,
    /// False for independent saved-position context whose source match was deleted.
    pub source_available: bool,
    pub play_session_id: Option<Uuid>,
    /// A live play checkpoint that must be explicitly resumed.
    pub play_paused: bool,
    /// Saved learning report available for this match; never implies generation.
    pub study_report_id: Option<Uuid>,
    pub play_phase: Option<String>,
    pub play_mode: Option<crate::play::PlayMode>,
    pub play_assisted: bool,
    /// Persistent numeric library entry ID; UUID remains the action identity.
    pub match_no: i64,
    pub filename: String,
    pub format: String,
    pub white: String,
    pub black: String,
    pub match_length: i32,
    pub position_count: i32,
    pub created_at: DateTime<Utc>,
    pub database_id: Uuid,
    pub display_name: String,
    pub played_on: Option<NaiveDate>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub place: Option<String>,
    pub result_state: String,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
    pub white_pr: Option<f64>,
    pub black_pr: Option<f64>,
    pub pr_method: Option<String>,
    pub pr_profile: Option<String>,
    pub analysis_status: Option<String>,
    pub game_count: i64,
    /// Source irregularities the import resolved; see `/api/matches/{id}/import-warnings`.
    pub import_warning_count: i32,
    pub tags: Vec<String>,
    pub comment: String,
    pub version: i64,
}
#[derive(Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct LibraryPage {
    pub items: Vec<DatabaseMatch>,
    pub next_cursor: Option<String>,
    /// Total matching rows when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
pub struct LibraryQuery {
    pub database_id: Option<Uuid>,
    pub q: Option<String>,
    pub player: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_id: Option<Uuid>,
    /// Matches of a virtual player profile; excludes `player_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub virtual_player_id: Option<Uuid>,
    pub date_from: Option<NaiveDate>,
    pub date_to: Option<NaiveDate>,
    pub date_field: Option<String>,
    pub tag: Option<String>,
    pub comment: Option<String>,
    /// Search checker Position-ID; returns each occurrence, including repeats in one game.
    pub position_id: Option<String>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub match_name: Option<String>,
    pub match_type: Option<String>,
    pub result: Option<String>,
    pub match_points_min: Option<i32>,
    pub match_points_max: Option<i32>,
    /// Sort field: id (or match_no), created_at, played_at, name, white, black,
    /// white_pr, black_pr, match_length, score, result, tournament, format,
    /// position_count, analysis_status, tags, comment, or play_mode. With position_id, also
    /// occurrence_database (case-insensitive name), occurrence_game, occurrence_move.
    /// With a player profile, opponent, player_score and player_pr use that profile's perspective.
    /// score compares the
    /// visible numeric white/black score pair; result retains result-state order.
    pub sort: Option<String>,
    /// asc or desc (default desc). Missing values sort last in either direction;
    /// equal values use ascending UUID order for stable pagination.
    pub direction: Option<String>,
    pub after: Option<String>,
    /// One-based result page. Mutually exclusive with `after`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<i64>,
    pub limit: Option<i64>,
}
#[derive(Serialize, Deserialize)]
struct OccurrenceCursor {
    id: Uuid,
    ordinal: i32,
}
#[derive(Serialize, Deserialize)]
struct LibraryCursor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    occurrence: Option<OccurrenceCursor>,
    scope: String,
    key: Option<String>,
    id: Uuid,
    // Annotation values can be tens of thousands of Unicode characters. Resolve
    // those keys from the scoped anchor instead of putting them into the URL.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    anchor: bool,
}
/// Match lifecycle states accepted by the metadata editor.
pub const METADATA_RESULT_STATES: [&str; 3] = ["unknown", "ongoing", "completed"];

#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct MetadataWrite {
    pub version: i64,
    #[serde(default)]
    pub display_name: String,
    pub played_on: Option<NaiveDate>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub place: Option<String>,
    pub result_state: String,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
}
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct LibraryAction {
    pub action: String,
    pub match_ids: Vec<Uuid>,
    pub database_id: Option<Uuid>,
    pub target_database_id: Option<Uuid>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
}
impl LibraryAction {
    fn required_destination(&self) -> ApiResult<Uuid> {
        self.target_database_id
            .ok_or_else(|| ApiError::invalid("target_database_id is required"))
    }
}

/// Application-level reasons a Library batch action could not update a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LibraryActionErrorCode {
    TooManyTags,
    PausedMatch,
    /// A database error stopped the batch at this match. Matches before it
    /// keep their results; the rest are `skipped` and unchanged.
    ActionFailed,
}

#[derive(Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct ActionItem {
    pub match_id: Uuid,
    pub status: String,
    pub created_id: Option<Uuid>,
    pub existing_id: Option<Uuid>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<LibraryActionErrorCode>,
}
#[derive(Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct ActionResponse {
    pub results: Vec<ActionItem>,
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Original,
    Sgf,
    Xg,
}
/// Safe filename component shared by archive members and the native save dialog.
pub fn export_basename(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("match");
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "\"<>:|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if clean.trim_matches('.').is_empty() {
        "match".to_string()
    } else {
        clean
    }
}

impl ExportFormat {
    fn converted_extension(self) -> Option<&'static str> {
        match self {
            Self::Original => None,
            Self::Sgf => Some("sgf"),
            Self::Xg => Some("xg"),
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct ExportRequest {
    pub match_ids: Vec<Uuid>,
    pub format: ExportFormat,
}

#[cfg(any(test, feature = "postgres-reference"))]
const DB_SELECT: &str = "SELECT d.*, (SELECT count(*) FROM matches m WHERE m.database_id=d.id) AS match_count FROM databases d";
fn validate_database(w: &DatabaseWrite) -> ApiResult<()> {
    if w.name.trim().is_empty()
        || w.name.chars().count() > 120
        || w.description.chars().count() > 2000
    {
        return Err(ApiError::invalid(
            "name must be 1–120 characters; description at most 2000",
        ));
    }
    Ok(())
}

impl LibraryQuery {
    /// The player whose sides the rows report: `(id, virtual profile)`.
    fn player_scope(&self) -> Option<(Uuid, bool)> {
        self.player_id
            .map(|id| (id, false))
            .or(self.virtual_player_id.map(|id| (id, true)))
    }
}
