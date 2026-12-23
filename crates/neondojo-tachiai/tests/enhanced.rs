#![allow(
    clippy::unwrap_used,
    reason = "clippy.toml exempts only test functions, not their helpers"
)]

mod common;

use neondojo_tachiai::{
    Board, CubeAction, CubeResponse, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Evaluator,
    MatchContext, Met, Scoring, Side,
};
use std::path::PathBuf;
use std::sync::Arc;

fn engine() -> Option<Evaluator> {
    let path = std::env::var_os("BGBLITZ_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME));
    Evaluator::load(&path, DEFAULT_WEIGHT_SET)
        .map_err(common::skipped)
        .ok()
}

fn race() -> Board {
    let mut b = [0; 26];
    b[6] = 1;
    b[24] = -1;
    Board::from_absolute(&b).unwrap()
}

fn scoring(a: i32, b: i32, c: i32, crawford: bool, owner: Option<Side>) -> Scoring {
    Scoring::Match {
        game: MatchContext::new(Arc::new(Met::default()), a, b, c, crawford),
        owner,
    }
}

#[test]
fn enhanced_prices_waiting_when_the_game_must_end_in_two_rolls() {
    let Some(e) = engine() else { return };
    // 11, 12, 13, 14 and 23 fail to bear off. The opponent wins on every reply.
    // 27/36 wins. Waiting wins only one point, a take would win the match.
    for (a, b, c, owner) in [(2, 1, 1, None), (4, 2, 2, Some(Side::White))] {
        let s = scoring(a, b, c, false, owner);
        let x = e
            .analyze_cube_enhanced(&race(), Side::White, 3, &s)
            .unwrap();
        assert_eq!(x.double_pass, Some(1.0));
        assert_eq!(x.double_take, Some(2.0));
        assert_eq!(x.no_double, Some(0.5));
        assert_eq!(x.decision.response, CubeResponse::Pass);
        assert!(x.decision.is_double());
    }
}

#[test]
fn enhanced_preserves_a_guaranteed_gammon() {
    let Some(e) = engine() else { return };
    let mut b = [0; 26];
    b[1] = 1;
    b[24] = -15;
    let s = scoring(2, 1, 1, false, None);
    let x = e
        .analyze_cube_enhanced(&Board::from_absolute(&b).unwrap(), Side::White, 3, &s)
        .unwrap();
    assert_eq!(x.no_double, Some(3.0));
    assert_eq!(x.decision.action, CubeAction::TooGood);
    assert_eq!(x.decision.cubeful, 1.0);
}

#[test]
fn enhanced_respects_score_ownership_and_depth() {
    let Some(e) = engine() else { return };
    for (ply, s) in [
        (1, scoring(2, 1, 1, false, None)),
        (2, scoring(2, 1, 1, false, None)),
        (3, scoring(2, 1, 1, true, None)),
        (3, scoring(3, 1, 1, false, None)),
        (3, scoring(2, 2, 1, false, None)),
        (3, scoring(2, 2, 2, false, Some(Side::White))),
        (3, scoring(4, 2, 2, false, Some(Side::Black))),
        (
            3,
            Scoring::Money {
                cube: neondojo_tachiai::CubeState::CENTRED,
                jacoby: true,
            },
        ),
    ] {
        let o = e.analyze_cube(&race(), Side::White, ply, &s).unwrap();
        assert_eq!(
            e.analyze_cube_enhanced(&race(), Side::White, ply, &s)
                .unwrap(),
            o
        );
    }
}

#[test]
fn enhanced_redoubles_from_blacks_view() {
    let Some(e) = engine() else { return };
    let mut b = [0; 26];
    b[1] = 1;
    b[19] = -1;
    let s = scoring(2, 4, 2, false, Some(Side::Black));
    let x = e
        .analyze_cube_enhanced(&Board::from_absolute(&b).unwrap(), Side::Black, 4, &s)
        .unwrap();
    assert_eq!(x.decision.action, CubeAction::Redouble);
    assert_eq!(x.decision.double_take, Some(0.75));
    assert_eq!(x.decision.no_double, Some(0.375));
    assert_eq!(x.no_double, Some(0.5));
}

#[test]
fn blocked_rolls_preserve_the_next_cube_opportunity() {
    let Some(mut e) = engine() else { return };
    let mut b = [0; 26];
    b[25] = 1;
    b[6] = 5;
    b[19..=24].fill(-2);
    let b = Board::from_absolute(&b).unwrap();
    let s = scoring(2, 1, 1, false, None);
    // White dances on every roll. Black cannot bear off all twelve
    // checkers in one turn. White can still offer the cube on every reply.
    let x = e.analyze_cube_enhanced(&b, Side::White, 3, &s).unwrap();
    assert_eq!(x.decision.response, CubeResponse::Take);
    assert_eq!(x.no_double, x.double_take);
    assert!(x.double_take.unwrap() > -1.0);
    e.set_threads(3);
    assert_eq!(x, e.analyze_cube_enhanced(&b, Side::White, 3, &s).unwrap());
    let deeper = e.analyze_cube_enhanced(&b, Side::White, 4, &s).unwrap();
    assert_eq!(deeper.no_double, deeper.double_take);
    assert_ne!(x.double_take, deeper.double_take);
}

// The rollout fixture contains private game records and stays outside Git.
// See docs/development/testing.md for the schema and the opt-in command.
#[test]
#[ignore = "requires the private 53-position rollout fixture and BGBlitz"]
fn enhanced_against_rollouts() {
    fn loss(nd: f64, dt: f64) -> f64 {
        (dt.min(1.0) - nd).max(0.0)
    }
    let file = std::env::var_os("TACHIAI_ENHANCED_CASES").expect("path to the rollout cases");
    let cases: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(cases.len(), 53);
    let mut evaluator = engine().expect("installed TachiAI weights");
    evaluator.set_threads(4);
    let mut seen = std::collections::HashSet::new();
    let (mut total, mut errors, mut waiting, mut large) = (0.0, 0.0, 0.0, 0);
    for c in &cases {
        let key: [u32; 3] = serde_json::from_value(c["key"].clone()).unwrap();
        assert!(seen.insert(key));
        let b: [i32; 26] = serde_json::from_value(c["b"].clone()).unwrap();
        let board = Board::from_absolute(&b).unwrap();
        let side = match c["p"].as_i64() {
            Some(0) => Side::White,
            Some(1) => Side::Black,
            _ => panic!("invalid player at {key:?}"),
        };
        let owner = match c["own"].as_str() {
            Some("0") => None,
            Some("x") => Some(side),
            _ => panic!("invalid owner at {key:?}"),
        };
        let [ours, theirs, cube] =
            ["ax", "ay", "val"].map(|k| serde_json::from_value::<i32>(c[k].clone()).unwrap());
        assert_eq!(c["craw"], 0);
        let (w, b) = if side == Side::White {
            (ours, theirs)
        } else {
            (theirs, ours)
        };
        let context = scoring(w, b, cube, false, owner);
        let [gnu, sage] =
            ["gnu", "sage"].map(|k| serde_json::from_value::<[f64; 2]>(c[k].clone()).unwrap());
        let target_nd = (gnu[0] + sage[0]) / 2.0;
        let target_dt = (gnu[1] + sage[1]) / 2.0;
        let result = evaluator
            .analyze_cube_enhanced(&board, side, 3, &context)
            .unwrap();
        assert_eq!(result.double_pass, Some(1.0));
        let nd = result.no_double.unwrap();
        let cost = loss(nd, result.double_take.unwrap());
        let error = (cost - loss(target_nd, target_dt)).abs();
        total += cost;
        errors += error;
        waiting += (nd - target_nd).abs();
        if error > 0.020 {
            large += 1;
            eprintln!("{key:?} absolute loss error {error:.6}");
        }
    }
    let n = cases.len() as f64;
    let (mean, mae, nd_mae) = (total / n, errors / n, waiting / n);
    eprintln!(
        "Mean loss {mean:.6}, loss MAE {mae:.6}, waiting MAE {nd_mae:.6}, large errors {large}"
    );
    assert!((0.004..=0.010).contains(&mean));
    assert!(mae < 0.005 && nd_mae < 0.025 && large <= 5);
}
