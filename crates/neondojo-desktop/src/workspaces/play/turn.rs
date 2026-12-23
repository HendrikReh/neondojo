//! Synchronous local checker-turn engine (`PlayTurnEntity`).
//!
//! Computes legal turns synchronously via `neondojo_rules::backgammon::checker_paths`
//! (or uses `session.legal_turns` when already populated by the backend), supports
//! hover move-preview arrows, single-click step execution (never drag-and-drop),
//! clicking dice to swap die order, half-used doubles die masks, `Z` undo with
//! silent reverse animation, forced pass detection, and turn confirmation.

use crate::review::checker_turn::InteractiveCheckerTurn;
use gpui_kit::Context;
use neondojo::play::{LiveCheckerTurn, PlaySession, live_checker_turns};
use neondojo_board::{
    CheckerFrame, apply_absolute_steps, checker_frame, relative_point, reverse_frame,
};
use neondojo_i18n::{I18n, Locale};

/// Computes live checker turns synchronously for `session`, preferring the
/// server's pre-matched `legal_turns` catalog and falling back to
/// `neondojo_rules::backgammon::checker_paths` matched by end-board against
/// `session.legal_moves`.
pub fn resolve_live_checker_turns(session: &PlaySession) -> Vec<LiveCheckerTurn> {
    if session.legal_moves.is_empty() {
        return Vec::new();
    }
    if let Some(turns) = &session.legal_turns
        && !turns.is_empty()
    {
        return turns.clone();
    }
    live_checker_turns(session).unwrap_or_default()
}

/// Pure helper computing legal turns directly from `(board, player, dice)`
/// without needing a backend session (used in tests and offline validation).
#[cfg(test)]
pub fn synchronous_checker_turns(
    board: &[i32; 26],
    player: i32,
    dice: [i32; 2],
) -> Vec<LiveCheckerTurn> {
    let Ok(paths) = neondojo_rules::backgammon::checker_paths(board, player, dice) else {
        return Vec::new();
    };
    let mut end_boards: Vec<[i32; 26]> = Vec::new();
    let mut out = Vec::with_capacity(paths.len());
    for path in &paths {
        let move_index = if let Some(idx) = end_boards.iter().position(|b| *b == path.board) {
            idx
        } else {
            let idx = end_boards.len();
            end_boards.push(path.board);
            idx
        };
        out.push(LiveCheckerTurn {
            turn: neondojo::play::CheckerTurn::from_path(path, player),
            move_index,
        });
    }
    out
}

/// GPUI entity managing the human player's local uncommitted checker turn.
#[derive(Debug, Default)]
pub struct PlayTurnEntity {
    checker: InteractiveCheckerTurn,
    /// Backend move index for each path in the shared controller's catalog.
    move_indices: Vec<usize>,
    legal_moves_count: usize,
}

impl PlayTurnEntity {
    pub fn new() -> Self {
        Self::default()
    }

    /// Synchronizes legal moves & dice from an accepted [`PlaySession`].
    ///
    /// When `preserve_steps` is `true` (e.g. live PlayMode or Tutor threshold
    /// change, or requesting a Hint), uncommitted steps and die-swap state are
    /// preserved intact.
    pub fn sync_session(
        &mut self,
        session: Option<&PlaySession>,
        preserve_steps: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = session {
            let dice = session
                .position
                .dice
                .iter()
                .filter_map(|&d| u8::try_from(d).ok().filter(|&v| (1..=6).contains(&v)))
                .collect();
            self.load_catalog(
                dice,
                resolve_live_checker_turns(session),
                session.legal_moves.len(),
                preserve_steps,
            );
        } else {
            *self = Self::default();
        }
        cx.notify();
    }

    fn load_catalog(
        &mut self,
        dice: Vec<u8>,
        paths: Vec<LiveCheckerTurn>,
        move_count: usize,
        preserve_steps: bool,
    ) {
        let (turns, indices) = paths
            .into_iter()
            .map(|path| (path.turn, path.move_index))
            .unzip();
        self.checker.replace_catalog(dice, turns, preserve_steps);
        self.move_indices = indices;
        self.legal_moves_count = move_count;
    }

    /// Directly loads turns and dice (useful in synchronous unit tests).
    #[cfg(test)]
    pub fn load_local_position(&mut self, board: &[i32; 26], player: i32, dice: [u8; 2]) {
        let turns = synchronous_checker_turns(board, player, dice.map(i32::from));
        let move_count = turns
            .iter()
            .map(|t| t.move_index)
            .max()
            .map_or(0, |m| m + 1);
        self.load_catalog(dice.to_vec(), turns, move_count, false);
    }

    /// Clears all uncommitted steps, hover state, and die-swap state.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        if self.checker.reset() {
            cx.notify();
        }
    }

    pub fn checker(&self) -> &InteractiveCheckerTurn {
        &self.checker
    }

    /// True when the human can move, has legal moves, yet no paths were resolved.
    pub fn missing_checker_paths(&self, can_move: bool) -> bool {
        can_move && self.move_indices.is_empty() && self.legal_moves_count > 0
    }

    /// True when the human is on move with zero legal checker plays.
    pub fn forced_pass(&self, can_move: bool) -> bool {
        can_move && self.legal_moves_count == 0
    }

    /// Returns the backend move index once the human has staged a complete checker turn.
    pub fn completed_move_index(&self, can_move: bool) -> Option<usize> {
        if !can_move || self.checker.steps().is_empty() {
            return None;
        }
        self.move_indices
            .get(self.checker.completed_path_index()?)
            .copied()
    }

    pub fn swap_dice_local(
        &mut self,
        can_move: bool,
        animating: bool,
        review_active: bool,
    ) -> bool {
        self.checker
            .swap_dice(can_move && !animating && !review_active)
    }

    pub fn swap_dice(
        &mut self,
        can_move: bool,
        animating: bool,
        review_active: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.swap_dice_local(can_move, animating, review_active) {
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Executes a single-click checker step from `point` using the preferred die
    /// and returns a [`CheckerFrame`] for immediate board animation + sound.
    pub fn click_point_local(
        &mut self,
        point: i32,
        base_board: &[i32; 26],
        human_player: u8,
        can_move: bool,
        review_active: bool,
    ) -> Option<CheckerFrame> {
        if review_active || !can_move {
            return None;
        }
        let before = apply_absolute_steps(base_board, &self.checker.step_pairs(), human_player);
        let step = self.checker.click_point(point)?;
        Some(checker_frame(
            &before,
            step.from,
            step.to,
            human_player,
            self.checker.dice(),
        ))
    }

    pub fn click_point(
        &mut self,
        point: i32,
        base_board: &[i32; 26],
        human_player: u8,
        can_move: bool,
        review_active: bool,
        cx: &mut Context<Self>,
    ) -> Option<CheckerFrame> {
        let frame =
            self.click_point_local(point, base_board, human_player, can_move, review_active)?;
        cx.notify();
        Some(frame)
    }

    /// Undoes the last uncommitted step (`Z`), returning a **silent** reverse
    /// animation frame (`sound: None`) including restoring any hit blot.
    pub fn undo_local(
        &mut self,
        base_board: &[i32; 26],
        human_player: u8,
        locked: bool,
        animating: bool,
        review_active: bool,
    ) -> Option<CheckerFrame> {
        if locked || animating || review_active {
            return None;
        }
        let popped = self.checker.undo()?;
        let board_before_popped =
            apply_absolute_steps(base_board, &self.checker.step_pairs(), human_player);
        let forward = checker_frame(
            &board_before_popped,
            popped.from,
            popped.to,
            human_player,
            self.checker.dice(),
        );
        Some(reverse_frame(&forward))
    }

    pub fn undo(
        &mut self,
        base_board: &[i32; 26],
        human_player: u8,
        locked: bool,
        animating: bool,
        review_active: bool,
        cx: &mut Context<Self>,
    ) -> Option<CheckerFrame> {
        let frame = self.undo_local(base_board, human_player, locked, animating, review_active)?;
        cx.notify();
        Some(frame)
    }

    /// Formats the currently staged steps in mover-relative notation (e.g. `"8/5 6/5"`).
    pub fn notation_summary(&self, locale: Locale, human_player: u8) -> String {
        let bar = I18n::t(locale, "play", "bar");
        let off = I18n::t(locale, "play", "off");
        self.checker
            .steps()
            .iter()
            .map(|step| {
                let from = if step.from == 0 || step.from == 25 {
                    bar.to_string()
                } else {
                    relative_point(step.from, human_player).to_string()
                };
                let to = if step.to < 0 || step.to > 25 {
                    off.to_string()
                } else {
                    relative_point(step.to, human_player).to_string()
                };
                format!("{from}/{to}")
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::play::interruption::board_array;
    use crate::workspaces::play::tests::make_session;
    use neondojo::play::{PlayMode, PlayPhase};

    #[test]
    fn play_study_and_positions_offer_the_same_swapped_steps_for_both_colors() {
        use crate::workspaces::positions::practice_board::CheckerPracticeDraft;
        use crate::workspaces::study::common::CheckerExerciseController;

        for (player, src, dest) in [(0, 8, 5), (1, 17, 20)] {
            let mut position = make_session(PlayPhase::Move, PlayMode::Competition).position;
            position.player = player;
            position.dice = vec![5, 3];
            let board = board_array(&position.board);
            let mut play = PlayTurnEntity::new();
            play.load_local_position(&board, player, [5, 3]);
            let mut study = CheckerExerciseController::from_position(&position, None);
            let mut practice = CheckerPracticeDraft::from_position(&position);

            assert!(play.swap_dice_local(true, false, false));
            assert!(study.swap_dice());
            assert!(practice.swap_dice(false));
            let options = play.checker().interaction_state(true);
            assert_eq!(study.interaction_state(), options);
            assert_eq!(practice.interaction_state(false), options);
            assert_eq!(options.checker_moves.get(&src), Some(&dest));

            assert!(
                play.click_point_local(src, &board, player as u8, true, false)
                    .is_some()
            );
            assert!(study.handle_point_click(src));
            assert!(practice.click_point(src, false));
            let after_step = play.checker().interaction_state(true);
            assert_eq!(study.interaction_state(), after_step);
            assert_eq!(practice.interaction_state(false), after_step);

            assert!(
                play.undo_local(&board, player as u8, false, false, false)
                    .is_some()
            );
            assert!(study.undo_step());
            assert!(practice.undo_step());
            assert_eq!(play.checker().interaction_state(true), options);
            assert_eq!(study.interaction_state(), options);
            assert_eq!(practice.interaction_state(false), options);
        }
    }

    #[test]
    fn refreshed_catalog_preserves_die_prefix_and_maps_completed_path_to_backend_move() {
        let session = make_session(PlayPhase::Move, PlayMode::Competition);
        let board = board_array(&session.position.board);
        let mut paths = resolve_live_checker_turns(&session);
        let mut turn = PlayTurnEntity::new();
        turn.load_catalog(vec![3, 1], paths.clone(), session.legal_moves.len(), false);
        assert!(turn.swap_dice_local(true, false, false));
        let step = turn.click_point_local(24, &board, 0, true, false).unwrap();
        assert_eq!((step.motions[0].from, step.motions[0].to), (24, 23));
        paths.reverse();
        turn.load_catalog(vec![3, 1], paths, session.legal_moves.len(), true);
        assert_eq!(turn.checker().dice(), [1, 3]);
        assert_eq!(turn.checker().steps()[0].die, 1);
        assert!(turn.completed_move_index(true).is_none());
        assert!(turn.click_point_local(13, &board, 0, true, false).is_some());
        assert_eq!(turn.completed_move_index(true), Some(1));
        assert_eq!(turn.completed_move_index(false), None);
        assert_eq!(turn.checker().steps()[1].die, 3);

        // Backend moves with missing paths cannot be submitted as a forced pass.
        turn.load_catalog(vec![6, 4], Vec::new(), 1, false);
        assert!(turn.missing_checker_paths(true));
        assert!(!turn.forced_pass(true));
        assert_eq!(turn.completed_move_index(true), None);
        assert!(turn.checker().steps().is_empty());
    }
}
