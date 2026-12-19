// SPDX-License-Identifier: MPL-2.0
//! Integration tests for NeonGammon 6.0.0 (Stage 13, DCFN v6.3) against the
//! verified `sl_s13_cubeful.dcfn` asset.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use neongammon_engine::{
    Assets, CubeContext, CubeOwner, Difficulty, DifficultyPolicy, EngineError, MatchInfo,
    RolloutConfig, RolloutControl, STARTING_BOARD, move_notation, simd_backend,
};

fn assets_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NEONDOJO_NEONGAMMON_ASSETS") {
        let p = PathBuf::from(dir);
        if p.join("models/sl_s13_cubeful.dcfn").is_file() {
            return Some(p);
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()?
        .parent()?
        .to_path_buf();
    let local = root.join("local-data/neongammon-6.0.0/assets");
    local
        .join("models/sl_s13_cubeful.dcfn")
        .is_file()
        .then_some(local)
}

#[test]
fn stage13_opening_checker_cube_and_long_match() {
    let Some(dir) = assets_dir() else {
        eprintln!("NeonGammon 6.0.0 assets not present; skipping Stage 13 integration test");
        return;
    };
    assert_eq!(simd_backend().unwrap(), "neon_i8mm_fp16");

    let assets = Assets::load(&dir).unwrap();
    assert_eq!(assets.fingerprint(), Assets::pinned_fingerprint());
    let engine = assets.engine().with_search_threads(4).unwrap();

    // Opening 3-1 at 1-ply, 2-ply, 3-ply: 8/5 6/5 is best.
    for plies in [1u8, 2, 3] {
        let moves = engine
            .checker_play(&STARTING_BOARD, 3, 1, &CubeContext::default(), plies, &[])
            .unwrap();
        assert!(!moves.is_empty());
        assert_eq!(moves[0].plies, plies);
        assert_eq!(
            move_notation(&STARTING_BOARD, &moves[0].board, 3, 1).unwrap(),
            "8/5 6/5"
        );
        assert!(moves[0].cubeful_equity.is_finite());
        assert!(moves[0].probs[0] > 0.5 && moves[0].probs[0] < 0.7);
    }

    // Cubeless money evaluation via dead cube works cleanly.
    let cubeless = engine
        .checker_play_cubeless(&STARTING_BOARD, 3, 1, 2, &[])
        .unwrap();
    assert_eq!(
        move_notation(&STARTING_BOARD, &cubeless[0].board, 3, 1).unwrap(),
        "8/5 6/5"
    );

    // Pre-roll cube action at 1-ply and 2-ply.
    for plies in [1u8, 2] {
        let cube = engine
            .cube_action(&STARTING_BOARD, &CubeContext::default(), plies)
            .unwrap();
        assert!(!cube.decision.should_double);
        assert!(cube.decision.equity_nd.is_finite());
        assert!(cube.probs[0] > 0.45 && cube.probs[0] < 0.60);
    }

    // >25-away long match (31-away vs 26-away) succeeds via analytic MET.
    let long_match = CubeContext {
        match_info: MatchInfo::new(31, 26, false).unwrap(),
        jacoby: false,
        beaver: false,
        ..CubeContext::default()
    };
    let moves = engine
        .checker_play(&STARTING_BOARD, 3, 1, &long_match, 2, &[])
        .unwrap();
    assert_eq!(
        move_notation(&STARTING_BOARD, &moves[0].board, 3, 1).unwrap(),
        "8/5 6/5"
    );
    let long_cube = engine.cube_action(&STARTING_BOARD, &long_match, 2).unwrap();
    assert!(long_cube.decision.equity_nd.is_finite());
}

#[test]
fn stage13_rollouts_beaver_and_cancellation() {
    let Some(dir) = assets_dir() else {
        eprintln!("NeonGammon 6.0.0 assets not present; skipping Stage 13 rollout test");
        return;
    };
    let assets = Assets::load(&dir).unwrap();
    let engine = assets.engine().with_search_threads(2).unwrap();
    let cfg = RolloutConfig {
        trials: 36,
        truncation_depth: 5,
        decision_ply: 1,
        truncation_ply: 1,
        late_ply: 1,
        late_threshold: 1,
        seed: 42,
        threads: 2,
    };

    // Cube rollout with progress callback.
    let seen = AtomicUsize::new(0);
    let cb = |done: usize, total: usize| {
        assert_eq!(total, 36);
        seen.fetch_max(done, Ordering::Relaxed);
    };
    let res = engine
        .rollout_cube_action(
            &STARTING_BOARD,
            &CubeContext {
                cube_value: 2,
                owner: CubeOwner::Player,
                ..CubeContext::default()
            },
            &cfg,
            &RolloutControl {
                progress: Some(&cb),
                cancel: None,
            },
        )
        .unwrap();
    assert_eq!(seen.load(Ordering::Relaxed), 36);
    assert!(res.decision.equity_nd.is_finite());
    assert!(res.nd_se >= 0.0);

    // Post-move (checker) rollout.
    let moves = engine
        .checker_play(&STARTING_BOARD, 3, 1, &CubeContext::default(), 1, &[])
        .unwrap();
    let post = engine
        .rollout_post_move(
            &moves[0].board,
            Some(&CubeContext::default()),
            &cfg,
            &RolloutControl::default(),
        )
        .unwrap();
    assert!(post.cubeful_equity.is_finite());
    assert!(post.cubeful_se.unwrap() >= 0.0);

    // Pre-cancelled rollout returns EngineError::Cancelled immediately.
    let cancel = AtomicBool::new(true);
    let err = engine
        .rollout_cube_action(
            &STARTING_BOARD,
            &CubeContext::default(),
            &cfg,
            &RolloutControl {
                progress: None,
                cancel: Some(&cancel),
            },
        )
        .unwrap_err();
    assert!(matches!(err, EngineError::Cancelled));

    // Recalibrated DifficultyPolicy selects legal moves and cube decisions.
    let mut policy = DifficultyPolicy::new(Difficulty::Casual, 42);
    let chosen = policy
        .select_checker_move(&engine, &STARTING_BOARD, 3, 1, &CubeContext::default())
        .unwrap();
    assert!(move_notation(&STARTING_BOARD, &chosen, 3, 1).is_ok());
    let cube_dec = policy
        .cube_decision(&engine, &STARTING_BOARD, &CubeContext::default())
        .unwrap();
    assert!(cube_dec.equity_nd.is_finite());
}
