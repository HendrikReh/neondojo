// SPDX-License-Identifier: MPL-2.0
//! Bit-exact comparison of the 1-ply cubeful analysis with golden fixtures
//! from the NeonGammon 4.1.0 wheel (`tools/neongammon-rs/generate_cube_fixtures.py`).
//!
//! The scalar cube functions need only the fixture. Checker play, cube action
//! and post-move analysis also need the model files: set
//! `NEONGAMMON_MODELS_DIR` to the wheel's `neongammon/_assets/models`.

use std::fmt::Debug;
use std::path::{Path, PathBuf};

use neongammon_engine::bearoff::BearoffDb;
use neongammon_engine::board::Board;
use neongammon_engine::cube::{
    CubeInfo, CubeOwner, cl2cf, cl2cf_money, contact_cube_x, cube_efficiency, get_match_points,
};
use neongammon_engine::match_equity::{MatchInfo, cubeless_mwc, eq2mwc, get_met, mwc2eq};
use neongammon_engine::{CubeContext, Engine, Stage11};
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
struct Context {
    cube_value: i32,
    owner: String,
    away1: i32,
    away2: i32,
    is_crawford: bool,
    jacoby: bool,
    beaver: bool,
    max_cube_value: i32,
}

impl Context {
    fn owner(&self) -> CubeOwner {
        match self.owner.as_str() {
            "centered" => CubeOwner::Centered,
            "player" => CubeOwner::Player,
            "opponent" => CubeOwner::Opponent,
            other => panic!("unknown owner {other}"),
        }
    }

    fn match_info(&self) -> MatchInfo {
        MatchInfo::new(self.away1, self.away2, self.is_crawford).unwrap()
    }

    fn cube_context(&self) -> CubeContext {
        CubeContext {
            cube_value: self.cube_value,
            owner: self.owner(),
            match_info: self.match_info(),
            jacoby: self.jacoby,
            beaver: self.beaver,
            max_cube_value: self.max_cube_value,
        }
    }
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

fn board(v: &[i32]) -> Board {
    v.try_into().expect("26 entries")
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn f32s(hex: &str) -> Vec<f32> {
    bytes(hex)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn f64s(hex: &str) -> Vec<f64> {
    bytes(hex)
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from_le_bytes(*c))
        .collect()
}

fn probs(hex: &str) -> [f32; 5] {
    f32s(hex).try_into().unwrap()
}

fn fixture() -> Fixture {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cube-1ply-4.1.0.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

/// Collects mismatches so one run reports how many cases differ.
#[derive(Default)]
struct Mismatches(Vec<String>, usize);

impl Mismatches {
    fn check<T: PartialEq + Debug>(&mut self, what: impl FnOnce() -> String, got: T, want: T) {
        self.1 += 1;
        if got != want {
            self.0
                .push(format!("{}: got {got:?}, want {want:?}", what()));
        }
    }

    fn bits32(&mut self, what: impl FnOnce() -> String, got: &[f32], want: &[f32]) {
        let g: Vec<u32> = got.iter().map(|x| x.to_bits()).collect();
        let w: Vec<u32> = want.iter().map(|x| x.to_bits()).collect();
        self.1 += 1;
        if g != w {
            self.0
                .push(format!("{}: got {got:?}, want {want:?}", what()));
        }
    }

    fn bits64(&mut self, what: impl FnOnce() -> String, got: &[f64], want: &[f64]) {
        let g: Vec<u64> = got.iter().map(|x| x.to_bits()).collect();
        let w: Vec<u64> = want.iter().map(|x| x.to_bits()).collect();
        self.1 += 1;
        if g != w {
            self.0
                .push(format!("{}: got {got:?}, want {want:?}", what()));
        }
    }

    fn assert_none(self, name: &str) {
        let Self(found, total) = self;
        for m in found.iter().take(12) {
            eprintln!("{name}: {m}");
        }
        assert!(
            found.is_empty(),
            "{name}: {} of {total} checks differ",
            found.len()
        );
    }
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

fn engine() -> Option<Engine> {
    let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
        eprintln!("NEONGAMMON_MODELS_DIR not set: 1-ply analysis comparison skipped");
        return None;
    };
    let dir = PathBuf::from(dir);
    let model = Stage11::load(&dir).unwrap();
    let db = BearoffDb::load(&dir.join(Path::new("../data/bearoff_1sided.db"))).unwrap();
    Some(Engine::new(model, Some(db)))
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
