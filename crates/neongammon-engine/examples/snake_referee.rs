// SPDX-License-Identifier: MPL-2.0
//! Independent, full-game PureTD referee for the centered no-beaver challenge.
use neongammon_engine::Board;
use neongammon_engine::board::{opponent_borne_off, player_borne_off};
use puretd_search::{BearoffStore, CancelToken, CubeState, Engine, RolloutConfig, RolloutPreset};
use puretd_sys::{BoardState, MAX_PLAYS, Play, get_legal_plays};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Deserialize)]
struct Arm {
    plays: Vec<Board>,
}

#[derive(Deserialize)]
struct Entry {
    root: Value,
    arms: Vec<Arm>,
}

fn position(board: Board, turn: i32) -> BoardState {
    BoardState {
        points: board[1..25].try_into().unwrap(),
        bar: [board[25], board[0]],
        off: [player_borne_off(&board), opponent_borne_off(&board)],
        turn,
    }
}

#[test]
fn first_bearoff_matches_puretd_legal_play() {
    // 8/2 1/off. The intermediate position still has all 15 checkers on board.
    let board = [
        0, 6, 8, -2, -2, -3, -3, -2, 1, 0, -1, 0, 0, -1, 0, -1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut after = board;
    after[8] -= 1;
    after[2] += 1;
    after[1] -= 1;
    let mut legal = vec![Play::default(); MAX_PLAYS];
    let n = get_legal_plays(&position(board, 0), 6, 1, &mut legal);
    assert!(
        legal[..n]
            .iter()
            .any(|p| p.resulting_state == position(after, 1))
    );
}

fn critical(old: &str, deep: &str, nd: f64, dt: f64) -> bool {
    old != deep || deep == "dp" || (dt - nd).abs() <= 0.05 || (dt - 1.0).abs() <= 0.05
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
    let engine = Engine::open(dir.join("cubeful_money_768_768_512_256_256.bin"))?
        .with_bearoff(Arc::new(BearoffStore::open(dir.join("bg_bearoff_c.bin"))?));
    let mode = std::env::args().nth(1);
    let referee = match mode.as_deref() {
        None => "puretd",
        Some("--first-cube") => "puretd-first-cube",
        Some("--critical-cube") => "puretd-critical",
        Some("--cube-control") => "puretd-control",
        _ => {
            return Err("expected --first-cube, --critical-cube, --cube-control or no flag".into());
        }
    };
    let control = mode.as_deref() == Some("--cube-control");
    let review = control || mode.as_deref() == Some("--critical-cube");
    let mut scratch = engine.new_scratch();
    let cancel = CancelToken::new();
    let cube = CubeState::default();
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let Entry { root, arms } = serde_json::from_str(&line?)?;
        assert!(
            root["cube_owner"] == "centered" && root["cube_value"] == 1 && root["beaver"] == false
        );
        let b = position(serde_json::from_value(root["board"].clone())?, 0);
        let [a, d] = serde_json::from_value(root["dice"].clone())?;
        let mut legal = vec![Play::default(); MAX_PLAYS];
        let n = get_legal_plays(&b, a, d, &mut legal);
        let mut boards: Vec<_> = arms.into_iter().flat_map(|arm| arm.plays).collect();
        boards.sort_unstable();
        boards.dedup();
        let plays = boards
            .iter()
            .map(|&board| {
                legal[..n]
                    .iter()
                    .copied()
                    .find(|p| p.resulting_state == position(board, 1))
                    .ok_or("Missing PureTD move")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let checker_only = matches!(
            root["split"].as_str(),
            Some("train" | "valid" | "benchmark")
        );
        let seed = root["seed"]
            .as_u64()
            .map_or(920000 + i as u64, |s| s + 100000);
        let cfg = RolloutConfig {
            trials: root["trials"].as_u64().unwrap_or(324).try_into()?,
            threads: 6,
            seed,
            ..RolloutConfig::from_preset(RolloutPreset::Fast)
        };
        if mode.is_some() {
            // App 2-ply for the initial cube. The v5 training pass sends
            // critical cases to 3-ply and reuses unchanged v4 rollouts.
            if review
                && !matches!(
                    (control, root["split"].as_str()),
                    (true, Some("benchmark")) | (false, Some("train" | "valid"))
                )
            {
                return Err("incorrect split for cube review".into());
            }
            let mut grades = Vec::new();
            let mut actions = Vec::new();
            for (play, board) in plays.iter().zip(&boards) {
                let state = &play.resulting_state;
                let old = engine.analyze_cube(state, cube, 0, &mut scratch)?;
                let deep = engine.analyze_cube(state, cube, 1, &mut scratch)?;
                let action = |offer: bool, take: bool| {
                    if !offer {
                        "nd"
                    } else if take {
                        "dt"
                    } else {
                        "dp"
                    }
                };
                let before = action(old.should_double, old.should_take);
                let after = action(deep.should_double, deep.should_take);
                let deep = if review {
                    let check = critical(before, after, deep.v_no_double, deep.v_double_take);
                    let selected = if check {
                        engine.analyze_cube(state, cube, 2, &mut scratch)?
                    } else {
                        deep
                    };
                    let chosen = action(selected.should_double, selected.should_take);
                    actions.push(json!([board, before, after, check, chosen]));
                    // Development labels start from 1-ply. The independent
                    // control starts from the fixed 2-ply benchmark.
                    if chosen == (if control { after } else { before }) {
                        continue;
                    }
                    selected
                } else {
                    actions.push(json!([board, before, after]));
                    deep
                };
                if deep.should_double && !deep.should_take {
                    grades.push((board, -1.0, 0.0));
                    continue;
                }
                let next = if deep.should_double {
                    cube.after_take(state.turn)
                } else {
                    cube
                };
                let (done, cancelled, stats) =
                    engine.rollout_position(state, Some(next), false, &cfg, &cancel, |_, _| {})?;
                assert!(!cancelled);
                assert_eq!(done, cfg.trials);
                // rollout_position reports the opponent's equity in units
                // of the cube AFTER the decision. Restore our original scale.
                let scale = f64::from(next.value) / f64::from(cube.value);
                grades.push((board, -scale * stats.mean, scale * stats.std_err));
            }
            println!(
                "{}",
                json!({"root":root,"plays":grades,"actions":actions,
                "referee":referee,"trials":cfg.trials})
            );
            continue;
        }
        let m = engine.rollout_moves(&b, Some(cube), &plays, &cfg, &cancel, |_| {})?;
        assert!(!m.cancelled);
        assert_eq!(m.completed_trials, cfg.trials);
        let grades = m
            .candidates
            .iter()
            .map(|c| (boards[c.index], c.stats.mean, c.stats.std_err))
            .collect::<Vec<_>>();
        let mut result = json!({"root":root,"plays":grades});
        if !root["split"].is_null() {
            result["trials"] = json!(cfg.trials);
            result["referee"] = json!("puretd");
        }
        if !checker_only {
            let cube_cfg = RolloutConfig {
                seed: if root["split"].is_null() {
                    seed
                } else {
                    seed + 50000
                },
                ..cfg
            };
            let r = engine.rollout_cube(&b, cube, &cube_cfg, &cancel, |_| {})?;
            assert!(!r.cancelled);
            assert_eq!(r.completed_trials, cfg.trials);
            result["values"] = json!([r.no_double.mean, r.double_take.mean, r.drop_value]);
            result["se"] = json!([r.no_double.std_err, r.double_take.std_err]);
        }
        println!("{result}");
    }
    Ok(())
}
#[test]
fn cube_review_covers_cash_reversals_and_boundaries() {
    assert!(critical("dp", "dp", 0.6, 1.4));
    assert!(critical("dt", "nd", 0.7, 0.3));
    assert!(critical("nd", "nd", 0.53, 0.50));
    assert!(critical("dt", "dt", 0.7, 0.97));
    assert!(!critical("nd", "nd", 0.6, 0.2));
    assert!(!critical("dt", "dt", 0.2, 0.8));
}
