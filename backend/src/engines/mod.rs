//! Local analysis adapters. The selected engine supplies evaluations and bot decisions.
mod asset_cache;
pub(crate) mod context;
mod dispatch;
mod game;
mod in_process;
mod native;
mod neongammon;
mod process;
mod provider;
mod puretd;
pub(crate) mod replay;
mod tachiai;

pub(crate) use context::{ensure_supported_away, validate_match_id_away};
pub use dispatch::{AnalysisEngine, EngineCost};
pub(crate) use dispatch::{forced_pass, validate_evaluation};
pub(crate) use game::GAME_TIMEOUT;
pub(crate) use in_process::{Backend, InProcessEngine};
pub(crate) use native::{
    assets as neongammon_assets, pinned_fingerprint as neongammon_fingerprint,
};
pub use neongammon::{
    EngineFork, NeonGammonCheckerCandidate, NeonGammonCubeDecision, NeonGammonCubeEvaluation,
    NeonGammonDifficulty, NeonGammonEngine, NeonGammonSnapshot, UnsupportedNeonGammonProfile,
};
pub(crate) use neongammon::{
    NeonGammonRolloutRequest, neongammon_version_has_cubeful_depth, valid_neongammon_depth,
};
#[cfg(all(test, unix))]
pub(crate) use process::tests::{hold_general_worker, hold_workers, unstartable_engine};
pub(crate) use process::{DuelWorkers, VerifiedBatch, shutdown_workers};
pub(crate) use provider::{EngineId, display_name};

/// Whether the native engine's assets are installed (not yet verified).
pub(crate) fn native_assets_available() -> bool {
    native::assets_dir().is_some()
}
pub use puretd::{PureTdEngine, PureTdSnapshot};
pub(crate) use puretd::{PureTdRollout, puretd_home};
pub use tachiai::{TachiEngine, TachiSnapshot};
pub(crate) use tachiai::{TachiRollout, bgblitz_home};

/// One rolled-out line for the side on roll, normalised to the current
/// cube (EMG in match play).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PairedRolloutLine {
    pub equity: f64,
    pub standard_error: f64,
    /// The cubeless outcomes of the line's games.
    pub probabilities: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PairedRolloutLines {
    pub trials: u32,
    /// The plays in the order they were asked for, or No Double and
    /// Double/Take (Double/Pass is +1 by definition).
    pub lines: Vec<PairedRolloutLine>,
    /// The standard error of the first play's equity minus the second's,
    /// from their difference trial by trial: the plays share their dice.
    pub gap_error: Option<f64>,
}
