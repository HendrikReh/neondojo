// SPDX-License-Identifier: MPL-2.0
//! Paired 1-ply comparisons. See tools/neongammon/benchmark_stage12.py.
use std::io::{self, BufRead};
use std::path::PathBuf;

use neongammon_engine::board::{check_game_over, is_race, validate_board};
use neongammon_engine::moves::possible_boards;
use neongammon_engine::{Assets, Board, CubeContext, CubeOwner, Engine, GameResult, MatchInfo};
use neongammon_engine::{Difficulty, DifficultyPolicy};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Decision {
    board: Board,
    dice: [i32; 2],
    candidates: Vec<Board>,
    // Historical XG exports carry a shortlist. Stage 12.1 requires the full set.
    #[serde(default)]
    complete: bool,
}

#[derive(Deserialize)]
struct Cubeful {
    board: Board,
    dice: Option<[i32; 2]>,
    cube_value: i32,
    cube_owner: String,
    #[serde(default)]
    away1: i32,
    #[serde(default)]
    away2: i32,
    #[serde(default)]
    is_crawford: bool,
    // Historical money and match archives retain the engine's default.
    beaver: Option<bool>,
}

impl Cubeful {
    fn pick(
        &self,
        engine: &Engine,
        level: Difficulty,
        seed: u64,
    ) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        let mut policy = DifficultyPolicy::with_plies(level, seed, 1, 1)?;
        let cube = CubeContext {
            cube_value: self.cube_value,
            beaver: self.beaver.unwrap_or(CubeContext::default().beaver),
            owner: match self.cube_owner.as_str() {
                "centered" => CubeOwner::Centered,
                "player" => CubeOwner::Player,
                "opponent" => CubeOwner::Opponent,
                _ => return Err(format!("Unknown cube owner {}", self.cube_owner).into()),
            },
            match_info: MatchInfo {
                away1: self.away1,
                away2: self.away2,
                is_crawford: self.is_crawford,
            },
            ..Default::default()
        };
        if let Some([a, b]) = self.dice {
            Ok(json!(policy.select_checker_move(
                engine,
                &self.board,
                a,
                b,
                &cube
            )?))
        } else {
            let decision = policy.cube_decision(engine, &self.board, &cube)?;
            Ok(json!([decision.should_double, decision.should_take]))
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
    let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
    let cubeful = std::env::args().nth(1).as_deref() == Some("--cubeful");
    let level = std::env::args()
        .nth(2)
        .map(|name| name.parse::<Difficulty>())
        .transpose()?
        .unwrap_or(Difficulty::FullStrength);
    let base = Assets::load(&dir)?.engine(cubeful);
    let candidate = Assets::load_stage12(&dir, &home)?.engine(cubeful);
    eprintln!("Stage 12 {}", Assets::stage12_fingerprint());
    for (index, line) in io::stdin().lock().lines().enumerate() {
        let line = line?;
        if cubeful {
            let row: Cubeful = serde_json::from_str(&line)?;
            let seed = 42 + index as u64;
            println!(
                "{}",
                json!([
                    row.pick(&base, level, seed)?,
                    row.pick(&candidate, level, seed)?
                ])
            );
            continue;
        }
        let Decision {
            board,
            dice,
            mut candidates,
            complete,
        } = serde_json::from_str(&line)?;
        validate_board(&board)?;
        if check_game_over(&board) != GameResult::NotOver {
            println!("{}", json!({"excluded":"terminal"}));
            continue;
        }
        let legal = possible_boards(&board, dice[0], dice[1])?;
        if complete {
            candidates.sort_unstable();
            if candidates != legal {
                return Err(
                    format!("Incomplete or invalid legal plays at row {}", index + 1).into(),
                );
            }
        } else if candidates.iter().any(|b| !legal.contains(b)) {
            println!("{}", json!({"excluded":"illegal_alternative"}));
            continue;
        }
        if legal.len() < 2 {
            println!("{}", json!({"excluded":"forced"}));
            continue;
        }
        let slot = base.model().select(&board);
        let stage11 = base.model().score_candidates(&legal, &board).best;
        let prob5 = candidate.model().score_slot(&legal, 0).best;
        let stage12 = if candidate.model().select(&board) == 0 {
            prob5
        } else {
            candidate.model().score_candidates(&legal, &board).best
        };
        println!(
            "{}",
            json!({"slot":slot, "race":is_race(&board), "legal_count":legal.len(),
            "picks":[legal[stage11],legal[prob5],legal[stage12]]})
        );
    }
    Ok(())
}
