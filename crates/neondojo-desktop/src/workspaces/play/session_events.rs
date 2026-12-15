//! Apply accepted revisions and coordinate turn, animation and board events.

use super::*;

impl PlayWorkspace {
    pub(super) fn handle_session_event(
        &mut self,
        event: PlaySessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PlaySessionEvent::LoadingStarted => {
                self.animation_entity.update(cx, |anim, cx| anim.cancel(cx));
                self.review.reset();
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlaySessionEvent::StoredSessionMissing => {
                self.show_setup(false);
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlaySessionEvent::SwitchedToCompetition { match_id } => {
                cx.emit(WorkspaceEvent::PlaySwitchedToCompetition { match_id });
            }
            PlaySessionEvent::LibraryMutated => {
                cx.emit(WorkspaceEvent::LibraryMutated {
                    changed: ChangedMatches::None,
                });
            }
            PlaySessionEvent::Error(err) => {
                self.threshold_saving = false;
                if err.session_version_conflict {
                    self.turn_entity.update(cx, |turn, cx| turn.reset(cx));
                    self.resign_open = false;
                    self.forfeit_open = false;
                    self.pause_warning_open = false;
                }
                self.animation_entity
                    .update(cx, |anim, cx| anim.set_pending_roll(None, Some(window), cx));
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlaySessionEvent::Accepted(accepted) => {
                self.on_session_accepted(*accepted, window, cx);
            }
        }
    }

    fn on_session_accepted(
        &mut self,
        accepted: AcceptedSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = accepted.session.as_ref();
        self.replay_index = None;
        self.original_turn = None;
        if accepted.from_load {
            self.rows.invalidate();
        }
        if accepted.action == Some(PlayActionKind::TakeBack) {
            self.marks.retain(|(id, game, index)| {
                *id != session.id || (*game <= session.game_no && *index < session.history.len())
            });
            self.save_marks(cx);
        }
        self.setup_open = false;
        self.resign_open = false;
        self.forfeit_open = false;
        self.pause_warning_open = false;
        self.more_menu_open = false;
        let coach_id = |state| self.coach_decision(state, cx).map(|d| d.id);
        let pending_coach = coach_id(Some(session));
        if pending_coach != coach_id(accepted.previous.as_deref()) {
            self.coach_details_open = false;
            if pending_coach.is_some() {
                window.focus(&self.focus_handle, cx);
            }
        } else if accepted.previous.is_none() && self.visible && !window.has_active_dialog(cx) {
            // Transitioning from empty Play into an active session enables
            // Play keyboard shortcuts immediately without requiring a board click.
            window.focus(&self.focus_handle, cx);
        }
        if !accepted.preserve_steps {
            self.selected_candidate = None;
            // Keep staged manual dice only while a Coach/Tutor skipped-double
            // feedback decision is awaiting confirmation on the same roll.
            let pending_manual_roll = session.manual_dice
                && matches!(session.phase, PlayPhase::Roll)
                && session
                    .pending_decision
                    .as_ref()
                    .and_then(|d| d.action.as_deref())
                    == Some("roll");
            if !pending_manual_roll {
                self.manual_dice_draft = [None, None];
            }
        }
        if !accepted.same_session
            || !accepted.same_game
            || accepted.action == Some(PlayActionKind::TakeBack)
        {
            self.learning_review_open = false;
            self.acknowledged_match_key = None;
        }
        if self.hint_open
            && session
                .pending_decision
                .as_ref()
                .is_some_and(|d| d.revealed)
        {
            self.hint_ready = true;
        }
        if self.threshold_saving {
            self.threshold_saving = false;
            self.threshold_saved_indicator = true;
        }

        self.review.advance(
            accepted.previous.as_deref(),
            session,
            !accepted.from_load && accepted.action != Some(PlayActionKind::TakeBack),
        );
        let review_reset = self.review.reset();
        if review_reset
            || should_autofocus_history(
                accepted.previous.as_deref(),
                session,
                accepted.same_session,
                accepted.same_game,
            )
        {
            self.pending_history_scroll_to_bottom = true;
        }
        if !accepted.same_session
            || accepted.previous.as_deref().is_none_or(|previous| {
                previous.play_mode != session.play_mode
                    || previous.tutor_threshold != session.tutor_threshold
            }) && !self
                .tutor_threshold_input
                .focus_handle(cx)
                .is_focused(window)
        {
            self.tutor_threshold_input.update(cx, |inp, cx| {
                inp.set_canonical_value(&format!("{:.3}", session.tutor_threshold), window, cx);
            });
        }

        self.turn_entity.update(cx, |t, cx| {
            t.sync_session(Some(session), accepted.preserve_steps, cx);
        });

        // Clear indeterminate pending-roll spinner and play server action animations / cube sound.
        self.animation_entity
            .update(cx, |anim, cx| anim.set_pending_roll(None, Some(window), cx));
        if !accepted.from_load
            && self.visible
            && let (Some(prev), Some(act)) = (accepted.previous.as_deref(), accepted.action)
        {
            let awaiting_staged = session
                .pending_decision
                .as_ref()
                .and_then(|d| d.action.as_ref())
                .is_some();
            if !awaiting_staged {
                let frames = action_frames(prev, session, act);
                if !frames.is_empty() {
                    self.animation_entity.update(cx, |anim, cx| {
                        let bot = frames.iter().any(|frame| match frame {
                            PlayFrame::Checker(_) => true,
                            PlayFrame::Dice(d) => {
                                !d.opening
                                    && !session.is_human_vs_human()
                                    && i32::from(d.player) != session.human_player
                            }
                        });
                        anim.play_transition(
                            frames,
                            self.options.bot.millis(true),
                            bot,
                            window,
                            cx,
                        );
                    });
                }
            }
            if is_new_cube_offer(prev, session) {
                self.animation_entity
                    .read(cx)
                    .play_cue(PlaySoundKind::Cube, cx);
            }
        }

        self.sync_preview_board(cx);
        self.push_stage_snapshot(cx);
        if accepted.action.is_some()
            && self.visible
            && pending_coach.is_some()
            && !self.options.coaching.includes(session)
        {
            self.continue_pending_decision(window, cx);
        } else {
            self.maybe_auto_advance(window, cx);
        }
        cx.notify();
    }

    pub(super) fn handle_animation_event(
        &mut self,
        event: PlayAnimationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event == PlayAnimationEvent::Started {
            self.match_header_status
                .update(cx, |view, cx| view.sync_time(self.options.clock, false, cx));
        } else {
            if self.visible && !self.setup_open && !self.is_ui_busy(cx) {
                self.board_stage
                    .update(cx, |stage, cx| stage.play_queued_source(window, cx));
            }
            self.push_stage_snapshot(cx);
            self.maybe_auto_advance(window, cx);
            cx.notify();
        }
    }

    pub(super) fn handle_stage_event(
        &mut self,
        event: PlayStageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PlayStageEvent::Roll => self.roll_turn(window, cx),
            PlayStageEvent::SetManualDie(slot, value) => {
                self.set_manual_die(slot, value, cx);
            }
            PlayStageEvent::SubmitManualDice => self.submit_manual_dice(window, cx),
            PlayStageEvent::Double => self.double_cube(window, cx),
            PlayStageEvent::Confirm(idx) => {
                self.dispatch_action(PlayActionKind::Move, Some(idx), None, None, window, cx);
            }
            PlayStageEvent::Pass => {
                self.dispatch_action(PlayActionKind::Pass, None, None, None, window, cx);
            }
            PlayStageEvent::ContinueDecision => self.continue_pending_decision(window, cx),
            PlayStageEvent::RetryDecision => {
                self.request_feedback(FeedbackOperation::Retry, window, cx)
            }
            PlayStageEvent::OpenCoachDetails => {
                self.coach_details_open = true;
                self.sync_preview_board(cx);
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlayStageEvent::RequestHint => {
                self.request_feedback(FeedbackOperation::Hint, window, cx)
            }
            PlayStageEvent::Undo => self.undo_checker_step(window, cx),
            PlayStageEvent::RetrySession => {
                self.session_entity.update(cx, |s, cx| {
                    s.retry(window, cx);
                });
            }
        }
    }
}
