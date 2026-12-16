// SPDX-License-Identifier: MPL-2.0
//! Time the unchanged Stage 12 search on paired game and specialist roots.
//! The offline raw 1-ply experiment does not override the search tree.
use neongammon_engine::{Assets, Board, CubeAction, CubeContext, ScoredMove};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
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

// Preserve rank (including ties), depth and the exact floating-point bits.
// Validate the legal set independently of its order in the archive.
fn checker_digest(moves: &[ScoredMove], expected: &mut [Board]) -> Result<String, &'static str> {
    let mut actual: Vec<_> = moves.iter().map(|m| m.board).collect();
    actual.sort_unstable();
    expected.sort_unstable();
    if actual != expected || actual.windows(2).any(|p| p[0] == p[1]) {
        return Err("legal plays differ from archive");
    }
    let mut hash = Sha256::new();
    for m in moves {
        if m.plies != 4 {
            return Err("wrong search depth");
        }
        hash.update([m.plies]);
        for point in m.board {
            hash.update(point.to_le_bytes());
        }
        for value in m
            .probs
            .into_iter()
            .chain([m.cubeless_equity, m.cubeful_equity, m.equity_diff])
        {
            if !value.is_finite() {
                return Err("invalid checker result");
            }
            hash.update(value.to_le_bytes());
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn cube_digest(action: &CubeAction) -> Result<String, &'static str> {
    let d = action.decision;
    let mut hash = Sha256::new();
    for value in action.probs.into_iter().chain([
        action.cubeless_equity,
        action.cube_x,
        d.equity_nd,
        d.equity_dt,
        d.equity_dp,
        d.optimal_equity,
        d.equity_dt_unbeavered,
    ]) {
        if !value.is_finite() {
            return Err("invalid cube result");
        }
        hash.update(value.to_le_bytes());
    }
    hash.update([action.is_race, d.should_double, d.should_take, d.is_beaver].map(u8::from));
    Ok(format!("{:x}", hash.finalize()))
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
        let mut turn: Turn = serde_json::from_str(&line?)?;
        let [a, b] = turn.dice;
        let start = Instant::now();
        let moves = engine.checker_play(&turn.board, a, b, &cube, 4, &[])?;
        let checker_ms = start.elapsed().as_secs_f64() * 1000.0;
        let best = moves.first().ok_or("missing best move")?;
        let start = Instant::now();
        let action = engine.cube_action(&turn.board, &cube, 4)?;
        let cube_ms = start.elapsed().as_secs_f64() * 1000.0;
        let checker_hash = checker_digest(&moves, &mut turn.candidates)?;
        let cube_hash = cube_digest(&action)?;
        println!(
            "{}",
            json!({"slot":turn.slot, "checker_ms":checker_ms, "cube_ms":cube_ms,
                "checker_sha256":checker_hash, "cube_sha256":cube_hash,
                "plays":moves.len(), "equity":best.cubeful_equity,
                "best":best.board, "double":action.decision.should_double,
                "take":action.decision.should_take})
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parity_includes_the_runner_up_and_rejects_incomplete_searches() {
        let first = ScoredMove {
            board: neongammon_engine::STARTING_BOARD,
            probs: [0.0; 5],
            cubeless_equity: 0.0,
            cubeful_equity: 0.0,
            equity_diff: 0.0,
            plies: 4,
        };
        let mut second = first.clone();
        second.board.swap(1, 2);
        let mut boards = [second.board, first.board];
        let mut moves = [first, second];
        let expected = checker_digest(&moves, &mut boards).unwrap();
        moves[1].equity_diff = -f64::EPSILON;
        assert_ne!(checker_digest(&moves, &mut boards).unwrap(), expected);
        assert!(checker_digest(&moves[..1], &mut boards).is_err());
        moves[1].plies = 1;
        assert!(checker_digest(&moves, &mut boards).is_err());
    }
}
