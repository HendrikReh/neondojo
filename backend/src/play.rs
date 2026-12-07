//! Durable native GNUbg matches. Each action runs in a bounded isolated process;
//! optimistic revisions fence concurrent requests without holding DB locks.
pub(crate) mod engine_match;
mod external;
mod feedback;
mod forfeit;
mod library;
mod native;
mod neongammon;
mod pause;
mod repo;
mod reports;
mod review_gate;
mod routes;
mod rules_process;
mod service;
mod sqlite;
#[cfg(test)]
pub(crate) mod testing;
pub use feedback::{
    FeedbackOperation, PlayAlternative, PlayAttempt, PlayDecision, PlayFeedbackRequest, PlayMode,
    PlayReview, PlayReviewRequest,
};
use feedback::{analyze_decision, present, should_pause_for_feedback, stage_choice};
pub(crate) use feedback::{default_auto_analysis, default_play_mode, default_threshold};
pub use library::{BOT_DATABASE_ID, PAUSED_MATCHES_DATABASE_ID};
use native::*;
pub(crate) use native::{benchmark_checker_turn, benchmark_external_checker_turn, probe_native};
use repo::*;
pub(crate) use review_gate::ACTIVE_COMPETITION_SQLITE;
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use review_gate::{active_competition_sql, finished_session_sql, review_blocked_sql};
pub(crate) use review_gate::{
    active_competition_sqlite, finished_session_sqlite, require_job_review_available_in,
    require_position_review_available_in, require_review_available_in,
    require_review_available_sqlite, review_blocked,
};
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use review_gate::{
    require_job_review_available, require_review_available, require_review_available_on,
};
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use routes::{PlayDoc, routes};
use service::*;
pub(crate) use service::{
    act_in_session_service, build_history_snapshots, change_mode_service, create_session_service,
    export_session_sgf_service, get_session_service, history_snapshots_service,
    list_sessions_service, named_export, review_session_service, update_feedback_service,
};
pub use service::{compute_checker_turns, live_checker_turns};

#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path, Query};
use crate::{
    api::{ApiError, ApiResult, AppState},
    engine::{Engine, resolve_binary_async},
    engines::EngineId,
    model::Position,
};
use anyhow::{Context, ensure};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{
    Router,
    extract::State,
    http::{StatusCode, header},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::FromRow;
use std::collections::HashMap;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

#[cfg(test)]
pub(crate) fn test_session_json(id: Uuid, overrides: serde_json::Value) -> serde_json::Value {
    let mut value = serde_json::json!({
        "opponent": "bot",
        "manual_dice": false,
        "can_take_back": false,
        "take_back_count": 0,
        "paused": false,
        "engine_snapshots": {
            "rules": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null },
            "bot": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null },
            "analysis": { "engine_id": "gnubg", "gnubg_path": "gnubg", "engine_version": null }
        },
        "library_match_id": null,
        "learning_used": false,
        "game_learning_used": false,
        "money_session_ended": false,
        "match_forfeited": false,
        "review": null,
        "play_mode": "competition",
        "tutor_threshold": 0.04,
        "error_thresholds": { "questionable": 0.005, "error": 0.02, "blunder": 0.08, "large_blunder": 0.12 },
        "training_auto_analysis": false,
        "analysis_plies": 1,
        "pending_decision": null,
        "decisions": [],
        "id": id,
        "version": 1,
        "human_player": 0,
        "human_name": "Human",
        "match_length": 5,
        "bearoff_direction": "right",
        "engine": { "id": "gnubg", "version": "test", "plies": 1 },
        "position": {
            "id": id, "match_uuid": id, "ordinal": 0, "game_no": 1, "ply": 0,
            "player": 0, "dice": [], "board": vec![0; 26],
            "position_id": "", "gnubg_match_id": "", "notation": ""
        },
        "phase": "move",
        "can_double": false,
        "legal_moves": [],
        "history": [],
        "scores": [0, 0],
        "game_no": 1,
        "winner": null,
        "opening": null
    });
    if let (Some(base), Some(extra)) = (value.as_object_mut(), overrides.as_object()) {
        for (key, val) in extra {
            base.insert(key.clone(), val.clone());
        }
    }
    value
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayEngine {
    pub id: String,
    pub version: String,
    /// Checker search depth. The NeonGammon Full Strength preset uses 2-ply for cube decisions.
    pub plies: i32,
    /// Pinned checker selection policy for this session.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub top_two: bool,
    /// Named NeonGammon opponent policy pinned to the match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<crate::engines::NeonGammonDifficulty>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayStep {
    pub from: i32,
    pub to: i32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayMove {
    pub notation: String,
    pub steps: Vec<PlayStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct CheckerTurn {
    pub steps: Vec<PlayStep>,
    /// The die used by each step, in the same order.
    pub dice: Vec<i32>,
}

impl CheckerTurn {
    /// Converts a rules path to the absolute step and die representation used by clients.
    pub fn from_path(path: &crate::backgammon::CheckerPath, player: i32) -> Self {
        let absolute = crate::backgammon::checker_turn_from_path(path, player);
        Self {
            steps: absolute
                .steps
                .into_iter()
                .map(|(from, to)| PlayStep { from, to })
                .collect(),
            dice: absolute.dice,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct LiveCheckerTurn {
    #[serde(flatten)]
    pub turn: CheckerTurn,
    /// Index into this session revision's GNUbg legal move catalog.
    pub move_index: usize,
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
struct CheckerTurnsRequest {
    board: [i32; 26],
    player: i32,
    dice: [i32; 2],
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayHistory {
    pub player: i32,
    pub dice: Vec<i32>,
    pub notation: String,
}
/// Read-only snapshots aligned one-for-one with the saved session history.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayHistorySnapshots {
    pub session_id: Uuid,
    pub version: i64,
    pub items: Vec<PlayHistorySnapshot>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayHistorySnapshot {
    pub index: usize,
    pub game_no: i32,
    pub move_no: i32,
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(examples("checker", "cube", "resign"))
    )]
    pub kind: String,
    pub before: Position,
    pub after: Position,
}
#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Debug, Deserialize)]
struct HistoryQuery {
    version: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PlayPhase {
    OpeningRoll,
    OpeningResult,
    Roll,
    Move,
    DoubleResponse,
    GameOver,
    MatchOver,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct OpeningRoll {
    pub white_die: i32,
    pub black_die: i32,
    pub winner: i32,
    pub rolls: Vec<[i32; 2]>,
}
/// Completed source games, attached after their final played history event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayGameResult {
    pub game_no: i32,
    pub history_index: usize,
    pub result: crate::model::GameResult,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PlayOpponent {
    #[default]
    Bot,
    Human,
}
pub(super) const MAX_TAKE_BACK_DEPTH: usize = 500;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct PlayCheckpoint {
    pub(super) sgf: String,
    pub(super) native_id: String,
    pub(super) position: Position,
    pub(super) phase: PlayPhase,
    pub(super) can_double: bool,
    pub(super) legal_moves: Vec<PlayMove>,
    pub(super) history: Vec<PlayHistory>,
    pub(super) scores: [i32; 2],
    pub(super) game_no: i32,
    pub(super) winner: Option<i32>,
    pub(super) opening: Option<OpeningRoll>,
    pub(super) decisions_len: usize,
    pub(super) learning_used: bool,
    pub(super) game_learning_used: bool,
    pub(super) money_session_ended: bool,
    pub(super) match_forfeited: bool,
}
impl PlayCheckpoint {
    pub(super) fn capture(session: &PlaySession, sgf: &str, native_id: &str) -> Self {
        Self {
            sgf: sgf.to_owned(),
            native_id: native_id.to_owned(),
            position: session.position.clone(),
            phase: session.phase.clone(),
            can_double: session.can_double,
            legal_moves: session.legal_moves.clone(),
            history: session.history.clone(),
            scores: session.scores,
            game_no: session.game_no,
            winner: session.winner,
            opening: session.opening.clone(),
            decisions_len: session.decisions.len(),
            learning_used: session.learning_used,
            game_learning_used: session.game_learning_used,
            money_session_ended: session.money_session_ended,
            match_forfeited: session.match_forfeited,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct StoredPlaySession {
    #[serde(flatten)]
    pub(super) session: PlaySession,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) undo_stack: Vec<PlayCheckpoint>,
}
#[derive(Serialize)]
pub(super) struct StoredPlaySessionRef<'a> {
    #[serde(flatten)]
    pub(super) session: &'a PlaySession,
    #[serde(skip_serializing_if = "slice_is_empty")]
    pub(super) undo_stack: &'a [PlayCheckpoint],
}
fn slice_is_empty<T>(slice: &[T]) -> bool {
    slice.is_empty()
}
pub(super) fn push_take_back_checkpoint(
    session: &PlaySession,
    undo_stack: &mut Vec<PlayCheckpoint>,
    checkpoint: PlayCheckpoint,
) {
    if !session.supports_take_back() {
        return;
    }
    if undo_stack.len() >= MAX_TAKE_BACK_DEPTH {
        let excess = undo_stack.len() + 1 - MAX_TAKE_BACK_DEPTH;
        undo_stack.drain(..excess);
    }
    undo_stack.push(checkpoint);
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlaySession {
    /// Whether the opponent is an engine bot or a second human player.
    #[serde(default)]
    pub opponent: PlayOpponent,
    /// Name of the second human player (side `1 - human_player`) in Human vs Human matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opponent_name: Option<String>,
    /// When true, dice are entered manually before each opening and regular roll.
    #[serde(default)]
    pub manual_dice: bool,
    /// True when at least one committed turn can be undone via `take_back`.
    #[serde(default)]
    pub can_take_back: bool,
    /// Number of committed turns currently available to undo via `take_back`.
    #[serde(default)]
    pub take_back_count: usize,
    /// The saved checkpoint is available for explicit resumption.
    pub paused: bool,
    pub engine_snapshots: PlayEngineSnapshots,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_results: Option<Vec<PlayGameResult>>,
    /// Current linked library entry; projected from the relational session link.
    pub library_match_id: Option<Uuid>,
    pub learning_used: bool,
    pub game_learning_used: bool,
    /// An explicitly closed money session cannot start another game.
    pub money_session_ended: bool,
    /// The human conceded the entire point match.
    pub match_forfeited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_report_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_report_version: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_game_no: Option<i32>,
    pub review: Option<PlayReview>,
    pub play_mode: PlayMode,
    pub tutor_threshold: f64,
    pub error_thresholds: crate::configuration::ErrorThresholds,
    pub training_auto_analysis: bool,
    pub analysis_plies: i32,
    pub pending_decision: Option<PlayDecision>,
    pub decisions: Vec<PlayDecision>,
    pub id: Uuid,
    pub version: i64,
    pub human_player: i32,
    pub human_name: String,
    pub match_length: i32,
    pub bearoff_direction: String,
    pub engine: PlayEngine,
    pub position: Position,
    pub phase: PlayPhase,
    pub can_double: bool,
    pub legal_moves: Vec<PlayMove>,
    /// Interactive paths derived from the saved roll and the rule engine's legal moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legal_turns: Option<Vec<LiveCheckerTurn>>,
    pub history: Vec<PlayHistory>,
    pub scores: [i32; 2],
    pub game_no: i32,
    pub winner: Option<i32>,
    pub opening: Option<OpeningRoll>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct PlayEngineSnapshots {
    pub rules: crate::settings::EngineSnapshot,
    pub bot: crate::settings::EngineSnapshot,
    pub analysis: crate::settings::EngineSnapshot,
}
impl PlaySession {
    fn rules_engine(&self) -> anyhow::Result<Engine> {
        self.engine_snapshots
            .rules
            .engine()?
            .into_rules_engine()
            .map(Engine::interactive)
    }
    fn analysis_engine(&self) -> anyhow::Result<crate::engines::AnalysisEngine> {
        self.engine_snapshots.analysis.engine()
    }
    fn analysis_version(&self) -> &str {
        self.engine_snapshots
            .analysis
            .engine_version
            .as_deref()
            .unwrap_or(&self.engine.version)
    }
    pub fn is_human_vs_human(&self) -> bool {
        self.opponent == PlayOpponent::Human
    }
    pub fn supports_take_back(&self) -> bool {
        self.is_human_vs_human() || self.manual_dice
    }
    pub(super) fn project_take_back(&mut self, undo_depth: usize) {
        let available = self.supports_take_back() && !self.paused && !self.money_session_ended;
        self.take_back_count = if available { undo_depth } else { 0 };
        self.can_take_back = self.take_back_count > 0;
    }
    pub(super) fn restore_checkpoint(&mut self, checkpoint: PlayCheckpoint) -> (String, String) {
        let PlayCheckpoint {
            sgf,
            native_id,
            position,
            phase,
            can_double,
            legal_moves,
            history,
            scores,
            game_no,
            winner,
            opening,
            decisions_len,
            learning_used,
            game_learning_used,
            money_session_ended,
            match_forfeited,
        } = checkpoint;
        self.position = position;
        self.phase = phase;
        self.can_double = can_double;
        self.legal_moves = legal_moves;
        self.legal_turns = None;
        self.history = history;
        self.scores = scores;
        self.game_no = game_no;
        self.winner = winner;
        self.opening = opening;
        self.decisions.truncate(decisions_len);
        self.pending_decision = None;
        self.review = None;
        self.study_report_id = None;
        self.study_report_version = None;
        self.review_game_no = None;
        self.game_results = None;
        self.learning_used = learning_used;
        self.game_learning_used = game_learning_used;
        self.money_session_ended = money_session_ended;
        self.match_forfeited = match_forfeited;
        (sgf, native_id)
    }
    pub fn is_human_turn(&self) -> bool {
        self.is_human_vs_human() || self.position.player == self.human_player
    }
    pub fn bot_name(&self) -> &str {
        crate::engines::display_name(&self.engine.id).unwrap_or("GNUbg")
    }
    pub fn player_name(&self, player: i32) -> &str {
        if player == self.human_player {
            if self.human_name.trim().is_empty() {
                if player == 0 { "White" } else { "Black" }
            } else {
                &self.human_name
            }
        } else if self.is_human_vs_human() {
            self.opponent_name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(if player == 0 { "White" } else { "Black" })
        } else {
            self.bot_name()
        }
    }
    pub fn white_name(&self) -> &str {
        self.player_name(0)
    }
    pub fn black_name(&self) -> &str {
        self.player_name(1)
    }
}
#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct CreatePlaySession {
    /// Play against a bot engine (`bot`, default) or a second human (`human`).
    #[serde(default)]
    pub opponent: PlayOpponent,
    /// Enter opening and turn dice manually instead of using GNUbg's RNG.
    #[serde(default)]
    pub manual_dice: bool,
    pub play_mode: Option<PlayMode>,
    pub tutor_threshold: Option<f64>,
    pub training_auto_analysis: Option<bool>,
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(minimum = 0, maximum = 1)
    )]
    pub human_player: i32,
    /// Zero starts a continuous money-game session; 1..25 starts a point match.
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(minimum = 0, maximum = 25)
    )]
    pub match_length: i32,
    /// Name of the human side for this match only; blank uses the saved player name.
    #[cfg_attr(any(test, feature = "postgres-reference"), schema(max_length = 120))]
    pub human_name: Option<String>,
    /// Name of the second human side in Human vs Human matches; invalid for bot matches.
    #[cfg_attr(any(test, feature = "postgres-reference"), schema(max_length = 120))]
    pub opponent_name: Option<String>,
    /// Bot engine for this match only (`gnubg` or `neongammon`); defaults to the saved play engine.
    pub play_engine: Option<String>,
    /// Bot checker depth for this match only. A named preset pins its own depth.
    pub play_plies: Option<i32>,
    /// Selective 3-ply for NeonGammon's two leading checker candidates.
    pub play_top_two: Option<bool>,
    /// Named NeonGammon opponent policy for this match only.
    pub play_difficulty: Option<crate::engines::NeonGammonDifficulty>,
}

impl CreatePlaySession {
    /// Applies this match's own player name, bot engine and strength over the
    /// saved settings without changing them.
    fn apply_match_choices(&self, settings: &mut crate::settings::AppSettings) -> ApiResult<()> {
        if let Some(name) = self.human_name.as_deref().map(str::trim) {
            if !crate::settings::valid_player_name(name) {
                return Err(ApiError::invalid(crate::settings::PLAYER_NAME_RULE));
            }
            if !name.is_empty() {
                name.clone_into(&mut settings.player_name);
            }
        }
        if self.opponent == PlayOpponent::Human {
            if let Some(name) = self.opponent_name.as_deref().map(str::trim)
                && !crate::settings::valid_player_name(name)
            {
                return Err(ApiError::invalid(crate::settings::PLAYER_NAME_RULE));
            }
            if self.play_engine.is_some()
                || self.play_plies.is_some()
                || self.play_top_two.is_some()
                || self.play_difficulty.is_some()
            {
                return Err(ApiError::invalid(
                    "Bot engine options are not valid for a Human vs Human match",
                ));
            }
            return Ok(());
        }
        if self.opponent_name.is_some() {
            return Err(ApiError::invalid(
                "opponent_name is only valid for a Human vs Human match",
            ));
        }
        if self.play_engine.is_none()
            && self.play_plies.is_none()
            && self.play_top_two.is_none()
            && self.play_difficulty.is_none()
        {
            return Ok(());
        }
        let engine = self
            .play_engine
            .clone()
            .unwrap_or_else(|| settings.play_engine.clone());
        let provider = EngineId::parse(&engine);
        let depths = provider.map_or_else(Vec::new, |provider| provider.depths("play"));
        if let Some(difficulty) = self.play_difficulty
            && (!provider.is_some_and(EngineId::has_difficulty_presets)
                || self.play_top_two == Some(true)
                || self
                    .play_plies
                    .is_some_and(|plies| !difficulty.accepts_checker_plies(plies)))
        {
            return Err(ApiError::invalid(
                "A NeonGammon difficulty preset requires NeonGammon and its own playing depth",
            ));
        }
        let plies = match (self.play_plies, self.play_difficulty) {
            (_, Some(difficulty)) => difficulty.checker_plies(),
            (Some(plies), None) => plies,
            (None, None) => provider
                .and_then(EngineId::play_plies_for_override)
                .filter(|_| engine != settings.play_engine)
                .or_else(|| {
                    depths
                        .contains(&settings.play_plies)
                        .then_some(settings.play_plies)
                })
                .unwrap_or_else(|| depths.first().copied().unwrap_or_default()),
        };
        // A named preset pins its own depth independently of the manual picker.
        if self.play_difficulty.is_none() && !depths.contains(&plies) {
            return Err(ApiError::invalid(
                "Engine or depth is not verified for this purpose",
            ));
        }
        let top_two = self.play_top_two.unwrap_or(false);
        if top_two && !crate::settings::supports_top_two(&engine, plies) {
            return Err(ApiError::invalid(crate::settings::TOP_TWO_PROFILE_ERROR));
        }
        settings.play_engine = engine;
        settings.play_plies = plies;
        settings.play_top_two = top_two;
        Ok(())
    }
}
#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PlayModeRequest {
    pub version: i64,
    pub play_mode: PlayMode,
    pub tutor_threshold: Option<f64>,
}
#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PlayAction {
    OpeningRoll,
    StartOpeningMove,
    Roll,
    Move,
    Pass,
    Double,
    Take,
    Drop,
    Resign,
    ForfeitMatch,
    NextGame,
    EndSession,
    Pause,
    Resume,
    TakeBack,
}
#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct PlayActionRequest {
    pub decision_id: Option<Uuid>,
    pub version: i64,
    pub action: PlayAction,
    #[serde(rename = "move")]
    pub move_index: Option<usize>,
    /// Resign the current game for a single (1), gammon (2), or backgammon (3).
    /// Required for resign; invalid for every other action.
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(minimum = 1, maximum = 3)
    )]
    pub resign_level: Option<i32>,
    /// Manual dice `[die_1, die_2]` (each 1..=6) when `manual_dice` is enabled.
    /// For `opening_roll`, `[white_die, black_die]` must differ.
    #[serde(default)]
    pub dice: Option<[i32; 2]>,
}
