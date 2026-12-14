//! Shared interactive checker-turn state machine used by Play, Positions Practice,
//! and Study (FSRS, Practice Rounds, Transfer Practice, Recurring Mistakes).
//!
//! Uses `neondojo_rules::backgammon::checker_turn_from_path` as the single
//! authoritative source of mover-relative → absolute coordinate conversion, and
//! preserves die identity per step so bearing off with two distinct dice from
//! the same point, second-die-only checkers, and White/Black symmetry all behave
//! identically across workspaces.

pub use neondojo::play::compute_checker_turns;
use neondojo::play::{CheckerTurn, PlayStep};
use neondojo_board::{BoardDiceInteraction, BoardInteractionState, DieUsage};
use std::collections::BTreeMap;

/// A single local checker step along with the die face it consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckerStepWithDie {
    pub from: i32,
    pub to: i32,
    pub die: u8,
}

/// Returns `true` when `turn` starts with every `(from, to, die)` in `prefix`.
pub fn turn_matches_prefix(turn: &CheckerTurn, prefix: &[CheckerStepWithDie]) -> bool {
    if turn.steps.len() < prefix.len() || turn.dice.len() < prefix.len() {
        return false;
    }
    prefix.iter().enumerate().all(|(idx, step)| {
        turn.steps[idx].from == step.from
            && turn.steps[idx].to == step.to
            && turn.dice[idx] == i32::from(step.die)
    })
}

/// Computes the next clickable source → step map at step `index`, prioritizing
/// `preferred_die` when a checker can legally move with either remaining die,
/// while still allowing checkers that can only move with the other die to be
/// clicked immediately without swapping.
pub fn next_checker_steps_iter<'a>(
    turns: impl IntoIterator<Item = &'a CheckerTurn>,
    index: usize,
    preferred_die: Option<u8>,
) -> BTreeMap<i32, CheckerStepWithDie> {
    let mut choices: BTreeMap<i32, CheckerStepWithDie> = BTreeMap::new();
    for turn in turns {
        let Some(step) = turn.steps.get(index) else {
            continue;
        };
        let Some(&die_i32) = turn.dice.get(index) else {
            continue;
        };
        let die = u8::try_from(die_i32).unwrap_or(0);
        if !choices.contains_key(&step.from) || preferred_die == Some(die) {
            choices.insert(
                step.from,
                CheckerStepWithDie {
                    from: step.from,
                    to: step.to,
                    die,
                },
            );
        }
    }
    choices
}

/// Reusable interactive click/swap/undo/die-usage state machine for checker turns.
#[derive(Debug, Clone, Default)]
pub struct InteractiveCheckerTurn {
    saved_dice: Vec<u8>,
    turns: Vec<CheckerTurn>,
    steps: Vec<CheckerStepWithDie>,
    hovered: Option<i32>,
    swapped: bool,
}

impl InteractiveCheckerTurn {
    pub fn new(dice: Vec<u8>, turns: Vec<CheckerTurn>) -> Self {
        Self {
            saved_dice: dice,
            turns,
            steps: Vec::new(),
            hovered: None,
            swapped: false,
        }
    }

    /// Refreshes legal paths and dice after the backend accepts a session update.
    /// A hint or mode change keeps the currently staged turn.
    pub fn replace_catalog(
        &mut self,
        dice: Vec<u8>,
        turns: Vec<CheckerTurn>,
        preserve_steps: bool,
    ) {
        self.saved_dice = dice;
        self.turns = turns;
        if !preserve_steps {
            self.reset();
        }
    }

    pub fn saved_dice(&self) -> &[u8] {
        &self.saved_dice
    }

    pub fn turns(&self) -> &[CheckerTurn] {
        &self.turns
    }

    /// Active dice in display order (reversed when swapped).
    pub fn dice(&self) -> Vec<u8> {
        if self.swapped {
            self.saved_dice.iter().copied().rev().collect()
        } else {
            self.saved_dice.clone()
        }
    }

    pub fn steps(&self) -> &[CheckerStepWithDie] {
        &self.steps
    }

    pub fn step_pairs(&self) -> Vec<(i32, i32)> {
        self.steps.iter().map(|s| (s.from, s.to)).collect()
    }

    pub fn play_steps(&self) -> Vec<PlayStep> {
        self.steps
            .iter()
            .map(|s| PlayStep {
                from: s.from,
                to: s.to,
            })
            .collect()
    }

    pub fn hovered(&self) -> Option<i32> {
        self.hovered
    }

    pub fn is_swapped(&self) -> bool {
        self.swapped
    }

    pub fn set_hover(&mut self, point: Option<i32>) -> bool {
        if self.hovered != point {
            self.hovered = point;
            true
        } else {
            false
        }
    }

    /// True when no legal checker moves exist (forced pass / dance).
    pub fn is_forced_pass(&self) -> bool {
        self.turns.is_empty() || (self.turns.len() == 1 && self.turns[0].steps.is_empty())
    }

    /// True when clicking the dice pair swaps their priority order.
    pub fn can_swap(&self, interactive: bool) -> bool {
        let dice = self.dice();
        interactive
            && !self.is_forced_pass()
            && self.steps.is_empty()
            && dice.len() == 2
            && dice[0] != dice[1]
    }

    /// Consumed-die mask (`Unused` / `Half` / `Used`) for the two displayed dice.
    pub fn used_dice(&self) -> [DieUsage; 2] {
        let dice = self.dice();
        let played: Vec<u8> = self.steps.iter().map(|s| s.die).collect();
        DieUsage::for_turn(&dice, &played)
    }

    /// Die states for the two displayed dice, greying out dice that no legal
    /// continuation of the staged steps can play (including a forced pass).
    pub fn dice_usage_with_blocked(&self) -> [DieUsage; 2] {
        let dice = self.dice();
        let played: Vec<u8> = self.steps.iter().map(|s| s.die).collect();
        let index = self.steps.len();
        let continuations = self.matching_turns();
        let remaining_moves = continuations
            .iter()
            .map(|turn| turn.steps.len().saturating_sub(index))
            .max()
            .unwrap_or(0);
        let mut playable: Vec<u8> = continuations
            .iter()
            .flat_map(|turn| turn.dice.iter().skip(index))
            .filter_map(|&die| u8::try_from(die).ok())
            .collect();
        playable.sort_unstable();
        playable.dedup();
        DieUsage::for_turn_with_blocked(&dice, &played, &playable, remaining_moves)
    }

    pub fn matching_turns(&self) -> Vec<&CheckerTurn> {
        self.turns
            .iter()
            .filter(|turn| turn_matches_prefix(turn, &self.steps))
            .collect()
    }

    /// Next clickable source → step map prioritizing the current preferred die.
    pub fn choices(&self) -> BTreeMap<i32, CheckerStepWithDie> {
        let continuations = self.matching_turns();
        let dice = self.dice();
        let preferred = dice.get(self.steps.len()).copied();
        next_checker_steps_iter(continuations, self.steps.len(), preferred)
    }

    /// Points holding checkers that can legally perform the next step.
    pub fn sources(&self) -> Vec<i32> {
        self.choices().keys().copied().collect()
    }

    /// Destination point(s) for `source` under the current preferred die.
    pub fn destinations_for(&self, source: i32) -> Vec<i32> {
        self.choices()
            .get(&source)
            .map(|step| vec![step.to])
            .unwrap_or_default()
    }

    /// Destination point(s) for the currently hovered source.
    pub fn destinations(&self) -> Vec<i32> {
        self.hovered
            .map(|src| self.destinations_for(src))
            .unwrap_or_default()
    }

    /// True when the current prefix forms a complete legal turn (or forced pass).
    pub fn is_complete(&self) -> bool {
        self.is_forced_pass() || self.completed_path_index().is_some()
    }

    /// Index in the original catalog of the first full path matching the staged dice and steps.
    pub fn completed_path_index(&self) -> Option<usize> {
        self.turns.iter().position(|turn| {
            turn.steps.len() == self.steps.len() && turn_matches_prefix(turn, &self.steps)
        })
    }

    /// Executes a single-click checker step from `point`.
    pub fn click_point(&mut self, point: i32) -> Option<CheckerStepWithDie> {
        let step = *self.choices().get(&point)?;
        self.steps.push(step);
        self.hovered = None;
        Some(step)
    }

    /// Swaps the priority order of two non-double dice before any step is played.
    /// Keeps any hovered source that remains legal so live hover preview arrows flip in place.
    pub fn swap_dice(&mut self, interactive: bool) -> bool {
        if !self.can_swap(interactive) {
            return false;
        }
        self.swapped = !self.swapped;
        if let Some(src) = self.hovered
            && !self.choices().contains_key(&src)
        {
            self.hovered = None;
        }
        true
    }

    /// Pops the last played checker step.
    pub fn undo(&mut self) -> Option<CheckerStepWithDie> {
        let popped = self.steps.pop()?;
        self.hovered = None;
        Some(popped)
    }

    /// Clears all played steps and hover state (preserving dice & legal turns).
    pub fn reset(&mut self) -> bool {
        if self.steps.is_empty() && self.hovered.is_none() && !self.swapped {
            return false;
        }
        self.steps.clear();
        self.hovered = None;
        self.swapped = false;
        true
    }

    /// Computes the chained `(from, to)` preview steps for hovering `source`
    /// along the active die order (showing e.g. both dice combined as two
    /// separate arrows, or up to 4 chained steps for doubles).
    pub fn preview_chain_for(&self, source: i32) -> Vec<(i32, i32)> {
        let choices = self.choices();
        let Some(&first) = choices.get(&source) else {
            return Vec::new();
        };
        self.preview_steps(first)
            .into_iter()
            .map(|s| (s.from, s.to))
            .collect()
    }

    fn preview_steps(&self, first: CheckerStepWithDie) -> Vec<CheckerStepWithDie> {
        let dice = self.dice();
        let mut sim_prefix = self.steps.clone();
        sim_prefix.push(first);
        let mut chain = vec![first];
        let mut current = first.to;

        while (1..=24).contains(&current) {
            let next_idx = sim_prefix.len();
            let preferred = dice.get(next_idx).copied();
            let continuations = self
                .turns
                .iter()
                .filter(|turn| turn_matches_prefix(turn, &sim_prefix));
            let next_choices = next_checker_steps_iter(continuations, next_idx, preferred);
            let Some(&next_step) = next_choices.get(&current) else {
                break;
            };
            chain.push(next_step);
            sim_prefix.push(next_step);
            current = next_step.to;
        }
        chain
    }

    pub fn interaction_state(&self, interactive: bool) -> BoardInteractionState {
        self.interaction_state_at(interactive, self.hovered)
    }

    pub fn interaction_state_at(
        &self,
        interactive: bool,
        hover: Option<i32>,
    ) -> BoardInteractionState {
        let choices = if interactive {
            self.choices()
        } else {
            BTreeMap::new()
        };
        let mut checker_move_chains = BTreeMap::new();
        let mut checker_dice = BTreeMap::new();
        for (&source, &first) in &choices {
            let chain = self.preview_steps(first);
            checker_move_chains.insert(
                source,
                chain.iter().map(|step| (step.from, step.to)).collect(),
            );
            checker_dice.insert(source, chain.iter().map(|step| step.die).collect());
        }
        let checker_moves: BTreeMap<_, _> = choices
            .into_iter()
            .map(|(src, step)| (src, step.to))
            .collect();
        let hovered_source = hover.filter(|src| checker_moves.contains_key(src));
        BoardInteractionState {
            checker_moves,
            checker_move_chains,
            checker_dice,
            hovered_source,
            dice: Some(BoardDiceInteraction {
                can_swap: self.can_swap(interactive),
                used: self.used_dice(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neondojo_rules::backgammon::initial_board;

    fn mirror_board(board: &[i32; 26]) -> [i32; 26] {
        let mut out = [0i32; 26];
        for i in 0..26 {
            out[25 - i] = -board[i];
        }
        out
    }

    fn turn_for(board: &[i32; 26], player: i32, dice: [u8; 2]) -> InteractiveCheckerTurn {
        let turns = compute_checker_turns(board, player, [i32::from(dice[0]), i32::from(dice[1])])
            .expect("valid position");
        InteractiveCheckerTurn::new(dice.to_vec(), turns)
    }

    #[test]
    fn blocked_dice_forced_pass() {
        // 10/9 and 10/4 are both blocked: neither die can be played.
        let mut board = [0i32; 26];
        board[10] = 1;
        board[9] = -2;
        board[4] = -2;
        let turn = turn_for(&board, 0, [6, 1]);
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Blocked, DieUsage::Blocked]
        );
        let black = turn_for(&mirror_board(&board), 1, [6, 1]);
        assert_eq!(
            black.dice_usage_with_blocked(),
            [DieUsage::Blocked, DieUsage::Blocked]
        );
    }

    #[test]
    fn blocked_dice_only_one_die_playable() {
        // 10/4 is blocked and 10/9/3 too, so only the 1 can be played.
        let mut board = [0i32; 26];
        board[10] = 1;
        board[4] = -2;
        board[3] = -2;
        let mut turn = turn_for(&board, 0, [6, 1]);
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Blocked, DieUsage::Unused]
        );
        turn.click_point(10).expect("10/9 with the 1");
        assert!(turn.is_complete());
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Blocked, DieUsage::Used]
        );
    }

    #[test]
    fn blocked_dice_both_playable_stay_open() {
        let mut turn = turn_for(&initial_board(), 0, [6, 1]);
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Unused, DieUsage::Unused]
        );
        turn.click_point(8).expect("8/7 or 8/2");
        let usage = turn.dice_usage_with_blocked();
        assert!(!usage.contains(&DieUsage::Blocked));
    }

    #[test]
    fn blocked_dice_double_with_two_legal_moves() {
        // 10/8/6 is legal, 6/4 is blocked: only two of four moves play.
        let mut board = [0i32; 26];
        board[10] = 1;
        board[4] = -2;
        let mut turn = turn_for(&board, 0, [2, 2]);
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Unused, DieUsage::Blocked]
        );
        turn.click_point(10).expect("10/8");
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Half, DieUsage::Blocked]
        );
        turn.click_point(8).expect("8/6");
        assert!(turn.is_complete());
        assert_eq!(
            turn.dice_usage_with_blocked(),
            [DieUsage::Used, DieUsage::Blocked]
        );
    }

    #[test]
    fn white_and_black_symmetry_highest_die_click() {
        let white_board = initial_board();
        let black_board = mirror_board(&white_board);

        let mut white = turn_for(&white_board, 0, [5, 3]);
        let mut black = turn_for(&black_board, 1, [5, 3]);

        // White clicks 8 -> prefers first/highest die (5) -> 8/3
        let w_step = white.click_point(8).expect("white 8/3");
        assert_eq!(
            w_step,
            CheckerStepWithDie {
                from: 8,
                to: 3,
                die: 5
            }
        );

        // Black clicks mirrored 17 (= 25 - 8) -> MUST ALSO prefer first/highest die (5) -> 17/22
        let b_step = black.click_point(17).expect("black 17/22");
        assert_eq!(
            b_step,
            CheckerStepWithDie {
                from: 17,
                to: 22,
                die: 5
            }
        );

        assert_eq!(white.used_dice(), black.used_dice());
        assert_eq!(white.used_dice(), [DieUsage::Used, DieUsage::Unused]);
    }

    #[test]
    fn white_and_black_symmetry_bear_off_two_distinct_dice_same_point() {
        // White has 2 checkers on point 3; Black has 1 checker on point 24 (out of the way)
        let mut white_board = [0i32; 26];
        white_board[3] = 2;
        white_board[24] = -1;
        let black_board = mirror_board(&white_board);

        let mut white = turn_for(&white_board, 0, [6, 4]);
        let mut black = turn_for(&black_board, 1, [6, 4]);

        assert_eq!(white.interaction_state(true).checker_dice[&3], vec![6]);
        assert_eq!(black.interaction_state(true).checker_dice[&22], vec![6]);

        // First click on White's 3 uses preferred die 6 (bear-off to -1)
        let w1 = white.click_point(3).expect("white bear-off with 6");
        assert_eq!(
            w1,
            CheckerStepWithDie {
                from: 3,
                to: -1,
                die: 6
            }
        );
        assert_eq!(white.used_dice(), [DieUsage::Used, DieUsage::Unused]);
        assert!(!white.is_complete());
        // Second click on White's 3 MUST use remaining die 4 (die identity preserved)
        let w2 = white.click_point(3).expect("white bear-off with 4");
        assert_eq!(
            w2,
            CheckerStepWithDie {
                from: 3,
                to: -1,
                die: 4
            }
        );
        assert!(white.is_complete());
        assert_eq!(white.used_dice(), [DieUsage::Used, DieUsage::Used]);

        // Mirrored Black on point 22 (= 25 - 3), bearing off to 26
        let b1 = black.click_point(22).expect("black bear-off with 6");
        assert_eq!(
            b1,
            CheckerStepWithDie {
                from: 22,
                to: 26,
                die: 6
            }
        );
        assert_eq!(black.used_dice(), [DieUsage::Used, DieUsage::Unused]);
        assert!(!black.is_complete());
        let b2 = black.click_point(22).expect("black bear-off with 4");
        assert_eq!(
            b2,
            CheckerStepWithDie {
                from: 22,
                to: 26,
                die: 4
            }
        );
        assert!(black.is_complete());
        assert_eq!(black.used_dice(), [DieUsage::Used, DieUsage::Used]);
    }

    #[test]
    fn white_and_black_symmetry_second_die_only_clickable_without_swap() {
        // White has checkers on 10 and 8. Black blocks point 4 (with 2 checkers) and point 2.
        // Roll [6, 1]: checker on 10 is blocked on 4 (6-die) but can move 10/9 (1-die).
        // Checker on 8 can move 8/2? Blocked! Let's block point 4 only, leaving 8/2 open for 6-die.
        let mut white_board = [0i32; 26];
        white_board[10] = 1;
        white_board[8] = 1;
        white_board[4] = -2;
        let black_board = mirror_board(&white_board);

        let mut white = turn_for(&white_board, 0, [6, 1]);
        let mut black = turn_for(&black_board, 1, [6, 1]);

        // Point 10 (White) can ONLY move with the second die (1), and must be clickable WITHOUT swap!
        assert!(white.sources().contains(&10));
        let w1 = white.click_point(10).expect("white 10/9 with 1-die");
        assert_eq!(
            w1,
            CheckerStepWithDie {
                from: 10,
                to: 9,
                die: 1
            }
        );
        assert_eq!(white.used_dice(), [DieUsage::Unused, DieUsage::Used]);
        // Now 8/2 completes the turn with the 6-die
        let w2 = white.click_point(8).expect("white 8/2 with 6-die");
        assert_eq!(
            w2,
            CheckerStepWithDie {
                from: 8,
                to: 2,
                die: 6
            }
        );
        assert!(white.is_complete());

        // Mirrored Black: point 15 (= 25 - 10) can ONLY move with second die (1) -> 15/16
        assert!(black.sources().contains(&15));
        let b1 = black.click_point(15).expect("black 15/16 with 1-die");
        assert_eq!(
            b1,
            CheckerStepWithDie {
                from: 15,
                to: 16,
                die: 1
            }
        );
        assert_eq!(black.used_dice(), [DieUsage::Unused, DieUsage::Used]);
        let b2 = black.click_point(17).expect("black 17/23 with 6-die");
        assert_eq!(
            b2,
            CheckerStepWithDie {
                from: 17,
                to: 23,
                die: 6
            }
        );
        assert!(black.is_complete());
    }

    #[test]
    fn white_and_black_symmetry_dice_swap() {
        let white_board = initial_board();
        let black_board = mirror_board(&white_board);

        let mut white = turn_for(&white_board, 0, [5, 3]);
        let mut black = turn_for(&black_board, 1, [5, 3]);

        assert!(white.can_swap(true));
        assert!(black.can_swap(true));
        assert!(white.swap_dice(true));
        assert!(black.swap_dice(true));
        assert_eq!(white.dice(), vec![3, 5]);
        assert_eq!(black.dice(), vec![3, 5]);

        // After swap, clicking 8 (White) / 17 (Black) uses the 3-die first
        let w1 = white.click_point(8).expect("white 8/5 after swap");
        assert_eq!(
            w1,
            CheckerStepWithDie {
                from: 8,
                to: 5,
                die: 3
            }
        );
        let b1 = black.click_point(17).expect("black 17/20 after swap");
        assert_eq!(
            b1,
            CheckerStepWithDie {
                from: 17,
                to: 20,
                die: 3
            }
        );

        // Cannot swap after a step has been played
        assert!(!white.can_swap(true));
        assert!(!black.can_swap(true));

        // Undo restores ability to swap
        assert!(white.undo().is_some());
        assert!(black.undo().is_some());
        assert!(white.can_swap(true));
        assert!(black.can_swap(true));
    }

    #[test]
    fn preview_chain_shows_combined_dice_swap_symmetry_and_blocked_points() {
        let white_board = initial_board();
        let black_board = mirror_board(&white_board);

        let mut white = turn_for(&white_board, 0, [5, 3]);
        let mut black = turn_for(&black_board, 1, [5, 3]);

        // Preferred die 5 first, then combined continuation with die 3.
        assert_eq!(white.preview_chain_for(13), vec![(13, 8), (8, 5)]);
        assert_eq!(black.preview_chain_for(12), vec![(12, 17), (17, 20)]);
        let interaction = white.interaction_state_at(true, Some(13));
        assert_eq!(
            interaction.checker_move_chains.get(&13),
            Some(&vec![(13, 8), (8, 5)])
        );

        // Swapping dice reverses the intermediate point (13 -> 10 -> 5).
        assert!(white.swap_dice(true));
        assert!(black.swap_dice(true));
        assert_eq!(white.preview_chain_for(13), vec![(13, 10), (10, 5)]);
        assert_eq!(black.preview_chain_for(12), vec![(12, 15), (15, 20)]);

        // Playing one step leaves only the single remaining die in the chain.
        assert!(white.click_point(13).is_some());
        assert_eq!(white.preview_chain_for(10), vec![(10, 5)]);

        // Blocking the final landing point stops after the first step.
        let mut blocked_final = [0i32; 26];
        blocked_final[13] = 2;
        blocked_final[5] = -2;
        let turn = turn_for(&blocked_final, 0, [5, 3]);
        assert_eq!(turn.preview_chain_for(13), vec![(13, 8)]);

        // Blocking the first die falls back to the second die and chains the first die after it.
        let mut blocked_first = [0i32; 26];
        blocked_first[13] = 2;
        blocked_first[8] = -2;
        let turn = turn_for(&blocked_first, 0, [5, 3]);
        assert_eq!(turn.preview_chain_for(13), vec![(13, 10), (10, 5)]);
    }

    #[test]
    fn preview_chain_handles_doubles_bar_and_bearoff() {
        // Doubles chain up to 4 legal steps and shrink as steps are played.
        let mut board = [0i32; 26];
        board[24] = 2;
        board[1] = -2;
        let mut doubles = turn_for(&board, 0, [4, 4]);
        assert_eq!(
            doubles.preview_chain_for(24),
            vec![(24, 20), (20, 16), (16, 12), (12, 8)]
        );
        assert!(doubles.click_point(24).is_some());
        assert_eq!(
            doubles.preview_chain_for(20),
            vec![(20, 16), (16, 12), (12, 8)]
        );

        // Single checker on the bar enters and chains the second die.
        let mut one_bar = [0i32; 26];
        one_bar[25] = 1;
        one_bar[6] = 1;
        one_bar[1] = -2;
        let turn = turn_for(&one_bar, 0, [5, 3]);
        assert_eq!(turn.preview_chain_for(25), vec![(25, 20), (20, 17)]);

        // Two checkers on the bar must both enter before continuing, so chain stops after bar entry.
        let mut two_bar = [0i32; 26];
        two_bar[25] = 2;
        two_bar[1] = -2;
        let turn = turn_for(&two_bar, 0, [5, 3]);
        assert_eq!(turn.preview_chain_for(25), vec![(25, 20)]);

        // Bearing off stops immediately; stepping onto a point then bearing off chains both steps.
        let mut bearoff = [0i32; 26];
        bearoff[6] = 1;
        bearoff[4] = 1;
        bearoff[19] = -2;
        let turn = turn_for(&bearoff, 0, [4, 3]);
        // 6 -> 2 (die 4), then 2 cannot bear off while 4 is occupied -> single arrow.
        assert_eq!(turn.preview_chain_for(6), vec![(6, 2)]);
        // 4 -> off (-1, die 4) stops after bearing off.
        assert_eq!(turn.preview_chain_for(4), vec![(4, -1)]);

        // Stepping off the sole highest point then bearing off with the second die chains both steps.
        let mut bearoff_chain = [0i32; 26];
        bearoff_chain[6] = 1;
        bearoff_chain[2] = 1;
        bearoff_chain[19] = -2;
        let chain_turn = turn_for(&bearoff_chain, 0, [4, 3]);
        assert_eq!(chain_turn.preview_chain_for(6), vec![(6, 2), (2, -1)]);
    }
}
