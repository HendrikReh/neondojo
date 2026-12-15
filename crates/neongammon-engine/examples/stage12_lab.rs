// SPDX-License-Identifier: MPL-2.0
//! Offline Stage 12 checker experiments. Trial weights never enter an app profile.
use neongammon_engine::board::{check_game_over, flip, validate_board};
use neongammon_engine::encoding::tesauro_inputs;
use neongammon_engine::moves::possible_boards;
use neongammon_engine::nn::compute_equity;
use neongammon_engine::routing::RoutingManifest;
use neongammon_engine::{Assets, Board, GameResult, SnakeCheckpoint};
use puretd_nn::{EvalScratch, Model, flip_prob5, prob5_clamp};
use serde::Deserialize;
use serde_json::json;
use std::io::{self, BufRead};
use std::path::PathBuf;

#[derive(Deserialize)]
struct Turn {
    board: Board,
    dice: [i32; 2],
    candidates: Option<Vec<Board>>,
}

// Same terminal precedence, perspective and first-best tie rule as Stage11::score_slot.
// This path is confined to the benchmark and never changes the pinned asset loader.
fn pick(model: &Model, scratch: &mut EvalScratch, plays: &[Board]) -> Result<usize, &'static str> {
    let mut scores = vec![0.0; plays.len()];
    let mut inputs = Vec::new();
    let mut terminal = Vec::new();
    let mut pending = Vec::new();
    for (i, b) in plays.iter().enumerate() {
        match check_game_over(b) {
            GameResult::NotOver => {
                inputs.extend_from_slice(&tesauro_inputs(&flip(b)));
                pending.push(i);
            }
            result => {
                scores[i] = f64::from(result as i32);
                terminal.push(i);
            }
        }
    }
    if !pending.is_empty() {
        let mut rows = vec![[0.0; 5]; pending.len()];
        model.forward_match_batch(&inputs, rows.as_flattened_mut(), scratch);
        for (&idx, p) in pending.iter().zip(rows) {
            if !p.iter().all(|v| v.is_finite()) {
                return Err("Non-finite trial probabilities");
            }
            scores[idx] = compute_equity(&flip_prob5(prob5_clamp(p)));
        }
    }
    terminal
        .into_iter()
        .chain(pending)
        .reduce(|a, b| if scores[b] > scores[a] { b } else { a })
        .ok_or("No plays")
}

// Decide once, on the root. Neither dice nor successor boards nor generator
// labels should influence which network scores the entire legal set.
fn stage123_route(slot: usize, board: &Board) -> &'static str {
    if slot == 10 {
        return "priming";
    }
    if slot == 22
        && board[0] == 0
        && board[25] == 0
        && board[1..=6].iter().any(|&v| v < 0)
        && board[19..=24].iter().map(|&v| (-v).max(0)).sum::<i32>() == 14
        && board[7..=24].windows(5).any(|w| w.iter().all(|&v| v >= 2))
    {
        return "snake_v3";
    }
    "prob5"
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let mode = args.first().and_then(|v| v.to_str()).unwrap_or("");
    let routes = RoutingManifest::stage11_phased();
    let mut specialists = Vec::new();
    let mut trial = None;
    match (mode, args.len()) {
        ("legal", 1) => (),
        ("specialists", 5) => {
            use SnakeCheckpoint::*;
            let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
            let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
            for (version, file) in [V2, V3, V4, V5].into_iter().zip(&args[1..]) {
                let assets = Assets::load_stage12_snake(&dir, &home, version, file)?;
                specialists.push(assets.engine(false));
            }
        }
        ("prob5", 2) | ("stage123", 3) => {
            if mode == "stage123" {
                let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
                let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
                let assets =
                    Assets::load_stage12_snake(&dir, &home, SnakeCheckpoint::V3, &args[1])?;
                specialists.push(assets.engine(false));
            }
            let model = Model::from_bytes(&std::fs::read(&args[args.len() - 1])?)?;
            if !model.is_wide_match_model() {
                return Err("Expected 5L-Wide Prob5".into());
            }
            let scratch = EvalScratch::new(&model);
            trial = Some((model, scratch));
        }
        _ => {
            return Err(
                "Expected legal, specialists V2 V3 V4 V5, prob5 FILE, or stage123 V3 PRIMING"
                    .into(),
            );
        }
    }
    for line in io::stdin().lock().lines() {
        let Turn {
            board,
            dice,
            candidates,
        } = serde_json::from_str(&line?)?;
        validate_board(&board)?;
        if check_game_over(&board) != GameResult::NotOver {
            return Err("Terminal root".into());
        }
        let legal = possible_boards(&board, dice[0], dice[1])?;
        let slot = routes.select(&board);
        if mode == "legal" {
            println!("{}", json!({"slot":slot,"candidates":legal}));
            continue;
        }
        // Return indices in the caller's order. Evaluation order stays canonical.
        let plays = match candidates {
            Some(plays) => plays,
            None if mode == "stage123" => legal.clone(),
            None => return Err("Missing alternatives".into()),
        };
        let mut sorted = plays.clone();
        sorted.sort_unstable();
        if legal.len() < 2 || sorted != legal {
            return Err("Expected all legal alternatives".into());
        }
        let index = |i: usize| {
            plays
                .iter()
                .position(|b| *b == legal[i])
                .expect("Verified alternative")
        };
        if mode == "stage123" {
            let route = stage123_route(slot, &board);
            let model = specialists[0].model();
            // Report the fixed v3 comparator on every Snake root.
            let v3 = (slot == 22).then(|| index(model.score_slot(&legal, 22).best));
            let selected = match route {
                "priming" => {
                    let (net, scratch) = trial.as_mut().ok_or("Missing priming model")?;
                    index(pick(net, scratch, &legal)?)
                }
                "snake_v3" => v3.ok_or("Expected Snake slot")?,
                _ => index(model.score_slot(&legal, 0).best),
            };
            println!(
                "{}",
                json!({"slot":slot,"route":route,"v3":v3,
                "selected":selected,"board":plays[selected]})
            );
            continue;
        }
        let choices = if let Some((model, scratch)) = &mut trial {
            vec![index(pick(model, scratch, &legal)?)]
        } else {
            if slot != 22 {
                return Err("Expected Snake".into());
            }
            specialists
                .iter()
                .map(|engine| index(engine.model().score_candidates(&legal, &board).best))
                .collect()
        };
        println!("{}", json!({"slot":slot,"picks":choices}));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_tight_holder_uses_the_specialist() {
        let routes = RoutingManifest::stage11_phased();
        let mut b = [0; 26];
        b[4] = -1;
        b[22] = -14;
        b[13..=17].fill(2);
        b[8] = 5;
        let route = |board: &Board| stage123_route(routes.select(board), board);
        assert_eq!(route(&b), "snake_v3");
        assert_eq!(route(&flip(&b)), "prob5");
        b[13] = 1;
        b[8] += 1;
        assert_eq!(route(&b), "prob5");
        b[13] = 2;
        b[8] -= 1;
        b[4] = 0;
        b[0] = 1;
        assert_eq!(route(&b), "prob5");
        b[0] = 0;
        b[4] = -2;
        b[22] = -13;
        assert_eq!(route(&b), "prob5");
    }

    #[test]
    fn priming_is_directional_and_does_not_replace_other_slots() {
        use neongammon_engine::routing::{GamePlan::*, game_plan_pair_index};
        let slot = 1 + game_plan_pair_index(Priming, Attacking);
        for i in 0..24 {
            assert_eq!(
                stage123_route(i, &[0; 26]),
                if i == slot { "priming" } else { "prob5" }
            );
        }
    }
}
