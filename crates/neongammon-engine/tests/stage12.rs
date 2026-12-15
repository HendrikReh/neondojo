// SPDX-License-Identifier: MPL-2.0
//! Tests with the same two verified asset directories used by NeonDojo.
use neongammon_engine::board::{flip, opponent_borne_off, player_borne_off};
use neongammon_engine::cube::{CubeInfo, cube_decision_1ply};
use neongammon_engine::moves::possible_boards;
use neongammon_engine::{
    Assets, Board, CubeContext, CubeOwner, Difficulty, DifficultyPolicy, EngineError, MatchInfo,
    RolloutConfig, RolloutControl, STARTING_BOARD, SnakeCheckpoint,
};
use puretd_nn::{EvalScratch, Model};
use std::path::PathBuf;
use std::sync::LazyLock;

const OPEN31: Board = [
    0, -2, 0, 0, 0, 2, 4, 0, 2, 0, 0, 0, -5, 5, 0, 0, 0, -3, 0, -5, 0, 0, 0, 0, 2, 0,
];
const BARS: Board = [
    1, -1, 0, 0, 0, 0, 4, 0, 3, 0, 0, 0, -5, 5, 0, 0, 0, -3, 0, -5, 0, 0, 0, 0, 2, 1,
];
const SNAKE: Board = [
    0, 0, 2, 2, 0, 0, -1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, -1, 0, -8, 3, 2, 2, 2, -5, 0,
];

fn home() -> PathBuf {
    std::env::var_os("NEONDOJO_PURETD_HOME").unwrap().into()
}

static ASSETS: LazyLock<Option<Assets>> = LazyLock::new(|| {
    let dir = PathBuf::from(std::env::var_os("NEONDOJO_NEONGAMMON_ASSETS")?);
    std::env::var_os("NEONDOJO_PURETD_HOME")?;
    Some(Assets::load_stage12(&dir, &home()).unwrap())
});

#[test]
#[ignore = "timed full search with both pinned asset directories"]
fn stage12_opening_search() {
    let engine = ASSETS
        .as_ref()
        .expect("Stage 12 assets")
        .engine(true)
        .with_search_threads(4)
        .unwrap();
    for depth in 1..=4 {
        let start = std::time::Instant::now();
        let moves = engine
            .checker_play(&STARTING_BOARD, 3, 1, &money(), depth, &[])
            .unwrap();
        eprintln!(
            "{depth}-ply opening on 4 threads took {:?}",
            start.elapsed()
        );
        assert_eq!(moves[0].board, OPEN31);
        assert_eq!(moves[0].plies, depth);
    }
}

fn money() -> CubeContext {
    CubeContext {
        beaver: false,
        ..Default::default()
    }
}

#[test]
fn pinned_assets_perspective_and_snake_routing() {
    assert_ne!(Assets::stage12_fingerprint(), Assets::pinned_fingerprint());
    let Some(assets) = ASSETS.as_ref() else {
        return;
    };
    assert_eq!(assets.fingerprint(), Assets::stage12_fingerprint());
    let engine = assets.engine(false);
    let model = engine.model();
    assert_eq!(model.select(&STARTING_BOARD), 0);
    assert_eq!(model.routing().root_pin_for(&SNAKE), Some(22));
    assert_eq!(model.select(&flip(&SNAKE)), 22);
    let base = Assets::load(&PathBuf::from(
        std::env::var_os("NEONDOJO_NEONGAMMON_ASSETS").unwrap(),
    ))
    .unwrap()
    .engine(false);
    let plays = possible_boards(&SNAKE, 6, 4).unwrap();
    assert_eq!(
        base.candidate_probs(&plays, &SNAKE),
        engine.candidate_probs(&plays, &SNAKE)
    );
    // Independent NumPy forward pass from the original Prob5 export.
    let expected = [
        [0.5543776, 0.17610162, 0.00788549, 0.11905681, 0.00546979],
        [0.4425726, 0.10565909, 0.00411784, 0.16846116, 0.01040039],
    ];
    let rows = engine.candidate_probs(&[OPEN31, BARS], &STARTING_BOARD);
    for ((board, got), want) in [OPEN31, BARS].iter().zip(rows).zip(expected) {
        assert_eq!(got, engine.evaluate_probs(board, &STARTING_BOARD));
        for (p, q) in got.into_iter().zip(want) {
            assert!((p - q).abs() < 2e-6, "{p} vs {q}");
        }
    }
}

fn scalar(model: &Model, board: &Board, turn: i32, owner: usize, offer: bool) -> f32 {
    // Independent PureTD encoding, with the original absolute board and turn.
    let mut x = [0.0; 200];
    puretd_sys::encode_state_slice(
        &puretd_sys::BoardState {
            points: board[1..25].try_into().unwrap(),
            bar: [board[25], board[0]],
            off: [player_borne_off(board), opponent_borne_off(board)],
            turn,
        },
        &mut x,
    );
    x[196 + owner] = 1.0;
    x[199] = f32::from(offer);
    let mut out = [0.0];
    model.forward_single(&x, &mut out, &mut EvalScratch::new(model));
    out[0]
}

#[test]
fn cube_actions_and_checker_values_match_the_native_money_network() {
    let Some(assets) = ASSETS.as_ref() else {
        return;
    };
    let engine = assets.engine(true);
    let model = Model::from_bytes(
        &std::fs::read(home().join("cubeful_money_768_768_512_256_256.bin")).unwrap(),
    )
    .unwrap();
    for (owner, us, them) in [
        (CubeOwner::Centered, 0, 0),
        (CubeOwner::Player, 1, 2),
        (CubeOwner::Opponent, 2, 1),
    ] {
        let cube = CubeContext {
            owner,
            cube_value: if us == 0 { 1 } else { 2 },
            ..money()
        };
        let action = engine.cube_action_1ply(&BARS, &cube).unwrap().decision;
        assert_eq!(action.equity_nd, scalar(&model, &BARS, 0, us, false));
        assert_eq!(action.equity_dt, 2.0 * scalar(&model, &BARS, 0, 2, false));
        if us == 2 {
            assert!(!action.should_double);
        }
        let moves = engine
            .checker_play_1ply(&STARTING_BOARD, 3, 1, &cube)
            .unwrap();
        assert_eq!(moves[0].board, OPEN31);
        for m in moves {
            let expected = -f64::from(scalar(&model, &m.board, 1, them, them != 2));
            assert_eq!(m.cubeful_equity, expected);
            assert_eq!(
                engine
                    .post_move_1ply(&m.board, &cube)
                    .unwrap()
                    .cubeful_equity,
                expected
            );
        }
    }
}

#[test]
fn rules_dead_cube_and_exact_bearoff() {
    let Some(assets) = ASSETS.as_ref() else {
        return;
    };
    let engine = assets.engine(true);
    for cube in [
        CubeContext::default(),
        CubeContext {
            jacoby: false,
            ..money()
        },
        CubeContext {
            max_cube_value: 4,
            ..money()
        },
        CubeContext {
            max_cube_value: 1,
            ..money()
        },
        CubeContext {
            match_info: MatchInfo {
                away1: 3,
                away2: 5,
                is_crawford: false,
            },
            ..money()
        },
        CubeContext {
            match_info: MatchInfo {
                away1: 1,
                away2: 3,
                is_crawford: true,
            },
            ..money()
        },
    ] {
        let a = engine.cube_action_1ply(&OPEN31, &cube).unwrap();
        let ci = CubeInfo {
            jacoby: cube.jacoby && cube.match_info.is_money(),
            beaver: cube.beaver,
            max_cube_value: cube.max_cube_value,
            match_info: cube.match_info,
            ..Default::default()
        };
        assert_eq!(a.decision, cube_decision_1ply(&a.probs, &ci, a.cube_x));
        if cube.max_cube_value == 1 || cube.match_info.is_crawford {
            assert!(!a.decision.should_double);
        }
    }
    let mut race = [0; 26];
    race[1] = 2;
    race[24] = -2;
    assert_eq!(engine.evaluate_probs(&race, &race), [0.0; 5]);
    assert_eq!(
        engine.cube_action_1ply(&race, &money()).unwrap().probs,
        [1., 0., 0., 0., 0.]
    );
    assert_eq!(
        engine
            .post_move_1ply(&race, &money())
            .unwrap()
            .cubeful_equity,
        -1.
    );
    race[1] = 0;
    assert_eq!(engine.evaluate_probs(&race, &race), [1., 0., 0., 0., 0.]);
    let invalid = CubeContext {
        cube_value: 3,
        ..money()
    };
    assert!(matches!(
        engine.cube_action_1ply(&BARS, &invalid),
        Err(EngineError::InvalidCube(_))
    ));
}

#[test]
fn search_depths_difficulty_and_rollouts() {
    let Some(assets) = ASSETS.as_ref() else {
        return;
    };
    let engine = assets.engine(true);
    let parallel = assets.engine(true).with_search_threads(2).unwrap();
    let cube = money();
    let serial = engine
        .checker_play(&STARTING_BOARD, 3, 1, &cube, 2, &[])
        .unwrap();
    assert_eq!(
        serial,
        parallel
            .checker_play(&STARTING_BOARD, 3, 1, &cube, 2, &[])
            .unwrap()
    );
    assert_eq!(serial[0].board, OPEN31);
    let mut race = [0; 26];
    race[3] = 3;
    race[20] = -2;
    for depth in 1..=4 {
        let moves = parallel
            .checker_play(&race, 2, 1, &cube, depth, &[])
            .unwrap();
        assert_eq!(moves[0].plies, depth);
        assert!(
            parallel
                .cube_action(&race, &cube, depth)
                .unwrap()
                .decision
                .optimal_equity
                .is_finite()
        );
    }
    for level in [
        Difficulty::Beginner,
        Difficulty::Casual,
        Difficulty::Intermediate,
        Difficulty::FullStrength,
    ] {
        let mut policy = DifficultyPolicy::with_plies(level, 42, 1, 1).unwrap();
        let pick = policy
            .select_checker_move(&engine, &STARTING_BOARD, 3, 1, &cube)
            .unwrap();
        assert!(serial.iter().any(|m| m.board == pick));
        assert!(
            policy
                .cube_decision(&engine, &OPEN31, &cube)
                .unwrap()
                .optimal_equity
                .is_finite()
        );
    }
    let config = RolloutConfig {
        trials: 4,
        truncation_depth: 2,
        ..Default::default()
    };
    let control = RolloutControl::default();
    let post = engine
        .rollout_post_move(&OPEN31, Some(&cube), &config, &control)
        .unwrap();
    assert!(post.cubeful_equity.is_finite());
    let threaded = RolloutConfig {
        threads: 2,
        ..config
    };
    assert_eq!(
        post,
        engine
            .rollout_post_move(&OPEN31, Some(&cube), &threaded, &control)
            .unwrap()
    );
    engine
        .rollout_cube_action(&OPEN31, &cube, &config, &control)
        .unwrap();
}

#[test]
fn snake_checkpoints_replace_only_the_pinned_expert() {
    check_expert(SnakeCheckpoint::V2, "NEONDOJO_SNAKE_V2_WEIGHTS");
    check_expert(SnakeCheckpoint::V3, "NEONDOJO_SNAKE_V3_WEIGHTS");
    check_expert(SnakeCheckpoint::V4, "NEONDOJO_SNAKE_V4_WEIGHTS");
    check_expert(SnakeCheckpoint::V5, "NEONDOJO_SNAKE_V5_WEIGHTS");
}

fn check_expert(checkpoint: SnakeCheckpoint, variable: &str) {
    let Some(assets) = ASSETS.as_ref() else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("NEONDOJO_NEONGAMMON_ASSETS").unwrap());
    assert!(matches!(
        Assets::load_stage12_snake(
            &dir,
            &home(),
            checkpoint,
            &dir.join("models/sl_s11r_bg_snake.weights.best")
        ),
        Err(EngineError::IntegrityMismatch(_))
    ));
    let Some(path) = std::env::var_os(variable) else {
        return;
    };
    let path = PathBuf::from(path);
    let next = Assets::load_stage12_snake(&dir, &home(), checkpoint, &path).unwrap();
    let wrong = if checkpoint == SnakeCheckpoint::V2 {
        SnakeCheckpoint::V3
    } else {
        SnakeCheckpoint::V2
    };
    assert!(matches!(
        Assets::load_stage12_snake(&dir, &home(), wrong, &path),
        Err(EngineError::IntegrityMismatch(_))
    ));
    assert_eq!(
        next.fingerprint(),
        Assets::stage12_snake_fingerprint(checkpoint)
    );
    if checkpoint == SnakeCheckpoint::V2 {
        assert_eq!(
            next.fingerprint(),
            "307864b45dd7596929f6615a72ca25e0c2b80e519d1534d7236f869dbe89bb76"
        );
    }
    assert_ne!(next.fingerprint(), assets.fingerprint());
    let new = next.engine(true);
    let old = assets.engine(true);
    assert_eq!(
        old.candidate_probs(&[OPEN31], &STARTING_BOARD),
        new.candidate_probs(&[OPEN31], &STARTING_BOARD)
    );
    let plays = possible_boards(&SNAKE, 6, 4).unwrap();
    assert_ne!(
        old.candidate_probs(&plays, &SNAKE),
        new.candidate_probs(&plays, &SNAKE)
    );
    assert_eq!(new.model().routing().root_pin_for(&SNAKE), Some(22));
}

#[test]
fn selective_review_only_checks_a_live_stage12_snake_offer() {
    let Some(assets) = ASSETS.as_ref() else {
        return;
    };
    let engine = assets.engine(true).with_search_threads(2).unwrap();
    let holder = [
        0, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0, 0, 2, 3, 3, 3, 2, 1, 1, 0, 0, 0, 0, -4, -10, 0,
    ];
    let cube = CubeContext::default();
    let eligible = engine
        .cube_action(&holder, &cube, 2)
        .unwrap()
        .decision
        .should_double;
    assert!(eligible);
    for (board, ctx, offer) in [
        (holder, cube, false),
        (flip(&holder), cube, true),
        (STARTING_BOARD, cube, true),
        (
            holder,
            CubeContext {
                owner: CubeOwner::Opponent,
                cube_value: 2,
                ..cube
            },
            true,
        ),
        (
            holder,
            CubeContext {
                max_cube_value: 1,
                ..cube
            },
            true,
        ),
        (
            holder,
            CubeContext {
                jacoby: false,
                ..cube
            },
            true,
        ),
        (
            holder,
            CubeContext {
                match_info: MatchInfo::new(5, 5, false).unwrap(),
                ..cube
            },
            true,
        ),
    ] {
        assert!(
            engine
                .review_snake_double(&board, &ctx, offer)
                .unwrap()
                .is_none()
        );
    }
    let check = engine
        .review_snake_double(&holder, &cube, eligible)
        .unwrap()
        .unwrap();
    let direct = engine
        .rollout_cube_action(
            &holder,
            &cube,
            &RolloutConfig {
                trials: 72,
                truncation_depth: 5,
                ultra_late_threshold: 2,
                ..Default::default()
            },
            &RolloutControl::default(),
        )
        .unwrap();
    assert_eq!(check, direct);
}
