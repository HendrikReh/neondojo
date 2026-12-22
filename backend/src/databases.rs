//! Independent match databases, indexed library browsing and bounded bulk management.
use crate::annotations::normalize_tag;
use crate::api::AppState;
use crate::domain_error::{DomainError, DomainResult, ErrorKind};
use crate::engine_matches::ENGINE_DUELS_DATABASE_ID;
use crate::play::PAUSED_MATCHES_DATABASE_ID;
use crate::search::literal_pattern;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Write},
};
use uuid::Uuid;

mod actions;
mod browse;
pub(crate) use browse::{rating_profile_clause, visit_player_matches};
mod match_date;
pub use match_date::MatchDate;
pub(crate) mod match_edit;
pub use match_edit::{MatchEdit, MatchEditTarget, MatchTagEdit};
mod repo;
mod routes;
mod source_metadata;
pub(crate) mod sqlite;
use actions::*;
use browse::*;
pub(crate) use browse::{
    ANALYSIS_STATUS_FILTERS, DATE_FIELDS, MATCH_TYPES, RESULT_STATES, filtered_analysis_ids,
    library_insights, library_matches, scoped_unrated, sort_spec, valid_match_points_range,
    valid_pr_range,
};
use repo::*;
pub(crate) use routes::{
    apply_actions_service, clear_database_service, create_database_service,
    delete_database_service, export_to_path_service, get_metadata_service, list_databases_service,
    update_database_service, update_metadata_service,
};
pub(crate) use source_metadata::metadata_from_trees;
pub use source_metadata::{SourceMetadata, source_metadata};
pub(crate) use sqlite::library_database_exists as library_database_exists_on_library;

/// Browse the library with the supplied filters and page cursor.
pub async fn browse_in(state: &AppState, query: LibraryQuery) -> DomainResult<LibraryPage> {
    browse_library(state.library(), query).await
}

pub use crate::position_browser::{
    CreateLibraryFilter, LibraryFilterDefinition, SavedLibraryFilter, UpdateLibraryFilter,
};

pub(crate) async fn unrated_match_ids_in(
    state: &AppState,
    player_id: Uuid,
    virtual_profile: bool,
) -> DomainResult<Vec<Uuid>> {
    unrated_match_ids_on_library(state.library(), player_id, virtual_profile).await
}

pub(crate) async fn unanalyzed_match_ids_in(
    state: &AppState,
    database_id: Option<Uuid>,
) -> DomainResult<Vec<Uuid>> {
    unanalyzed_match_ids_on_library(state.library(), database_id).await
}

pub(crate) async fn library_analysis_statuses_in(
    state: &AppState,
    match_ids: &[Uuid],
    changed_job: Option<Uuid>,
) -> anyhow::Result<Vec<(Uuid, Option<String>)>> {
    library_analysis_statuses_on_library(state.library(), match_ids.to_vec(), changed_job).await
}

pub(crate) async fn library_bulk_job_statuses_in(
    state: &AppState,
    job_ids: &[Uuid],
) -> anyhow::Result<Vec<LibraryBulkJobStatus>> {
    sqlite::bulk_job_statuses(state.library(), job_ids.to_vec()).await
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
    let (match_ids, job_ids) = (match_ids.to_vec(), job_ids.to_vec());
    state
        .library()
        .read(move |db| {
            Ok((
                library_analysis_statuses_on_connection(db, &match_ids, changed_job)?,
                sqlite::bulk_job_statuses_in(db, &job_ids)?,
            ))
        })
        .await
}

/// The library row of one match on the store `state` runs on.
async fn match_row(state: &AppState, id: Uuid) -> DomainResult<DatabaseMatch> {
    library_match(state.library(), id).await
}

/// The collection that receives imports when the caller names none.
pub(crate) async fn default_collection(state: &AppState) -> anyhow::Result<Uuid> {
    state
        .library()
        .read(crate::store::matches_sqlite::default_database_id)
        .await
}

pub(crate) async fn require_destination(state: &AppState, id: Uuid) -> DomainResult<()> {
    match state
        .library()
        .read(move |db| Ok::<_, anyhow::Error>(sqlite::destination_refusal(db, id)?))
        .await?
    {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

const MAX_ACTIONS: usize = 100;
const MAX_EXPORTS: usize = 50;
const MAX_EXPORT_BYTES: i64 = 64 * 1024 * 1024;
pub(crate) fn conflict(message: &str) -> DomainError {
    DomainError::new(ErrorKind::Conflict, message)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    #[serde(default)]
    pub analyzed_count: i64,
    #[serde(default)]
    pub eligible_count: i64,
}
#[derive(Deserialize)]
pub struct DatabaseWrite {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: Option<i64>,
}
#[derive(Deserialize)]
pub struct DatabaseDelete {
    pub version: i64,
    #[serde(default)]
    pub delete_matches: bool,
}
#[derive(Deserialize)]
pub struct DatabaseVersion {
    pub version: i64,
}
/// Lightweight progress for a tracked whole-match job. A deleted or
/// review-restricted job has status `missing` and no disclosed progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryBulkJobStatus {
    pub id: Uuid,
    pub match_id: Option<Uuid>,
    pub status: String,
    pub progress: i32,
    pub completed_games: i32,
    pub total_games: i32,
    pub error: Option<String>,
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
            error: job.error.clone(),
        }
    }
}

/// One stored occurrence of the searched checker position.
#[derive(Debug, Serialize, Deserialize)]
pub struct LibraryOccurrence {
    pub id: Uuid,
    pub game_no: i32,
    pub move_no: i32,
    pub database_name: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct DatabaseMatch {
    #[serde(default)]
    pub review_state: ReviewState,
    #[serde(default)]
    pub source_revision: i64,
    #[serde(default)]
    pub analysis_id: Option<String>,
    #[serde(default)]
    pub analysis_revision: Option<String>,
    /// Present in position-filtered results, where every stored occurrence is a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<LibraryOccurrence>,
    /// Sides belonging to the requested player profile, when filtered by player_id.
    /// 0 is White and 1 is Black. Both may belong to the same profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_sides: Option<Vec<i16>>,
    /// Profile of the other side, when filtered by player_id and that side
    /// belongs to a different catalogued player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub white_player_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub black_player_id: Option<Uuid>,
    pub match_length: i32,
    pub position_count: i32,
    pub created_at: DateTime<Utc>,
    pub database_id: Uuid,
    pub display_name: String,
    pub played_on: Option<MatchDate>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub place: Option<String>,
    pub result_state: String,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
    pub white_pr: Option<f64>,
    pub black_pr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub white_pr_override: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub black_pr_override: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub white_net_luck: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub black_net_luck: Option<f64>,
    pub pr_method: Option<String>,
    pub pr_profile: Option<String>,
    pub analysis_status: Option<String>,
    pub game_count: i64,
    /// Source irregularities the import resolved; see `/api/matches/{id}/import-warnings`.
    pub import_warning_count: i32,
    pub tags: Vec<String>,
    pub comment: String,
    #[serde(default)]
    pub annotation_version: i64,
    pub version: i64,
}
#[derive(Serialize, Deserialize)]
pub struct LibraryPage {
    pub items: Vec<DatabaseMatch>,
    pub next_cursor: Option<String>,
    /// Total matching rows when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}
/// Counts over distinct matches. Each category totals the same filtered set.
#[derive(Debug, Default)]
pub struct LibraryInsights {
    pub total: i64,
    pub completed: i64,
    pub imported: i64,
    pub partial: i64,
    pub months: Vec<(String, i64)>,
    pub players: Vec<(String, i64)>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    #[default]
    New,
    Reviewing,
    Reviewed,
    Revisit,
}
impl ReviewState {
    pub fn key(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Reviewing => "reviewing",
            Self::Reviewed => "reviewed",
            Self::Revisit => "revisit",
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryRefinements {
    pub review: Option<ReviewState>,
    pub recent_days: Option<u16>,
    pub engine: Option<String>,
    pub min_plies: Option<u8>,
    pub loss_milli: Option<u32>,
}
impl LibraryRefinements {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    pub(crate) fn validate(&self) -> DomainResult<()> {
        if self.recent_days == Some(0)
            || self.min_plies.is_some_and(|n| !(1..=5).contains(&n))
            || self.loss_milli == Some(0)
            || self.engine.as_deref().is_some_and(|e| {
                !matches!(
                    e,
                    "gnubg" | "neongammon" | "puretd" | "tachiai" | "tachiai_enhanced"
                )
            })
        {
            return Err(DomainError::invalid("Invalid library filter"));
        }
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct LibraryQuery {
    /// Restrict browsing and export to a player comparison. Empty means no matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_match_ids: Option<Vec<Uuid>>,
    #[serde(default, skip_serializing_if = "LibraryRefinements::is_empty")]
    pub refinements: LibraryRefinements,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub match_name: Option<String>,
    pub match_type: Option<String>,
    pub result: Option<String>,
    pub match_points_min: Option<i32>,
    pub match_points_max: Option<i32>,
    /// Filter by analysis status: `none`, `imported`, `partial`, `completed`, `failed`, or `active`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_status: Option<String>,
    /// Filter by presence of import warnings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_warnings: Option<bool>,
    /// Filter by match file format (case-insensitive, e.g. `xg`, `sgf`, `mat`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Filter matches where at least one side's visible PR is at least `pr_min`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_min: Option<f64>,
    /// Filter matches where at least one side's visible PR is at most `pr_max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_max: Option<f64>,
    /// Sort field: id (or match_no), created_at, played_at, name, white, black,
    /// white_pr, black_pr, match_length, score, result, tournament, place, format,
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
pub struct MetadataWrite {
    pub version: i64,
    #[serde(default)]
    pub display_name: String,
    pub played_on: Option<MatchDate>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub place: Option<String>,
    pub result_state: String,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
}
#[derive(Deserialize)]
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
    fn required_destination(&self) -> DomainResult<Uuid> {
        self.target_database_id
            .ok_or_else(|| DomainError::invalid("target_database_id is required"))
    }
}

/// Application-level reasons a Library batch action could not update a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryActionErrorCode {
    TooManyTags,
    PausedMatch,
    /// Engine duel matches belong exclusively to the Engine Duels system database.
    EngineDuelMatch,
    /// A copy of a Competition match still being played would escape the
    /// review gate and count toward the performance rating.
    RunningCompetitionMatch,
    /// A database error stopped the batch at this match. Matches before it
    /// keep their results; the rest are `skipped` and unchanged.
    ActionFailed,
}

#[derive(Serialize)]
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
pub struct ActionResponse {
    pub results: Vec<ActionItem>,
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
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
pub struct ExportRequest {
    pub match_ids: Vec<Uuid>,
    pub format: ExportFormat,
}

fn validate_database(w: &DatabaseWrite) -> DomainResult<()> {
    if w.name.trim().is_empty()
        || w.name.chars().count() > 120
        || w.description.chars().count() > 2000
    {
        return Err(DomainError::invalid(
            "name must be 1–120 characters; description at most 2000",
        ));
    }
    Ok(())
}

impl LibraryQuery {
    /// The player whose sides the rows report: `(id, virtual profile)`.
    pub(crate) fn validate_refinements(&self) -> DomainResult<()> {
        self.refinements.validate()?;
        if self.player_id.is_some() && self.virtual_player_id.is_some() {
            return Err(DomainError::invalid(
                "Choose either player_id or virtual_player_id",
            ));
        }
        if matches!(self.result.as_deref(), Some("player_won" | "player_lost"))
            && self.player_scope().is_none()
        {
            return Err(DomainError::invalid(
                "Choose a player for a relative result",
            ));
        }
        Ok(())
    }

    fn player_scope(&self) -> Option<(Uuid, bool)> {
        self.player_id
            .map(|id| (id, false))
            .or(self.virtual_player_id.map(|id| (id, true)))
    }
}
