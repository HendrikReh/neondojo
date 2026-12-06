// SPDX-License-Identifier: MPL-2.0
//! The stratified rollout dice against the libc++ reference dumper
//! (`tools/neongammon-rs/dice_reference.cpp`).

mod common;

use common::read_fixture;
use neongammon_engine::dice::stratified_dice;
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    seed: u32,
    trials: usize,
    moves: usize,
    lines: Vec<String>,
}

#[test]
fn stratified_dice_match_the_wheel() {
    let fixture: Fixture = read_fixture("dice-4.1.1.json");
    for case in fixture.cases {
        let dice = stratified_dice(case.trials, case.moves, case.seed);
        assert_eq!(dice.len(), case.lines.len());
        for (t, (trial, line)) in dice.iter().zip(&case.lines).enumerate() {
            let got: String = trial.iter().map(|(a, b)| format!("{a}{b}")).collect();
            assert_eq!(&got, line, "seed {} trial {t}", case.seed);
        }
    }
}
