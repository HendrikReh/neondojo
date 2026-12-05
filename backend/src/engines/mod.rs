//! Local analysis adapters. GNUbg remains the independent import/rules engine.
pub(crate) mod context;
mod dispatch;
mod game;
mod native;
mod process;
mod provider;
mod puretd;
pub(crate) mod replay;
mod sage;
mod tachiai;

pub(crate) use context::{ensure_supported_away, validate_match_id_away};
pub use dispatch::{AnalysisEngine, EngineCost};
pub(crate) use dispatch::{forced_pass, validate_evaluation};
pub(crate) use game::GAME_TIMEOUT;
#[cfg(all(test, unix))]
pub(crate) use process::tests::{
    FakeWorker, assert_reaped, hold_general_worker, hold_workers, unstartable_engine,
};
pub(crate) use process::{DuelWorkers, VerifiedBatch, shutdown_workers};
pub(crate) use provider::{EngineId, display_name};

/// Whether the native engine's assets are installed (not yet verified).
pub(crate) fn native_assets_available() -> bool {
    native::assets_dir().is_some()
}
pub use puretd::{PureTdEngine, PureTdSnapshot};
pub(crate) use puretd::{PureTdRollout, PureTdRolloutLine, PureTdRolloutLines};
use sage::{CheckerScope, CubeScope, cube_request};
pub use sage::{
    EngineFork, RolloutCapabilities, SageCheckerCandidate, SageCubeDecision, SageCubeEvaluation,
    SageDifficulty, SageEngine, SageSnapshot,
};
pub(crate) use sage::{
    RolloutEvaluation, SageOpponentCube, sage_version_has_cubeful_depth, valid_sage_depth,
};
pub use tachiai::{TachiEngine, TachiSnapshot};
pub(crate) use tachiai::{TachiRollout, TachiRolloutLine, TachiRolloutLines};
