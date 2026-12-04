// SPDX-License-Identifier: MPL-2.0
//! Comparison of the difficulty presets with golden fixtures from the
//! NeonGammon 4.1.0 wheel (`tools/neongammon-rs/generate_difficulty_fixtures.py`):
//! Python's random stream and weighted choices, then whole policies making
//! sequences of checker and cube choices with and without reseeding.
//!
//! The policy comparison needs the model files: set `NEONGAMMON_MODELS_DIR`
//! to the wheel's `neongammon/_assets/models`.

mod common;

use common::{Context, Mismatches, board, engine, f64s, read_fixture};
use neongammon_engine::difficulty::PythonRandom;
use neongammon_engine::{Difficulty, DifficultyPolicy};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    random: Vec<Draws>,
    choices: Vec<Choices>,
    policies: Vec<Policy>,
}

#[derive(Deserialize)]
struct Draws {
    seed: u64,
    values: String,
}

#[derive(Deserialize)]
struct Choices {
    seed: u64,
    weights: String,
    picks: Vec<usize>,
}

#[derive(Deserialize)]
struct Policy {
    difficulty: String,
    checker_plies: u8,
    seed: u64,
    calls: Vec<Call>,
}

#[derive(Deserialize)]
struct Call {
    reseed: Option<u64>,
    board: Vec<i32>,
    ctx: usize,
    dice: Option<[i32; 2]>,
    result: serde_json::Value,
}

#[derive(Deserialize)]
struct Contexts {
    contexts: Vec<Context>,
}

fn fixture() -> Fixture {
    read_fixture("difficulty-4.1.0.json")
}

#[test]
fn python_random_matches_wheel() {
    let f = fixture();
    let mut m = Mismatches::default();
    for d in &f.random {
        let mut rng = PythonRandom::new(d.seed);
        let want = f64s(&d.values);
        let got: Vec<f64> = want.iter().map(|_| rng.random()).collect();
        m.bits64(|| format!("seed {}", d.seed), &got, &want);
    }
    for c in &f.choices {
        let mut rng = PythonRandom::new(c.seed);
        let weights = f64s(&c.weights);
        let got: Vec<usize> = c
            .picks
            .iter()
            .map(|_| rng.choice(&weights).unwrap())
            .collect();
        m.check(
            || format!("seed {} weights {weights:?}", c.seed),
            got,
            c.picks.clone(),
        );
    }
    m.assert_none("python random");
}

#[test]
fn policies_match_wheel() {
    let Some(engine) = engine() else { return };
    let f = fixture();
    let contexts = read_fixture::<Contexts>("cube-1ply-4.1.0.json").contexts;
    let mut m = Mismatches::default();
    let (mut checker_deviations, mut cube_deviations) = (0, 0);
    for (p, policy) in f.policies.iter().enumerate() {
        let difficulty: Difficulty = policy.difficulty.parse().unwrap();
        let cube_plies = if difficulty == Difficulty::FullStrength {
            2
        } else {
            1
        };
        let mut player =
            DifficultyPolicy::with_plies(difficulty, policy.seed, policy.checker_plies, cube_plies)
                .unwrap();
        for (i, call) in policy.calls.iter().enumerate() {
            if let Some(seed) = call.reseed {
                player.reseed(seed);
            }
            let b = board(&call.board);
            let cube = contexts[call.ctx].cube_context();
            let what = || {
                format!(
                    "policy {p} ({} {}-ply seed {}) call {i} board {:?} ctx {} dice {:?}",
                    policy.difficulty,
                    policy.checker_plies,
                    policy.seed,
                    call.board,
                    call.ctx,
                    call.dice
                )
            };
            match call.dice {
                Some([d1, d2]) => {
                    let got = player
                        .select_checker_move(&engine, &b, d1, d2, &cube)
                        .unwrap();
                    let want: Vec<i32> = serde_json::from_value(call.result.clone()).unwrap();
                    let best = engine
                        .checker_play(&b, d1, d2, &cube, policy.checker_plies, &[])
                        .unwrap()
                        .first()
                        .map(|mv| mv.board);
                    checker_deviations += usize::from(best.is_some_and(|best| best != got));
                    m.check(what, got.to_vec(), want);
                }
                None => {
                    let d = player.cube_decision(&engine, &b, &cube).unwrap();
                    let want: [bool; 2] = serde_json::from_value(call.result.clone()).unwrap();
                    let plain = engine.cube_action(&b, &cube, cube_plies).unwrap().decision;
                    cube_deviations += usize::from(
                        plain.should_double != d.should_double
                            || plain.should_take != d.should_take,
                    );
                    m.check(what, [d.should_double, d.should_take], want);
                }
            }
        }
    }
    eprintln!(
        "policies: {checker_deviations} checker and {cube_deviations} cube choices differ from the engine's"
    );
    assert!(
        checker_deviations > 0 && cube_deviations > 0,
        "fixture exercises no randomness"
    );
    m.assert_none("policies");
}
