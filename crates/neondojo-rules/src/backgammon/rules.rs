use super::board::{is_finished, local_board, valid_board};
use anyhow::{Context, Result, ensure};

fn step(b: &[i32; 26], from: usize, to: usize, die: i32) -> Option<[i32; 26]> {
    if !(1..=25).contains(&from) || to >= from || b[from] <= 0 || (b[25] > 0 && from != 25) {
        return None;
    }
    if to > 0 {
        if from - to != die as usize || b[to] < -1 {
            return None;
        }
    } else {
        if from > 6 || b[7..=25].iter().any(|n| *n > 0) {
            return None;
        }
        if die < from as i32 || (die > from as i32 && b[from + 1..=6].iter().any(|n| *n > 0)) {
            return None;
        }
    }
    let mut out = *b;
    out[from] -= 1;
    if to > 0 {
        if out[to] == -1 {
            out[to] = 0;
            out[0] -= 1;
        }
        out[to] += 1;
    }
    Some(out)
}

fn any_step(board: &[i32; 26], die: i32) -> bool {
    (1..=25).any(|from| step(board, from, from.saturating_sub(die as usize), die).is_some())
}

fn turn_dice(dice: [i32; 2]) -> Vec<i32> {
    if dice[0] == dice[1] {
        vec![dice[0]; 4]
    } else {
        dice.to_vec()
    }
}

pub struct CheckerPath {
    pub board: [i32; 26],
    pub steps: Vec<(usize, usize, i32)>,
}

/// Complete checker turn in absolute board coordinates (`0` = Black bar,
/// `25` = White bar, `-1` = White bear-off, `26` = Black bear-off) paired with
/// the die face consumed by each step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbsoluteCheckerTurn {
    pub steps: Vec<(i32, i32)>,
    pub dice: Vec<i32>,
}

/// Converts a mover-relative [`CheckerPath`] into absolute board coordinates.
pub fn checker_turn_from_path(path: &CheckerPath, player: i32) -> AbsoluteCheckerTurn {
    let absolute = |point: i32| if player == 0 { point } else { 25 - point };
    let mut steps = Vec::with_capacity(path.steps.len());
    let mut dice = Vec::with_capacity(path.steps.len());
    for &(from, to, die) in &path.steps {
        steps.push((
            absolute(from as i32),
            absolute(if to == 0 { -1 } else { to as i32 }),
        ));
        dice.push(die);
    }
    AbsoluteCheckerTurn { steps, dice }
}

/// Complete checker paths in mover-relative coordinates, with absolute end
/// boards. An active position with no legal path is a forced pass.
pub fn checker_paths(board: &[i32; 26], player: i32, dice: [i32; 2]) -> Result<Vec<CheckerPath>> {
    ensure!(matches!(player, 0 | 1), "Invalid checker turn player");
    ensure!(
        dice.iter().all(|die| (1..=6).contains(die)),
        "Invalid checker turn dice"
    );
    ensure!(
        board.iter().all(|count| (-15..=15).contains(count)),
        "Invalid checker counts"
    );
    valid_board(board)?;
    ensure!(
        board.iter().any(|&count| count > 0) && board.iter().any(|&count| count < 0),
        "Checker turns require an active position"
    );

    let before = local_board(board, player);
    let available = turn_dice(dice);
    let required = max_plays(&before, &available);
    let high = dice[0].max(dice[1]);
    let higher_die = (dice[0] != dice[1] && any_step(&before, high)).then_some(high);
    let mut paths = Vec::new();
    if required > 0 {
        collect_checker_paths(&before, &available, &mut Vec::new(), required, &mut paths);
    }
    let full_boards = paths
        .iter()
        .filter(|path| path.steps.len() == required)
        .map(|path| path.board)
        .collect::<Vec<_>>();
    paths.retain_mut(|path| {
        if path.steps.len() < required && !full_boards.contains(&path.board) {
            return false;
        }
        if let ([(from, to, die)], Some(high)) = (path.steps.as_slice(), higher_die)
            && *die != high
            && !(is_finished(&path.board) && step(&before, *from, *to, high).is_some())
        {
            return false;
        }
        path.board = local_board(&path.board, player);
        true
    });
    Ok(paths)
}

fn collect_checker_paths(
    board: &[i32; 26],
    dice: &[i32],
    steps: &mut Vec<(usize, usize, i32)>,
    required: usize,
    paths: &mut Vec<CheckerPath>,
) {
    if steps.len() == required || is_finished(board) {
        paths.push(CheckerPath {
            board: *board,
            steps: steps.clone(),
        });
        return;
    }
    for (index, &die) in dice.iter().enumerate() {
        if index > 0 && dice[index - 1] == die {
            continue;
        }
        let mut remaining = dice.to_vec();
        remaining.remove(index);
        for from in 1usize..=25 {
            let to = from.saturating_sub(die as usize);
            if let Some(after) = step(board, from, to, die) {
                steps.push((from, to, die));
                collect_checker_paths(&after, &remaining, steps, required, paths);
                steps.pop();
            }
        }
    }
}

fn max_plays(board: &[i32; 26], dice: &[i32]) -> usize {
    let mut best = 0;
    for (i, die) in dice.iter().enumerate() {
        if i > 0 && dice[i - 1] == *die {
            continue;
        }
        let mut rest = dice.to_vec();
        rest.remove(i);
        for from in 1usize..=25 {
            if let Some(after) = step(board, from, from.saturating_sub(*die as usize), *die) {
                best = best.max(1 + max_plays(&after, &rest));
                if best == dice.len() {
                    return best;
                }
            }
        }
    }
    best
}

/// Bearing off the last checker ends the game, so a play can stop before every
/// die is used. The rules still require the most dice that any order can use,
/// so such a short play stands only for a full play with the same result:
/// `3/off` with 5-2 is `3/1/off`, unless the 1-point holds a blot the full play
/// hits. Returns true when a play of `required` dice ends on `target`.
fn full_play_reaches(board: &[i32; 26], dice: &[i32], required: usize, target: &[i32; 26]) -> bool {
    if required == 0 {
        return board == target;
    }
    dice.iter().enumerate().any(|(i, die)| {
        if i > 0 && dice[i - 1] == *die {
            return false;
        }
        let mut rest = dice.to_vec();
        rest.remove(i);
        (1usize..=25).any(|from| {
            step(board, from, from.saturating_sub(*die as usize), *die)
                .is_some_and(|after| full_play_reaches(&after, &rest, required - 1, target))
        })
    })
}

fn apply_pairs(board: &[i32; 26], moves: &[(usize, usize)], dice: &[i32]) -> Option<[i32; 26]> {
    let Some(&(from, to)) = moves.first() else {
        // Refuse missing checker moves when a remaining die is still playable.
        return (!dice.iter().any(|d| any_step(board, *d))).then_some(*board);
    };
    for (i, die) in dice.iter().enumerate() {
        if i > 0 && dice[i - 1] == *die {
            continue;
        }
        if let Some(next) = step(board, from, to, *die) {
            let mut rest = dice.to_vec();
            rest.remove(i);
            if let Some(result) = apply_pairs(&next, &moves[1..], &rest) {
                return Some(result);
            }
        }
    }
    None
}

type ExpandedPlay = ([i32; 26], Vec<(usize, usize)>);

fn expand_runs(
    board: &[i32; 26],
    runs: &[(usize, usize)],
    dice: &[i32],
    remaining: usize,
    allow_short_finish: bool,
) -> Option<ExpandedPlay> {
    if runs.is_empty() {
        // Bearing off the final checker ends the game. The caller checks that
        // a short finish matches a play that uses every required die.
        return (remaining == 0 || (allow_short_finish && is_finished(board)))
            .then(|| (*board, Vec::new()));
    }
    if remaining == 0 || runs.len() > remaining || remaining > dice.len() {
        return None;
    }
    for (run, &(from, target)) in runs.iter().enumerate() {
        if runs[..run].contains(&(from, target)) {
            continue;
        }
        for (die_index, &die) in dice.iter().enumerate() {
            if die_index > 0 && dice[die_index - 1] == die {
                continue;
            }
            let to = from.saturating_sub(die as usize);
            // Joined notation has no intermediate hits. A hit must be an explicit
            // endpoint in the source, otherwise choosing a path would invent one.
            if to < target || (to != target && board[to] == -1) {
                continue;
            }
            let Some(next) = step(board, from, to, die) else {
                continue;
            };
            let mut next_runs = runs.to_vec();
            if to == target {
                next_runs.remove(run);
            } else {
                next_runs[run].0 = to;
            }
            let mut next_dice = dice.to_vec();
            next_dice.remove(die_index);
            if let Some((after, mut steps)) = expand_runs(
                &next,
                &next_runs,
                &next_dice,
                remaining - 1,
                allow_short_finish,
            ) {
                steps.insert(0, (from, to));
                return Some((after, steps));
            }
        }
    }
    None
}

/// Expand a play whose runs may join several dice into one From/To pair, as XG
/// files imported from text do. Expand at most four dice using the replayed
/// board, including bar priority and legal overshoots. SGF imports themselves
/// continue to require explicit steps.
pub fn expand_joined_play(
    board: &mut [i32; 26],
    player: i32,
    dice: [i32; 2],
    runs: &[(usize, usize)],
) -> Result<Vec<(usize, usize)>> {
    ensure!(dice.iter().all(|d| (1..=6).contains(d)), "invalid dice");
    ensure!(
        runs.len() <= 4
            && runs
                .iter()
                .all(|&(from, to)| (1..=25).contains(&from) && to < from),
        "invalid checker run"
    );
    let available = turn_dice(dice);
    let before = local_board(board, player);
    let required = max_plays(&before, &available);
    // Prefer the short notation of a final bear-off, such as `3/off`, while it
    // matches a full play; otherwise expand the runs with every required die.
    let (after, steps) = expand_runs(&before, runs, &available, required, true)
        .filter(|(after, steps)| {
            steps.len() == required || full_play_reaches(&before, &available, required, after)
        })
        .or_else(|| expand_runs(&before, runs, &available, required, false))
        .context("checker runs cannot be expanded to a legal, complete play")?;
    if steps.len() == 1 && dice[0] != dice[1] {
        let high = dice[0].max(dice[1]);
        let (from, to) = steps[0];
        ensure!(
            step(&before, from, to, high).is_some() || !any_step(&before, high),
            "single checker move must use the larger die"
        );
    }
    *board = local_board(&after, player);
    Ok(steps)
}

/// Apply a complete turn in the given order. Pairs are mover-relative, with
/// bar at 25 and off at 0. The input and output boards use absolute colors.
pub fn apply_checker_turn(
    board: &[i32; 26],
    player: i32,
    dice: [i32; 2],
    pairs: &[(usize, usize)],
) -> Result<[i32; 26]> {
    ensure!(
        matches!(player, 0 | 1) && dice.iter().all(|die| (1..=6).contains(die)),
        "Invalid checker turn context"
    );
    let available = turn_dice(dice);
    let before = local_board(board, player);
    let after =
        apply_pairs(&before, pairs, &available).context("Illegal or incomplete checker move")?;
    let required = max_plays(&before, &available);
    ensure!(
        pairs.len() == required
            || (is_finished(&after) && full_play_reaches(&before, &available, required, &after)),
        "checker play does not use the maximum possible dice"
    );
    if pairs.len() == 1 && dice[0] != dice[1] {
        let high = dice[0].max(dice[1]);
        let (from, to) = pairs[0];
        ensure!(
            step(&before, from, to, high).is_some() || !any_step(&before, high),
            "single checker move must use the larger die"
        );
    }
    Ok(local_board(&after, player))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joined_runs_interleave_bar_entries_before_continuing() {
        let mut board = [0; 26];
        board[25] = 2;
        board[1] = -1;
        let steps = expand_joined_play(&mut board, 0, [3, 3], &[(25, 19), (25, 19)]).unwrap();
        assert_eq!(&steps[..2], &[(25, 22), (25, 22)]);
        assert_eq!(steps.len(), 4);
        assert_eq!(board[25], 0);
        assert_eq!(board[19], 2);
    }

    #[test]
    fn joined_runs_do_not_invent_intermediate_hits() {
        let mut board = [0; 26];
        board[13] = 1;
        board[8] = -1;
        let steps = expand_joined_play(&mut board, 0, [5, 1], &[(13, 7)]).unwrap();
        assert_eq!(steps, vec![(13, 12), (12, 7)]);
        assert_eq!(board[8], -1);
        assert_eq!(board[0], 0);
        assert_eq!(board[7], 1);
        board[13] = 1;
        board[7] = 0;
        board[12] = -2;
        let before = board;
        assert!(expand_joined_play(&mut board, 0, [5, 1], &[(13, 7)]).is_err());
        assert_eq!(board, before);
    }

    #[test]
    fn joined_runs_keep_endpoint_hits_for_both_players() {
        for player in [0, 1] {
            let mut local = [0; 26];
            local[13] = 1;
            local[7] = -1;
            let mut board = if player == 0 {
                local
            } else {
                std::array::from_fn(|i| -local[25 - i])
            };
            let steps = expand_joined_play(&mut board, player, [5, 1], &[(13, 7)]).unwrap();
            assert_eq!(steps.len(), 2);
            let after = if player == 0 {
                board
            } else {
                std::array::from_fn(|i| -board[25 - i])
            };
            assert_eq!(after[13], 0);
            assert_eq!(after[7], 1);
            assert_eq!(after[0], -1);
        }
    }

    /// Last checker on the 3-point, roll 5-2. GNUbg 1.08.003 lists only
    /// `3/1*/off` when an opposing blot sits on the 1-point and `3/off`
    /// without the blot.
    fn last_checker_on_three(blot_on_one: bool) -> [i32; 26] {
        let mut board = [0; 26];
        board[3] = 1;
        if blot_on_one {
            board[1] = -1;
            board[19] = -14;
        } else {
            board[19] = -15;
        }
        board
    }

    fn mirrored(board: [i32; 26]) -> [i32; 26] {
        std::array::from_fn(|i| -board[25 - i])
    }

    #[test]
    fn final_bear_off_must_use_both_dice_when_that_hits() {
        for player in [0, 1] {
            let local = last_checker_on_three(true);
            let board = if player == 0 { local } else { mirrored(local) };
            let paths = checker_paths(&board, player, [5, 2]).unwrap();
            let steps = paths
                .iter()
                .map(|path| path.steps.clone())
                .collect::<Vec<_>>();
            assert_eq!(steps, vec![vec![(3, 1, 2), (1, 0, 5)]], "player {player}");
            let after = if player == 0 {
                paths[0].board
            } else {
                mirrored(paths[0].board)
            };
            assert_eq!(after[0], -1, "the hit blot is on the bar");

            assert!(apply_checker_turn(&board, player, [5, 2], &[(3, 0)]).is_err());
            assert_eq!(
                apply_checker_turn(&board, player, [5, 2], &[(3, 1), (1, 0)]).unwrap(),
                paths[0].board
            );

            let mut joined = board;
            assert!(expand_joined_play(&mut joined, player, [5, 2], &[(3, 0)]).is_err());
            assert_eq!(joined, board);
            let mut joined = board;
            assert_eq!(
                expand_joined_play(&mut joined, player, [5, 2], &[(3, 1), (1, 0)]).unwrap(),
                vec![(3, 1), (1, 0)]
            );
            assert_eq!(joined, paths[0].board);
        }
    }

    #[test]
    fn final_bear_off_may_skip_a_die_when_the_board_is_the_same() {
        let board = last_checker_on_three(false);
        let paths = checker_paths(&board, 0, [5, 2]).unwrap();
        assert!(paths.iter().any(|path| path.steps == [(3, 0, 5)]));
        assert!(paths.iter().all(|path| is_finished(&path.board)));
        let after = apply_checker_turn(&board, 0, [5, 2], &[(3, 0)]).unwrap();
        assert!(is_finished(&after));
        let mut joined = board;
        assert_eq!(
            expand_joined_play(&mut joined, 0, [5, 2], &[(3, 0)]).unwrap(),
            vec![(3, 0)]
        );

        // Doubles: 2-2 bears off from the 3-point in two steps or fewer.
        let mut board = last_checker_on_three(true);
        board[3] = 0;
        board[4] = 1;
        board[2] = 1;
        assert!(apply_checker_turn(&board, 0, [2, 2], &[(4, 2), (2, 0), (2, 0)]).is_ok());
    }

    #[test]
    fn joined_bearing_off_and_single_die_priority_follow_the_rules() {
        let mut board = [0; 26];
        board[6] = 1;
        board[24] = -1;
        let steps = expand_joined_play(&mut board, 0, [5, 4], &[(6, 0)]).unwrap();
        assert_eq!(steps.len(), 2);
        assert!(!board.iter().any(|n| *n > 0));
        let mut board = [0; 26];
        board[25] = 1;
        board[14] = -2;
        let before = board;
        assert!(expand_joined_play(&mut board, 0, [6, 5], &[(25, 20)]).is_err());
        assert_eq!(board, before);
    }
}
