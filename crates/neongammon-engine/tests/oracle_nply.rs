// SPDX-License-Identifier: MPL-2.0
//! Bit-exact comparison of the 2–4 ply analysis with golden fixtures from
//! the NeonGammon 5.0.0 wheel (`tools/neongammon-rs/generate_nply_fixtures.py`).
//!
//! Needs the model files: set `NEONGAMMON_MODELS_DIR` to the wheel's
//! `neongammon/_assets/models`. `NEONGAMMON_MAX_PLIES` (default 4) limits
//! the depths compared; run in release mode for 3 and 4 ply.
//!
//! The engine reports the native probabilities; the analyzer's results pass
//! them through [`nested_probs`] first, and so does the comparison.

mod common;

use common::{Context, Mismatches, board, engine, f32s, f64s, read_fixture};
use neongammon_engine::board::Board;
use neongammon_engine::nn::nested_probs;
use neongammon_engine::{CubeContext, ScoredMove};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    checker_play: Vec<CheckerPlay>,
    cubeless_play: Vec<CheckerPlay>,
    cube_action: Vec<CubeActionCase>,
    post_move: Vec<PostMoveCase>,
    endpoints: Vec<Endpoints>,
}

#[derive(Deserialize)]
struct CubeFixture {
    contexts: Vec<Context>,
}

#[derive(Deserialize)]
struct CheckerPlay {
    board: Vec<i32>,
    dice: [i32; 2],
    #[serde(default)]
    ctx: usize,
    plies: u8,
    force: Vec<Vec<i32>>,
    moves: Vec<Move>,
}

#[derive(Deserialize)]
struct Move {
    board: Vec<i32>,
    equity: String,
    probs: String,
    level: String,
}

#[derive(Deserialize)]
struct CubeActionCase {
    board: Vec<i32>,
    ctx: usize,
    plies: u8,
    probs: String,
    values: String,
    flags: [bool; 3],
}

#[derive(Deserialize)]
struct PostMoveCase {
    board: Vec<i32>,
    ctx: usize,
    plies: u8,
    probs: String,
    equity: String,
}

#[derive(Deserialize)]
struct Endpoints {
    board: Vec<i32>,
    ctx: usize,
    endpoints: Vec<Vec<i32>>,
    moves: Vec<Move>,
}

fn fixture() -> Fixture {
    read_fixture("nply-5.0.0.json")
}

fn contexts() -> Vec<CubeContext> {
    read_fixture::<CubeFixture>("cube-1ply-5.0.0.json")
        .contexts
        .iter()
        .map(Context::cube_context)
        .collect()
}

/// The analyzer's view of native single-precision probabilities.
fn reported(p: &[f32; 5]) -> [f32; 5] {
    nested_probs(p.map(f64::from)).map(|v| v as f32)
}

fn max_plies() -> u8 {
    std::env::var("NEONGAMMON_MAX_PLIES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4)
}

fn compare_moves(m: &mut Mismatches, what: &dyn Fn() -> String, got: &[ScoredMove], want: &[Move]) {
    let got_boards: Vec<Board> = got.iter().map(|mv| mv.board).collect();
    let want_boards: Vec<Board> = want.iter().map(|mv| board(&mv.board)).collect();
    m.check(|| format!("ranking {}", what()), got_boards, want_boards);
    for (mv, want) in got.iter().zip(want) {
        m.bits64(
            || format!("equities {} move {:?}", what(), mv.board),
            &[mv.cubeful_equity, mv.cubeless_equity, mv.equity_diff],
            &f64s(&want.equity),
        );
        m.bits64(
            || format!("probs {} move {:?}", what(), mv.board),
            &nested_probs(mv.probs),
            &f64s(&want.probs),
        );
        m.check(
            || format!("level {} move {:?}", what(), mv.board),
            format!("{}-ply", mv.plies),
            want.level.clone(),
        );
    }
}

#[test]
fn cubeful_checker_play_matches_wheel() {
    let Some(engine) = engine() else { return };
    let ctxs = contexts();
    let mut m = Mismatches::default();
    for case in fixture()
        .checker_play
        .iter()
        .filter(|c| c.plies <= max_plies())
    {
        let force: Vec<Board> = case.force.iter().map(|b| board(b)).collect();
        let moves = engine
            .checker_play(
                &board(&case.board),
                case.dice[0],
                case.dice[1],
                &ctxs[case.ctx],
                case.plies,
                &force,
            )
            .unwrap();
        let what = || {
            format!(
                "{}-ply {:?} {:?} ctx {}",
                case.plies, case.board, case.dice, case.ctx
            )
        };
        compare_moves(&mut m, &what, &moves, &case.moves);
    }
    m.assert_none("cubeful checker play");
}

#[test]
fn cubeless_checker_play_matches_wheel() {
    let Some(engine) = engine() else { return };
    let mut m = Mismatches::default();
    for case in fixture()
        .cubeless_play
        .iter()
        .filter(|c| c.plies <= max_plies())
    {
        let force: Vec<Board> = case.force.iter().map(|b| board(b)).collect();
        let moves = engine
            .checker_play_cubeless(
                &board(&case.board),
                case.dice[0],
                case.dice[1],
                case.plies,
                &force,
            )
            .unwrap();
        let what = || format!("{}-ply {:?} {:?}", case.plies, case.board, case.dice);
        compare_moves(&mut m, &what, &moves, &case.moves);
    }
    m.assert_none("cubeless checker play");
}

#[test]
fn endpoint_scores_match_wheel() {
    let Some(engine) = engine() else { return };
    if max_plies() < 3 {
        return;
    }
    let ctxs = contexts();
    let mut m = Mismatches::default();
    for case in &fixture().endpoints {
        let ends: Vec<Board> = case.endpoints.iter().map(|b| board(b)).collect();
        let moves = engine
            .score_endpoints(&board(&case.board), &ends, &ctxs[case.ctx], 3)
            .unwrap();
        let what = || format!("{:?} ctx {}", case.board, case.ctx);
        compare_moves(&mut m, &what, &moves, &case.moves);
    }
    m.assert_none("endpoint scores");
}

#[test]
fn cube_action_matches_wheel() {
    let Some(engine) = engine() else { return };
    let ctxs = contexts();
    let mut m = Mismatches::default();
    for case in fixture()
        .cube_action
        .iter()
        .filter(|c| c.plies <= max_plies())
    {
        let r = engine
            .cube_action(&board(&case.board), &ctxs[case.ctx], case.plies)
            .unwrap();
        let what = || format!("{}-ply {:?} ctx {}", case.plies, case.board, case.ctx);
        let d = r.decision;
        m.bits32(
            || format!("probs {}", what()),
            &reported(&r.probs),
            &f32s(&case.probs),
        );
        m.bits32(
            || format!("values {}", what()),
            &[
                r.cubeless_equity,
                d.equity_nd,
                d.equity_dt,
                d.equity_dp,
                d.optimal_equity,
                d.equity_dt_unbeavered,
            ],
            &f32s(&case.values),
        );
        m.check(
            || format!("flags {}", what()),
            [d.should_double, d.should_take, d.is_beaver],
            case.flags,
        );
    }
    m.assert_none("cube action");
}

#[test]
fn post_move_analysis_matches_wheel() {
    let Some(engine) = engine() else { return };
    let ctxs = contexts();
    let mut m = Mismatches::default();
    for case in fixture()
        .post_move
        .iter()
        .filter(|c| c.plies <= max_plies())
    {
        let r = engine
            .post_move(&board(&case.board), &ctxs[case.ctx], case.plies)
            .unwrap();
        let what = || format!("{}-ply {:?} ctx {}", case.plies, case.board, case.ctx);
        m.bits32(
            || format!("probs {}", what()),
            &reported(&r.probs),
            &f32s(&case.probs),
        );
        m.bits64(
            || format!("equities {}", what()),
            &[r.cubeless_equity, r.cubeful_equity],
            &f64s(&case.equity),
        );
    }
    m.assert_none("post move");
}
