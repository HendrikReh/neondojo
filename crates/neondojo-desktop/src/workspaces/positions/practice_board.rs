//! Synchronous click-to-move checker practice state machine powered by
//! [`crate::review::checker_turn::InteractiveCheckerTurn`].
//!
//! Used by both **Similar Positions & Practice** and **All Analyzed Decisions**
//! checker practice without requiring any backend round-trip to compute legal turns.

use crate::review::checker_turn::{InteractiveCheckerTurn, compute_checker_turns};
use neondojo::model::Position;
use neondojo::play::PlayStep;
use neondojo_board::{
    BoardInteractionState, BoardPosition, MovePreview, MovePreviewStep, apply_absolute_steps,
    project_move,
};

/// Converts a backend [`Position`] (`Vec<i32>` board/dice) into a [`BoardPosition`].
pub fn position_to_board_position(pos: &Position, hide_notation: bool) -> BoardPosition {
    crate::review::position_to_board_position_with_options(pos, hide_notation)
}

/// Interactive checker move builder mirroring `CheckerPracticeBoard.tsx`.
#[derive(Debug, Clone)]
pub struct CheckerPracticeDraft {
    pub initial_board: [i32; 26],
    pub player: u8,
    pub original_dice: [u8; 2],
    pub gnubg_match_id: String,
    pub turn_error: Option<String>,
    turn: InteractiveCheckerTurn,
}

impl CheckerPracticeDraft {
    /// Initializes a checker practice draft from a backend [`Position`] in the default locale.
    pub fn from_position(position: &Position) -> Self {
        Self::from_position_in_locale(position, neondojo_i18n::Locale::DEFAULT)
    }

    /// Initializes a checker practice draft from a backend [`Position`] with localized errors.
    pub fn from_position_in_locale(position: &Position, locale: neondojo_i18n::Locale) -> Self {
        let bp = position_to_board_position(position, true);
        let dice_pair = [
            bp.dice.first().copied().unwrap_or(0),
            bp.dice.get(1).copied().unwrap_or(0),
        ];
        let (turns, turn_error) = if dice_pair[0] >= 1 && dice_pair[1] >= 1 {
            match compute_checker_turns(
                &bp.board,
                i32::from(bp.player),
                [i32::from(dice_pair[0]), i32::from(dice_pair[1])],
            ) {
                Ok(t) => (t, None),
                Err(err) => (Vec::new(), Some(err.to_string())),
            }
        } else {
            (
                Vec::new(),
                Some(
                    neondojo_i18n::I18n::t(
                        locale,
                        "position-browser",
                        "practiceRequiresCheckerRoll",
                    )
                    .to_owned(),
                ),
            )
        };

        let dice_vec = dice_pair
            .into_iter()
            .filter(|&d| (1..=6).contains(&d))
            .collect();

        Self {
            initial_board: bp.board,
            player: bp.player,
            original_dice: dice_pair,
            gnubg_match_id: bp.gnubg_match_id,
            turn_error,
            turn: InteractiveCheckerTurn::new(dice_vec, turns),
        }
    }

    /// Displayed dice order, accounting for user dice swap.
    pub fn displayed_dice(&self) -> [u8; 2] {
        let dice = self.turn.dice();
        [
            dice.first().copied().unwrap_or(self.original_dice[0]),
            dice.get(1).copied().unwrap_or(self.original_dice[1]),
        ]
    }

    pub fn play_steps(&self) -> Vec<PlayStep> {
        self.turn.play_steps()
    }

    pub fn set_hover(&mut self, point: Option<i32>) -> bool {
        self.turn.set_hover(point)
    }

    /// Next legal points: when `source` is `None`, returns clickable source points;
    /// when `source` is `Some(from)`, returns destination points from `from`.
    pub fn next_points(&self, source: Option<i32>) -> Vec<i32> {
        match source {
            None => self.turn.sources(),
            Some(from) => self.turn.destinations_for(from),
        }
    }

    pub fn is_forced_pass(&self) -> bool {
        self.turn_error.is_none() && self.turn.is_forced_pass()
    }

    pub fn can_swap_dice(&self, busy: bool) -> bool {
        self.turn_error.is_none() && self.turn.can_swap(!busy)
    }

    pub fn can_submit(&self) -> bool {
        self.turn_error.is_none() && self.turn.is_complete()
    }

    pub fn can_undo(&self) -> bool {
        !self.turn.steps().is_empty()
    }

    /// Board after applying the currently drafted partial steps.
    pub fn current_board(&self) -> [i32; 26] {
        apply_absolute_steps(&self.initial_board, &self.turn.step_pairs(), self.player)
    }

    /// Current [`BoardPosition`] to pass to [`neondojo_board::BoardView`].
    pub fn board_position(&self) -> BoardPosition {
        let dice = self.displayed_dice();
        BoardPosition {
            board: self.current_board(),
            player: self.player,
            dice: dice.into_iter().filter(|&d| (1..=6).contains(&d)).collect(),
            gnubg_match_id: self.gnubg_match_id.clone(),
            notation: String::new(),
        }
    }

    /// Builds [`BoardInteractionState`] for [`neondojo_board::BoardView`].
    pub fn interaction_state(&self, busy: bool) -> BoardInteractionState {
        self.turn.interaction_state(!busy)
    }

    /// Clicks a checker source point, advancing one step along the preferred (or sole legal) die.
    pub fn click_point(&mut self, from: i32, busy: bool) -> bool {
        if busy {
            return false;
        }
        self.turn.click_point(from).is_some()
    }

    /// Swaps the active first die when no steps have been made yet.
    pub fn swap_dice(&mut self, busy: bool) -> bool {
        self.turn.swap_dice(!busy)
    }

    /// Pops the last played checker step.
    pub fn undo_step(&mut self) -> bool {
        self.turn.undo().is_some()
    }

    /// Resets the draft to the initial board.
    pub fn reset(&mut self) {
        self.turn.reset();
    }

    /// Projects the user's drafted steps into a [`MovePreview`] for the
    /// "Your move" arrow overlay (`BoardViewMode::Arrows`).
    pub fn project_draft_preview(&self) -> MovePreview {
        let steps = self.turn.steps();
        if steps.is_empty() {
            return MovePreview::Ok {
                board: self.initial_board,
                steps: Vec::new(),
                forced: self.is_forced_pass(),
            };
        }

        let mut sim = self.initial_board;
        let sign = if self.player == 0 { 1 } else { -1 };
        let opp_bar = if self.player == 0 { 0usize } else { 25usize };
        let mut preview_steps = Vec::with_capacity(steps.len());

        for step in steps {
            let hit = (1..=24).contains(&step.to) && sim[step.to as usize] == -sign;
            if (0..=25).contains(&step.from) {
                sim[step.from as usize] -= sign;
            }
            if (1..=24).contains(&step.to) {
                let target = step.to as usize;
                if hit {
                    sim[target] = 0;
                    sim[opp_bar] -= sign;
                }
                sim[target] += sign;
            }
            preview_steps.push(MovePreviewStep {
                from: step.from,
                to: step.to,
                die: i32::from(step.die),
                hit,
            });
        }

        MovePreview::Ok {
            board: sim,
            steps: preview_steps,
            forced: false,
        }
    }

    /// Projects an engine best-play notation (e.g. `"8/5 6/5"`) onto the initial position.
    pub fn project_notation_preview(&self, notation: &str) -> MovePreview {
        let dice: Vec<u8> = self
            .original_dice
            .into_iter()
            .filter(|&d| (1..=6).contains(&d))
            .collect();
        project_move(&self.initial_board, self.player, &dice, notation)
    }
}
