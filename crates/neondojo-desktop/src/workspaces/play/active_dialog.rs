//! Active floating dialog renderer for [`PlayWorkspace`].
//!
//! Extracted from `workspaces/play/mod.rs` to keep the top-level Play workspace
//! focused on session, turn, and keyboard orchestration while preserving all
//! `test_support()` dialog IDs and the exact `playInterruption` priority stack.

use super::*;

impl PlayWorkspace {
    pub(super) fn render_active_dialog(
        &mut self,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let locale = current_locale(cx);
        let session = self.session_entity.read(cx).snapshot();
        let ui_busy = self.is_ui_busy(cx);
        let weak_drag_start = cx.weak_entity();
        let weak_drag_move = cx.weak_entity();
        let weak_drag_end = cx.weak_entity();
        let on_drag_start = Rc::new(move |pos, _win: &mut Window, cx: &mut App| {
            let _ = weak_drag_start.update(cx, |ws, cx| {
                ws.dialog_state.start_drag(pos);
                cx.notify();
            });
        });
        let on_drag_move = Rc::new(move |pos, dlg_size, win: &mut Window, cx: &mut App| {
            let vp = win.viewport_size();
            let vp_size = (vp.width.into(), vp.height.into());
            let _ = weak_drag_move.update(cx, |ws, cx| {
                if ws.dialog_state.update_drag(pos, dlg_size, vp_size) {
                    cx.notify();
                }
            });
        });
        let on_drag_end = Rc::new(move |_win: &mut Window, cx: &mut App| {
            let _ = weak_drag_end.update(cx, |ws, cx| {
                if ws.dialog_state.end_drag() {
                    cx.notify();
                }
            });
        });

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
            let error_banner = self.render_error_banner(p, cx);
            let weak = cx.weak_entity();
            let cb = PlaySetupCallbacks {
                on_opponent: {
                    let w = weak.clone();
                    Rc::new(move |opponent, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.opponent = opponent;
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        });
                    })
                },
                on_manual_dice: {
                    let w = weak.clone();
                    Rc::new(move |manual, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.manual_dice = manual;
                            cx.notify();
                        });
                    })
                },
                on_engine: {
                    let w = weak.clone();
                    Rc::new(move |eng, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.select_engine(eng, &ws.engines);
                            cx.notify();
                        });
                    })
                },
                on_strength: {
                    let w = weak.clone();
                    Rc::new(move |strength, _, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.select_strength(strength, &ws.engines);
                            cx.notify();
                        });
                    })
                },
                on_human_player: {
                    let w = weak.clone();
                    Rc::new(move |human, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.human_player_override = Some(human);
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        });
                    })
                },
                on_match_length: {
                    let w = weak.clone();
                    Rc::new(move |len, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.match_length_override = Some(len);
                            cx.notify();
                        });
                    })
                },
                on_mode: {
                    let w = weak.clone();
                    Rc::new(move |mode, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.mode_override = Some(mode);
                            cx.notify();
                        });
                    })
                },
                on_auto_analysis: {
                    let w = weak.clone();
                    Rc::new(move |auto, _win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.setup_choices.training_auto_analysis_override = Some(auto);
                            cx.notify();
                        });
                    })
                },
                on_open_settings: {
                    let w = weak.clone();
                    Rc::new(move |_win, cx| {
                        let _ = w.update(cx, |_ws, cx| {
                            cx.emit(WorkspaceEvent::OpenSettings {
                                category: SettingsCategory::Play,
                            });
                        });
                    })
                },
                on_submit: {
                    let w = weak.clone();
                    Rc::new(move |win, cx| {
                        let _ = w.update(cx, |ws, cx| {
                            ws.start_setup_match(win, cx);
                        });
                    })
                },
                on_resume: {
                    let w = weak.clone();
                    Rc::new(move |win, cx| {
                        let _ = w.update(cx, |ws, cx| ws.resume_match(win, cx));
                    })
                },
                on_open_paused_matches: {
                    let w = weak.clone();
                    Rc::new(move |_win, cx| {
                        let _ = w.update(cx, |_, cx| {
                            cx.emit(WorkspaceEvent::OpenLibraryDatabase {
                                database_id: PAUSED_MATCHES_DATABASE_ID,
                            });
                        });
                    })
                },
            };

            let (body, footer) = render_play_setup_form(
                &self.setup_choices,
                &self.setup_name_input,
                &self.setup_opponent_name_input,
                &self.engines,
                session.as_deref(),
                error_banner,
                ui_busy,
                p,
                cb,
                window.viewport_size().width >= px(880.0),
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
            let on_close = {
                let w = weak;
                Rc::new(move |_win: &mut Window, cx: &mut App| {
                    let _ = w.update(cx, |ws, cx| {
                        if !ws.session_entity.read(cx).is_locked() {
                            ws.setup_open = false;
                            ws.session_entity.update(cx, |s, cx| s.clear_error(cx));
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        }
                    });
                })
            };
            return Some(render_play_board_dialog(
                PlayBoardDialogProps {
                    id: "play-setup-dialog".into(),
                    heading: SharedString::from(I18n::t(locale, "play", "newMatch")),
                    width_px: 960.0,
                    max_height_px: 760.0,
                    footer: Some(footer),
                    modal_backdrop: None,
                    dismissible: true,
                    busy: ui_busy,
                    palette: p,
                },
                &self.dialog_state,
                body,
                Some(on_close),
                on_drag_start,
                on_drag_move,
                on_drag_end,
                window,
                cx,
            ));
        }

        let session = session?;
        let white_name = self.player_name(Some(&session), 0, cx);
        let black_name = self.player_name(Some(&session), 1, cx);
        let can_forfeit = session.match_length > 0
            && !session.paused
            && !matches!(session.phase, PlayPhase::MatchOver);

        // 2. Forfeit confirmation (stacks above other dialogs when opened)
        if self.forfeit_open && can_forfeit {
            self.dialog_state
                .sync_dialog_key(Some("forfeit"), true, true, window, cx);
            let err = self.render_error_banner(p, cx);
            let w1 = cx.weak_entity();
            let w2 = cx.weak_entity();
            let close_cb = Rc::new(move |_win: &mut Window, cx: &mut App| {
                let _ = w1.update(cx, |ws, cx| {
                    if !ws.session_entity.read(cx).is_locked() {
                        ws.forfeit_open = false;
                        ws.session_entity.update(cx, |s, cx| s.clear_error(cx));
                        ws.push_stage_snapshot(cx);
                        cx.notify();
                    }
                });
            });
            let body = render_forfeit_dialog_body(
                ui_busy,
                err,
                p,
                close_cb.clone(),
                Rc::new(move |win, cx| {
                    let _ = w2.update(cx, |ws, cx| {
                        ws.dispatch_action(PlayActionKind::ForfeitMatch, None, None, None, win, cx);
                    });
                }),
                cx,
            );
            return Some(render_play_board_dialog(
                PlayBoardDialogProps {
                    id: "play-forfeit-dialog".into(),
                    heading: SharedString::from(I18n::t(locale, "play-resign", "forfeitMatch")),
                    width_px: 440.0,
                    max_height_px: 420.0,
                    footer: None,
                    modal_backdrop: Some(p.overlay),
                    dismissible: true,
                    busy: ui_busy,
                    palette: p,
                },
                &self.dialog_state,
                body,
                Some(close_cb),
                on_drag_start,
                on_drag_move,
                on_drag_end,
                window,
                cx,
            ));
        }

        // 3. Pause unsaved-draft warning dialog
        if self.pause_warning_open {
            self.dialog_state
                .sync_dialog_key(Some("pause-warning"), true, true, window, cx);
            let err = self.render_error_banner(p, cx);
            let w1 = cx.weak_entity();
            let w2 = cx.weak_entity();
            let close_cb = Rc::new(move |_win: &mut Window, cx: &mut App| {
                let _ = w1.update(cx, |ws, cx| {
                    if !ws.session_entity.read(cx).is_locked() {
                        ws.pause_warning_open = false;
                        ws.session_entity.update(cx, |s, cx| s.clear_error(cx));
                        ws.push_stage_snapshot(cx);
                        cx.notify();
                    }
                });
            });
            let body = render_pause_warning_body(
                ui_busy,
                err,
                p,
                close_cb.clone(),
                Rc::new(move |win, cx| {
                    let _ = w2.update(cx, |ws, cx| ws.pause_match(win, cx));
                }),
                cx,
            );
            return Some(render_play_board_dialog(
                PlayBoardDialogProps {
                    id: "play-pause-dialog".into(),
                    heading: SharedString::from(I18n::t(locale, "play", "pauseMatch")),
                    width_px: 430.0,
                    max_height_px: 360.0,
                    footer: None,
                    modal_backdrop: Some(p.overlay),
                    dismissible: true,
                    busy: ui_busy,
                    palette: p,
                },
                &self.dialog_state,
                body,
                Some(close_cb),
                on_drag_start,
                on_drag_move,
                on_drag_end,
                window,
                cx,
            ));
        }

        // 4. Learning review modal
        if self.learning_review_open
            && let Some(review) = session.review.as_ref()
        {
            self.dialog_state
                .sync_dialog_key(Some("learning-review"), true, true, window, cx);
            let w1 = cx.weak_entity();
            let w2 = cx.weak_entity();
            let close_cb = Rc::new(move |_win: &mut Window, cx: &mut App| {
                let _ = w1.update(cx, |ws, cx| {
                    ws.learning_review_open = false;
                    cx.notify();
                });
            });
            let body = render_learning_review_body(
                &session,
                review,
                self.debrief(&session, p, cx),
                p,
                Rc::new(move |mid, _win, cx| {
                    let _ = w2.update(cx, |_ws, cx| {
                        cx.emit(WorkspaceEvent::OpenStudyReport { match_id: mid });
                    });
                }),
                cx,
            );
            return Some(render_play_board_dialog(
                PlayBoardDialogProps {
                    id: "play-learning-review-dialog".into(),
                    heading: SharedString::from(I18n::t(locale, "play-mode", "review")),
                    width_px: 620.0,
                    max_height_px: 640.0,
                    footer: None,
                    modal_backdrop: Some(p.overlay),
                    dismissible: true,
                    busy: ui_busy,
                    palette: p,
                },
                &self.dialog_state,
                body,
                Some(close_cb),
                on_drag_start,
                on_drag_move,
                on_drag_end,
                window,
                cx,
            ));
        }

        // 5. Coach Details modal (opened from inline PlayCoachToolbar)
        if self.coach_details_open && self.coach_decision(Some(&session), cx).is_some() {
            self.dialog_state
                .sync_dialog_key(Some("coach-details"), true, true, window, cx);
            let err = self.render_error_banner(p, cx);
            let fb_cb = self.build_feedback_callbacks(cx);
            let w1 = cx.weak_entity();
            let close_cb = Rc::new(move |_win: &mut Window, cx: &mut App| {
                let _ = w1.update(cx, |ws, cx| {
                    ws.coach_details_open = false;
                    cx.notify();
                });
            });
            let preview_opt = has_play_move_preview(&session).then_some(&self.preview_board);
            let body = div()
                .v_flex()
                .gap(px(10.0))
                .when_some(err, |this, e| this.child(e))
                .when_some(
                    render_feedback_body(
                        &session,
                        &white_name,
                        &black_name,
                        ui_busy,
                        self.selected_candidate,
                        self.preview_mode,
                        preview_opt,
                        p,
                        fb_cb,
                        cx,
                    ),
                    |this, panel| this.child(panel),
                )
                .into_any_element();
            return Some(render_play_board_dialog(
                PlayBoardDialogProps {
                    id: "play-coach-details-dialog".into(),
                    heading: SharedString::from(I18n::t(locale, "play-mode", "details")),
                    width_px: if preview_opt.is_some() { 700.0 } else { 540.0 },
                    max_height_px: 720.0,
                    footer: None,
                    modal_backdrop: Some(p.overlay),
                    dismissible: true,
                    busy: ui_busy,
                    palette: p,
                },
                &self.dialog_state,
                body,
                Some(close_cb),
                on_drag_start,
                on_drag_move,
                on_drag_end,
                window,
                cx,
            ));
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

        let err_banner = self.render_error_banner(p, cx);
        let resignation_declined = self
            .session_entity
            .read(cx)
            .error()
            .is_some_and(|e| e.resignation_declined);
        let fb = play_feedback_state(Some(&session));

        match interruption {
            PlayInterruption::Resign => {
                let w_lvl = cx.weak_entity();
                let w_ok = cx.weak_entity();
                let w_forfeit = cx.weak_entity();
                let w_close = cx.weak_entity();
                let close_cb = Rc::new(move |_win: &mut Window, cx: &mut App| {
                    let _ = w_close.update(cx, |ws, cx| {
                        if !ws.session_entity.read(cx).is_locked() {
                            ws.resign_open = false;
                            ws.session_entity.update(cx, |s, cx| s.clear_error(cx));
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        }
                    });
                });
                let body = render_resign_dialog_body(
                    &session,
                    &white_name,
                    &black_name,
                    self.resign_level,
                    ui_busy,
                    can_forfeit,
                    resignation_declined,
                    err_banner,
                    p,
                    Rc::new(move |lvl, _win, cx| {
                        let _ = w_lvl.update(cx, |ws, cx| {
                            ws.resign_level = lvl;
                            cx.notify();
                        });
                    }),
                    Rc::new(move |lvl, win, cx| {
                        let _ = w_ok.update(cx, |ws, cx| {
                            ws.dispatch_action(
                                PlayActionKind::Resign,
                                None,
                                None,
                                Some(lvl.as_i32()),
                                win,
                                cx,
                            );
                        });
                    }),
                    Rc::new(move |_win, cx| {
                        let _ = w_forfeit.update(cx, |ws, cx| {
                            ws.resign_open = false;
                            ws.forfeit_open = true;
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        });
                    }),
                    close_cb.clone(),
                    cx,
                );
                let resign_heading = if session.is_human_vs_human() {
                    let resigner = if session.position.player == 0 {
                        &white_name
                    } else {
                        &black_name
                    };
                    format!("{resigner} · {}", I18n::t(locale, "play-resign", "heading"))
                } else {
                    I18n::t(locale, "play-resign", "heading").to_string()
                };
                Some(render_play_board_dialog(
                    PlayBoardDialogProps {
                        id: "play-resign-dialog".into(),
                        heading: SharedString::from(resign_heading),
                        width_px: 520.0,
                        max_height_px: 580.0,
                        footer: None,
                        modal_backdrop: Some(p.overlay),
                        dismissible: true,
                        busy: ui_busy,
                        palette: p,
                    },
                    &self.dialog_state,
                    body,
                    Some(close_cb),
                    on_drag_start,
                    on_drag_move,
                    on_drag_end,
                    window,
                    cx,
                ))
            }
            PlayInterruption::Hint => {
                let w_close = cx.weak_entity();
                let close_cb = Rc::new(move |_win: &mut Window, cx: &mut App| {
                    let _ = w_close.update(cx, |ws, cx| {
                        if !ws.session_entity.read(cx).is_locked() {
                            ws.hint_open = false;
                            ws.hint_ready = false;
                            ws.session_entity.update(cx, |s, cx| s.clear_error(cx));
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        }
                    });
                });
                let loading = self.session_entity.read(cx).is_busy();
                let preview_opt = (self.hint_ready && has_play_move_preview(&session))
                    .then_some(&self.preview_board);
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
                                &session,
                                dec,
                                &white_name,
                                &black_name,
                                self.selected_candidate,
                                self.preview_mode,
                                preview_opt,
                                p,
                                &fb_cb,
                                cx,
                            ))
                        })
                    })
                    .into_any_element();
                Some(render_play_board_dialog(
                    PlayBoardDialogProps {
                        id: "play-hint-dialog".into(),
                        heading: SharedString::from(I18n::t(locale, "play-mode", "hint")),
                        width_px: if preview_opt.is_some() { 700.0 } else { 540.0 },
                        max_height_px: 720.0,
                        footer: None,
                        modal_backdrop: Some(p.overlay),
                        dismissible: true,
                        busy: ui_busy,
                        palette: p,
                    },
                    &self.dialog_state,
                    body,
                    Some(close_cb),
                    on_drag_start,
                    on_drag_move,
                    on_drag_end,
                    window,
                    cx,
                ))
            }
            PlayInterruption::Cube => {
                let fb_cb = self.build_feedback_callbacks(cx);
                let fb_panel = render_feedback_body(
                    &session,
                    &white_name,
                    &black_name,
                    ui_busy,
                    self.selected_candidate,
                    self.preview_mode,
                    None,
                    p,
                    fb_cb,
                    cx,
                );
                let w = cx.weak_entity();
                let body = render_cube_dialog_body(
                    &session,
                    ui_busy,
                    fb.awaiting,
                    fb.competition,
                    can_forfeit,
                    err_banner,
                    fb_panel,
                    p,
                    {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.dispatch_action(PlayActionKind::Take, None, None, None, win, cx);
                            });
                        })
                    },
                    {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.dispatch_action(PlayActionKind::Drop, None, None, None, win, cx);
                            });
                        })
                    },
                    {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.request_feedback(FeedbackOperation::Hint, win, cx);
                            });
                        })
                    },
                    {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| ws.take_back_turn(win, cx));
                        })
                    },
                    {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| ws.request_pause(win, cx));
                        })
                    },
                    {
                        let w = w;
                        Rc::new(move |_win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.forfeit_open = true;
                                ws.push_stage_snapshot(cx);
                                cx.notify();
                            });
                        })
                    },
                    cx,
                );
                let cube_heading = if session.is_human_vs_human() {
                    let responder = if session.position.player == 0 {
                        &white_name
                    } else {
                        &black_name
                    };
                    format!("{responder} · {}", I18n::t(locale, "play", "cubeDecision"))
                } else {
                    I18n::t(locale, "play", "cubeDecision").to_string()
                };
                Some(render_play_board_dialog(
                    PlayBoardDialogProps {
                        id: "play-cube-dialog".into(),
                        heading: SharedString::from(cube_heading),
                        width_px: 520.0,
                        max_height_px: 660.0,
                        footer: None,
                        // The player needs to inspect the position before taking or passing.
                        modal_backdrop: Some(p.overlay.opacity(0.25)),
                        dismissible: false,
                        busy: ui_busy,
                        palette: p,
                    },
                    &self.dialog_state,
                    body,
                    None,
                    on_drag_start,
                    on_drag_move,
                    on_drag_end,
                    window,
                    cx,
                ))
            }
            PlayInterruption::Feedback => {
                let fb_cb = self.build_feedback_callbacks(cx);
                let preview_opt = has_play_move_preview(&session).then_some(&self.preview_board);
                let fb_panel = render_feedback_body(
                    &session,
                    &white_name,
                    &black_name,
                    ui_busy,
                    self.selected_candidate,
                    self.preview_mode,
                    preview_opt,
                    p,
                    fb_cb,
                    cx,
                );
                let mode_key = match session.play_mode {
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
                Some(render_play_board_dialog(
                    PlayBoardDialogProps {
                        id: "play-feedback-dialog".into(),
                        heading: SharedString::from(I18n::t(locale, "play-mode", mode_key)),
                        width_px: if preview_opt.is_some() { 700.0 } else { 540.0 },
                        max_height_px: 740.0,
                        footer: None,
                        modal_backdrop: Some(p.overlay),
                        dismissible: false,
                        busy: ui_busy,
                        palette: p,
                    },
                    &self.dialog_state,
                    body,
                    None,
                    on_drag_start,
                    on_drag_move,
                    on_drag_end,
                    window,
                    cx,
                ))
            }
            PlayInterruption::GameOver | PlayInterruption::MatchOver => {
                let fb_cb = self.build_feedback_callbacks(cx);
                let fb_panel = render_feedback_body(
                    &session,
                    &white_name,
                    &black_name,
                    ui_busy,
                    self.selected_candidate,
                    self.preview_mode,
                    None,
                    p,
                    fb_cb,
                    cx,
                );
                let failed = self.session_entity.read(cx).error().is_some();
                let match_key = format!("{}:{}", session.id, session.game_no);
                let w = cx.weak_entity();
                let res_cb = PlayResultCallbacks {
                    on_next_game: {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.dispatch_action(
                                    PlayActionKind::NextGame,
                                    None,
                                    None,
                                    None,
                                    win,
                                    cx,
                                );
                            });
                        })
                    },
                    on_end_session: {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.dispatch_action(
                                    PlayActionKind::EndSession,
                                    None,
                                    None,
                                    None,
                                    win,
                                    cx,
                                );
                            });
                        })
                    },
                    on_take_back: {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| ws.take_back_turn(win, cx));
                        })
                    },
                    on_pause: {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| ws.request_pause(win, cx));
                        })
                    },
                    on_forfeit: {
                        let w = w.clone();
                        Rc::new(move |_win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.forfeit_open = true;
                                ws.push_stage_snapshot(cx);
                                cx.notify();
                            });
                        })
                    },
                    on_new_match: {
                        let w = w.clone();
                        let mk = match_key.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.acknowledged_match_key = Some(mk.clone());
                                ws.open_new_match_setup(win, cx);
                            });
                        })
                    },
                    on_back_to_board: {
                        let w = w.clone();
                        let mk = match_key;
                        Rc::new(move |_win, cx| {
                            let _ = w.update(cx, |ws, cx| {
                                ws.acknowledged_match_key = Some(mk.clone());
                                ws.push_stage_snapshot(cx);
                                cx.notify();
                            });
                        })
                    },
                    on_learning_review: {
                        let w = w.clone();
                        Rc::new(move |win, cx| {
                            let _ = w.update(cx, |ws, cx| ws.open_learning_review(win, cx));
                        })
                    },
                    on_open_study_report: {
                        let w = w;
                        Rc::new(move |mid, _win, cx| {
                            let _ = w.update(cx, |_ws, cx| {
                                cx.emit(WorkspaceEvent::OpenStudyReport { match_id: mid });
                            });
                        })
                    },
                };

                let heading =
                    if interruption == PlayInterruption::MatchOver && session.money_session_ended {
                        I18n::t(locale, "play", "sessionEnded")
                    } else if interruption == PlayInterruption::MatchOver {
                        I18n::t(locale, "play", "match_over")
                    } else {
                        I18n::t(locale, "play", "game_over")
                    };

                let body = render_result_dialog_body(
                    interruption,
                    &session,
                    &white_name,
                    &black_name,
                    ui_busy,
                    failed,
                    can_forfeit,
                    err_banner,
                    fb_panel,
                    p,
                    res_cb,
                    cx,
                );
                let body = if interruption == PlayInterruption::MatchOver {
                    div()
                        .v_flex()
                        .gap(px(8.))
                        .child(body)
                        .child(self.rematch_buttons(ui_busy, p, cx))
                        .into_any_element()
                } else {
                    body
                };
                Some(render_play_board_dialog(
                    PlayBoardDialogProps {
                        id: "play-result-dialog".into(),
                        heading: SharedString::from(heading),
                        width_px: 520.0,
                        max_height_px: 640.0,
                        footer: None,
                        modal_backdrop: Some(p.overlay),
                        dismissible: false,
                        busy: ui_busy,
                        palette: p,
                    },
                    &self.dialog_state,
                    body,
                    None,
                    on_drag_start,
                    on_drag_move,
                    on_drag_end,
                    window,
                    cx,
                ))
            }
        }
    }
}
