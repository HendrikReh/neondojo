//! Keyboard routing for live play, setup and history review.

use super::*;

impl PlayWorkspace {
    pub(super) fn start_setup_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible
            && self.setup_open
            && !self.is_ui_busy(cx)
            && let Some(request) = self.setup_choices.to_create_request(&self.engines)
        {
            self.session_entity.update(cx, |session, cx| {
                session.create_session(request, window, cx);
            });
        }
    }

    pub(super) fn handle_primary_step(
        &mut self,
        _: &PrimaryPlayStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open || self.is_ui_busy(cx) || self.original_turn.is_some() {
            return;
        }
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if session.paused || self.review.is_active(Some(&session)) {
            return;
        }
        let fb = play_feedback_state(Some(&session));
        if fb.awaiting {
            self.continue_pending_decision(window, cx);
            return;
        }
        if session.manual_dice && matches!(session.phase, PlayPhase::OpeningRoll | PlayPhase::Roll)
        {
            self.submit_manual_dice(window, cx);
        } else if matches!(session.phase, PlayPhase::Roll) {
            self.roll_turn(window, cx);
        } else if matches!(session.phase, PlayPhase::Move) && session.is_human_turn() {
            let (forced, completed) = {
                let turn = self.turn_entity.read(cx);
                (turn.forced_pass(true), turn.completed_move_index(true))
            };
            if forced {
                self.dispatch_action(PlayActionKind::Pass, None, None, None, window, cx);
            } else if let Some(move_idx) = completed {
                self.dispatch_action(PlayActionKind::Move, Some(move_idx), None, None, window, cx);
            }
        }
    }

    pub(super) fn handle_play_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible
            || self.setup_open
            || self.coach_details_open
            || self.more_menu_open
            || self.pause_warning_open
            || self.forfeit_open
            || self.active_interruption(cx).is_some()
            || self
                .tutor_threshold_input
                .focus_handle(cx)
                .is_focused(window)
        {
            return;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "s" && !mods.shift && self.animation_entity.read(cx).opponent_animation() {
            self.animation_entity.update(cx, |anim, cx| anim.cancel(cx));
            cx.stop_propagation();
            return;
        }
        if self.is_ui_busy(cx) {
            return;
        }
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if key == "m" && !mods.shift {
            self.toggle_mark(cx);
            cx.stop_propagation();
            return;
        }
        if !mods.shift && self.coach_decision(Some(&session), cx).is_some() {
            match key {
                "r" => self.handle_stage_event(PlayStageEvent::RetryDecision, window, cx),
                "e" => self.handle_stage_event(PlayStageEvent::OpenCoachDetails, window, cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if !mods.shift
            && let Some(idx) = self.review.selected_index(Some(&session))
            && matches!(key, "up" | "down")
        {
            self.step_history(&session, idx, key == "down", window, cx);
            cx.stop_propagation();
            return;
        }
        if session.paused
            || self.review.is_active(Some(&session))
            || play_feedback_state(Some(&session)).awaiting
        {
            return;
        }
        if event.keystroke.key == "space" && !mods.shift {
            if matches!(session.phase, PlayPhase::Move) && session.is_human_turn() {
                let animating = self.animation_entity.read(cx).is_animating();
                if self
                    .turn_entity
                    .update(cx, |t, cx| t.swap_dice(true, animating, false, cx))
                {
                    cx.stop_propagation();
                }
            }
            return;
        }
        if !session.manual_dice
            || !matches!(session.phase, PlayPhase::OpeningRoll | PlayPhase::Roll)
        {
            return;
        }
        match event.keystroke.key.as_str() {
            "1" | "2" | "3" | "4" | "5" | "6" => {
                if let Ok(die) = event.keystroke.key.parse::<u8>() {
                    match self.manual_dice_draft {
                        [None, _] | [Some(_), Some(_)] => {
                            self.manual_dice_draft = [Some(die), None];
                        }
                        [Some(first), None] => {
                            self.manual_dice_draft = [Some(first), Some(die)];
                        }
                    }
                    self.push_stage_snapshot(cx);
                    cx.notify();
                }
            }
            "backspace" => {
                if self.manual_dice_draft[1].is_some() {
                    self.manual_dice_draft[1] = None;
                } else {
                    self.manual_dice_draft[0] = None;
                }
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn handle_offer_double(
        &mut self,
        _: &OfferDouble,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open {
            return;
        }
        self.double_cube(window, cx);
    }

    pub(super) fn handle_request_hint(
        &mut self,
        _: &RequestHint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open {
            return;
        }
        self.request_feedback(FeedbackOperation::Hint, window, cx);
    }

    pub(super) fn handle_undo_step(
        &mut self,
        _: &UndoCheckerStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open {
            return;
        }
        self.undo_checker_step(window, cx);
    }

    pub(super) fn handle_return_to_live(
        &mut self,
        _: &ReturnToLiveGame,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible {
            return;
        }
        if self.original_turn.is_some() {
            self.restore_turn(cx);
        } else if self.review.is_active(self.session(cx)) {
            self.exit_history_review(cx);
        } else if self.more_menu_open {
            self.more_menu_open = false;
            cx.notify();
        } else if self.setup_open && !self.session_entity.read(cx).is_locked() {
            self.setup_open = false;
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }

    pub(super) fn handle_show_initial(
        &mut self,
        _: &ShowInitialBoard,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.is_active(self.session(cx)) {
            self.review.set_view_mode(BoardViewMode::Before);
            self.push_stage_snapshot(cx);
            cx.notify();
        } else {
            self.preview_mode = BoardViewMode::Before;
            self.sync_preview_board(cx);
            cx.notify();
        }
    }

    pub(super) fn handle_show_final(
        &mut self,
        _: &ShowFinalBoard,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.is_active(self.session(cx)) {
            self.review.set_view_mode(BoardViewMode::After);
            self.push_stage_snapshot(cx);
            cx.notify();
        } else {
            self.preview_mode = BoardViewMode::After;
            self.sync_preview_board(cx);
            cx.notify();
        }
    }
}
