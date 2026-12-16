// SPDX-License-Identifier: MPL-2.0
//! Alternate warmed Prob5 models on the same variable-size batches of legal plays.
//! Input is the complete validation split. Time only the native neural-net calls.
use neongammon_engine::Board;
use neongammon_engine::GameResult;
use neongammon_engine::board::{check_game_over, flip};
use neongammon_engine::encoding::tesauro_inputs;
use puretd_nn::{EvalScratch, Model};
use serde::Deserialize;
use std::hint::black_box;
use std::io::{self, BufRead};
use std::time::Instant;

#[derive(Deserialize)]
struct Turn {
    candidates: Vec<Board>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 {
        return Err("pass the parent and candidate BGNV paths".into());
    }
    let models = args
        .iter()
        .map(|p| Model::from_bytes(&std::fs::read(p)?).map_err(Box::<dyn std::error::Error>::from))
        .collect::<Result<Vec<_>, _>>()?;
    if models.iter().any(|m| !m.is_wide_match_model()) {
        return Err("expected wide Prob5 networks".into());
    }
    let mut batches = Vec::new();
    for line in io::stdin().lock().lines().take(1024) {
        let turn: Turn = serde_json::from_str(&line?)?;
        let mut x = Vec::new();
        for b in turn.candidates {
            if check_game_over(&b) == GameResult::NotOver {
                x.extend_from_slice(&tesauro_inputs(&flip(&b)));
            }
        }
        if !x.is_empty() {
            batches.push(x);
        }
    }
    if batches.len() != 1024 {
        return Err("expected 1,024 validation decisions".into());
    }
    let mut timings = Vec::new();
    for round in 0..=10 {
        let mut elapsed = [0.0; 2];
        for index in [round % 2, 1 - round % 2] {
            let model = &models[index];
            let mut scratch = EvalScratch::new(model);
            let mut out = vec![0.0; batches.iter().map(Vec::len).max().unwrap() / 196 * 5];
            let start = Instant::now();
            for batch in &batches {
                let scores = &mut out[..batch.len() / 196 * 5];
                model.forward_match_batch(batch, scores, &mut scratch);
                black_box(scores);
            }
            elapsed[index] = start.elapsed().as_secs_f64() * 1e6 / batches.len() as f64;
        }
        if round > 0 {
            timings.push(elapsed);
        }
    }
    let mut ratios = timings.iter().map(|t| t[1] / t[0]).collect::<Vec<_>>();
    ratios.sort_by(f64::total_cmp);
    println!(
        "{}",
        serde_json::json!({
            "microseconds_per_decision":timings,
            "decisions":batches.len(),
            "median_ratio":(ratios[4] + ratios[5])/2.0,
        })
    );
    Ok(())
}
