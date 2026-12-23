//! Live match actions, manual dice, coach feedback and automatic progression.

use super::*;

impl PlayWorkspace {
    /// Automatically progresses `OpeningRoll`, `OpeningResult`, and finished
    /// money-game auto-review checkpoints once idle.
    pub(super) fn maybe_auto_advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible
            || self.setup_open
            || self.forfeit_open
            || self.session_entity.read(cx).is_busy()
            || self.session_entity.read(cx).error().is_some()
            || self.animation_entity.read(cx).is_animating()
        {
            return;
        }
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if session.paused || self.review.is_active(Some(&session)) {
            return;
        }

        // Money-game auto-review when a money game finishes.
        if is_money_game_finished(Some(&session)) && session.review.is_none() {
            let review_key = format!("{}:{}:{}", session.id, session.game_no, session.version);
            if self.auto_money_reviews.insert(review_key) {
                self.session_entity.update(cx, |s, cx| {
                    s.review_session(window, cx);
                });
                self.push_stage_snapshot(cx);
            }
            return;
        }

        let phase_action = match session.phase {
            PlayPhase::OpeningRoll if !session.manual_dice => Some(PlayActionKind::OpeningRoll),
            PlayPhase::OpeningResult => Some(PlayActionKind::StartOpeningMove),
            _ => None,
        };
        if let Some(act) = phase_action
            && self
                .auto_opening_tokens
                .insert((session.id, session.version))
        {
            self.dispatch_action(act, None, None, None, window, cx);
        }
    }

    pub(super) fn dispatch_action(
        &mut self,
        action: PlayActionKind,
        move_index: Option<usize>,
        decision_id: Option<Uuid>,
        resign_level: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_action_with_dice(
            action,
            move_index,
            decision_id,
            resign_level,
            None,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_action_with_dice(
        &mut self,
        action: PlayActionKind,
        move_index: Option<usize>,
        decision_id: Option<Uuid>,
        resign_level: Option<i32>,
        dice: Option<[i32; 2]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if self.original_turn.is_some()
            || session.paused
            || self.is_ui_busy(cx)
            || self.review.is_active(Some(&session))
        {
            return;
        }
        let show_pending_roll = !session.manual_dice
            && (action == PlayActionKind::OpeningRoll
                || (action == PlayActionKind::Roll
                    && (decision_id.is_some()
                        || matches!(
                            session.play_mode,
                            PlayMode::Competition | PlayMode::Training
                        )
                        || !session.can_double)));
        if show_pending_roll {
            self.animation_entity.update(cx, |anim, cx| {
                anim.set_pending_roll(Some(action), Some(window), cx);
            });
        }
        let started = self.session_entity.update(cx, |s, cx| {
            s.perform_action(
                action,
                move_index,
                decision_id,
                resign_level,
                dice,
                window,
                cx,
            )
        });
        if !started && show_pending_roll {
            self.animation_entity.update(cx, |anim, cx| {
                anim.set_pending_roll(None, Some(window), cx);
            });
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn set_manual_die(&mut self, slot: usize, value: u8, cx: &mut Context<Self>) {
        if slot >= 2 || !(1..=6).contains(&value) || self.is_ui_busy(cx) {
            return;
        }
        self.manual_dice_draft[slot] = Some(value);
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn submit_manual_dice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if !session.manual_dice
            || self.pause_warning_open
            || self.forfeit_open
            || self.active_interruption(cx).is_some()
        {
            return;
        }
        let [Some(d0), Some(d1)] = self.manual_dice_draft else {
            return;
        };
        let dice = [i32::from(d0), i32::from(d1)];
        match session.phase {
            PlayPhase::OpeningRoll => {
                if d0 == d1 {
                    return;
                }
                self.dispatch_action_with_dice(
                    PlayActionKind::OpeningRoll,
                    None,
                    None,
                    None,
                    Some(dice),
                    window,
                    cx,
                );
            }
            PlayPhase::Roll => {
                let routine_id = play_feedback_state(Some(&session))
                    .routine_roll
                    .map(|d| d.id);
                self.dispatch_action_with_dice(
                    PlayActionKind::Roll,
                    None,
                    routine_id,
                    None,
                    Some(dice),
                    window,
                    cx,
                );
            }
            _ => {}
        }
    }

    pub(super) fn roll_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if session.manual_dice {
            self.submit_manual_dice(window, cx);
            return;
        }
        if !matches!(session.phase, PlayPhase::Roll)
            || self.pause_warning_open
            || self.active_interruption(cx).is_some()
        {
            return;
        }
        let routine_id = play_feedback_state(Some(&session))
            .routine_roll
            .map(|d| d.id);
        self.dispatch_action(PlayActionKind::Roll, None, routine_id, None, window, cx);
    }

    pub(super) fn double_cube(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if !matches!(session.phase, PlayPhase::Roll)
            || !session.is_human_turn()
            || !session.can_double
            || self.pause_warning_open
            || self.active_interruption(cx).is_some()
        {
            return;
        }
        self.dispatch_action(PlayActionKind::Double, None, None, None, window, cx);
    }

    pub(super) fn continue_pending_decision(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        let Some(decision) = session.pending_decision.as_ref() else {
            return;
        };
        let Some(act_str) = decision.action.as_deref() else {
            return;
        };
        let Some(kind) = PlayActionKind::from_action_str(act_str) else {
            return;
        };
        let dice = if kind == PlayActionKind::Roll && session.manual_dice {
            match self.manual_dice_draft {
                [Some(d0), Some(d1)] => Some([i32::from(d0), i32::from(d1)]),
                _ => return,
            }
        } else {
            None
        };
        self.dispatch_action_with_dice(
            kind,
            decision.move_index,
            Some(decision.id),
            None,
            dice,
            window,
            cx,
        );
    }

    pub(super) fn request_feedback(
        &mut self,
        operation: FeedbackOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if self.original_turn.is_some()
            || session.paused
            || self.is_ui_busy(cx)
            || self.review.is_active(Some(&session))
        {
            return;
        }
        if matches!(operation, FeedbackOperation::Hint) {
            let fb = play_feedback_state(Some(&session));
            if fb.competition
                || fb.awaiting
                || fb.routine_roll.is_some()
                || !session.is_human_turn()
                || !match session.phase {
                    PlayPhase::Roll => session.can_double,
                    PlayPhase::Move => !self.turn_entity.read(cx).forced_pass(true),
                    PlayPhase::DoubleResponse => true,
                    _ => false,
                }
            {
                return;
            }
            self.hint_open = true;
            self.hint_ready = false;
            self.selected_candidate = None;
        }
        self.session_entity.update(cx, |s, cx| {
            s.update_feedback(operation, window, cx);
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn switch_mode(
        &mut self,
        mode: PlayMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_ui_busy(cx) {
            return;
        }
        let Some(s) = self.session(cx) else { return };
        if mode == s.play_mode {
            return;
        }
        // Before the first decision, returning to Competition keeps the match rated.
        if !s.is_human_vs_human()
            && s.play_mode == PlayMode::Competition
            && !s.learning_used
            && !s.is_unplayed()
        {
            let identity = (s.id, s.version);
            let locale = current_locale(cx);
            let t = |key| I18n::t(locale, "play", key);
            let choice = window.prompt(
                gpui_kit::PromptLevel::Warning,
                t("leaveCompetition"),
                Some(t("ratingWarning")),
                &[
                    gpui_kit::PromptButton::new(t("switchMode")),
                    gpui_kit::PromptButton::cancel(t("stay")),
                ],
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                if choice.await == Ok(0) {
                    let _ = this.update_in(cx, |ws, window, cx| {
                        if ws.visible
                            && !ws.setup_open
                            && !ws.is_ui_busy(cx)
                            && ws
                                .session(cx)
                                .is_some_and(|s| (s.id, s.version) == identity)
                        {
                            ws.apply_mode(mode, window, cx);
                        }
                    });
                }
            })
            .detach();
            return;
        }
        self.apply_mode(mode, window, cx);
    }

    fn apply_mode(&mut self, mode: PlayMode, window: &mut Window, cx: &mut Context<Self>) {
        self.session_entity.update(cx, |s, cx| {
            s.change_mode(mode, None, window, cx);
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn save_tutor_threshold(
        &mut self,
        draft: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session(cx) else {
            return;
        };
        if session.play_mode != PlayMode::Tutor || self.threshold_saving {
            return;
        }
        let saved = session.tutor_threshold;
        let value = draft.parse::<f64>().ok().filter(|v| *v > 0.0 && *v <= 1.0);
        if value == Some(saved) {
            return;
        }
        let Some(value) = value.filter(|_| {
            !session.paused
                && !matches!(session.phase, PlayPhase::MatchOver)
                && !self.is_ui_busy(cx)
        }) else {
            self.tutor_threshold_input.update(cx, |input, cx| {
                input.set_canonical_value(&format!("{saved:.3}"), window, cx);
            });
            return;
        };
        self.threshold_saved_indicator = false;
        self.threshold_saving = self.session_entity.update(cx, |s, cx| {
            s.change_mode(PlayMode::Tutor, Some(value), window, cx)
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn undo_checker_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible || self.setup_open {
            return;
        }
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        let locked = self.session_entity.read(cx).is_locked();
        let animating = self.animation_entity.read(cx).is_animating();
        let review_active = self.review.is_active(Some(&session));
        let base_board = board_array(&session.position.board);
        let active_u8 = u8::try_from(session.position.player).unwrap_or(0).min(1);
        let reversed = self.turn_entity.update(cx, |t, cx| {
            t.undo(&base_board, active_u8, locked, animating, review_active, cx)
        });
        if let Some(frame) = reversed {
            // `reverse_frame` has `sound: None`, guaranteeing silent undo!
            self.animation_entity.update(cx, |anim, cx| {
                anim.enqueue(vec![PlayFrame::Checker(frame)], Some(window), cx);
            });
        }
    }

    pub(super) fn take_back_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if !session.supports_take_back()
            || !session.can_take_back
            || session.paused
            || session.money_session_ended
            || self.is_ui_busy(cx)
            || self.review.is_active(Some(&session))
        {
            return;
        }
        self.dispatch_action(PlayActionKind::TakeBack, None, None, None, window, cx);
    }

    pub(super) fn request_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        let has_draft = !self.turn_entity.read(cx).checker().steps().is_empty()
            && session
                .pending_decision
                .as_ref()
                .and_then(|d| d.action.as_deref())
                != Some("move");
        if has_draft {
            self.session_entity.update(cx, |s, cx| s.clear_error(cx));
            self.pause_warning_open = true;
            self.push_stage_snapshot(cx);
            cx.notify();
        } else {
            self.pause_match(window, cx);
        }
    }

    pub(super) fn pause_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.animation_entity.read(cx).is_animating() {
            return;
        }
        self.pause_warning_open = false;
        self.session_entity.update(cx, |s, cx| {
            s.perform_action(PlayActionKind::Pause, None, None, None, None, window, cx);
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn resume_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if session.paused {
            self.session_entity.update(cx, |s, cx| {
                s.perform_action(PlayActionKind::Resume, None, None, None, None, window, cx);
            });
        } else {
            self.setup_open = false;
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn set_sounds_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.sounds_enabled = enabled;
        self.animation_entity.update(cx, |anim, cx| {
            anim.set_sounds_enabled(enabled, cx);
        });
        if let Some(mut state) = cx.try_global::<LocalUiState>().cloned() {
            state.play_sounds = enabled;
            cx.set_global(state);
        }
        cx.notify();
    }
}
