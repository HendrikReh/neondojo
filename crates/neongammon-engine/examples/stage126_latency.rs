// SPDX-License-Identifier: MPL-2.0
//! Time the unchanged Stage 12 search on paired game and specialist roots.
//! The offline raw 1-ply experiment does not override the search tree.
use neongammon_engine::{Assets, Board, CubeContext};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Deserialize)]
struct Turn {
    board: Board,
    dice: [i32; 2],
    candidates: Vec<Board>,
    slot: usize,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
    let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
    let assets = Assets::load_stage12(&dir, &home)?;
    let engine = assets.engine(true).with_search_threads(4)?;
    let cube = CubeContext {
        beaver: false,
        ..Default::default()
    };
    for line in io::stdin().lock().lines() {
        let turn: Turn = serde_json::from_str(&line?)?;
        let [a, b] = turn.dice;
        let start = Instant::now();
        let moves = engine.checker_play(&turn.board, a, b, &cube, 4, &[])?;
        let checker_ms = start.elapsed().as_secs_f64() * 1000.0;
        let best = moves.first().ok_or("missing best move")?;
        if best.plies != 4 || !turn.candidates.contains(&best.board) {
            return Err("wrong search depth or unknown move".into());
        }
        let start = Instant::now();
        let action = engine.cube_action(&turn.board, &cube, 4)?;
        let cube_ms = start.elapsed().as_secs_f64() * 1000.0;
        println!(
            "{}",
            json!({"slot":turn.slot, "checker_ms":checker_ms, "cube_ms":cube_ms,
                "best":best.board, "double":action.decision.should_double,
                "take":action.decision.should_take})
        );
    }
    Ok(())
}
