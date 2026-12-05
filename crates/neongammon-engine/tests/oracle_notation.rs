// SPDX-License-Identifier: MPL-2.0
//! Comparison of the move notation with golden fixtures from the NeonGammon
//! 4.1.0 wheel (`tools/neongammon-rs/generate_notation_fixtures.py`): every
//! legal play of several rolls per position, the play order of the move
//! generator, and boards only the board-difference fallback describes.

mod common;

use common::{Mismatches, board, read_fixture};
use neongammon_engine::move_notation;
use neongammon_engine::moves::possible_boards;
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
    notation: Vec<String>,
}

#[test]
fn notation_matches_wheel() {
    let fixture: Fixture = read_fixture("notation-4.1.0.json");
    let mut m = Mismatches::default();
    let mut fallback = 0;
    for case in &fixture.cases {
        let before = board(&case.board);
        let [d1, d2] = case.dice;
        let legal = possible_boards(&before, d1, d2).unwrap();
        for (play, want) in case.plays.iter().zip(&case.notation) {
            let after = board(play);
            fallback += usize::from(!legal.contains(&after));
            let got = move_notation(&before, &after, d1, d2).unwrap();
            m.check(
                || format!("board {:?} dice {:?} play {play:?}", case.board, case.dice),
                got,
                want.clone(),
            );
        }
    }
    assert!(fallback > 0, "fixture has no fallback plays");
    m.assert_none("notation");
}
