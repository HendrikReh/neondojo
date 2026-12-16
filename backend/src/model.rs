use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Analysis,
    Dice,
    Match,
    Rollout,
}
impl JobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Analysis => "analysis",
            Self::Dice => "dice",
            Self::Match => "match",
            Self::Rollout => "rollout",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JobResult {
    Analysis(crate::engine::Analysis),
    Dice(crate::engine::Distribution),
    Match(Box<MatchAnalysisSummary>),
    Rollout(Box<crate::position_rollouts::LocalRolloutResult>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchSummary {
    pub id: Uuid,
    /// Whether there is a source match file available.
    pub source_available: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub manual_position: bool,
    pub filename: String,
    pub format: String,
    pub white: String,
    pub black: String,
    pub match_length: i32,
    pub position_count: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameResultReason {
    Single,
    Gammon,
    Backgammon,
    Drop,
    Resignation,
    Recorded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameResult {
    /// 0 is White; 1 is Black.
    pub winner: i32,
    pub points: i32,
    /// Accepted cube value, before any declined offer.
    pub cube: i32,
    /// Only present when the source supports this cube calculation.
    pub multiplier: Option<i32>,
    pub reason: GameResultReason,
    pub scores_after: [i32; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchGame {
    /// Whether the game rules allow a doubling cube, independently of ownership and score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Terminal source evidence, an explicit award, or an unambiguous delta established by both explicit next-game scores.
    pub result: Option<GameResult>,
    pub game_no: i32,
    pub position_count: i32,
    pub white_score: i32,
    pub black_score: i32,
    pub crawford: bool,
}

pub(crate) fn default_cube_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Position {
    /// Source rule retained with portable practice positions when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cube_enabled: Option<bool>,
    pub id: Uuid,
    pub match_uuid: Uuid,
    pub ordinal: i32,
    pub game_no: i32,
    pub ply: i32,
    pub player: i32,
    pub dice: Vec<i32>,
    pub board: Vec<i32>,
    pub position_id: String,
    pub gnubg_match_id: String,
    pub notation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    /// Immutable provider, installation and model identity captured at submission.
    pub engine_snapshot: crate::settings::EngineSnapshot,
    pub id: Uuid,
    pub position_uuid: Option<Uuid>,
    pub match_uuid: Option<Uuid>,
    /// Source game number for a single-game match analysis; null means the whole match.
    pub game_no: Option<i32>,
    pub total_games: i32,
    pub completed_games: i32,
    pub kind: String,
    /// Depth in NeonDojo's ply convention; 1-ply is the raw evaluation.
    pub plies: i32,
    pub status: String,
    pub progress: i32,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
    pub attempts: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct AnalysisComparisonRun {
    #[serde(flatten)]
    pub job: Job,
    /// Selected game's checkpoint from a whole-match analysis.
    pub game_summary: Option<MatchAnalysisSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobEvent {
    pub id: i64,
    pub job_id: Uuid,
    pub event: String,
    pub data: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

/// JSON encoded in the `data:` line of each job SSE message.
#[derive(Debug, Serialize)]
pub struct JobProgress {
    pub status: JobStatus,
    pub progress: i32,
    pub error: Option<String>,
    pub attempt: Option<i32>,
    pub total_games: Option<i32>,
    pub completed_games: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ImportResponse {
    pub r#match: MatchSummary,
    pub duplicate: bool,
    /// Source irregularities the importer resolved explicitly.
    pub warnings: Vec<ImportWarning>,
}

/// An irregularity in the source file that the import kept visible instead
/// of rejecting the whole match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportWarningKind {
    /// The source marks a played checker move as illegal. The import keeps the
    /// position recorded after it as a setup and stores no decision for it.
    IllegalPlayReplaced,
    /// The game starts from a recorded position instead of the opening setup.
    CustomStartPosition,
    /// The game has no result because the next game starts without its footer.
    UnfinishedGame,
    /// A MAT move is not legal in the replayed position. The game ends before
    /// it without a result; later games are imported from their headers.
    IllegalPlayTruncated,
    /// A MAT move cannot be read. The game ends before it without a result;
    /// later games are imported from their headers.
    UnreadablePlayTruncated,
    /// The game header's score differs from the previous game's result. The
    /// recorded header score is used.
    ScoreMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportWarning {
    pub kind: ImportWarningKind,
    pub game_no: i32,
    /// Checker move number as counted in the source file.
    pub source_ply: Option<i32>,
    /// One-based line of a text source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_line: Option<i32>,
    /// The rejected source text, trimmed and shortened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_text: Option<String>,
    /// White and Black score that follows from the previous game's result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_score: Option<[i32; 2]>,
    /// White and Black score recorded in the game header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_score: Option<[i32; 2]>,
}

impl ImportWarning {
    /// A warning located by game and source move number only.
    pub fn at(kind: ImportWarningKind, game_no: i32, source_ply: Option<i32>) -> Self {
        Self {
            kind,
            game_no,
            source_ply,
            source_line: None,
            source_text: None,
            expected_score: None,
            recorded_score: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MatchPage {
    pub items: Vec<MatchSummary>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionPage {
    pub items: Vec<Position>,
    /// Opaque cursor; continue with the same filters.
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiceCount {
    pub dice: [i32; 2],
    pub count: i64,
    #[serde(default)]
    pub player_counts: [i64; 2],
    pub expected_probability: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiceStats {
    pub total: i64,
    #[serde(default)]
    pub player_totals: [i64; 2],
    pub rolls: Vec<DiceCount>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerAnalysisSummary {
    pub player: i32,
    pub checker_decisions: i32,
    pub cube_decisions: i32,
    pub forced_moves: i32,
    pub unavailable: i32,
    pub doubtful: i32,
    pub bad: i32,
    pub very_bad: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub blunder: i32,
    /// Sum of normalized equity losses, not a performance rating (PR).
    pub checker_equity_loss: f64,
    pub cube_equity_loss: f64,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchAnalysisSummary {
    pub engine: String,
    pub plies: i32,
    pub total_games: i32,
    pub completed_games: i32,
    pub total_moves: i32,
    pub analyzed_moves: i32,
    pub players: [PlayerAnalysisSummary; 2],
    /// Normalized loss and non-trivial decision denominator for the selected engine.
    /// Missing for legacy results or if any analyzed game lacks native statistics.
    #[serde(default)]
    pub performance_rating: Option<PerformanceRatingSummary>,
    /// Optional derived counts for fast projection, absent from older jobs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xg_counts_v1: Option<crate::match_analysis::xg::Counts>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceRatingSummary {
    /// One-point adjustment applies to PR only, never to the saved equity.
    #[serde(
        default = "unit_multiplier",
        skip_serializing_if = "is_unit_multiplier"
    )]
    pub multiplier: f64,
    /// 500 × normalized loss / (unforced checker + close/actual cube).
    /// Distinguish GNUbg's exported totals from NeonDojo's replay-based calculation.
    pub method: String,
    pub profile: String,
    /// Number of games contributing complete native statistics.
    pub games: i32,
    pub players: [PlayerPerformanceRating; 2],
}

fn unit_multiplier() -> f64 {
    1.0
}
fn is_unit_multiplier(value: &f64) -> bool {
    *value == 1.0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerPerformanceRating {
    pub player: i32,
    /// Null if the native denominator is zero; lower values indicate less equity lost.
    pub value: Option<f64>,
    pub normalized_equity_loss: f64,
    pub unforced_checker_moves: i32,
    pub close_cube_decisions: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MoveAnalysis {
    pub id: i64,
    /// Imported board before this checker move; cube-only decisions have no checker board.
    pub position_uuid: Option<Uuid>,
    pub game_no: i32,
    #[serde(flatten)]
    pub decision: crate::match_analysis::Decision,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MoveAnalysisPage {
    pub items: Vec<MoveAnalysis>,
    pub next_cursor: Option<i64>,
}

/// Decision severity for normalized equity loss. Existing category identifiers are retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveSeverity {
    None,
    Doubtful,
    Bad,
    Blunder,
    VeryBad,
}

impl MoveSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Doubtful => "doubtful",
            Self::Bad => "bad",
            Self::Blunder => "blunder",
            Self::VeryBad => "very_bad",
        }
    }
}
