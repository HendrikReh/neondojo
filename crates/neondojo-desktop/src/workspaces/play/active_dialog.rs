//! Active floating dialog renderer for [`PlayWorkspace`].
//!
//! Extracted from `workspaces/play/mod.rs` to keep the top-level Play workspace
//! focused on session, turn, and keyboard orchestration while preserving all
//! `test_support()` dialog IDs and the exact `playInterruption` priority stack.

use super::*;

/// A button in a play dialog, wired to the workspace.
fn action(
    cx: &mut Context<PlayWorkspace>,
    run: impl Fn(&mut PlayWorkspace, &mut Window, &mut Context<PlayWorkspace>) + 'static,
) -> PlayVoidCallback {
    let workspace = cx.weak_entity();
    Rc::new(move |window, cx| {
        let _ = workspace.update(cx, |ws, cx| run(ws, window, cx));
    })
}

/// A choice in a play dialog, wired to the workspace.
fn choice<T: 'static>(
    cx: &mut Context<PlayWorkspace>,
    run: impl Fn(&mut PlayWorkspace, T, &mut Context<PlayWorkspace>) + 'static,
) -> PlayArgCallback<T> {
    let workspace = cx.weak_entity();
    Rc::new(move |value, _, cx| {
        let _ = workspace.update(cx, |ws, cx| run(ws, value, cx));
    })
}

/// Closes a dialog and its error, unless an action is still running.
fn close_unless_locked(
    cx: &mut Context<PlayWorkspace>,
    close: impl Fn(&mut PlayWorkspace) + 'static,
) -> PlayVoidCallback {
    action(cx, move |ws, _, cx| {
        if !ws.session_entity.read(cx).is_locked() {
            close(ws);
            ws.session_entity.update(cx, |s, cx| s.clear_error(cx));
            ws.push_stage_snapshot(cx);
            cx.notify();
        }
    })
}

impl PlayWorkspace {
    pub(super) fn render_active_dialog(
        &mut self,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let props = self.active_dialog(p, window, cx)?;
        let drag = Self::dialog_drag(cx);
        Some(render_play_board_dialog(
            props,
            &self.dialog_state,
            drag,
            window,
            cx,
        ))
    }

    fn dialog_drag(cx: &mut Context<Self>) -> PlayBoardDialogDrag {
        let weak_drag_start = cx.weak_entity();
        let weak_drag_move = cx.weak_entity();
        PlayBoardDialogDrag {
            on_start: Rc::new(move |pos, _win: &mut Window, cx: &mut App| {
                let _ = weak_drag_start.update(cx, |ws, cx| {
                    ws.dialog_state.start_drag(pos);
                    cx.notify();
                });
            }),
            on_move: Rc::new(move |pos, dlg_size, win: &mut Window, cx: &mut App| {
                let vp = win.viewport_size();
                let vp_size = (vp.width.into(), vp.height.into());
                let _ = weak_drag_move.update(cx, |ws, cx| {
                    if ws.dialog_state.update_drag(pos, dlg_size, vp_size) {
                        cx.notify();
                    }
                });
            }),
            on_end: action(cx, |ws, _, cx| {
                if ws.dialog_state.end_drag() {
                    cx.notify();
                }
            }),
        }
    }

    /// The dialog with the highest priority, if one is open.
    fn active_dialog(
        &mut self,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PlayBoardDialogProps> {
        let session = self.session_entity.read(cx).snapshot();
        let ui_busy = self.is_ui_busy(cx);

        // 1. Setup dialog (non-modal; preserves empty-state focus exception!)
        if self.visible && self.setup_open {
            let setup_key = if self.setup_focus_on_open {
                "setup-focused"
            } else {
                "setup-idle"
            };
            self.dialog_state.sync_dialog_key(
                Some(setup_key),
                false,
                self.setup_focus_on_open,
                window,
                cx,
            );
            return Some(self.setup_dialog(session.as_deref(), ui_busy, p, window, cx));
        }

        let session = session?;
        let white_name = self.player_name(Some(&session), 0, cx);
        let black_name = self.player_name(Some(&session), 1, cx);
        let shown = PlayDialogMatch {
            session: &session,
            white_name: &white_name,
            black_name: &black_name,
            busy: ui_busy,
            can_forfeit: session.match_length > 0
                && !session.paused
                && !matches!(session.phase, PlayPhase::MatchOver),
            palette: p,
        };

        // 2. Forfeit confirmation (stacks above other dialogs when opened)
        if self.forfeit_open && shown.can_forfeit {
            self.dialog_state
                .sync_dialog_key(Some("forfeit"), true, true, window, cx);
            return Some(self.forfeit_dialog(shown, cx));
        }

        // 3. Pause unsaved-draft warning dialog
        if self.pause_warning_open {
            self.dialog_state
                .sync_dialog_key(Some("pause-warning"), true, true, window, cx);
            return Some(self.pause_warning_dialog(shown, cx));
        }

        // 4. Learning review modal
        if self.learning_review_open
            && let Some(review) = session.review.as_ref()
        {
            self.dialog_state
                .sync_dialog_key(Some("learning-review"), true, true, window, cx);
            return Some(self.learning_review_dialog(shown, review, cx));
        }

        // 5. Coach Details modal (opened from inline PlayCoachToolbar)
        if self.coach_details_open && self.coach_decision(Some(&session), cx).is_some() {
            self.dialog_state
                .sync_dialog_key(Some("coach-details"), true, true, window, cx);
            return Some(self.coach_details_dialog(shown, cx));
        }

        // 6. Authoritative `playInterruption` stack
        let Some(interruption) = self.active_interruption(cx) else {
            self.dialog_state
                .sync_dialog_key(None, false, false, window, cx);
            return None;
        };

        let key = match interruption {
            PlayInterruption::Resign => "interruption-resign",
            PlayInterruption::Hint => "interruption-hint",
            PlayInterruption::Cube => "interruption-cube",
            PlayInterruption::Feedback => "interruption-feedback",
            PlayInterruption::GameOver => "interruption-game-over",
            PlayInterruption::MatchOver => "interruption-match-over",
        };
        self.dialog_state
            .sync_dialog_key(Some(key), true, true, window, cx);

        Some(match interruption {
            PlayInterruption::Resign => self.resign_dialog(shown, cx),
            PlayInterruption::Hint => self.hint_dialog(shown, cx),
            PlayInterruption::Cube => self.cube_dialog(shown, cx),
            PlayInterruption::Feedback => self.feedback_dialog(shown, cx),
            PlayInterruption::GameOver | PlayInterruption::MatchOver => {
                self.result_dialog(shown, interruption, cx)
            }
        })
    }

    fn setup_dialog(
        &self,
        session: Option<&PlaySession>,
        ui_busy: bool,
        p: NeonPalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let error_banner = self.render_error_banner(p, cx);
        let callbacks = Self::setup_callbacks(cx);
        let (body, footer) = render_play_setup_form(
            PlaySetupForm {
                choices: &self.setup_choices,
                name_input: &self.setup_name_input,
                opponent_name_input: &self.setup_opponent_name_input,
                engines: &self.engines,
                session,
                busy: ui_busy,
                palette: p,
                wide: window.viewport_size().width >= px(880.0),
            },
            error_banner,
            callbacks,
            cx,
        );
        let footer = if session.is_some() {
            div()
                .v_flex()
                .gap(px(6.))
                .child(self.rematch_buttons(ui_busy, p, cx))
                .child(footer)
                .into_any_element()
        } else {
            footer
        };
        PlayBoardDialogProps {
            id: "play-setup-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play", "newMatch")),
            width_px: 960.0,
            max_height_px: 760.0,
            body,
            footer: Some(footer),
            modal_backdrop: None,
            on_close: Some(close_unless_locked(cx, |ws| ws.setup_open = false)),
            busy: ui_busy,
            palette: p,
        }
    }

    fn setup_callbacks(cx: &mut Context<Self>) -> PlaySetupCallbacks {
        PlaySetupCallbacks {
            on_opponent: choice(cx, |ws, opponent, cx| {
                ws.setup_choices.opponent = opponent;
                ws.push_stage_snapshot(cx);
                cx.notify();
            }),
            on_manual_dice: choice(cx, |ws, manual, cx| {
                ws.setup_choices.manual_dice = manual;
                cx.notify();
            }),
            on_engine: choice(cx, |ws, eng, cx| {
                ws.setup_choices.select_engine(eng, &ws.engines);
                cx.notify();
            }),
            on_strength: choice(cx, |ws, strength, cx| {
                ws.setup_choices.select_strength(strength, &ws.engines);
                cx.notify();
            }),
            on_human_player: choice(cx, |ws, human, cx| {
                ws.setup_choices.human_player_override = Some(human);
                ws.push_stage_snapshot(cx);
                cx.notify();
            }),
            on_match_length: choice(cx, |ws, len, cx| {
                ws.setup_choices.match_length_override = Some(len);
                cx.notify();
            }),
            on_mode: choice(cx, |ws, mode, cx| {
                ws.setup_choices.mode_override = Some(mode);
                cx.notify();
            }),
            on_auto_analysis: choice(cx, |ws, auto, cx| {
                ws.setup_choices.training_auto_analysis_override = Some(auto);
                cx.notify();
            }),
            on_open_settings: action(cx, |_, _, cx| {
                cx.emit(WorkspaceEvent::OpenSettings {
                    category: SettingsCategory::Play,
                });
            }),
            on_submit: action(cx, Self::start_setup_match),
            on_resume: action(cx, Self::resume_match),
            on_open_paused_matches: action(cx, |_, _, cx| {
                cx.emit(WorkspaceEvent::OpenLibraryDatabase {
                    database_id: PAUSED_MATCHES_DATABASE_ID,
                });
            }),
        }
    }

    fn forfeit_dialog(
        &self,
        shown: PlayDialogMatch,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let err = self.render_error_banner(p, cx);
        let on_close = close_unless_locked(cx, |ws| ws.forfeit_open = false);
        let on_forfeit = action(cx, |ws, win, cx| {
            ws.dispatch_action(PlayActionKind::ForfeitMatch, None, None, None, win, cx);
        });
        let body = render_forfeit_dialog_body(shown.busy, err, p, on_close.clone(), on_forfeit, cx);
        PlayBoardDialogProps {
            id: "play-forfeit-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play-resign", "forfeitMatch")),
            width_px: 440.0,
            max_height_px: 420.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: Some(on_close),
            busy: shown.busy,
            palette: p,
        }
    }

    fn pause_warning_dialog(
        &self,
        shown: PlayDialogMatch,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let err = self.render_error_banner(p, cx);
        let on_close = close_unless_locked(cx, |ws| ws.pause_warning_open = false);
        let on_pause = action(cx, Self::pause_match);
        let body = render_pause_warning_body(shown.busy, err, p, on_close.clone(), on_pause, cx);
        PlayBoardDialogProps {
            id: "play-pause-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play", "pauseMatch")),
            width_px: 430.0,
            max_height_px: 360.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: Some(on_close),
            busy: shown.busy,
            palette: p,
        }
    }

    fn learning_review_dialog(
        &self,
        shown: PlayDialogMatch,
        review: &PlayReview,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let debrief = self.debrief(shown.session, p, cx);
        let on_open_study_report = choice(cx, |_, match_id, cx| {
            cx.emit(WorkspaceEvent::OpenStudyReport { match_id });
        });
        let body = render_learning_review_body(
            shown.session,
            review,
            debrief,
            p,
            on_open_study_report,
            cx,
        );
        PlayBoardDialogProps {
            id: "play-learning-review-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play-mode", "review")),
            width_px: 620.0,
            max_height_px: 640.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: Some(action(cx, |ws, _, cx| {
                ws.learning_review_open = false;
                cx.notify();
            })),
            busy: shown.busy,
            palette: p,
        }
    }

    /// The chosen candidate play, shown on `board` where the dialog has one.
    fn candidate_preview<'a>(&self, board: Option<&'a Entity<BoardView>>) -> CandidatePreview<'a> {
        CandidatePreview {
            selected: self.selected_candidate,
            mode: self.preview_mode,
            board,
        }
    }

    fn feedback_panel(
        &self,
        shown: PlayDialogMatch,
        board: Option<&Entity<BoardView>>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let callbacks = self.build_feedback_callbacks(cx);
        render_feedback_body(shown, self.candidate_preview(board), callbacks, cx)
    }

    fn coach_details_dialog(
        &self,
        shown: PlayDialogMatch,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let err = self.render_error_banner(p, cx);
        let preview_opt = has_play_move_preview(shown.session).then_some(&self.preview_board);
        let body = div()
            .v_flex()
            .gap(px(10.0))
            .when_some(err, |this, e| this.child(e))
            .when_some(
                self.feedback_panel(shown, preview_opt, cx),
                |this, panel| this.child(panel),
            )
            .into_any_element();
        PlayBoardDialogProps {
            id: "play-coach-details-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play-mode", "details")),
            width_px: if preview_opt.is_some() { 700.0 } else { 540.0 },
            max_height_px: 720.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: Some(action(cx, |ws, _, cx| {
                ws.coach_details_open = false;
                cx.notify();
            })),
            busy: shown.busy,
            palette: p,
        }
    }

    fn resign_dialog(
        &self,
        shown: PlayDialogMatch,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let err_banner = self.render_error_banner(p, cx);
        let resignation_declined = self
            .session_entity
            .read(cx)
            .error()
            .is_some_and(|e| e.resignation_declined);
        let on_close = close_unless_locked(cx, |ws| ws.resign_open = false);
        let confirm = cx.weak_entity();
        let callbacks = PlayResignCallbacks {
            on_select_level: choice(cx, |ws, level, cx| {
                ws.resign_level = level;
                cx.notify();
            }),
            on_confirm: Rc::new(move |level, win, cx| {
                let _ = confirm.update(cx, |ws, cx| {
                    ws.dispatch_action(
                        PlayActionKind::Resign,
                        None,
                        None,
                        Some(level.as_i32()),
                        win,
                        cx,
                    );
                });
            }),
            on_forfeit: action(cx, |ws, _, cx| {
                ws.resign_open = false;
                ws.forfeit_open = true;
                ws.push_stage_snapshot(cx);
                cx.notify();
            }),
            on_cancel: on_close.clone(),
        };
        let body = render_resign_dialog_body(
            shown,
            self.resign_level,
            resignation_declined,
            err_banner,
            callbacks,
            cx,
        );
        PlayBoardDialogProps {
            id: "play-resign-dialog".into(),
            heading: heading_for_player_on_roll(
                shown,
                I18n::t(current_locale(cx), "play-resign", "heading"),
            ),
            width_px: 520.0,
            max_height_px: 580.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: Some(on_close),
            busy: shown.busy,
            palette: p,
        }
    }

    fn hint_dialog(&self, shown: PlayDialogMatch, cx: &mut Context<Self>) -> PlayBoardDialogProps {
        let locale = current_locale(cx);
        let p = shown.palette;
        let session = shown.session;
        let err_banner = self.render_error_banner(p, cx);
        let loading = self.session_entity.read(cx).is_busy();
        let preview_opt =
            (self.hint_ready && has_play_move_preview(session)).then_some(&self.preview_board);
        let fb_cb = self.build_feedback_callbacks(cx);
        let body = div()
            .id("play-hint-dialog-body")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .when_some(err_banner, |this, e| this.child(e))
            .when(loading, |this| {
                this.child(div().text_body().text_color(p.muted).child(I18n::t(
                    locale,
                    "play",
                    "hintLoading",
                )))
            })
            .when(!loading && self.hint_ready, |this| {
                this.when_some(session.pending_decision.as_ref(), |inner, dec| {
                    inner.child(dialogs::render_decision_details(
                        shown,
                        dec,
                        self.candidate_preview(preview_opt),
                        &fb_cb,
                        cx,
                    ))
                })
            })
            .into_any_element();
        PlayBoardDialogProps {
            id: "play-hint-dialog".into(),
            heading: SharedString::from(I18n::t(locale, "play-mode", "hint")),
            width_px: if preview_opt.is_some() { 700.0 } else { 540.0 },
            max_height_px: 720.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: Some(close_unless_locked(cx, |ws| {
                ws.hint_open = false;
                ws.hint_ready = false;
            })),
            busy: shown.busy,
            palette: p,
        }
    }

    fn cube_dialog(&self, shown: PlayDialogMatch, cx: &mut Context<Self>) -> PlayBoardDialogProps {
        let p = shown.palette;
        let err_banner = self.render_error_banner(p, cx);
        let fb = play_feedback_state(Some(shown.session));
        let fb_panel = self.feedback_panel(shown, None, cx);
        let callbacks = PlayCubeCallbacks {
            on_take: action(cx, |ws, win, cx| {
                ws.dispatch_action(PlayActionKind::Take, None, None, None, win, cx);
            }),
            on_drop: action(cx, |ws, win, cx| {
                ws.dispatch_action(PlayActionKind::Drop, None, None, None, win, cx);
            }),
            on_hint: action(cx, |ws, win, cx| {
                ws.request_feedback(FeedbackOperation::Hint, win, cx);
            }),
            on_take_back: action(cx, Self::take_back_turn),
            on_pause: action(cx, Self::request_pause),
            on_forfeit: action(cx, Self::open_forfeit),
        };
        let body = render_cube_dialog_body(
            shown,
            fb.awaiting,
            fb.competition,
            err_banner,
            fb_panel,
            callbacks,
            cx,
        );
        PlayBoardDialogProps {
            id: "play-cube-dialog".into(),
            heading: heading_for_player_on_roll(
                shown,
                I18n::t(current_locale(cx), "play", "cubeDecision"),
            ),
            width_px: 520.0,
            max_height_px: 660.0,
            body,
            footer: None,
            // The player needs to inspect the position before taking or passing.
            modal_backdrop: Some(p.overlay.opacity(0.25)),
            on_close: None,
            busy: shown.busy,
            palette: p,
        }
    }

    fn open_forfeit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.forfeit_open = true;
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn feedback_dialog(
        &self,
        shown: PlayDialogMatch,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let err_banner = self.render_error_banner(p, cx);
        let preview_opt = has_play_move_preview(shown.session).then_some(&self.preview_board);
        let fb_panel = self.feedback_panel(shown, preview_opt, cx);
        let mode_key = match shown.session.play_mode {
            PlayMode::Competition => "competition",
            PlayMode::Training => "training",
            PlayMode::Coach => "coach",
            PlayMode::Tutor => "tutor",
        };
        let body = div()
            .v_flex()
            .gap(px(10.0))
            .when_some(err_banner, |this, e| this.child(e))
            .when_some(fb_panel, |this, panel| this.child(panel))
            .into_any_element();
        PlayBoardDialogProps {
            id: "play-feedback-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play-mode", mode_key)),
            width_px: if preview_opt.is_some() { 700.0 } else { 540.0 },
            max_height_px: 740.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: None,
            busy: shown.busy,
            palette: p,
        }
    }

    fn result_dialog(
        &self,
        shown: PlayDialogMatch,
        interruption: PlayInterruption,
        cx: &mut Context<Self>,
    ) -> PlayBoardDialogProps {
        let p = shown.palette;
        let session = shown.session;
        let err_banner = self.render_error_banner(p, cx);
        let fb_panel = self.feedback_panel(shown, None, cx);
        let failed = self.session_entity.read(cx).error().is_some();
        let callbacks = Self::result_callbacks(session, cx);
        let body = render_result_dialog_body(
            shown,
            interruption,
            failed,
            err_banner,
            fb_panel,
            callbacks,
            cx,
        );
        let body = if interruption == PlayInterruption::MatchOver {
            div()
                .v_flex()
                .gap(px(8.))
                .child(body)
                .child(self.rematch_buttons(shown.busy, p, cx))
                .into_any_element()
        } else {
            body
        };
        let heading = if interruption == PlayInterruption::MatchOver && session.money_session_ended
        {
            "sessionEnded"
        } else if interruption == PlayInterruption::MatchOver {
            "match_over"
        } else {
            "game_over"
        };
        PlayBoardDialogProps {
            id: "play-result-dialog".into(),
            heading: SharedString::from(I18n::t(current_locale(cx), "play", heading)),
            width_px: 520.0,
            max_height_px: 640.0,
            body,
            footer: None,
            modal_backdrop: Some(p.overlay),
            on_close: None,
            busy: shown.busy,
            palette: p,
        }
    }

    fn result_callbacks(session: &PlaySession, cx: &mut Context<Self>) -> PlayResultCallbacks {
        let match_key = format!("{}:{}", session.id, session.game_no);
        let back_key = match_key.clone();
        PlayResultCallbacks {
            on_next_game: action(cx, |ws, win, cx| {
                ws.dispatch_action(PlayActionKind::NextGame, None, None, None, win, cx);
            }),
            on_end_session: action(cx, |ws, win, cx| {
                ws.dispatch_action(PlayActionKind::EndSession, None, None, None, win, cx);
            }),
            on_take_back: action(cx, Self::take_back_turn),
            on_pause: action(cx, Self::request_pause),
            on_forfeit: action(cx, Self::open_forfeit),
            on_new_match: action(cx, move |ws, win, cx| {
                ws.acknowledged_match_key = Some(match_key.clone());
                ws.open_new_match_setup(win, cx);
            }),
            on_back_to_board: action(cx, move |ws, _, cx| {
                ws.acknowledged_match_key = Some(back_key.clone());
                ws.push_stage_snapshot(cx);
                cx.notify();
            }),
            on_learning_review: action(cx, Self::open_learning_review),
            on_open_study_report: choice(cx, |_, match_id, cx| {
                cx.emit(WorkspaceEvent::OpenStudyReport { match_id });
            }),
        }
    }
}

/// Two people share the board, so their dialogs also name who has to decide.
fn heading_for_player_on_roll(shown: PlayDialogMatch, heading: &str) -> SharedString {
    if !shown.session.is_human_vs_human() {
        return heading.to_string().into();
    }
    let player = if shown.session.position.player == 0 {
        shown.white_name
    } else {
        shown.black_name
    };
    format!("{player} · {heading}").into()
}
