//! Board facts that differ between two checker plays of the same roll.
//!
//! The facts are counted from the resulting boards alone. They describe what
//! a play does (blots left, shots allowed, points made, checkers hit); the
//! engine's equities remain the measure of which play is better.

use crate::backgammon::board::{has_contact, local_board, pip_counts, validate};
use crate::move_assessments::after_checker_play;
use serde::{Deserialize, Serialize};

/// The board is already mover-relative. Generate complete legal turns for
/// the other side, which enters on 1..6. A former blot that disappeared was
/// hit, even when the hitting checker moved on. Count each roll once, using
/// the costliest blot hit by any legal path for the pip-loss statistic.
fn hitting_rolls(local: &[i32; 26]) -> (i32, i32) {
    if !has_contact(local) || !local[1..=24].contains(&1) {
        return (0, 0);
    }
    let blots: Vec<usize> = (1..=24).filter(|&p| local[p] == 1).collect();
    let (mut rolls, mut pips) = (0, 0);
    for first in 1..=6 {
        for second in first..=6 {
            let Ok(paths) = crate::backgammon::checker_paths(local, 1, [first, second]) else {
                // Inactive or invalid boards have no legal reply.
                return (0, 0);
            };
            if let Some(&blot) = blots
                .iter()
                .find(|&&p| paths.iter().any(|path| path.board[p] <= 0))
            {
                let weight = if first == second { 1 } else { 2 };
                rolls += weight;
                pips += weight * (25 - blot as i32);
            }
        }
    }
    (rolls, pips)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayFacts {
    /// The mover's single checkers on points 1 to 24, as point numbers.
    pub blots: Vec<i32>,
    /// Opponent rolls out of 36 that can hit one of those blots.
    pub hitting_rolls: i32,
    /// Pips the mover loses to hits, summed over the 36 opponent rolls when
    /// each roll hits the blot that costs most. Divide by 36 for the average.
    pub hit_pips: i32,
    /// Checkers on the mover's 1 to 3 points while the opponent still has a
    /// checker behind the mover's rearmost one; 0 once contact is over.
    pub deep_checkers: i32,
    /// Checkers beyond the third on any point.
    pub stacked_checkers: i32,
    /// Points the mover holds with two or more checkers.
    pub points: Vec<i32>,
    /// Held points among the mover's home points 1 to 6.
    pub home_points: i32,
    /// Longest run of adjacent held points.
    pub longest_prime: i32,
    /// Opponent checkers on the bar after the play.
    pub opponent_on_bar: i32,
    pub pips: i32,
    pub opponent_pips: i32,
}

pub(crate) fn facts(board: &[i32; 26], player: i32) -> PlayFacts {
    let local = local_board(board, player);
    let held = |point: usize| local[point] >= 2;
    let mut longest = 0;
    let mut run = 0;
    for point in 1..=24 {
        run = if held(point) { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let point_numbers = |keep: &dyn Fn(usize) -> bool| -> Vec<i32> {
        (1..=24usize)
            .filter(|point| keep(*point))
            .map(|point| point as i32)
            .collect()
    };
    let (hitting_rolls, hit_pips) = hitting_rolls(&local);
    let contact = has_contact(&local);
    let [pips, opponent_pips] = pip_counts(&local);
    PlayFacts {
        blots: point_numbers(&|point| local[point] == 1),
        hitting_rolls,
        hit_pips,
        deep_checkers: if contact {
            local[1..=3].iter().copied().filter(|n| *n > 0).sum()
        } else {
            0
        },
        stacked_checkers: local[1..=24].iter().map(|count| (count - 3).max(0)).sum(),
        points: point_numbers(&held),
        home_points: (1..=6).filter(|point| held(*point)).count() as i32,
        longest_prime: longest,
        opponent_on_bar: (-local[0]).max(0),
        pips,
        opponent_pips,
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveExplanationRequest {
    /// Absolute-color board before the play, as in the game-plan request.
    pub board: [i32; 26],
    /// Mover: 0 White, 1 Black.
    pub player: i32,
    pub dice: [i32; 2],
    /// Checker notation of the two plays to compare.
    pub best: String,
    pub played: String,
}

#[derive(Debug, Serialize)]
pub struct MoveExplanation {
    pub best: PlayFacts,
    pub played: PlayFacts,
}

pub fn explain(request: &MoveExplanationRequest) -> Result<MoveExplanation, &'static str> {
    if !(0..=1).contains(&request.player) {
        return Err("player must be 0 (White) or 1 (Black)");
    }
    if request.dice.iter().any(|die| !(1..=6).contains(die)) {
        return Err("dice must be between 1 and 6");
    }
    validate(&request.board).map_err(|_| "Invalid board")?;
    let after = |notation: &str| {
        after_checker_play(request.board, request.player, request.dice, notation)
            .ok_or("A play is not legal checker notation for this board and roll")
    };
    Ok(MoveExplanation {
        best: facts(&after(&request.best)?, request.player),
        played: facts(&after(&request.played)?, request.player),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backgammon::initial_board;

    fn opening(player: i32, best: &str, played: &str) -> MoveExplanation {
        explain(&MoveExplanationRequest {
            board: initial_board(),
            player,
            dice: [6, 1],
            best: best.into(),
            played: played.into(),
        })
        .unwrap()
    }

    #[test]
    fn opening_six_one_counts_points_blots_and_shots() {
        let result = opening(0, "13/7 8/7", "8/2 6/5");
        // Making the bar point leaves no blot and a three-point block.
        assert_eq!(result.best.blots, Vec::<i32>::new());
        assert_eq!(result.best.hitting_rolls, 0);
        assert_eq!(result.best.points, vec![6, 7, 8, 13, 24]);
        assert_eq!(result.best.longest_prime, 3);
        // Blots on the 2 and 5 points face the two checkers on the 1 point:
        // any 1 (11 rolls), any 4 without a 1 (9 rolls) and 2-2 hit.
        assert_eq!(result.played.blots, vec![2, 5]);
        assert_eq!(result.played.hitting_rolls, 21);
        assert_eq!(result.best.hit_pips, 0);
        // The checkers on the 1 point reach the 2 point with a 1 (11 rolls,
        // 23 pips each); the other ten hitting rolls take the 5 point for 20.
        assert_eq!(result.played.hit_pips, 11 * 23 + 10 * 20);
        // 8/2 puts a checker out of play; both plays keep five on the midpoint
        // or the 6 point.
        assert_eq!(result.best.deep_checkers, 0);
        assert_eq!(result.played.deep_checkers, 1);
        assert_eq!(result.best.stacked_checkers, 1 + 2);
        assert_eq!(result.played.stacked_checkers, 2 + 1);
        assert_eq!(result.played.points, vec![6, 8, 13, 24]);
        assert_eq!(result.played.longest_prime, 1);
        assert_eq!(result.best.pips, 160);
        assert_eq!(result.played.pips, 160);
        assert_eq!(result.best.opponent_pips, 167);
    }

    #[test]
    fn both_colors_see_the_same_facts_on_the_mirrored_board() {
        // Black's opening points mirror White's; Black's 13/7 8/7 is the same play.
        let white = opening(0, "13/7 8/7", "24/23 13/7");
        let black = opening(1, "13/7 8/7", "24/23 13/7");
        assert_eq!(white.best, black.best);
        assert_eq!(white.played, black.played);
        // Splitting the back checkers and slotting the bar point leaves three blots.
        assert_eq!(white.played.blots, vec![7, 23, 24]);
        assert_eq!(white.played.points, vec![6, 8, 13]);
    }

    #[test]
    fn hits_and_bar_entry_are_counted() {
        // White has a blot on the 5 point; Black has one checker on the bar.
        let mut board = [0; 26];
        board[5] = 1;
        board[6] = 2;
        board[0] = -1;
        // Entering with a 5 hits (11 rolls). 4-1 and 3-2 enter with one die and
        // hit with the other (4 rolls). 1-1 only reaches the 4 point, and no
        // other double lands on the 5 point.
        // Each hit sends the checker from the 5 point to the bar: 20 pips.
        assert_eq!(hitting_rolls(&board), (15, 15 * 20));
        let facts = facts(&board, 0);
        assert_eq!(facts.opponent_on_bar, 1);
        assert_eq!(facts.opponent_pips, 25);
    }

    #[test]
    fn hitting_requires_a_complete_turn_in_both_orientations() {
        let mut board = [0; 26];
        board[0] = -1;
        board[4] = -1;
        board[1] = 1;
        board[6] = 2;
        board[9] = 2;
        // On 1-5 entering on 1 would hit, but neither 1/6 nor 4/9 can use
        // the five. Entering on 5 and moving 4/5 uses both dice and is mandatory.
        for player in [0, 1] {
            let f = facts(&local_board(&board, player), player);
            assert_eq!((f.hitting_rolls, f.hit_pips), (9, 9 * 24));
        }
        board[9] = 0;
        assert_eq!(hitting_rolls(&board), (11, 11 * 24));
    }

    #[test]
    fn higher_die_and_forced_pass_constrain_bar_hits() {
        let mut board = [0; 26];
        board[0] = -1;
        board[1] = 1;
        board[3..=6].fill(2);
        // 1-2 cannot use both. The higher die enters without hitting.
        assert_eq!(hitting_rolls(&board), (9, 9 * 24));
        board[1..=6].fill(2);
        board[7] = 1;
        assert_eq!(hitting_rolls(&board), (0, 0));
    }

    #[test]
    fn invalid_requests_are_rejected() {
        let request = |dice, best: &str| MoveExplanationRequest {
            board: initial_board(),
            player: 0,
            dice,
            best: best.into(),
            played: "13/7 8/7".into(),
        };
        assert!(explain(&request([6, 1], "13/7 8/7")).is_ok());
        assert!(explain(&request([7, 1], "13/7 8/7")).is_err());
        assert!(explain(&request([6, 1], "24/1")).is_err());
        assert!(explain(&request([6, 1], "")).is_err());
    }
}
