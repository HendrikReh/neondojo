//! Filtered, paginated list of one player's analyzed decisions.
//!
//! The list reads the same selected analyses as the mistake groups, so a
//! decision found here can be practiced through the same references.
use super::{
    MistakeKind, MistakePracticeQuestion, kind as mistake_kind, source::SourceDecision,
    validate_loss, validate_player,
};
use crate::domain_error::{DomainError, DomainResult};
use crate::{api::AppState, cube_context::cube_context, game_plan::GamePlan};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 100;
/// Decisions a page may skip: far more than one player has in a large
/// library, so every page the result list offers stays reachable.
const MAX_OFFSET: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Checker,
    CubeOffer,
    CubeResponse,
}

impl DecisionKind {
    fn name(self) -> &'static str {
        match self {
            Self::Checker => "checker",
            Self::CubeOffer => "cube_offer",
            Self::CubeResponse => "cube_response",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CubeStage {
    InitialDouble,
    Redouble,
    InitialTake,
    RecubeTake,
}

impl CubeStage {
    pub const ALL: [Self; 4] = [
        Self::InitialDouble,
        Self::Redouble,
        Self::InitialTake,
        Self::RecubeTake,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::InitialDouble => "initial_double",
            Self::Redouble => "redouble",
            Self::InitialTake => "initial_take",
            Self::RecubeTake => "recube_take",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.label() == label)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionSearchQuery {
    /// Stable player identity and match window for a drill-down from Insights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<crate::player_insights::PlayerStatsQuery>,
    /// Exact player name, ignoring case and surrounding spaces.
    /// Omit or leave blank to search across all players in scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<DecisionKind>,
    /// Only errors of this type; implies a positive loss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mistake_kind: Option<MistakeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_plan: Option<GamePlan>,
    /// Minimum normalized equity loss; 0 includes correct decisions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_loss: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_loss: Option<f64>,
    /// Points the deciding player still needs; match play only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<i32>,
    /// Points the opponent still needs; match play only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opponent_away: Option<i32>,
    /// Cube value before the decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_value: Option<i32>,
    /// self, opponent or centered, relative to the deciding player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_owner: Option<CubeOwnerFilter>,
    /// Order by equity loss; the largest loss comes first by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<LossDirection>,
    /// One-based page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    /// Optional checker tactical theme filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<crate::checker_themes::CheckerTheme>,
    /// Optional checker coach-note bit filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coach_note: Option<crate::checker_themes::CoachNote>,
    /// Optional match-score situation filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score_situation: Option<crate::player_insights::ScoreSituation>,
    /// Inclusive lower bound on `decision_index.played_on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_from: Option<chrono::NaiveDate>,
    /// Inclusive upper bound on `decision_index.played_on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_to: Option<chrono::NaiveDate>,
    /// When true, exclude assisted/bot-assisted matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independent_only: Option<bool>,
    /// Optional Crawford-game filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crawford: Option<bool>,
    /// Optional cube-stage filter (initial double / redouble / initial take / recube take).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_stage: Option<CubeStage>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LossDirection {
    Asc,
    #[default]
    Desc,
}

impl LossDirection {
    /// Both orders follow decision_index_player_loss: descending reads it
    /// forward, ascending reverses every key so it is read backward. The row
    /// number within the match only orders otherwise equal decisions, such as
    /// a checker play and a cube action at the same imported move.
    pub(super) fn order_by(self) -> &'static str {
        match self {
            Self::Desc => "d.equity_loss DESC,d.match_id,d.game_no,d.decision_no,d.seq",
            Self::Asc => {
                "d.equity_loss,d.match_id DESC,d.game_no DESC,d.decision_no DESC,d.seq DESC"
            }
        }
    }
}

/// Native decision-table columns. Other searches keep the loss ordering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DecisionSearchSort {
    Match,
    Dice,
    Move,
    Kind,
    Score,
    Cube,
    Played,
    Best,
    #[default]
    Loss,
    Source,
    GamePlan,
    Theme,
    PlayedOn,
}

impl DecisionSearchSort {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CubeOwnerFilter {
    #[serde(rename = "self")]
    Own,
    Opponent,
    Centered,
}

#[derive(Serialize)]
pub struct DecisionHit {
    #[serde(flatten)]
    pub question: MistakePracticeQuestion,
    pub game_plan: GamePlan,
    /// Error type when the played action was not best.
    pub mistake_kind: Option<MistakeKind>,
    pub played: String,
    pub best: String,
    pub equity_loss: f64,
    /// 0 is money play.
    pub match_length: i32,
    /// Points still needed by the deciding player and the opponent.
    pub away: Option<[i32; 2]>,
    pub crawford: bool,
    pub cube_value: i32,
    /// Absolute color; absent while the cube is centered.
    pub cube_owner: Option<i32>,
    /// True when the practice endpoints accept this reference.
    pub practicable: bool,
}

#[derive(Serialize)]
pub struct DecisionSearchPage {
    pub items: Vec<serde_json::Value>,
    pub total: usize,
    pub page: usize,
    pub limit: usize,
}

pub(super) struct Context {
    pub(super) match_length: i32,
    pub(super) away: Option<[i32; 2]>,
    pub(super) crawford: bool,
    pub(super) cube_value: i32,
    pub(super) cube_owner: Option<i32>,
}

pub(super) fn context(row: &SourceDecision) -> Option<Context> {
    let player = row.decision.player;
    let decoded = cube_context(&row.question.position.gnubg_match_id, player).ok()?;
    let own = usize::try_from(player).ok()?;
    Some(Context {
        match_length: decoded.match_length,
        away: decoded.away.map(|away| [away[own], away[1 - own]]),
        crawford: decoded.crawford,
        cube_value: decoded.cube_value,
        cube_owner: decoded.cube_owner,
    })
}

/// Cube ownership relative to the deciding player.
pub(super) fn owner_filter(context: &Context, player: i32) -> CubeOwnerFilter {
    match context.cube_owner {
        None => CubeOwnerFilter::Centered,
        Some(owner) if owner == player => CubeOwnerFilter::Own,
        Some(_) => CubeOwnerFilter::Opponent,
    }
}

impl CubeOwnerFilter {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Own => "self",
            Self::Opponent => "opponent",
            Self::Centered => "centered",
        }
    }
}

impl DecisionHit {
    pub(super) fn new(row: SourceDecision, context: &Context, practicable: bool) -> Self {
        let error = (row.decision.equity_loss > 0.0).then(|| mistake_kind(&row.decision));
        Self {
            game_plan: row.plan,
            mistake_kind: error,
            match_length: context.match_length,
            away: context.away,
            crawford: context.crawford,
            cube_value: context.cube_value,
            cube_owner: context.cube_owner,
            practicable,
            played: row.decision.played,
            best: row.decision.best,
            equity_loss: row.decision.equity_loss,
            question: row.question,
        }
    }
}

/// One validated decision search: $1 the player's lowercase names (optional), $2 the
/// database, then the filters.
pub(super) struct Search {
    pub(super) report: Option<crate::player_insights::PlayerStatsQuery>,
    pub(super) player: Option<Vec<String>>,
    pub(super) database: Option<Uuid>,
    pub(super) kind: Option<&'static str>,
    pub(super) mistake: Option<&'static str>,
    pub(super) plan: Option<&'static str>,
    pub(super) min_loss: f64,
    pub(super) max_loss: Option<f64>,
    pub(super) away: Option<i32>,
    pub(super) opponent_away: Option<i32>,
    pub(super) cube_value: Option<i32>,
    pub(super) owner: Option<&'static str>,
    pub(super) theme: Option<&'static str>,
    pub(super) score_situation: Option<&'static str>,
    pub(super) coach_note_bit: Option<i64>,
    pub(super) played_from: Option<String>,
    pub(super) played_to: Option<String>,
    pub(super) independent_only: bool,
    pub(super) crawford: Option<bool>,
    pub(super) cube_stage: Option<&'static str>,
    pub(super) direction: LossDirection,
    pub(super) sort: DecisionSearchSort,
    pub(super) page: usize,
    pub(super) limit: usize,
}

impl Search {
    /// A validated request whose `player` (when supplied) holds the one
    /// validated name it asks for; the caller resolves it to the profile's
    /// names, then checks the database. Name resolution cannot refuse, so the
    /// refusals keep their order.
    pub(super) fn validated(q: DecisionSearchQuery) -> DomainResult<Self> {
        let player = match q.player.as_deref() {
            Some(raw) if !raw.trim().is_empty() => Some(vec![validate_player(raw)?]),
            _ => None,
        };
        let min_loss = validate_loss(q.min_loss.or(Some(0.0)))?;
        if q.max_loss
            .is_some_and(|max| !max.is_finite() || max < min_loss)
        {
            return Err(DomainError::invalid(
                "max_loss must be finite and at least min_loss",
            ));
        }
        if let (Some(from), Some(to)) = (q.played_from, q.played_to)
            && from > to
        {
            return Err(DomainError::invalid(
                "played_from must be on or before played_to",
            ));
        }
        if [q.away, q.opponent_away]
            .into_iter()
            .flatten()
            .any(|away| !(1..=64).contains(&away))
            || q.cube_value
                .is_some_and(|value| !crate::backgammon::board::is_valid_cube_value(value))
        {
            return Err(DomainError::invalid(format!(
                "Away scores must be 1 to 64 and the cube value a power of two up to {}",
                crate::backgammon::board::MAX_CUBE_VALUE
            )));
        }
        let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
        let page = q.page.unwrap_or(1);
        let skipped = page
            .checked_sub(1)
            .and_then(|index| index.checked_mul(limit));
        if !(1..=MAX_LIMIT).contains(&limit) || skipped.is_none_or(|skipped| skipped > MAX_OFFSET) {
            return Err(DomainError::invalid(format!(
                "limit must be 1 to {MAX_LIMIT} and page must start within the first {MAX_OFFSET} decisions"
            )));
        }
        Ok(Self {
            report: q.report,
            player,
            database: q.database_id,
            kind: q.kind.map(DecisionKind::name),
            mistake: q.mistake_kind.map(super::history::kind_name),
            plan: q.game_plan.map(crate::position_game_plans::label),
            min_loss,
            max_loss: q.max_loss,
            away: q.away,
            opponent_away: q.opponent_away,
            cube_value: q.cube_value,
            owner: q.cube_owner.map(CubeOwnerFilter::name),
            theme: q.theme.map(crate::checker_themes::CheckerTheme::label),
            score_situation: q
                .score_situation
                .map(crate::player_insights::ScoreSituation::label),
            coach_note_bit: q.coach_note.map(crate::checker_themes::CoachNote::bit),
            played_from: q.played_from.map(|d| d.format("%Y-%m-%d").to_string()),
            played_to: q.played_to.map(|d| d.format("%Y-%m-%d").to_string()),
            independent_only: q.independent_only.unwrap_or(false),
            crawford: q.crawford,
            cube_stage: q.cube_stage.map(CubeStage::label),
            direction: q.direction.unwrap_or_default(),
            sort: DecisionSearchSort::Loss,
            page,
            limit,
        })
    }

    pub(super) fn offset(&self) -> usize {
        (self.page - 1) * self.limit
    }
}

pub(crate) fn validate_search_query(q: &DecisionSearchQuery) -> DomainResult<()> {
    let mut probe = q.clone();
    probe.page = None;
    probe.limit = None;
    let _ = Search::validated(probe)?;
    Ok(())
}

pub(crate) async fn search_decisions_sorted_service(
    s: &AppState,
    q: DecisionSearchQuery,
    sort: DecisionSearchSort,
) -> Result<DecisionSearchPage, crate::domain_error::DomainError> {
    let library = s.library();
    let mut search = Search::validated(q)?;
    search.sort = sort;
    let (items, total, search) = super::sqlite::search(library, search).await?;
    Ok(DecisionSearchPage {
        items,
        total,
        page: search.page,
        limit: search.limit,
    })
}
