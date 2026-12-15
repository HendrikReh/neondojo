// SPDX-License-Identifier: MPL-2.0
//! Native 2-ply decisions for reply training and blind evaluation.
use std::io::{self, BufRead};
use std::path::PathBuf;

use neongammon_engine::{Assets, Board, CubeContext, SnakeCheckpoint};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Root {
    board: Board,
    dice: [i32; 2],
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
    let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
    let mode = std::env::args().nth(1);
    let load = |version, var| {
        let path = PathBuf::from(std::env::var(var)?);
        Ok::<_, Box<dyn std::error::Error>>(Assets::load_stage12_snake(
            &dir, &home, version, &path,
        )?)
    };
    let baseline = if matches!(mode.as_deref(), Some("--v5-baseline" | "--v5")) {
        load(SnakeCheckpoint::V4, "NEONDOJO_SNAKE_V4_WEIGHTS")?
    } else {
        load(SnakeCheckpoint::V3, "NEONDOJO_SNAKE_V3_WEIGHTS")?
    };
    let mut assets = vec![Assets::load_stage12(&dir, &home)?, baseline];
    let pairs = match mode.as_deref() {
        Some("--pairs") => true,
        Some("--baseline" | "--v5-baseline") => false,
        Some("--compare") => {
            assets.push(load(SnakeCheckpoint::V4, "NEONDOJO_SNAKE_V4_WEIGHTS")?);
            false
        }
        Some("--v5") => {
            assets.push(load(SnakeCheckpoint::V5, "NEONDOJO_SNAKE_V5_WEIGHTS")?);
            false
        }
        _ => return Err("expected --pairs, --baseline, --compare, --v5-baseline or --v5".into()),
    };
    let models = assets.iter().map(Assets::fingerprint).collect::<Vec<_>>();
    let engines = assets
        .iter()
        .map(|a| a.engine(true).with_search_threads(4))
        .collect::<Result<Vec<_>, _>>()?;
    let cube = CubeContext {
        beaver: false,
        ..Default::default()
    };
    for line in io::stdin().lock().lines() {
        let line = line?;
        let root: Value = serde_json::from_str(&line)?;
        let Root {
            board,
            dice: [a, b],
        } = serde_json::from_str(&line)?;
        assert!(
            root["cube_owner"] == "centered" && root["cube_value"] == 1 && root["beaver"] == false
        );
        if pairs {
            assert!(matches!(root["split"].as_str(), Some("train" | "valid")));
        } else {
            assert_eq!(root["split"], "benchmark");
        }
        let mut picks = Vec::new();
        for engine in &engines {
            assert_eq!(engine.model().routing().root_pin_for(&board), Some(22));
            let ranked = engine.checker_play(&board, a, b, &cube, 2, &[])?;
            assert!(ranked.len() >= 2 && ranked[0].plies == 2 && ranked[1].plies == 2);
            picks.push([ranked[0].board, ranked[1].board]);
        }
        let result = if pairs {
            let other = if picks[1][0] == picks[0][0] {
                picks[0][1]
            } else {
                picks[1][0]
            };
            let plays = [picks[0][0], other];
            let mut equities = Vec::new();
            for engine in &engines {
                let ranked = engine.score_endpoints(&board, &plays, &cube, 2)?;
                equities.push(
                    plays.map(|b| ranked.iter().find(|m| m.board == b).unwrap().cubeful_equity),
                );
            }
            json!({"root":root,"arms":[{"plays":plays}],"models":models,"native":equities})
        } else {
            let arms = picks
                .iter()
                .map(|p| json!({"plays":[p[0]]}))
                .collect::<Vec<_>>();
            json!({"root":root,"arms":arms,"models":models})
        };
        println!("{result}");
    }
    Ok(())
}
