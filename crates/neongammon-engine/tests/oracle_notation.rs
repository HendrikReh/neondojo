// SPDX-License-Identifier: MPL-2.0
//! Comparison of the move notation with golden fixtures from the NeonGammon
//! 5.0.0 wheel (`tools/neongammon-rs/generate_notation_fixtures.py`): every
//! legal play of several rolls per position, the play order of the move
//! generator, and boards the generator does not list for the roll: those no
//! legal sequence of the dice reaches are errors (`null` in the fixture).

mod common;

use common::{Mismatches, board, read_fixture};
use neongammon_engine::moves::possible_boards;
use neongammon_engine::{EngineError, move_notation};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    board: Vec<i32>,
    dice: [i32; 2],
    plays: Vec<Vec<i32>>,
    notation: Vec<Option<String>>,
}

#[test]
fn notation_matches_wheel() {
    let fixture: Fixture = read_fixture("notation-5.0.0.json");
    let mut m = Mismatches::default();
    let mut unlisted = 0;
    let mut rejected = 0;
    for case in &fixture.cases {
        let before = board(&case.board);
        let [d1, d2] = case.dice;
        let legal = possible_boards(&before, d1, d2).unwrap();
        for (play, want) in case.plays.iter().zip(&case.notation) {
            let after = board(play);
            unlisted += usize::from(!legal.contains(&after));
            rejected += usize::from(want.is_none());
            let got = match move_notation(&before, &after, d1, d2) {
                Ok(notation) => Some(notation),
                Err(EngineError::UnreachablePlay(..)) => None,
                Err(e) => panic!("{e}"),
            };
            m.check(
                || format!("board {:?} dice {:?} play {play:?}", case.board, case.dice),
                got,
                want.clone(),
            );
        }
    }
    assert!(
        unlisted > rejected,
        "fixture has no unlisted plays the wheel accepts"
    );
    assert!(rejected > 0, "fixture has no rejected plays");
    m.assert_none("notation");
}
