//! Offline second referee for Stage 12.4. No NeonGammon or PureTD model is loaded.
//! Read [root, dice, afterstates, seed] per line. Seed zero asks for an
//! exhaustive two-ply comparison. Nonzero seeds roll out a subset on shared dice.
//! Pass --long for the independent Stage 12.6 review (432 trials, 14 half-moves).
use std::io::{self, BufRead};
use std::path::PathBuf;

use neondojo_rules::backgammon::checker_paths;
use neondojo_tachiai::{
    Board, CubeState, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Evaluator, RolloutControl,
    RolloutGame, RolloutPosition, RolloutSettings, Side,
};
use serde_json::json;

type Points = [i32; 26];
type Query = (Points, [i32; 2], Vec<Points>, i32);
type Error = Box<dyn std::error::Error>;

fn absolute(mut b: Points) -> Result<Points, Error> {
    // NeonGammon stores a count on both bars. The rules crate signs Black's bar.
    if b.iter().any(|v| !(-15..=15).contains(v)) || b[0] < 0 {
        return Err("invalid checker count".into());
    }
    b[0] = -b[0];
    Board::from_absolute(&b)?;
    Ok(b)
}

fn boards((root, dice, plays, seed): Query) -> Result<(Board, Vec<Board>, i32), Error> {
    let root = absolute(root)?;
    let legal: std::collections::BTreeSet<_> = checker_paths(&root, 0, dice)?
        .into_iter()
        .map(|p| p.board)
        .collect();
    let mut after = Vec::new();
    for play in plays {
        let b = absolute(play)?;
        let board = Board::from_absolute(&b)?;
        if !legal.contains(&b) || after.contains(&board) {
            return Err("illegal or repeated afterstate".into());
        }
        after.push(board);
    }
    if after.len() < 2 || (seed == 0 && after.len() != legal.len()) {
        return Err("incomplete checker comparison".into());
    }
    Ok((Board::from_absolute(&root)?, after, seed))
}

fn main() -> Result<(), Error> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (trials, depth) = match args.as_slice() {
        [] => (144, 6),
        [arg] if arg == "--long" => (432, 14),
        _ => return Err("expected --long or no arguments".into()),
    };
    let home = std::env::var_os("BGBLITZ_HOME")
        .map_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME), PathBuf::from);
    let mut engine = Evaluator::load(&home, DEFAULT_WEIGHT_SET)?;
    // Parallelism is across independent batches in the caller.
    engine.set_threads(1);
    for line in io::stdin().lock().lines() {
        let (board, after, seed) = boards(serde_json::from_str(&line?)?)?;
        let results = if seed == 0 {
            after
                .iter()
                .map(|b| {
                    // Black rolls next. Both outputs are from the White mover's view.
                    engine
                        .evaluate_ply(b, Side::Black, Side::White, 2, None)
                        .equity
                        .equity
                })
                .collect::<Vec<_>>()
        } else {
            let root = RolloutPosition {
                board,
                on_roll: Side::White,
                cube: CubeState::CENTRED,
                game: RolloutGame::Money { jacoby: false },
            };
            let settings = RolloutSettings {
                trials,
                ply: 1,
                seed,
                truncation: Some(depth),
                variance_reduction: true,
                cubeful: false,
            };
            let ranked =
                engine.rollout_plays(&root, &after, &settings, &RolloutControl::default())?;
            // rollout_plays sorts its results. Restore the caller's order.
            after
                .iter()
                .map(|b| {
                    ranked
                        .iter()
                        .find(|r| r.position == *b && r.trials == settings.trials)
                        .map(|r| r.cubeless.effective())
                        .ok_or("missing rollout")
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        if !results.iter().all(|v| v.is_finite()) {
            return Err("invalid reference equity".into());
        }
        println!("{}", json!(results));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use neondojo_rules::backgammon::initial_board;

    #[test]
    fn signs_only_the_black_bar() {
        let mut b = initial_board();
        b[1] += 1;
        b[0] = 1;
        b[24] -= 1;
        b[25] = 1;
        let signed = absolute(b).unwrap();
        assert_eq!((signed[0], signed[25]), (-1, 1));
        assert!(absolute(signed).is_err());
    }

    #[test]
    fn only_rollouts_may_take_a_shortlist() {
        let root = initial_board();
        let dice = [3, 1];
        let mut moves: Vec<_> = checker_paths(&root, 0, dice)
            .unwrap()
            .iter()
            .map(|p| p.board)
            .collect();
        moves.sort_unstable();
        moves.dedup();
        assert!(boards((root, dice, moves.clone(), 0)).is_ok());
        moves.truncate(2);
        assert!(boards((root, dice, moves.clone(), 0)).is_err());
        assert!(boards((root, dice, moves.clone(), 42)).is_ok());
        moves[0] = moves[1];
        assert!(boards((root, dice, moves, 42)).is_err());
    }
}
