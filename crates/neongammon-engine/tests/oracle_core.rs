// SPDX-License-Identifier: MPL-2.0
//! Bit-exact comparison with golden fixtures from the NeonGammon 5.0.0 wheel
//! (`tools/neongammon-rs/generate_fixtures.py`).
//!
//! Move generation, routing and encodings need only the fixture. Network
//! outputs also need the 5.0.0 model files: set `NEONGAMMON_MODELS_DIR` to the
//! wheel's `neongammon/_assets/models` directory.

use std::path::PathBuf;

use neongammon_engine::Stage11;
use neongammon_engine::board::Board;
use neongammon_engine::encoding::{extended_contact_inputs, tesauro_inputs};
use neongammon_engine::moves::{possible_boards, possible_boards_unsorted};
use neongammon_engine::nn::clamp_probs_to_board;
use neongammon_engine::routing::RoutingManifest;
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    positions: Vec<Position>,
}

#[derive(Deserialize)]
struct Position {
    board: Vec<i32>,
    dice: [i32; 2],
    moves_unsorted: Vec<Vec<i32>>,
    slot: usize,
    tesauro: String,
    extended: String,
    post_move: Vec<i32>,
    post_move_probs: String,
}

fn board(v: &[i32]) -> Board {
    v.try_into().expect("26 entries")
}

fn floats(hex: &str) -> Vec<u32> {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn to_bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn fixture() -> Fixture {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/core-5.0.0.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn move_generation_matches_wheel_order() {
    let mut out = Vec::new();
    for p in fixture().positions {
        let b = board(&p.board);
        possible_boards_unsorted(&b, p.dice[0], p.dice[1], &mut out).unwrap();
        let expected: Vec<Board> = p.moves_unsorted.iter().map(|m| board(m)).collect();
        assert_eq!(
            out, expected,
            "unsorted moves for {:?} {:?}",
            p.board, p.dice
        );
        // The wheel's sorted API is the lexicographic order of the same set
        // (asserted when the fixture is generated).
        let mut sorted = expected.clone();
        sorted.sort();
        assert_eq!(possible_boards(&b, p.dice[0], p.dice[1]).unwrap(), sorted);
    }
}

#[test]
fn routing_matches_wheel() {
    let routing = RoutingManifest::stage11_phased();
    for p in fixture().positions {
        assert_eq!(
            routing.select(&board(&p.board)),
            p.slot,
            "slot for {:?}",
            p.board
        );
    }
}

#[test]
fn encodings_are_bit_identical() {
    let mut mismatches = Vec::new();
    for p in fixture().positions {
        let b = board(&p.board);
        assert_eq!(
            to_bits(&tesauro_inputs(&b)),
            floats(&p.tesauro),
            "tesauro for {:?}",
            p.board
        );
        let got = to_bits(&extended_contact_inputs(&b));
        let want = floats(&p.extended);
        for (i, (g, w)) in got.iter().zip(&want).enumerate() {
            if g != w {
                mismatches.push(format!(
                    "{:?} input {i}: rust {} wheel {}",
                    p.board,
                    f32::from_bits(*g),
                    f32::from_bits(*w)
                ));
            }
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} mismatches, first: {:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(12)]
    );
}

#[test]
fn network_outputs_are_bit_identical() {
    let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
        eprintln!("NEONGAMMON_MODELS_DIR not set: network output comparison skipped");
        return;
    };
    let model = Stage11::load(&PathBuf::from(dir)).unwrap();
    let mut mismatches = Vec::new();
    for p in fixture().positions {
        // The binding's evaluate_board clamps impossible gammons after evaluating.
        let post = board(&p.post_move);
        let mut probs = model.evaluate_probs(&post, &board(&p.board));
        clamp_probs_to_board(&mut probs, &post);
        let got = to_bits(&probs);
        let want = floats(&p.post_move_probs);
        if got != want {
            let g: Vec<f32> = got.iter().map(|b| f32::from_bits(*b)).collect();
            let w: Vec<f32> = want.iter().map(|b| f32::from_bits(*b)).collect();
            mismatches.push(format!("slot {}: rust {g:?} wheel {w:?}", p.slot));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} mismatches, first: {:#?}",
        mismatches.len(),
        &mismatches[..mismatches.len().min(8)]
    );
}

#[derive(Deserialize)]
struct BearoffFixture {
    bearoff: Vec<BearoffCase>,
}

#[derive(Deserialize)]
struct BearoffCase {
    board: Vec<i32>,
    post_move: bool,
    probs: String,
}

#[test]
fn bearoff_lookups_are_bit_identical() {
    let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
        eprintln!("NEONGAMMON_MODELS_DIR not set: bearoff comparison skipped");
        return;
    };
    let db_path = PathBuf::from(dir).join("../data/bearoff_1sided.db");
    let db = neongammon_engine::bearoff::BearoffDb::load(&db_path).unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/core-5.0.0.json");
    let cases: BearoffFixture = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let mut mismatches = Vec::new();
    for c in &cases.bearoff {
        let got = to_bits(&db.lookup_probs(&board(&c.board), c.post_move).unwrap());
        let want = floats(&c.probs);
        if got != want {
            let g: Vec<f32> = got.iter().map(|b| f32::from_bits(*b)).collect();
            let w: Vec<f32> = want.iter().map(|b| f32::from_bits(*b)).collect();
            mismatches.push(format!(
                "{:?} post={}: rust {g:?} wheel {w:?}",
                c.board, c.post_move
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} mismatch, first: {:#?}",
        mismatches.len(),
        cases.bearoff.len(),
        &mismatches[..mismatches.len().min(6)]
    );
}

/// The batched paths (delta for two or three boards, Accelerate GEMM from
/// four) sum in a different order than single-board evaluation. The C++
/// comment bounds that drift; an exact oracle comes with 1-ply checker play.
#[test]
fn grouped_evaluation_stays_close_to_single_boards() {
    let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
        eprintln!("NEONGAMMON_MODELS_DIR not set: grouped evaluation check skipped");
        return;
    };
    let model = Stage11::load(&PathBuf::from(dir)).unwrap();
    let mut worst = 0.0f32;
    for p in fixture().positions {
        let pre = board(&p.board);
        let candidates: Vec<Board> = p.moves_unsorted.iter().map(|m| board(m)).collect();
        let scores = model.score_candidates(&candidates, &pre);
        let slot = model.select(&pre);
        for (c, probs) in candidates.iter().zip(&scores.probs) {
            if neongammon_engine::board::check_game_over(c)
                != neongammon_engine::GameResult::NotOver
            {
                continue;
            }
            let single = model.probs_with_slot(c, slot);
            for (a, b) in probs.iter().zip(single) {
                worst = worst.max((a - b).abs());
            }
        }
    }
    eprintln!("largest grouped/single difference: {worst:e}");
    assert!(worst < 1e-5, "grouped evaluation drifted by {worst}");
}
