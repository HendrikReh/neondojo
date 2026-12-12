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
pub const MAX_RIVALS: usize = 8;
/// Latest results shown per rival.
pub const RECENT_RESULTS: usize = 5;
/// Decisions returned for one insight at most.
pub const MAX_INSIGHT_DECISIONS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum InsightPlayer {
    /// A player profile with all its aliases.
    Profile(Uuid),
    /// A virtual profile with all its members.
    Virtual(Uuid),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlayerStatsQuery {
    pub player: InsightPlayer,
    /// First played date counted; `None` counts every match. A match without
    /// a played date counts on the date it was imported.
    pub since: Option<NaiveDate>,
    /// Count only matches played without learning aids: the sides that can
    /// enter a performance rating.
    pub independent_only: bool,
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
    /// Pooled rates over the analysed matches against this rival.
    pub rate: Option<f64>,
    pub opponent_rate: Option<f64>,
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
    /// Rolls left out because their score or rules cannot be evaluated.
    pub skipped_rolls: usize,
}

impl LuckPoint {
    /// The player's luck minus the opponent's.
    pub fn net(&self) -> f64 {
        self.own - self.opponent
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
    /// How the luck was calculated, such as `neongammon_1ply_v1`.
    pub method: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerStats {
    pub record: MatchRecord,
    /// Ascending match length, money play first.
    pub lengths: Vec<LengthStats>,
    /// Most matches first.
    pub rivals: Vec<RivalStats>,
    pub dice: DiceStats,
    pub luck: LuckStats,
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
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThemeInsight {
    pub theme: CheckerTheme,
    /// Checker errors of the theme; `decisions` counts errors, not plays.
    pub own: Rate,
    pub opponent: Rate,
    pub impact: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoteInsight {
    pub note: CoachNote,
    pub own: Rate,
    pub opponent: Rate,
    pub impact: Option<f64>,
}

/// One type of cube error: how often it happened among the decisions where
/// it could.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct CubeErrorCount {
    pub errors: usize,
    pub loss: f64,
    pub opportunities: usize,
}

impl CubeErrorCount {
    pub fn share(&self) -> Option<f64> {
        (self.opportunities > 0).then(|| self.errors as f64 / self.opportunities as f64)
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
    /// Positive when the player doubles too early, negative when too late:
    /// the share of wrong doubles minus the share of missed doubles.
    pub fn doubling(&self) -> Option<f64> {
        Some(self.wrong_doubles.share()? - self.missed_doubles.share()?)
    }

    /// Positive when the player takes too much, negative when they pass too
    /// much: the share of wrong takes minus the share of wrong passes.
    pub fn taking(&self) -> Option<f64> {
        Some(self.wrong_takes.share()? - self.wrong_passes.share()?)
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerInsights {
    pub record: MatchRecord,
    /// The player's matches in the scope, and those with analysed decisions
    /// against an opponent.
    pub matches: usize,
    pub analysed_matches: usize,
    pub own: Rate,
    pub opponent: Rate,
    pub own_checker: Rate,
    pub opponent_checker: Rate,
    pub own_cube: Rate,
    pub opponent_cube: Rate,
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
    fn cube_tendency_compares_shares_of_the_opportunities() {
        let tendency = CubeTendency {
            wrong_doubles: CubeErrorCount {
                errors: 2,
                loss: 0.1,
                opportunities: 20,
            },
            missed_doubles: CubeErrorCount {
                errors: 3,
                loss: 0.3,
                opportunities: 10,
            },
            ..CubeTendency::default()
        };
        assert!((tendency.doubling().unwrap() - (0.1 - 0.3)).abs() < 1e-12);
        assert_eq!(tendency.taking(), None);
    }
}
