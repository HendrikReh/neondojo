// SPDX-License-Identifier: MPL-2.0
//! Offline comparison on Stage 12.6 money cases. Never rewrite a model equity.
use std::io::{self, BufRead};
use std::path::PathBuf;

use neongammon_engine::board::{
    check_game_over, is_race, opponent_borne_off, player_borne_off, validate_board,
};
use neongammon_engine::routing::RoutingManifest;
use neongammon_engine::{Assets, Board, CubeContext, CubeDecision, CubeOwner, GameResult};
use puretd_search::{CubeState, Engine, EngineMode, SearchConfig};
use puretd_sys::BoardState;
use serde::Deserialize;
use serde_json::json;

type Error = Box<dyn std::error::Error>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    game: u32,
    turn: u32,
    board: Board,
    dice: Option<[i32; 2]>,
    cube_owner: String,
    cube_value: i32,
    beaver: bool,
}

impl Case {
    fn contexts(&self) -> Result<(CubeContext, CubeState), Error> {
        validate_board(&self.board)?;
        if self.turn == 0
            || self.dice.is_some()
            || self.beaver
            || check_game_over(&self.board) != GameResult::NotOver
            || is_race(&self.board)
            || !(1..=16).contains(&RoutingManifest::stage11_phased().select(&self.board))
        {
            return Err("expected an ordinary, pre-roll contact root without beavers".into());
        }
        let (owner, pure) = match (self.cube_owner.as_str(), self.cube_value) {
            ("centered", 1) => (CubeOwner::Centered, CubeState::centered(true)),
            ("player", 2) => (
                CubeOwner::Player,
                CubeState::new(puretd_search::CubeOwner::White, 2, true),
            ),
            _ => return Err("invalid cube owner or value".into()),
        };
        Ok((
            CubeContext {
                owner,
                cube_value: self.cube_value,
                beaver: false,
                ..Default::default()
            },
            pure,
        ))
    }
}

// One-ply direct money offers only. Preserve the taker's choice even on a tie.
fn candidate(cube: &CubeContext, d: CubeDecision) -> [bool; 2] {
    let centered = CubeContext {
        beaver: false,
        ..Default::default()
    };
    let cash = *cube == centered && !d.should_take && d.equity_dt > d.equity_dp;
    [d.should_double || cash, d.should_take]
}

fn main() -> Result<(), Error> {
    let dir = PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?);
    let home = PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?);
    let stage = Assets::load_stage12(&dir, &home)?.engine(true);
    let base = Assets::load(&dir)?.engine(true);
    // Matches the native NeonDojo money adapter. Contact excludes bearoff lookups.
    let mut pure = Engine::open(home.join("cubeful_money_768_768_512_256_256.bin"))?;
    let mut cfg = SearchConfig::default_for_mode(EngineMode::Cubeful);
    cfg.clamp_cubeful_leaves = true;
    cfg.threads = 1;
    pure.set_config(cfg)?;
    let mut scratch = pure.new_scratch();
    for line in io::stdin().lock().lines() {
        let row: Case = serde_json::from_str(&line?)?;
        let (cube, state) = row.contexts()?;
        let b = &row.board;
        if stage.model().select(b) != 0 {
            return Err("unexpected specialist route".into());
        }
        let board = BoardState {
            points: b[1..25].try_into()?,
            bar: [b[25], b[0]],
            off: [player_borne_off(b), opponent_borne_off(b)],
            turn: 0,
        };
        let p = pure.analyze_cube(&board, state, 0, &mut scratch)?;
        let d = stage.cube_action_1ply(b, &cube)?.decision;
        let old = base.cube_action_1ply(b, &cube)?.decision;
        println!(
            "{}",
            json!({
                "key": [row.game, row.turn, row.cube_owner],
                "picks": [[old.should_double, old.should_take], [d.should_double, d.should_take]],
                "stage12": [d.equity_nd, d.equity_dt, d.equity_dp],
                "puretd": [p.v_no_double, p.v_double_take, p.v_double_pass],
                "native": [p.should_double, p.should_take],
                "candidate": candidate(&cube, d),
            })
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use neongammon_engine::MatchInfo;

    #[test]
    fn clamping_no_double_alone_still_plays_on_at_one() {
        let cube = CubeContext {
            beaver: false,
            ..Default::default()
        };
        let info = neongammon_engine::CubeInfo {
            jacoby: true,
            ..Default::default()
        };
        let stage =
            neongammon_engine::cube::decision_from_raw_equities(&info, 1.0, 0.7, false, None);
        assert_eq!([stage.should_double, stage.should_take], [false, false]);
        let native = puretd_search::money_cube_decision(
            1.0,
            1.4,
            puretd_nn::CubePerspective::Centered,
            true,
        );
        assert_eq!(native, (true, false));
        assert_eq!(candidate(&cube, stage), [native.0, native.1]);
    }

    #[test]
    fn only_a_centered_jacoby_pass_can_override_playing_on() {
        let cube = CubeContext {
            beaver: false,
            ..Default::default()
        };
        let d = CubeDecision {
            equity_nd: 1.2,
            equity_dt: 1.4,
            equity_dp: 1.0,
            ..Default::default()
        };
        assert_eq!(candidate(&cube, d), [true, false]);
        for other in [
            CubeContext {
                owner: CubeOwner::Player,
                cube_value: 2,
                ..cube
            },
            CubeContext {
                owner: CubeOwner::Opponent,
                cube_value: 2,
                ..cube
            },
            CubeContext {
                max_cube_value: 4,
                ..cube
            },
            CubeContext {
                jacoby: false,
                ..cube
            },
            CubeContext {
                beaver: true,
                ..cube
            },
            CubeContext {
                match_info: MatchInfo {
                    away1: 5,
                    away2: 3,
                    is_crawford: false,
                },
                ..cube
            },
        ] {
            assert_eq!(candidate(&other, d), [false, false]);
        }
        let tie = CubeDecision {
            equity_dt: 1.0,
            should_take: true,
            ..d
        };
        assert_eq!(candidate(&cube, tie), [false, true]);
        assert_eq!(
            candidate(
                &cube,
                CubeDecision {
                    should_double: true,
                    ..tie
                }
            ),
            [true, true]
        );
    }
}
