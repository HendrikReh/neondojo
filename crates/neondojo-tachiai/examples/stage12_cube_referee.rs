//! Independent, full-game Jacoby rollouts for the Stage 12 centered-offer study.
//! Input [NeonGammon board, seed]. White is the original doubler throughout.
use std::io::{self, BufRead};
use std::path::PathBuf;

use neondojo_tachiai::rollout::rollout_dice;
use neondojo_tachiai::{
    Board, CubeResponse, CubeState, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Evaluator, Scoring,
    Side,
};
use serde_json::json;

type Error = Box<dyn std::error::Error>;
const TRIALS: u32 = 1296;
const TAKEN: CubeState = CubeState {
    value: 2,
    owner: Some(Side::Black),
};

// Score the actual terminal board. Unturned Jacoby games always pay a single.
fn payoff(board: Board, winner: Side, cube: CubeState) -> i32 {
    let loser = winner.opponent();
    let result = if cube.owner.is_none() || board.borne_off(loser) > 0 {
        1
    } else {
        let b = board.to_absolute();
        let backgammon = match winner {
            Side::White => b[0] < 0 || b[1..=6].iter().any(|&n| n < 0),
            Side::Black => b[25] > 0 || b[19..=24].iter().any(|&n| n > 0),
        };
        if backgammon { 3 } else { 2 }
    };
    winner.sign() * cube.value * result
}

fn play(
    engine: &Evaluator,
    mut board: Board,
    mut cube: CubeState,
    rolls: &[(i32, i32)],
) -> Result<i32, Error> {
    let mut mover = Side::White;
    for (index, &dice) in rolls.iter().enumerate() {
        // The root action is already fixed. A later pass wins the pre-offer cube.
        if index != 0 && cube.owner.is_none_or(|owner| owner == mover) {
            let scoring = Scoring::Money {
                cube,
                jacoby: cube.owner.is_none(),
            };
            let decision = engine.analyze_cube(&board, mover, 1, &scoring)?.decision;
            if decision.is_double() {
                if decision.response == CubeResponse::Pass {
                    return Ok(mover.sign() * cube.value);
                }
                cube.value = cube.value.checked_mul(2).ok_or("cube overflow")?;
                cube.owner = Some(mover.opponent());
            }
        }
        let scoring = Scoring::Money {
            cube,
            jacoby: cube.owner.is_none(),
        };
        if let Some(best) = engine
            .rank_plays(&board, mover, dice, 1, &scoring, true)?
            .first()
        {
            board = best.play.position;
            if board.is_game_over() {
                return Ok(payoff(board, mover, cube));
            }
        }
        // A blocked roll is still a turn.
        mover = mover.opponent();
    }
    Err("game exceeded safety limit, discard the comparison".into())
}

fn main() -> Result<(), Error> {
    let home = std::env::var_os("BGBLITZ_HOME")
        .map_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME), PathBuf::from);
    let mut engine = Evaluator::load(&home, DEFAULT_WEIGHT_SET)?;
    engine.set_threads(1);
    for line in io::stdin().lock().lines() {
        let (mut points, seed): ([i32; 26], i32) = serde_json::from_str(&line?)?;
        if seed == 0 || points[0] < 0 || points.iter().any(|v| !(-15..=15).contains(v)) {
            return Err("invalid cube query".into());
        }
        points[0] = -points[0];
        let board = Board::from_absolute(&points)?;
        if board.is_game_over() {
            return Err("terminal cube query".into());
        }
        let mut totals = [0i64; 2];
        // Every ordered pair of first and second rolls occurs once. Pair all subsequent rolls too.
        for dice in rollout_dice(TRIALS, seed, TRIALS as usize, 512) {
            totals[0] += i64::from(play(&engine, board, CubeState::CENTRED, &dice)?);
            totals[1] += i64::from(play(&engine, board, TAKEN, &dice)?);
        }
        let [nd, dt] = totals.map(|v| v as f64 / f64::from(TRIALS));
        println!(
            "{}",
            json!({"seed":seed, "trials":TRIALS, "marks":[nd,dt,1.0]})
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_turned_cube_pays_gammons_and_backgammons() {
        for winner in [Side::White, Side::Black] {
            for (p, n, multiple) in [(12, 14, 1), (12, 15, 2), (3, 15, 3), (0, 15, 3)] {
                let mut b = [0; 26];
                b[if winner == Side::White { p } else { 25 - p }] = -winner.sign() * n;
                let board = Board::from_absolute(&b).unwrap();
                assert_eq!(payoff(board, winner, CubeState::CENTRED), winner.sign());
                assert_eq!(payoff(board, winner, TAKEN), winner.sign() * 2 * multiple);
            }
        }
    }

    #[test]
    fn common_dice_cover_two_full_rolls() {
        let dice = rollout_dice(TRIALS, 127000001, TRIALS as usize, 2);
        let pairs = dice.into_iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(pairs.len(), 36 * 36);
    }
}
