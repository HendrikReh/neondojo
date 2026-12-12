//! Local analysis adapters. GNUbg remains the independent import/rules engine.
pub(crate) mod context;
mod dispatch;
mod game;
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
pub(crate) use native::{
    assets as neongammon_assets, pinned_fingerprint as neongammon_fingerprint,
};
pub use neongammon::{
    EngineFork, NeonGammonCheckerCandidate, NeonGammonCubeDecision, NeonGammonCubeEvaluation,
    NeonGammonDifficulty, NeonGammonEngine, NeonGammonSnapshot,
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
pub(crate) use puretd::{PureTdRollout, PureTdRolloutLine, PureTdRolloutLines, puretd_home};
pub use tachiai::{TachiEngine, TachiSnapshot};
pub(crate) use tachiai::{TachiRollout, TachiRolloutLine, TachiRolloutLines, bgblitz_home};
