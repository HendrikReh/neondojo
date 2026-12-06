// SPDX-License-Identifier: MPL-2.0
//! Bit-exact comparison of the 1-ply cubeful analysis with golden fixtures
//! from the NeonGammon 4.1.1 wheel (`tools/neongammon-rs/generate_cube_fixtures.py`).
//!
//! The scalar cube functions need only the fixture. Checker play, cube action
//! and post-move analysis also need the model files: set
//! `NEONGAMMON_MODELS_DIR` to the wheel's `neongammon/_assets/models`.

mod common;

use common::{Context, Mismatches, board, engine, f32s, f64s, probs, read_fixture};
use neongammon_engine::board::Board;
use neongammon_engine::cube::{
    CubeInfo, cl2cf, cl2cf_money, contact_cube_x, cube_efficiency, get_match_points,
};
use neongammon_engine::match_equity::{cubeless_mwc, eq2mwc, get_met, mwc2eq};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    contexts: Vec<Context>,
    met: String,
    efficiency: Vec<(i32, i32, bool, String)>,
    scalars: Vec<Scalar>,
    checker_play: Vec<CheckerPlay>,
    cube_action: Vec<CubeActionCase>,
    post_move: Vec<PostMoveCase>,
}

#[derive(Deserialize)]
struct Scalar {
    probs: String,
    ctx: usize,
    x: String,
    cl2cf: String,
    money: Option<String>,
    mwc: Option<String>,
    ratios: Option<String>,
    points: Option<String>,
}

#[derive(Deserialize)]
struct CheckerPlay {
    board: Vec<i32>,
    dice: [i32; 2],
    ctx: usize,
    moves: Vec<Move>,
}

#[derive(Deserialize)]
struct Move {
    board: Vec<i32>,
    equity: String,
    probs: String,
}

#[derive(Deserialize)]
struct CubeActionCase {
    board: Vec<i32>,
    ctx: usize,
    probs: String,
    values: String,
    flags: [bool; 3],
}

#[derive(Deserialize)]
struct PostMoveCase {
    board: Vec<i32>,
    ctx: usize,
    probs: String,
    equity: String,
}

fn fixture() -> Fixture {
    read_fixture("cube-1ply-4.1.1.json")
}

#[test]
fn match_equity_table_matches_wheel() {
    let want = f32s(&fixture().met);
    let mut got = Vec::new();
    for a1 in 1..=25 {
        for a2 in 1..=25 {
            for post in [false, true] {
                got.push(get_met(a1, a2, post));
            }
        }
    }
    let mut m = Mismatches::default();
    m.bits32(|| "MET".into(), &got, &want);
    m.assert_none("met");
}

#[test]
fn cube_life_matches_wheel() {
    let mut m = Mismatches::default();
    for (pp, op, race, want) in fixture().efficiency {
        let got = [
            cube_efficiency(race, pp, op),
            contact_cube_x(0.7375, 0.00175, pp, op),
            contact_cube_x(0.7625, 0.00125, pp, op),
        ];
        m.bits32(|| format!("{pp}/{op} race={race}"), &got, &f32s(&want));
    }
    m.assert_none("cube life");
}

#[test]
fn janowski_conversions_match_wheel() {
    let fx = fixture();
    let mut m = Mismatches::default();
    for s in &fx.scalars {
        let c = &fx.contexts[s.ctx];
        let p = probs(&s.probs);
        let x = f32s(&s.x)[0];
        let what = || format!("probs {p:?} ctx {} x {x}", s.ctx);
        // The `cl2cf` binding's CubeInfo: no beaver, default contact life.
        let ci = CubeInfo {
            cube_value: c.cube_value,
            owner: c.owner(),
            match_info: c.match_info(),
            jacoby: c.jacoby,
            max_cube_value: c.max_cube_value,
            ..CubeInfo::default()
        };
        m.bits32(
            || format!("cl2cf {}", what()),
            &[cl2cf(&p, &ci, x)],
            &f32s(&s.cl2cf),
        );
        if let Some(money) = &s.money {
            let got = [false, true].map(|j| cl2cf_money(&p, c.owner(), x, j));
            m.bits32(|| format!("cl2cf_money {}", what()), &got, &f32s(money));
        }
        if let Some(want) = &s.mwc {
            let (a1, a2, cv, craw) = (c.away1, c.away2, c.cube_value, c.is_crawford);
            let mwc = cubeless_mwc(&p, a1, a2, cv, craw);
            let wide = p.map(f64::from);
            let eq = (2.0 * wide[0] - 1.0 + wide[1] - wide[3] + wide[2] - wide[4]) as f32;
            let got = [
                mwc,
                mwc2eq(mwc, a1, a2, cv, craw),
                eq2mwc(eq, a1, a2, cv, craw),
            ];
            m.bits32(|| format!("mwc {}", what()), &got, &f32s(want));
        }
        if let (Some(ratios), Some(points)) = (&s.ratios, &s.points) {
            let r = f32s(ratios);
            let (pc, oc) = get_match_points(
                c.away1,
                c.away2,
                c.cube_value,
                c.is_crawford,
                r[0],
                r[1],
                r[2],
                r[3],
                c.max_cube_value,
            );
            m.bits32(|| format!("points {}", what()), &[pc, oc], &f32s(points));
        }
    }
    m.assert_none("janowski");
}

#[test]
fn checker_play_matches_wheel() {
    let Some(engine) = engine() else { return };
    let fx = fixture();
    let mut m = Mismatches::default();
    for case in &fx.checker_play {
        let b = board(&case.board);
        let ctx = fx.contexts[case.ctx].cube_context();
        let moves = engine
            .checker_play_1ply(&b, case.dice[0], case.dice[1], &ctx)
            .unwrap();
        let what = || format!("{:?} {:?} ctx {}", case.board, case.dice, case.ctx);
        let got: Vec<Board> = moves.iter().map(|mv| mv.board).collect();
        let want: Vec<Board> = case.moves.iter().map(|mv| board(&mv.board)).collect();
        m.check(|| format!("ranking {}", what()), got, want);
        for (mv, want) in moves.iter().zip(&case.moves) {
            m.bits64(
                || format!("equities {} move {:?}", what(), mv.board),
                &[mv.cubeful_equity, mv.cubeless_equity, mv.equity_diff],
                &f64s(&want.equity),
            );
            m.bits32(
                || format!("probs {} move {:?}", what(), mv.board),
                &mv.probs.map(|p| p as f32),
                &f32s(&want.probs),
            );
        }
    }
    m.assert_none("checker play");
}

#[test]
fn cube_action_matches_wheel() {
    let Some(engine) = engine() else { return };
    let fx = fixture();
    let mut m = Mismatches::default();
    for case in &fx.cube_action {
        let ctx = fx.contexts[case.ctx].cube_context();
        let r = engine.cube_action_1ply(&board(&case.board), &ctx).unwrap();
        let what = || format!("{:?} ctx {}", case.board, case.ctx);
        let d = r.decision;
        m.bits32(|| format!("probs {}", what()), &r.probs, &f32s(&case.probs));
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
    let fx = fixture();
    let mut m = Mismatches::default();
    for case in &fx.post_move {
        let ctx = fx.contexts[case.ctx].cube_context();
        let r = engine.post_move_1ply(&board(&case.board), &ctx).unwrap();
        let what = || format!("{:?} ctx {}", case.board, case.ctx);
        m.bits32(|| format!("probs {}", what()), &r.probs, &f32s(&case.probs));
        m.bits64(
            || format!("equities {}", what()),
            &[r.cubeless_equity, r.cubeful_equity],
            &f64s(&case.equity),
        );
    }
    m.assert_none("post move");
}
