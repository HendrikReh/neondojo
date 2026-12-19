//! Live Stage 13 (`NeonGammon 6.0.0`, `DCFN v6.3`) verification tests across
//! checker play (1–4 ply), cube decisions, opponent presets, rollouts, cubeless
//! money play, >25-away matches, and the WC2014 reference match.
//!
//! Run in release with the verified 6.0.0 assets:
//! `cargo test --release -p neondojo --lib native_stage13 -- --ignored --nocapture`.

use super::{
    CheckerRequest, CubeRequest, OpponentCheckerRequest, OpponentCubeRequest, Request,
    ResignationRequest, Response,
};
use crate::engines::context::Context;
use crate::engines::native::Runtime;
use crate::engines::neongammon::{
    CheckerScope, CubeScope, NeonGammonDifficulty, NeonGammonRolloutRequest,
};
use crate::engines::{NeonGammonEngine, NeonGammonSnapshot};
use neongammon_engine::cube::CubeOwner;

fn money_context() -> Context {
    Context {
        cube_value: 1,
        cube_owner: CubeOwner::Centered,
        away1: 0,
        away2: 0,
        is_crawford: false,
        jacoby: true,
        player: 0,
        dice: [0, 0],
        pending_double: false,
        beaver: false,
        max_cube_value: 0,
    }
}

#[test]
#[ignore = "requires the NeonGammon 6.0.0 assets; run in release"]
fn native_stage13_exercises_checker_cube_presets_and_rollouts() {
    let mut profile = NeonGammonSnapshot::native(2, 4);
    let (mut worker, _) = Runtime::initialize(&profile).expect("spawn Stage 13 2-ply runtime");

    let send = |w: &mut Runtime, req: Request| -> Response {
        w.dispatch(&req, &|_, _| {}, &std::sync::atomic::AtomicBool::new(false))
            .expect("runtime request")
            .0
    };

    // Checker play (searched + all legal + top-two).
    for scope in [
        CheckerScope::Searched,
        CheckerScope::AllLegal,
        CheckerScope::BotTopTwo,
    ] {
        let Response::Checker(cands) = send(
            &mut worker,
            Request::Checker(CheckerRequest {
                board: neongammon_engine::STARTING_BOARD,
                dice: [3, 1],
                context: money_context(),
                scope,
            }),
        ) else {
            panic!("expected checker response");
        };
        assert_eq!(cands[0].notation, "8/5 6/5");
    }

    // Cube evaluation and cube decision agree on equities.
    let Response::CubeEvaluation(eval) = send(
        &mut worker,
        Request::Cube(CubeRequest {
            board: neongammon_engine::STARTING_BOARD,
            context: money_context(),
            scope: CubeScope::Evaluation,
        }),
    ) else {
        panic!("expected cube evaluation");
    };
    let Response::CubeDecision(dec) = send(
        &mut worker,
        Request::Cube(CubeRequest {
            board: neongammon_engine::STARTING_BOARD,
            context: money_context(),
            scope: CubeScope::Decision,
        }),
    ) else {
        panic!("expected cube decision");
    };
    assert_eq!(eval.no_double, dec.no_double);
    assert_eq!(eval.take, dec.take);
    assert_eq!(eval.pass, dec.pass);
    assert_eq!(eval.probabilities.len(), 6);

    // Resignation acceptance check: offering a single resignation when ahead
    // is accepted; offering a single resignation when facing a gammon loss is declined.
    let Response::Resignation(res_accept) = send(
        &mut worker,
        Request::Resignation(ResignationRequest {
            board: neongammon_engine::STARTING_BOARD,
            dice: [3, 1],
            context: money_context(),
            level: 1,
        }),
    ) else {
        panic!("expected resignation response");
    };
    assert!(res_accept.accept);

    let mut gammon_trouble = [0; 26];
    gammon_trouble[25] = 2; // 2 mover checkers on the bar, 15 still on board
    gammon_trouble[13] = 13;
    gammon_trouble[24] = -1; // opponent has 1 checker left to bear off -> gammon/BG threat
    let mut no_jacoby = money_context();
    no_jacoby.jacoby = false;
    let Response::Resignation(res_decline) = send(
        &mut worker,
        Request::Resignation(ResignationRequest {
            board: gammon_trouble,
            dice: [0, 0],
            context: no_jacoby,
            level: 1,
        }),
    ) else {
        panic!("expected resignation response");
    };
    assert!(!res_decline.accept);

    // Cube rollout completes with finite equities and SEs.
    let Response::Rollout(rollout) = send(
        &mut worker,
        Request::Rollout(NeonGammonRolloutRequest {
            checker: false,
            board: neongammon_engine::STARTING_BOARD,
            context: money_context(),
            cube_enabled: true,
            beaver: false,
            max_cube_value: 0,
            decision_plies: 1,
            trials: 36,
            truncation_plies: 5,
            seed: 42,
        }),
    ) else {
        panic!("expected rollout response");
    };
    assert_eq!(rollout.trials, 36);
    assert_eq!(rollout.equities.len(), 3);
    assert!(rollout.equities.iter().all(|v| v.is_finite()));

    // Opponent presets (1-ply).
    profile.plies = 1;
    let (mut w1, _) = Runtime::initialize(&profile).expect("spawn Stage 13 1-ply runtime");
    for diff in [
        NeonGammonDifficulty::Beginner,
        NeonGammonDifficulty::Casual,
        NeonGammonDifficulty::Intermediate,
    ] {
        let Response::OpponentChecker(_) = send(
            &mut w1,
            Request::OpponentChecker(OpponentCheckerRequest {
                board: neongammon_engine::STARTING_BOARD,
                dice: [3, 1],
                context: money_context(),
                difficulty: diff,
                seed: 42,
            }),
        ) else {
            panic!("expected opponent checker");
        };
        let Response::OpponentCube(_) = send(
            &mut w1,
            Request::OpponentCube(OpponentCubeRequest {
                board: neongammon_engine::STARTING_BOARD,
                context: money_context(),
                difficulty: diff,
                seed: 42,
            }),
        ) else {
            panic!("expected opponent cube");
        };
    }

    // Cubeless profile succeeds cleanly on money play without Jacoby.
    let mut cubeless = NeonGammonSnapshot::native(2, 2);
    cubeless.cubeless = true;
    let (mut wc, _) = Runtime::initialize(&cubeless).expect("spawn cubeless Stage 13 runtime");
    let mut no_jac = money_context();
    no_jac.jacoby = false;
    let Response::Checker(cands) = send(
        &mut wc,
        Request::Checker(CheckerRequest {
            board: neongammon_engine::STARTING_BOARD,
            dice: [3, 1],
            context: no_jac,
            scope: CheckerScope::Searched,
        }),
    ) else {
        panic!("expected cubeless checker response");
    };
    assert_eq!(cands[0].notation, "8/5 6/5");
}

#[tokio::test]
#[ignore = "requires the NeonGammon 6.0.0 assets; analyses the WC2014 reference match"]
async fn native_stage13_analyzes_reference_match() {
    let profile = NeonGammonEngine::probe(2, 4).await.unwrap();
    let engine = NeonGammonEngine::new(profile).unwrap();
    let replay =
        crate::engines::replay::PreparedMatch::parse(crate::benchmarks::REFERENCE_SGF).unwrap();
    let mut checkers = 0;
    let mut cubes = 0;
    for game_no in 1..=10 {
        let analyzed = engine
            .analyze_prepared_game(&replay, game_no, 2, None)
            .await
            .unwrap();
        checkers += analyzed
            .decisions
            .iter()
            .filter(|d| d.kind == "checker")
            .count();
        cubes += analyzed
            .decisions
            .iter()
            .filter(|d| d.kind == "cube")
            .count();
    }
    assert_eq!((checkers, cubes), (460, 278));
}
