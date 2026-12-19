//! Statistics and insights of one player across their matches.
//!
//! **Stats** count the player's matches (record and win rate per match
//! length, head-to-head rivals), the rolls they and their opponents got, and
//! the luck of those rolls. **Insights** read the decision index of the
//! displayed analyses: how much equity the player loses per decision in each
//! game plan and cube situation, by tactical theme and recurring pattern,
//! measured against the opponents of the same matches.
//!
//! Rates use the performance-rating scale: 500 × the average normalized
//! equity loss per analysed decision. Unlike a PR, they count every analysed
//! decision, including trivial cube turns, and they also read imported
//! analyses. A player's scope is a real profile or a virtual profile
//! ([`player_scope`](crate::player_scope)); a match in which both sides belong
//! to the scope counts in the record but not against an opponent.
use crate::{
    api::AppState,
    checker_themes::{CheckerTheme, CoachNote},
    domain_error::DomainError,
    game_plan::GamePlan,
    recurring_mistakes::MistakeKind,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod luck;
#[cfg(test)]
mod service_tests;
pub(crate) mod sqlite;

/// Rates use the PR scale: 500 × average normalized loss per decision.
pub const RATE_SCALE: f64 = 500.0;
/// Rivals listed in Stats.
pub const MAX_RIVALS: usize = 25;
/// Latest results shown per rival.
pub const RECENT_RESULTS: usize = 5;
/// Decisions returned for one insight at most.
pub const MAX_INSIGHT_DECISIONS: usize = 20;
/// Minimum analysed matches required to report earlier-vs-recent trend deltas.
pub const MIN_TREND_MATCHES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum InsightPlayer {
    /// A player profile with all its aliases.
    Profile(Uuid),
    /// A virtual profile with all its members.
    Virtual(Uuid),
}

/// Match format filter shared by Stats and Insights.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "length", rename_all = "snake_case")]
pub enum MatchFormatFilter {
    #[default]
    All,
    MatchPlay,
    Money,
    ExactLength(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlayerStatsQuery {
    pub player: InsightPlayer,
    /// Exact profile of the displayed, complete native analysis. Absent for all sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_profile: Option<Uuid>,
    /// First played date counted; `None` counts every match. A match without
    /// a played date counts on the date it was imported.
    pub since: Option<NaiveDate>,
    /// Count only matches played without learning aids: the sides that can
    /// enter a performance rating.
    pub independent_only: bool,
    /// Restrict to matches in one library database; `None` counts every database.
    #[serde(default)]
    pub database_id: Option<Uuid>,
    /// Restrict by match format (all, match play, money, or exact match length).
    #[serde(default)]
    pub format: MatchFormatFilter,
    /// Restrict to the most recent `N` matches matching the other filters.
    #[serde(default)]
    pub last_n_matches: Option<usize>,
    /// Compare only matches played against this real profile.
    #[serde(default)]
    pub opponent: Option<Uuid>,
    /// Select the preceding, disjoint last-N window.
    #[serde(default)]
    pub previous_window: bool,
    /// Only library matches added after the training snapshot (Unix microseconds).
    #[serde(default)]
    pub added_after: Option<i64>,
    #[serde(default)]
    pub all_rivals: bool,
}

/// Compact, stable identity for the full rating label (including the engine
/// version, depth and cube rules). The same label can occur in many jobs.
pub fn rating_profile_id(label: &str) -> Uuid {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(label.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hash[..16]);
    Uuid::from_bytes(bytes)
}

impl PlayerStatsQuery {
    /// All-time query for one player with default filters.
    pub fn new(player: InsightPlayer) -> Self {
        Self {
            player,
            rating_profile: None,
            since: None,
            independent_only: false,
            database_id: None,
            format: MatchFormatFilter::All,
            last_n_matches: None,
            opponent: None,
            previous_window: false,
            added_after: None,
            all_rivals: false,
        }
    }
}

/// Count of analysed matches by displayed analysis source.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AnalysisSourceMix {
    pub native_matches: usize,
    pub imported_matches: usize,
}

impl AnalysisSourceMix {
    pub fn total(&self) -> usize {
        self.native_matches + self.imported_matches
    }

    pub fn is_mixed(&self) -> bool {
        self.native_matches > 0 && self.imported_matches > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchOutcome {
    Win,
    Loss,
    /// No recorded winner, or both sides belong to the player.
    Undecided,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MatchRecord {
    pub matches: usize,
    pub wins: usize,
    pub losses: usize,
}

impl MatchRecord {
    /// Share of decided matches won.
    pub fn win_rate(&self) -> Option<f64> {
        let decided = self.wins + self.losses;
        (decided > 0).then(|| self.wins as f64 / decided as f64)
    }
}

/// A loss rate with the decisions behind it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Rate {
    pub decisions: usize,
    /// Sum of normalized equity losses.
    pub loss: f64,
}

impl Rate {
    /// 500 × average loss per decision; `None` without decisions.
    pub fn value(&self) -> Option<f64> {
        (self.decisions > 0).then(|| RATE_SCALE * self.loss / self.decisions as f64)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LengthStats {
    /// 0 is money play.
    pub match_length: i32,
    pub record: MatchRecord,
    /// Matches with analysed decisions of the player.
    pub analysed_matches: usize,
    /// Median per-match rate over all, checker and cube decisions.
    pub median_rate: Option<f64>,
    pub median_checker_rate: Option<f64>,
    pub median_cube_rate: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RivalStats {
    /// The opponent's player profile; `None` for a bot or an uncatalogued name.
    pub profile_id: Option<Uuid>,
    pub name: String,
    pub record: MatchRecord,
    /// Matches against this rival with analysed decisions of the player.
    pub analysed_matches: usize,
    /// Pooled rates over the analysed matches against this rival.
    pub rate: Option<f64>,
    pub opponent_rate: Option<f64>,
    /// Pooled checker and cube rates of the player against this rival.
    pub own_checker_rate: Option<f64>,
    pub own_cube_rate: Option<f64>,
    /// Average net luck per match against this rival (over matches with luck).
    pub avg_net_luck: Option<f64>,
    /// Latest results first.
    pub recent: Vec<MatchOutcome>,
}

/// The 21 distinct rolls, smaller die first: 1-1, 2-1, 2-2, 3-1, …, 6-6.
pub const ROLLS: [[i32; 2]; 21] = {
    let mut rolls = [[0; 2]; 21];
    let mut index = 0;
    let mut high = 1;
    while high <= 6 {
        let mut low = 1;
        while low <= high {
            rolls[index] = [low, high];
            index += 1;
            low += 1;
        }
        high += 1;
    }
    rolls
};

/// The index of a roll in [`ROLLS`], either die order.
pub fn roll_index(die1: i32, die2: i32) -> Option<usize> {
    let (low, high) = (die1.min(die2), die1.max(die2));
    if !(1..=6).contains(&low) || !(1..=6).contains(&high) {
        return None;
    }
    let (low, high) = (low as usize, high as usize);
    Some(high * (high - 1) / 2 + low - 1)
}

/// Pips a roll moves at most: doubles count four times.
pub fn roll_pips(die1: i32, die2: i32) -> i32 {
    if die1 == die2 { 4 * die1 } else { die1 + die2 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DicePhase {
    /// The first roll of each game.
    Opening,
    /// Later rolls while the sides are in contact.
    Contact,
    /// Later rolls once contact is over.
    Race,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RollCounts {
    /// Rolls per entry of [`ROLLS`].
    pub counts: [usize; 21],
    /// Pips of those rolls, doubles counted four times.
    pub pips: usize,
}

impl RollCounts {
    pub fn rolls(&self) -> usize {
        self.counts.iter().sum()
    }

    pub fn average_pips(&self) -> Option<f64> {
        let rolls = self.rolls();
        (rolls > 0).then(|| self.pips as f64 / rolls as f64)
    }

    pub(crate) fn add(&mut self, die1: i32, die2: i32) {
        if let Some(index) = roll_index(die1, die2) {
            self.counts[index] += 1;
            self.pips += roll_pips(die1, die2) as usize;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DicePhaseStats {
    pub phase: DicePhase,
    pub own: RollCounts,
    pub opponent: RollCounts,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiceStats {
    /// Opening, contact and race, in that order.
    pub phases: Vec<DicePhaseStats>,
    /// Games whose opening roll the player and the opponent won.
    pub opening_rolls_won: usize,
    pub opening_rolls_lost: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LuckPoint {
    pub match_id: Uuid,
    pub played: String,
    pub match_length: i32,
    pub games: usize,
    /// Summed luck of the player's and the opponent's rolls, in normalized equity.
    pub own: f64,
    pub opponent: f64,
    /// Evaluated rolls of the player and the opponent in this match.
    pub own_rolls: u32,
    pub opponent_rolls: u32,
    /// Rolls left out because their score or rules cannot be evaluated.
    pub skipped_rolls: usize,
}

impl LuckPoint {
    /// The player's luck minus the opponent's.
    pub fn net(&self) -> f64 {
        self.own - self.opponent
    }

    /// Net luck per 100 evaluated rolls in this match.
    pub fn net_per_100_rolls(&self) -> Option<f64> {
        let rolls = u64::from(self.own_rolls) + u64::from(self.opponent_rolls);
        (rolls > 0).then(|| 100.0 * self.net() / rolls as f64)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LuckStats {
    /// Matches against an opponent in the scope.
    pub matches: usize,
    /// Matches with recorded rolls whose luck is not calculated yet.
    pub pending: usize,
    /// Matches with calculated luck, oldest first.
    pub points: Vec<LuckPoint>,
    /// Total evaluated rolls of the player and the opponent across `points`.
    pub total_own_rolls: u64,
    pub total_opponent_rolls: u64,
    /// Net luck per 100 evaluated rolls across all points.
    pub luck_per_100_rolls: Option<f64>,
    /// How the luck was calculated, such as `neongammon_6.0.0_1ply_v1`.
    pub method: &'static str,
}

/// One match with both analysed error rates (both sides) and calculated luck.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkillVsLuckPoint {
    pub match_id: Uuid,
    pub outcome: MatchOutcome,
    /// Player's overall PR-scale rate for this match.
    pub own_rate: f64,
    /// Opponent's overall PR-scale rate for this match.
    pub opponent_rate: f64,
    /// Player's net luck (`own - opponent`) for this match.
    pub net_luck: f64,
}

impl SkillVsLuckPoint {
    /// Positive when the player had a lower (better) rate than the opponent.
    pub fn skill_advantage(&self) -> f64 {
        self.opponent_rate - self.own_rate
    }
}

/// Summary of matches that have both analysed rates and calculated luck.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SkillVsLuckStats {
    pub paired_matches: usize,
    /// Paired matches where `own_rate < opponent_rate`.
    pub outplayed_matches: usize,
    /// Paired matches won by the player.
    pub won_matches: usize,
    /// Paired matches, oldest first.
    pub points: Vec<SkillVsLuckPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatsMatch {
    pub id: Uuid,
    pub opponent: Option<String>,
    pub opponent_profile: Option<Uuid>,
    pub score: Option<[i32; 2]>,
    pub outcome: MatchOutcome,
    pub own_rate: Option<f64>,
    pub opponent_rate: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerStats {
    pub selection: Vec<StatsMatch>,
    pub unrated: Vec<Uuid>,
    pub record: MatchRecord,
    /// Ascending match length, money play first.
    pub lengths: Vec<LengthStats>,
    /// Most matches first.
    pub rivals: Vec<RivalStats>,
    pub dice: DiceStats,
    pub luck: LuckStats,
    pub skill_vs_luck: SkillVsLuckStats,
    pub analysis_sources: AnalysisSourceMix,
}

/// Pool aliases by profile whenever possible, just as the directory does.
#[derive(PartialEq, Eq, Hash)]
enum RivalKey {
    Profile(Uuid),
    Name(String),
}

fn rival_key(profile: Option<Uuid>, name: &str) -> RivalKey {
    profile.map_or_else(
        || RivalKey::Name(name.trim().to_lowercase()),
        RivalKey::Profile,
    )
}

impl PlayerStats {
    /// Update derived displays using the original scoped rates, without rereading decisions.
    pub fn replace_luck(&mut self, luck: LuckStats) {
        use std::collections::HashMap;
        self.skill_vs_luck = sqlite::skill_vs_luck(&self.selection, &luck);
        let by_id: HashMap<_, _> = self.selection.iter().map(|m| (m.id, m)).collect();
        let mut totals = HashMap::new();
        for point in &luck.points {
            if let Some(m) = by_id.get(&point.match_id) {
                let Some(name) = &m.opponent else {
                    continue;
                };
                let key = rival_key(m.opponent_profile, name);
                let (net, n) = totals.entry(key).or_insert((0.0, 0usize));
                *net += point.net();
                *n += 1;
            }
        }
        for r in &mut self.rivals {
            r.avg_net_luck = totals
                .get(&rival_key(r.profile_id, &r.name))
                .map(|(net, n)| net / *n as f64);
        }
        self.luck = luck;
    }
}

/// A group of decisions compared in Insights: the checker plays of one game
/// plan, or one side of the cube.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsightCategory {
    Opening,
    Racing,
    Attacking,
    Priming,
    Anchoring,
    PureRace,
    /// Decisions whether to double.
    Doubling,
    /// Decisions whether to take a double.
    Taking,
}

impl InsightCategory {
    pub const ALL: [Self; 8] = [
        Self::Opening,
        Self::Racing,
        Self::Attacking,
        Self::Priming,
        Self::Anchoring,
        Self::PureRace,
        Self::Doubling,
        Self::Taking,
    ];

    pub fn game_plan(self) -> Option<GamePlan> {
        match self {
            Self::Opening => Some(GamePlan::Opening),
            Self::Racing => Some(GamePlan::Racing),
            Self::Attacking => Some(GamePlan::Attacking),
            Self::Priming => Some(GamePlan::Priming),
            Self::Anchoring => Some(GamePlan::Anchoring),
            Self::PureRace => Some(GamePlan::PureRace),
            Self::Doubling | Self::Taking => None,
        }
    }

    pub(crate) fn of(question_kind: &str, game_plan: &str) -> Option<Self> {
        match question_kind {
            "cube_offer" => Some(Self::Doubling),
            "cube_response" => Some(Self::Taking),
            "checker" => match GamePlan::parse(game_plan)? {
                GamePlan::Opening => Some(Self::Opening),
                GamePlan::Racing => Some(Self::Racing),
                GamePlan::Attacking => Some(Self::Attacking),
                GamePlan::Priming => Some(Self::Priming),
                GamePlan::Anchoring => Some(Self::Anchoring),
                GamePlan::PureRace => Some(Self::PureRace),
            },
            _ => None,
        }
    }
}

/// What a share of the player's decisions costs or gains against the
/// opponents: the change of the player's overall rate if they played that
/// share at their opponents' rate. Positive values cost rating.
pub fn impact(
    own: Rate,
    opponent: Rate,
    own_base: usize,
    opponent_base: usize,
    own_total: usize,
) -> Option<f64> {
    if own_total == 0 || own_base == 0 || opponent_base == 0 {
        return None;
    }
    let expected = opponent.loss / opponent_base as f64 * own_base as f64;
    Some(RATE_SCALE * (own.loss - expected) / own_total as f64)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryInsight {
    pub category: InsightCategory,
    pub own: Rate,
    pub opponent: Rate,
    /// See [`impact`]; positive values are weaknesses.
    pub impact: Option<f64>,
    /// Own decisions with equity loss >= error threshold.
    pub errors_ge_error: u64,
    /// Own decisions with equity loss >= blunder threshold.
    pub blunders: u64,
    /// Summed equity loss of own blunders.
    pub blunder_loss: f64,
    /// Recent-half PR-scale rate minus earlier-half PR-scale rate (negative = improving).
    pub trend_delta: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThemeInsight {
    pub theme: CheckerTheme,
    /// Checker errors of the theme; `decisions` counts errors, not plays.
    pub own: Rate,
    pub opponent: Rate,
    pub impact: Option<f64>,
    pub errors_ge_error: u64,
    pub opponent_errors_ge_error: u64,
    pub blunders: u64,
    pub blunder_loss: f64,
    /// Recent-half PR-scale loss per checker play minus earlier-half (negative = improving).
    pub trend_delta: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoteInsight {
    pub note: CoachNote,
    pub own: Rate,
    pub opponent: Rate,
    pub impact: Option<f64>,
    pub errors_ge_error: u64,
    pub opponent_errors_ge_error: u64,
    pub blunders: u64,
    pub blunder_loss: f64,
    /// Recent-half PR-scale loss per checker play minus earlier-half (negative = improving).
    pub trend_delta: Option<f64>,
}

/// One type of cube error: how often it happened among the decisions where
/// it could.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CubeErrorCount {
    pub errors: usize,
    pub errors_ge_error: u64,
    pub blunders: u64,
    pub blunder_loss: f64,
    pub loss: f64,
    pub opportunities: usize,
    /// Recent-half PR-scale loss per opportunity minus earlier-half (negative = improving).
    pub trend_delta: Option<f64>,
}

impl CubeErrorCount {
    pub fn share(&self) -> Option<f64> {
        (self.opportunities > 0).then(|| self.errors as f64 / self.opportunities as f64)
    }
}

fn equity_loss_bias(positive: &CubeErrorCount, negative: &CubeErrorCount) -> Option<f64> {
    let total = positive.loss + negative.loss;
    if total > 0.0 {
        Some((positive.loss - negative.loss) / total)
    } else if positive.opportunities > 0 || negative.opportunities > 0 {
        Some(0.0)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CubeTendency {
    pub missed_doubles: CubeErrorCount,
    pub wrong_doubles: CubeErrorCount,
    pub wrong_takes: CubeErrorCount,
    pub wrong_passes: CubeErrorCount,
}

impl CubeTendency {
    /// Equity-loss-weighted doubling bias in `[-1.0, 1.0]`: positive when the
    /// player loses more equity to wrong doubles (doubles too early), negative
    /// when they lose more to missed doubles (doubles too late).
    /// Returns `Some(0.0)` when doubling opportunities exist with zero loss on
    /// both sides, and `None` when there is neither loss nor opportunity.
    pub fn doubling(&self) -> Option<f64> {
        equity_loss_bias(&self.wrong_doubles, &self.missed_doubles)
    }

    /// Equity-loss-weighted taking bias in `[-1.0, 1.0]`: positive when the
    /// player loses more equity to wrong takes (takes too much), negative when
    /// they lose more to wrong passes (passes too much).
    /// Returns `Some(0.0)` when taking opportunities exist with zero loss on
    /// both sides, and `None` when there is neither loss nor opportunity.
    pub fn taking(&self) -> Option<f64> {
        equity_loss_bias(&self.wrong_takes, &self.wrong_passes)
    }

    pub(crate) fn count_mut(&mut self, kind: MistakeKind) -> Option<&mut CubeErrorCount> {
        match kind {
            MistakeKind::MissedDouble => Some(&mut self.missed_doubles),
            MistakeKind::PrematureDouble => Some(&mut self.wrong_doubles),
            MistakeKind::WrongTake => Some(&mut self.wrong_takes),
            MistakeKind::WrongPass => Some(&mut self.wrong_passes),
            MistakeKind::Checker | MistakeKind::UnclassifiedCube => None,
        }
    }
}

/// Match-score bucket of a decision, from the deciding player's perspective.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreSituation {
    Money,
    /// 1-away vs 1-away (double match point).
    Dmp,
    /// 2-away vs >2-away.
    GammonGo,
    /// >2-away vs 2-away.
    GammonSave,
    /// Match play where the deciding player needs more points than the opponent.
    Trailing,
    /// Match play where both sides need the same number of points (other than DMP).
    Even,
    /// Match play where the deciding player needs fewer points than the opponent.
    Leading,
}

impl ScoreSituation {
    pub const ALL: [Self; 7] = [
        Self::Money,
        Self::Dmp,
        Self::GammonGo,
        Self::GammonSave,
        Self::Trailing,
        Self::Even,
        Self::Leading,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Money => "money",
            Self::Dmp => "dmp",
            Self::GammonGo => "gammon_go",
            Self::GammonSave => "gammon_save",
            Self::Trailing => "trailing",
            Self::Even => "even",
            Self::Leading => "leading",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.label() == label)
    }

    pub fn classify(
        match_length: i32,
        away_own: Option<i32>,
        away_opponent: Option<i32>,
    ) -> Option<Self> {
        if match_length == 0 {
            return Some(Self::Money);
        }
        let (own, opp) = (away_own?, away_opponent?);
        if own == 1 && opp == 1 {
            Some(Self::Dmp)
        } else if own == 2 && opp > 2 {
            Some(Self::GammonGo)
        } else if own > 2 && opp == 2 {
            Some(Self::GammonSave)
        } else if own > opp {
            Some(Self::Trailing)
        } else if own == opp {
            Some(Self::Even)
        } else {
            Some(Self::Leading)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScoreSituationInsight {
    pub situation: ScoreSituation,
    pub own: Rate,
    pub opponent: Rate,
    pub own_checker: Rate,
    pub own_cube: Rate,
    pub impact: Option<f64>,
    pub errors_ge_error: u64,
    pub blunders: u64,
    pub blunder_loss: f64,
}

/// Cube decisions in one stage (initial double, redouble, initial take, or recube take).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CubeStageCount {
    pub opportunities: usize,
    pub errors: usize,
    pub errors_ge_error: u64,
    pub blunders: u64,
    pub blunder_loss: f64,
    pub loss: f64,
}

impl CubeStageCount {
    /// 500 × average loss per opportunity; `None` without opportunities.
    pub fn rate(&self) -> Option<f64> {
        (self.opportunities > 0).then(|| RATE_SCALE * self.loss / self.opportunities as f64)
    }

    /// Share of opportunities with equity loss >= error threshold.
    pub fn error_rate(&self) -> Option<f64> {
        (self.opportunities > 0).then(|| self.errors_ge_error as f64 / self.opportunities as f64)
    }
}

/// Initial-cube vs recube breakdown of the player's cube decisions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CubeStageBreakdown {
    /// `cube_offer` when `cube_owner = 'centered'`.
    pub initial_double: CubeStageCount,
    /// `cube_offer` when `cube_owner = 'self'`.
    pub redouble: CubeStageCount,
    /// `cube_response` when `cube_value = 1`.
    pub initial_take: CubeStageCount,
    /// `cube_response` when `cube_value >= 2`.
    pub recube_take: CubeStageCount,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerInsights {
    pub unrated: Vec<Uuid>,
    pub thresholds: crate::configuration::ErrorThresholds,
    pub luck_matches: usize,
    pub luck_pending: usize,
    pub record: MatchRecord,
    /// The player's matches in the scope, and those with analysed decisions
    /// against an opponent.
    pub matches: usize,
    pub analysed_matches: usize,
    pub analysis_sources: AnalysisSourceMix,
    pub own: Rate,
    pub opponent: Rate,
    pub own_checker: Rate,
    pub opponent_checker: Rate,
    pub own_cube: Rate,
    pub opponent_cube: Rate,
    /// Total own errors >= error threshold across all analysed decisions.
    pub errors_ge_error: u64,
    /// Total own blunders (>= blunder threshold) across all analysed decisions.
    pub blunders: u64,
    /// Summed equity loss of own blunders.
    pub blunder_loss: f64,
    /// Own blunders per 100 analysed decisions.
    pub blunder_rate: Option<f64>,
    /// Fraction of total own equity loss coming from blunders (0.0..=1.0).
    pub blunder_loss_share: Option<f64>,
    /// Average net luck per match with calculated luck.
    pub luck_per_match: Option<f64>,
    /// [`InsightCategory::ALL`] order.
    pub categories: Vec<CategoryInsight>,
    /// [`CheckerTheme::ALL`] order.
    pub themes: Vec<ThemeInsight>,
    /// [`CoachNote::ALL`] order.
    pub notes: Vec<NoteInsight>,
    pub cube: CubeTendency,
    pub opponent_cube_tendency: CubeTendency,
    /// [`ScoreSituation::ALL`] order.
    pub score_situations: Vec<ScoreSituationInsight>,
    pub cube_stages: CubeStageBreakdown,
}

/// Which decisions of the player an insight lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum InsightFocus {
    /// Every error of the player.
    All,
    Category(InsightCategory),
    Theme(CheckerTheme),
    Note(CoachNote),
    Cube(MistakeKind),
    Score(ScoreSituation),
    Stage(crate::recurring_mistakes::CubeStage),
}

pub(crate) async fn stats_service(
    state: &AppState,
    query: PlayerStatsQuery,
) -> Result<PlayerStats, DomainError> {
    sqlite::refresh(state.library(), query).await?;
    state
        .library()
        .read(move |db| sqlite::stats(db, query))
        .await
}

pub(crate) async fn insights_service(
    state: &AppState,
    query: PlayerStatsQuery,
) -> Result<PlayerInsights, DomainError> {
    sqlite::refresh(state.library(), query).await?;
    state
        .library()
        .read(move |db| sqlite::insights(db, query))
        .await
}

/// The player's largest errors of one insight, as decision search hits
/// (`DecisionHit` JSON), largest loss first.
pub(crate) async fn decisions_service(
    state: &AppState,
    query: PlayerStatsQuery,
    focus: InsightFocus,
    limit: usize,
) -> Result<Vec<serde_json::Value>, DomainError> {
    if !(1..=MAX_INSIGHT_DECISIONS).contains(&limit) {
        return Err(crate::api::ApiError::invalid(format!(
            "limit must be between 1 and {MAX_INSIGHT_DECISIONS}"
        ))
        .into());
    }
    sqlite::refresh(state.library(), query).await?;
    state
        .library()
        .read(move |db| sqlite::decisions(db, query, focus, limit))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_are_indexed_in_order_either_way_round() {
        assert_eq!(ROLLS[0], [1, 1]);
        assert_eq!(ROLLS[1], [1, 2]);
        assert_eq!(ROLLS[20], [6, 6]);
        for (index, [low, high]) in ROLLS.into_iter().enumerate() {
            assert_eq!(roll_index(low, high), Some(index));
            assert_eq!(roll_index(high, low), Some(index));
        }
        assert_eq!(roll_index(0, 3), None);
        assert_eq!(roll_pips(3, 3), 12);
        assert_eq!(roll_pips(6, 1), 7);
    }

    #[test]
    fn the_average_roll_moves_eight_and_a_sixth_pips() {
        let mut counts = RollCounts::default();
        for die1 in 1..=6 {
            for die2 in 1..=6 {
                counts.add(die1, die2);
            }
        }
        assert_eq!(counts.rolls(), 36);
        assert!((counts.average_pips().unwrap() - 49.0 / 6.0).abs() < 1e-12);
    }

    #[test]
    fn impact_measures_rate_against_the_opponents() {
        // 100 own decisions in the group losing 2.0, opponents lose 1.0 over
        // 100: the player loses 1.0 more over 400 decisions in total.
        let own = Rate {
            decisions: 100,
            loss: 2.0,
        };
        let opponent = Rate {
            decisions: 100,
            loss: 1.0,
        };
        let value = impact(own, opponent, 100, 100, 400).unwrap();
        assert!((value - 500.0 * 1.0 / 400.0).abs() < 1e-12);
        assert_eq!(impact(own, opponent, 100, 0, 400), None);
    }

    #[test]
    fn cube_tendency_uses_equity_loss_weighted_bias() {
        // Reckless doubler: huge wrong doubles across many no-double turns,
        // only 1 small missed double out of 5 opportunities.
        // Old opportunity-share formula gave (5/200 - 1/5) = -0.175 ("Doubles late").
        // Equity-loss bias correctly plots strongly positive ("Doubles early").
        let reckless = CubeTendency {
            wrong_doubles: CubeErrorCount {
                errors: 5,
                loss: 0.80,
                opportunities: 200,
                ..CubeErrorCount::default()
            },
            missed_doubles: CubeErrorCount {
                errors: 1,
                loss: 0.05,
                opportunities: 5,
                ..CubeErrorCount::default()
            },
            ..CubeTendency::default()
        };
        let bias = reckless.doubling().unwrap();
        assert!(bias > 0.0, "expected positive bias, got {bias}");
        assert!((bias - (0.80 - 0.05) / (0.80 + 0.05)).abs() < 1e-12);
        // Only doubling has data: taking returns None for 1D partial plotting.
        assert_eq!(reckless.taking(), None);

        // Zero loss with opportunities returns Some(0.0); no opportunities and no loss returns None.
        let perfect_doubler = CubeTendency {
            wrong_doubles: CubeErrorCount {
                opportunities: 10,
                ..CubeErrorCount::default()
            },
            ..CubeTendency::default()
        };
        assert_eq!(perfect_doubler.doubling(), Some(0.0));
        assert_eq!(perfect_doubler.taking(), None);
        assert_eq!(CubeTendency::default().doubling(), None);
        assert_eq!(CubeTendency::default().taking(), None);

        // Taking axis works symmetrically even when doubling is empty.
        let loose_taker = CubeTendency {
            wrong_takes: CubeErrorCount {
                errors: 3,
                loss: 0.45,
                opportunities: 15,
                ..CubeErrorCount::default()
            },
            wrong_passes: CubeErrorCount {
                errors: 1,
                loss: 0.05,
                opportunities: 20,
                ..CubeErrorCount::default()
            },
            ..CubeTendency::default()
        };
        assert_eq!(loose_taker.doubling(), None);
        assert!((loose_taker.taking().unwrap() - 0.8).abs() < 1e-12);
    }

    #[test]
    fn score_situation_classification_covers_all_buckets() {
        assert_eq!(
            ScoreSituation::classify(0, None, None),
            Some(ScoreSituation::Money)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(1), Some(1)),
            Some(ScoreSituation::Dmp)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(2), Some(5)),
            Some(ScoreSituation::GammonGo)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(5), Some(2)),
            Some(ScoreSituation::GammonSave)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(2), Some(2)),
            Some(ScoreSituation::Even)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(6), Some(4)),
            Some(ScoreSituation::Trailing)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(4), Some(6)),
            Some(ScoreSituation::Leading)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(1), Some(4)),
            Some(ScoreSituation::Leading)
        );
        assert_eq!(
            ScoreSituation::classify(7, Some(4), Some(1)),
            Some(ScoreSituation::Trailing)
        );
    }
}
