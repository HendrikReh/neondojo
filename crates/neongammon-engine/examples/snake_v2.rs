// SPDX-License-Identifier: MPL-2.0
//! Feed frozen positions to Stage 12. Use --pairs to select training moves
//! and --v3 to compare three networks with offer review disabled.
use std::io::{self, BufRead};
use std::path::PathBuf;
use std::time::Instant;

use neongammon_engine::{
    Assets, Board, CubeContext, CubeOwner, Engine, EngineError, SnakeCheckpoint,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Root {
    board: Board,
    dice: [i32; 2],
    cube_value: i32,
    cube_owner: String,
    beaver: Option<bool>,
}

fn evaluate(
    engine: &Engine,
    root: &Root,
    cube: &CubeContext,
    review_offers: bool,
) -> Result<Value, EngineError> {
    let board = &root.board;
    let [a, b] = root.dice;
    let mut plays = Vec::new();
    for depth in 1..=2 {
        let moves = engine.checker_play(board, a, b, cube, depth, &[])?;
        assert!(moves.len() >= 2 && moves[0].plies == depth);
        plays.push(moves[0].board);
    }
    let base = engine.cube_action(board, cube, 2)?.decision;
    let started = Instant::now();
    let review = if review_offers {
        engine.review_snake_double(board, cube, base.should_double)?
    } else {
        None
    };
    let micros = started.elapsed().as_micros();
    Ok(json!({
        "plays": plays,
        "double": base.should_double, "take": base.should_take,
        "review": review.map(|r| r.decision.should_double),
        "review_us": micros
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
    let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
    let weights = PathBuf::from(std::env::var("NEONDOJO_SNAKE_V2_WEIGHTS")?);
    let base = Assets::load_stage12(&dir, &home)?;
    let next = Assets::load_stage12_snake(&dir, &home, SnakeCheckpoint::V2, &weights)?;
    let mode = std::env::args().nth(1);
    let mut assets = vec![base, next];
    match mode.as_deref() {
        Some("--v3") => {
            let path = PathBuf::from(std::env::var("NEONDOJO_SNAKE_V3_WEIGHTS")?);
            assets.push(Assets::load_stage12_snake(
                &dir,
                &home,
                SnakeCheckpoint::V3,
                &path,
            )?);
        }
        None | Some("--pairs") => (),
        _ => return Err("expected --pairs or --v3".into()),
    }
    let models = assets.iter().map(Assets::fingerprint).collect::<Vec<_>>();
    let engines = assets
        .iter()
        .map(|a| a.engine(true).with_search_threads(4))
        .collect::<Result<Vec<_>, _>>()?;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let root: Root = serde_json::from_str(&line)?;
        let cube = CubeContext {
            cube_value: root.cube_value,
            beaver: root.beaver.unwrap_or(true),
            owner: match root.cube_owner.as_str() {
                "centered" => CubeOwner::Centered,
                "player" => CubeOwner::Player,
                _ => return Err("unsupported cube owner".into()),
            },
            ..Default::default()
        };
        // For v3 training compare the two 1-ply choices. On agreement,
        // retain the original network's runner-up as the second candidate.
        if mode.as_deref() == Some("--pairs") {
            let [a, b] = root.dice;
            let old = engines[0].checker_play_1ply(&root.board, a, b, &cube)?;
            let v2 = engines[1].checker_play_1ply(&root.board, a, b, &cube)?;
            let other = if v2[0].board == old[0].board {
                &old[1]
            } else {
                old.iter()
                    .find(|m| m.board == v2[0].board)
                    .ok_or("Missing legal play")?
            };
            let root: Value = serde_json::from_str(&line)?;
            assert!(matches!(root["split"].as_str(), Some("train" | "valid")));
            println!(
                "{}",
                json!({"root": root, "arms": [{"plays":[old[0].board, other.board]}],
                "models": models, "v1_equities": [old[0].cubeful_equity,other.cubeful_equity]})
            );
            continue;
        }
        let mut arms = Vec::new();
        for engine in &engines {
            assert_eq!(engine.model().routing().root_pin_for(&root.board), Some(22));
            arms.push(evaluate(engine, &root, &cube, mode.is_none())?);
        }
        let root: Value = serde_json::from_str(&line)?;
        println!("{}", json!({"root": root, "arms": arms, "models": models}));
    }
    Ok(())
}
