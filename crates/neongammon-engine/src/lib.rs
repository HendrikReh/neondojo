// SPDX-License-Identifier: MPL-2.0
// In-process runtime integration of NeonGammon 6.0.0 Stage 13 (DCFN v6.3)
// from HendrikReh/neongammon (tag v6.0.0, commit 912ddcd0).
// Original work Copyright (C) 2026 Mark Higgins.

//! NeonGammon 6.0.0 (`Stage 13`, `DCFN v6.3`) runtime engine.
//!
//! Compiles and links the pinned NeonGammon v6.0.0 C++ Stage 13 engine
//! (`DirectCubefulEngine`, ARMv8.6-A `i8mm` + FP16 NEON on Apple Silicon M2+)
//! behind a thin C ABI bridge, guarded at runtime by `check_cpu_support()` so
//! Apple M1 machines fail gracefully instead of crashing with `SIGILL`.

#![allow(
    clippy::needless_range_loop,
    reason = "board loops use the point number as well as the index"
)]

pub mod analysis;
pub mod assets;
pub mod board;
pub mod cpu;
pub mod cube;
pub mod dice;
pub mod difficulty;
pub mod moves;
pub mod notation;
pub mod stage13;

pub use analysis::{
    CubeAction, CubeActionRollout, Engine, MAX_PLIES, PostMove, PostMoveRollout, RolloutConfig,
    RolloutControl, ScoredMove,
};
pub use assets::Assets;
pub use board::{Board, STARTING_BOARD};
pub use cpu::{check_cpu_support, supports_stage13_simd};
pub use cube::{CubeContext, CubeDecision, CubeOwner, MatchInfo};
pub use difficulty::{Difficulty, DifficultyPolicy};
pub use notation::move_notation;
pub use stage13::{
    Probs, STAGE13_MODEL_FILENAME, STAGE13_MODEL_SHA256, Stage13Model, nested_probs, simd_backend,
};

/// Errors the engine reports instead of substituting a result.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("{0}")]
    UnsupportedCpu(String),
    #[error("die must be between 1 and 6, got {0}")]
    InvalidDie(i32),
    #[error("invalid board: {0}")]
    InvalidBoard(String),
    #[error("no legal play for dice ({0}, {1}) connects the given boards")]
    UnreachablePlay(i32, i32),
    #[error("invalid cube: {0}")]
    InvalidCube(String),
    #[error("search depth must be between 1 and 4 plies, got {0}")]
    InvalidDepth(u8),
    #[error("invalid match score: {0}")]
    InvalidMatch(String),
    #[error("invalid weight file: {0}")]
    InvalidWeights(String),
    #[error("asset {0} does not match its pinned SHA-256 digest")]
    IntegrityMismatch(String),
    #[error("unknown difficulty {0:?}")]
    InvalidDifficulty(String),
    #[error("invalid rollout settings: {0}")]
    InvalidRollout(String),
    #[error("cannot start the search threads: {0}")]
    Threads(String),
    #[error("the rollout was cancelled")]
    Cancelled,
    #[error("cannot read {0}: {1}")]
    Io(String, #[source] std::io::Error),
}
