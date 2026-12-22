//! Saved checker occurrences with context-preserving search and durable filter definitions.
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    api::AppState,
    model::{MatchSummary, MoveSeverity, Position},
    search::literal_pattern,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

mod browse;
mod filters;
mod routes;
mod sqlite;
#[cfg(test)]
pub(crate) use browse::explain as browse_explain;
pub(crate) use browse::search_saved_positions;
pub(crate) use filters::{
    create_saved_filter, delete_saved_filter, list_saved_filters, update_saved_filter,
};
pub(crate) use routes::check_analysis_readiness;
use routes::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionBrowserSort {
    #[default]
    Match,
    Loss,
    MatchId,
    Database,
    Game,
    Ply,
    Player,
    Opponent,
    Dice,
    Score,
    Cube,
    PlayedMove,
    Decks,
    Tags,
    Comment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionBrowserDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionAnalysisState {
    Ready,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PositionFilterDefinition {
    /// NeonGammon plan for the player on roll.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_plan: Option<crate::game_plan::GamePlan>,
    /// Supported definition version: exactly 1.
    pub schema_version: i32,
    pub database_id: Option<Uuid>,
    pub q: Option<String>,
    /// Literal name substring of the player on roll, rather than either match participant.
    pub player: Option<String>,
    pub match_name: Option<String>,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub tag: Option<String>,
    pub comment: Option<String>,
    pub position_id: Option<String>,
    pub match_points_min: Option<i32>,
    pub match_points_max: Option<i32>,
    pub die1: Option<i32>,
    pub die2: Option<i32>,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
    /// Points still needed by the player on roll (match play only, 1..=64).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<i32>,
    /// Points still needed by the opponent (match play only, 1..=64).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opponent_away: Option<i32>,
    pub crawford: Option<bool>,
    pub cube_value: Option<i32>,
    pub analysis_state: Option<PositionAnalysisState>,
    /// Selected normalized equity loss. Individual hints do not imply a played-move loss.
    pub min_loss: Option<f64>,
    pub max_loss: Option<f64>,
    #[serde(default)]
    pub sort: PositionBrowserSort,
    /// Omitted: loss descending; all other columns ascending. Legacy definitions
    /// omit this field when serialized to preserve their stored definition format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<PositionBrowserDirection>,
}

impl Default for PositionFilterDefinition {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({"schema_version":1}))
            .expect("valid default definition")
    }
}

impl FilterDefinition for PositionFilterDefinition {
    const SCOPE: &'static str = "positions";

    fn database_id(&self) -> Option<Uuid> {
        self.database_id
    }

    fn validate(mut self) -> DomainResult<Self> {
        if self.schema_version != 1 {
            return Err(DomainError::invalid(
                "Unsupported position filter schema_version; expected 1",
            ));
        }
        for (text, max) in [
            (&mut self.q, 200),
            (&mut self.player, 240),
            (&mut self.match_name, 240),
            (&mut self.tournament, 240),
            (&mut self.round, 120),
            (&mut self.comment, 200),
            (&mut self.position_id, 14),
        ] {
            if let Some(value) = text {
                *value = value.trim().to_owned();
                if value.chars().count() > max || value.chars().any(char::is_control) {
                    return Err(DomainError::invalid(
                        "Position filter text is too long or contains control characters",
                    ));
                }
                if value.is_empty() {
                    *text = None;
                }
            }
        }
        if let Some(tag) = self.tag.take() {
            let normalized = crate::annotations::normalize_tag(&tag)?;
            if !normalized.is_empty() {
                self.tag = Some(normalized);
            }
        }
        if self
            .position_id
            .as_deref()
            .is_some_and(|id| !crate::engine::valid_id(id, 14))
        {
            return Err(DomainError::invalid(
                "position_id must be a 14-character GNUbg checker ID",
            ));
        }
        if [
            self.match_points_min,
            self.match_points_max,
            self.white_score,
            self.black_score,
        ]
        .into_iter()
        .flatten()
        .any(|n| !(0..=32767).contains(&n))
            || self
                .match_points_min
                .zip(self.match_points_max)
                .is_some_and(|(min, max)| min > max)
        {
            return Err(DomainError::invalid(
                "Match points and scores must be 0–32767 with minimum <= maximum",
            ));
        }
        if [self.away, self.opponent_away]
            .into_iter()
            .flatten()
            .any(|n| !(1..=64).contains(&n))
        {
            return Err(DomainError::invalid("Away scores must be 1–64"));
        }
        if [self.die1, self.die2]
            .into_iter()
            .flatten()
            .any(|n| !(1..=6).contains(&n))
        {
            return Err(DomainError::invalid("Dice must be 1–6"));
        }
        if self.die1.zip(self.die2).is_some_and(|(a, b)| a > b) {
            std::mem::swap(&mut self.die1, &mut self.die2);
        }
        if self
            .cube_value
            .is_some_and(|n| !crate::backgammon::board::is_valid_cube_value(n))
        {
            return Err(DomainError::invalid(format!(
                "cube_value must be a power of two from 1 to {}",
                crate::backgammon::board::MAX_CUBE_VALUE
            )));
        }
        if [self.min_loss, self.max_loss]
            .into_iter()
            .flatten()
            .any(|n| !n.is_finite() || !(0.0..=1000.0).contains(&n))
            || self
                .min_loss
                .zip(self.max_loss)
                .is_some_and(|(min, max)| min > max)
        {
            return Err(DomainError::invalid(
                "Loss bounds must be finite, 0–1000, with minimum <= maximum",
            ));
        }
        Ok(self)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionBrowserNote {
    pub scope: String,
    pub tags: Vec<String>,
    pub comment_excerpt: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionNativeError {
    pub job_id: Option<Uuid>,
    pub analysis_id: String,
    pub imported_analysis_id: Option<Uuid>,
    pub engine: String,
    pub plies: Option<i32>,
    pub depth: Option<String>,
    pub equity_loss: f64,
    pub severity: MoveSeverity,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionDeckMembership {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionBrowserHit {
    pub position: Position,
    pub match_info: MatchSummary,
    /// False when only saved occurrences remain after source deletion.
    pub source_available: bool,
    /// Persistent library number, independent of the match UUID and row order.
    pub match_no: i64,
    pub database_id: Uuid,
    pub database_name: String,
    pub display_name: String,
    pub tournament: Option<String>,
    pub round: Option<String>,
    pub white_score: Option<i32>,
    pub black_score: Option<i32>,
    pub crawford: Option<bool>,
    pub cube_value: Option<i32>,
    /// -1: centered; 0: White; 1: Black; null: unknown source context.
    pub cube_owner: Option<i32>,
    pub tags: Vec<String>,
    pub notes: Vec<PositionBrowserNote>,
    pub card_ready: bool,
    /// Learning decks for this checker decision's full Position-ID/Match-ID identity.
    pub decks: Vec<PositionDeckMembership>,
    pub native_error: Option<PositionNativeError>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionBrowserPage {
    pub items: Vec<PositionBrowserHit>,
    pub next_cursor: Option<String>,
    /// Total matching rows when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PositionBrowserQuery {
    /// URL-encoded JSON PositionFilterDefinition, applied only to explicitly saved positions.
    /// Omitted: the saved collection in match order.
    pub filters: Option<String>,
    pub after: Option<String>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
    /// Default 25, maximum 100.
    pub limit: Option<i64>,
}

/// Table cursors identify an anchor in the same filtered query. Sort values are
/// read from that row, keeping long comments and tag arrays out of the URL.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TableCursor {
    scope: String,
    anchor: Uuid,
}

/// A filter saved under a name in `position_filters`. `D` is its definition,
/// one of the kinds of [`FilterDefinition`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedFilter<D> {
    pub id: Uuid,
    pub name: String,
    pub definition: D,
    pub version: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub database_missing: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateFilter<D> {
    pub name: String,
    pub definition: D,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateFilter<D> {
    pub name: String,
    pub definition: D,
    pub expected_version: i64,
}

pub type SavedPositionFilter = SavedFilter<PositionFilterDefinition>;
pub type CreatePositionFilter = CreateFilter<PositionFilterDefinition>;
pub type UpdatePositionFilter = UpdateFilter<PositionFilterDefinition>;

pub type SavedDecisionSearch = SavedFilter<DecisionFilterDefinition>;
pub type CreateDecisionSearch = CreateFilter<DecisionFilterDefinition>;
pub type UpdateDecisionSearch = UpdateFilter<DecisionFilterDefinition>;

pub type SavedLibraryFilter = SavedFilter<LibraryFilterDefinition>;
pub type CreateLibraryFilter = CreateFilter<LibraryFilterDefinition>;
pub type UpdateLibraryFilter = UpdateFilter<LibraryFilterDefinition>;

/// What a kind of saved filter adds to the rules they all share.
pub(crate) trait FilterDefinition: Serialize + DeserializeOwned + Send + 'static {
    /// The `scope` of the stored definition. Position filters leave it out.
    const SCOPE: &'static str;

    /// The definition as it is stored, or what is wrong with it.
    fn validate(self) -> DomainResult<Self>;

    fn database_id(&self) -> Option<Uuid>;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeletePositionFilter {
    pub expected_version: i64,
}

/// Stored definition for a named Saved Decision Search inside `position_filters`
/// (`schema_version = 1`, `scope = "decisions"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionFilterDefinition {
    pub schema_version: i32,
    pub scope: String,
    #[serde(flatten)]
    pub query: crate::recurring_mistakes::DecisionSearchQuery,
    /// Relative period preset (e.g. `"month"`, `"quarter"`, `"year"`), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
}

impl DecisionFilterDefinition {
    pub fn from_query(
        query: crate::recurring_mistakes::DecisionSearchQuery,
        period: Option<String>,
    ) -> Self {
        Self {
            schema_version: 1,
            scope: Self::SCOPE.to_owned(),
            query,
            period: period.filter(|p| !p.trim().is_empty() && p != "all"),
        }
    }
}

impl FilterDefinition for DecisionFilterDefinition {
    const SCOPE: &'static str = "decisions";

    fn database_id(&self) -> Option<Uuid> {
        self.query.database_id
    }

    fn validate(mut self) -> DomainResult<Self> {
        if self.schema_version != 1 {
            return Err(DomainError::invalid(
                "Unsupported decision filter schema_version; expected 1",
            ));
        }
        if self.scope != Self::SCOPE {
            return Err(DomainError::invalid(
                "Unsupported decision filter scope; expected 'decisions'",
            ));
        }
        self.period = self.period.take().and_then(|p| {
            let trimmed = p.trim();
            matches!(trimmed, "month" | "quarter" | "year").then(|| trimmed.to_owned())
        });
        crate::recurring_mistakes::validate_search_query(&self.query)?;
        Ok(self)
    }
}

/// Stored definition for a named Saved Library Filter (Smart Collection) inside
/// `position_filters` (`schema_version = 1`, `scope = "library"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryFilterDefinition {
    pub schema_version: i32,
    pub scope: String,
    #[serde(flatten)]
    pub query: crate::databases::LibraryQuery,
}

impl LibraryFilterDefinition {
    pub fn from_query(mut query: crate::databases::LibraryQuery) -> Self {
        // Strip transient paging/cursor state before saving.
        query.after = None;
        query.page = None;
        query.limit = None;
        Self {
            schema_version: 1,
            scope: Self::SCOPE.to_owned(),
            query,
        }
    }
}

impl FilterDefinition for LibraryFilterDefinition {
    const SCOPE: &'static str = "library";

    fn database_id(&self) -> Option<Uuid> {
        self.query.database_id
    }

    fn validate(mut self) -> DomainResult<Self> {
        if self.schema_version != 1 {
            return Err(DomainError::invalid(
                "Unsupported library filter schema_version; expected 1",
            ));
        }
        if self.scope != Self::SCOPE {
            return Err(DomainError::invalid(
                "Unsupported library filter scope; expected 'library'",
            ));
        }
        self.query.validate_refinements()?;
        self.query.after = None;
        self.query.page = None;
        self.query.limit = None;
        if self
            .query
            .date_from
            .zip(self.query.date_to)
            .is_some_and(|(a, b)| a > b)
        {
            return Err(DomainError::invalid("date_from must not exceed date_to"));
        }
        if !crate::databases::valid_match_points_range(
            self.query.match_points_min,
            self.query.match_points_max,
        ) {
            return Err(DomainError::invalid("Invalid match points range"));
        }
        if !crate::databases::valid_pr_range(self.query.pr_min, self.query.pr_max) {
            return Err(DomainError::invalid("Invalid PR range"));
        }
        if self
            .query
            .analysis_status
            .as_deref()
            .is_some_and(|v| !crate::databases::ANALYSIS_STATUS_FILTERS.contains(&v))
        {
            return Err(DomainError::invalid("Invalid analysis_status filter"));
        }
        Ok(self)
    }
}

#[derive(Debug, Serialize)]
pub struct PositionAnalysisReadiness {
    pub analysis_required: i64,
    pub unavailable: i64,
    pub first_analysis_required: Option<Uuid>,
}
