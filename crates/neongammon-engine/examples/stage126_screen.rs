// SPDX-License-Identifier: MPL-2.0
//! Find rare Snake decisions in raw Stage 11R self-play, without loading a trial network.
use neongammon_engine::board::{check_game_over, flip};
use neongammon_engine::difficulty::PythonRandom;
use neongammon_engine::moves::possible_boards;
use neongammon_engine::{Assets, Engine, EngineError, GameResult, STARTING_BOARD};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::path::PathBuf;

fn game(engine: &Engine, index: u64) -> Result<Value, EngineError> {
    let mut random = PythonRandom::new(12_620_261_217 + index);
    let mut die = || (random.random() * 6.0) as i32 + 1;
    let mut board = STARTING_BOARD;
    let mut roots = vec![];
    for turn in 0..1024 {
        let (a, mut b) = (die(), die());
        while turn == 0 && a == b {
            b = die();
        }
        let dice = [a.max(b), a.min(b)];
        let moves = possible_boards(&board, dice[0], dice[1])?;
        let slot = engine.model().select(&board);
        if slot == 22 && moves.len() > 1 {
            roots.push(json!({"board":board, "dice":dice, "turn":turn,
                "slot":slot, "candidates":moves}));
        }
        let best = if moves.len() == 1 {
            0
        } else {
            engine.model().score_slot(&moves, slot).best
        };
        if check_game_over(&moves[best]) != GameResult::NotOver {
            return Ok(json!({"game":index, "turns":turn+1, "roots":roots}));
        }
        board = flip(&moves[best]);
    }
    panic!("game {index} did not terminate");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
    let engine = Assets::load(&dir)?.engine(false);
    let count: u64 = std::env::args()
        .nth(1)
        .ok_or("specify game count")?
        .parse()?;
    for first in (0..count).step_by(256) {
        let games = (first..count.min(first + 256))
            .into_par_iter()
            .map(|index| game(&engine, index))
            .collect::<Result<Vec<_>, _>>()?;
        for entry in games {
            println!("{entry}");
        }
    }
    Ok(())
}
