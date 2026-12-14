//! A Study tab renders only when its inputs change. GPUI callbacks update the workspace
//! and write to the relevant tab model. The workspace retains the active tab view.
use super::*;
use std::cell::Cell;

#[derive(PartialEq, Eq)]
pub(super) enum TabInputs {
    Overview {
        player: String,
        independent_only: bool,
    },
    Flashcards {
        player: String,
        recommended: Option<Uuid>,
        round: Option<Uuid>,
        viewport_width_px: u32,
        study_board_width: u32,
        dragging_preview_splitter: bool,
        dragging_board_splitter: bool,
    },
    Reports {
        find_query: Option<String>,
        find_current: usize,
    },
    Mistakes {
        player: String,
        independent_only: bool,
        viewport_width_px: u32,
    },
    History,
}

impl TabInputs {
    pub fn from_workspace(ws: &StudyWorkspace, cx: &App) -> Self {
        match ws.active_tab {
            StudyTab::Overview => Self::Overview {
                player: ws.selected_player.clone(),
                independent_only: ws.independent_only,
            },
            StudyTab::Flashcards => Self::Flashcards {
                player: ws.selected_player.clone(),
                recommended: ws
                    .overview
                    .read(cx)
                    .summary
                    .as_ref()
                    .and_then(|s| s.next_deck.as_ref())
                    .map(|deck| deck.id),
                round: ws.resumable_round_id,
                viewport_width_px: ws.last_viewport_width.round().max(0.0) as u32,
                study_board_width: ws.study_board_width,
                dragging_preview_splitter: ws.dragging_preview_splitter,
                dragging_board_splitter: ws.dragging_board_splitter,
            },
            StudyTab::Reports => Self::Reports {
                find_query: ws
                    .report_find_query
                    .as_ref()
                    .filter(|_| ws.report_find_open)
                    .map(|r| r.as_str().to_owned()),
                find_current: ws.report_find_current,
            },
            StudyTab::Mistakes => Self::Mistakes {
                player: ws.selected_player.clone(),
                independent_only: ws.independent_only,
                viewport_width_px: ws.last_viewport_width.round().max(0.0) as u32,
            },
            StudyTab::History => Self::History,
        }
    }
}

pub(super) struct StudyTabView {
    owner: gpui_kit::WeakEntity<StudyWorkspace>,
    pub inputs: TabInputs,
    pub(super) report_find_query: Option<regex::Regex>,
    report_find_count: Rc<Cell<usize>>,
    overview: Entity<StudyOverviewState>,
    flashcards: Entity<FlashcardsState>,
    fsrs: Entity<FsrsReviewState>,
    practice_round: Entity<PracticeRoundState>,
    reports: Entity<StudyReportsState>,
    mistakes: Entity<RecurringMistakesState>,
    history: Entity<PracticeHistoryState>,
    overview_player_picker: Entity<PlayerPicker>,
    mistakes_player_picker: Entity<PlayerPicker>,
    #[cfg(test)]
    pub renders: usize,
}
impl StudyTabView {
    pub(super) fn new(
        ws: &StudyWorkspace,
        owner: gpui_kit::WeakEntity<StudyWorkspace>,
        inputs: TabInputs,
    ) -> Self {
        Self {
            owner,
            inputs,
            report_find_query: ws.report_find_query.clone(),
            report_find_count: ws.report_find_count.clone(),
            overview: ws.overview.clone(),
            flashcards: ws.flashcards.clone(),
            fsrs: ws.fsrs.clone(),
            practice_round: ws.practice_round.clone(),
            reports: ws.reports.clone(),
            mistakes: ws.mistakes.clone(),
            history: ws.history.clone(),
            overview_player_picker: ws.overview_player_picker.clone(),
            mistakes_player_picker: ws.mistakes_player_picker.clone(),
            #[cfg(test)]
            renders: 0,
        }
    }
}

impl Render for StudyTabView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let Some(ws_entity) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let palette = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        match &self.inputs {
            TabInputs::Overview {
                player,
                independent_only,
            } => {
                let cb = OverviewCallbacks {
                    on_horizon: Rc::new({
                        let ws = ws_entity.clone();
                        move |days, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.overview.as_mut(cx).horizon = days;
                                cx.notify();
                            })
                        }
                    }),
                    on_goal: Rc::new({
                        let ws = ws_entity.clone();
                        move |accuracy, loss, _, cx| {
                            ws.update(cx, |w, cx| {
                                update_local_ui_state(cx, |state| {
                                    state.study.accuracy_goal = accuracy;
                                    state.study.loss_goal_milli = loss;
                                });
                                w.overview.update(cx, |_, cx| cx.notify());
                            })
                        }
                    }),
                    on_mixed: Rc::new({
                        let ws = ws_entity.clone();
                        move |window, cx| {
                            ws.update(cx, |w, cx| {
                                w.select_tab(StudyTab::Flashcards, window, cx);
                                w.launch_practice(10, None, true, window, cx);
                            })
                        }
                    }),
                    on_follow_up: Rc::new({
                        let ws = ws_entity.clone();
                        move |scope, window, cx| {
                            ws.update(cx, |w, cx| {
                                w.select_tab(StudyTab::Flashcards, window, cx);
                                w.launch_transfer(scope, window, cx);
                            })
                        }
                    }),
                    on_study_deck: Rc::new({
                        let ws = ws_entity.clone();
                        move |deck_id, window, cx| {
                            ws.update(cx, |w, cx| w.start_fsrs_study(deck_id, window, cx))
                        }
                    }),
                    on_open_flashcards: Rc::new({
                        let ws = ws_entity.clone();
                        move |window, cx| {
                            ws.update(cx, |w, cx| w.select_tab(StudyTab::Flashcards, window, cx))
                        }
                    }),
                    on_open_mistakes: Rc::new({
                        let ws = ws_entity.clone();
                        move |window, cx| {
                            ws.update(cx, |w, cx| w.select_tab(StudyTab::Mistakes, window, cx))
                        }
                    }),
                    on_practice_mistake: Rc::new({
                        let ws = ws_entity.clone();
                        move |gp, mk, window, cx| {
                            ws.update(cx, |w, cx| {
                                w.launch_mistake_practice_scoped(
                                    gp,
                                    mk,
                                    MistakePracticeScope::overview_default(&w.selected_player),
                                    window,
                                    cx,
                                );
                            });
                        }
                    }),
                    on_save_new_cards_per_day: Rc::new({
                        let ws = ws_entity.clone();
                        move |val, window, cx| {
                            ws.update(cx, |w, cx| w.save_new_cards_per_day(val, window, cx))
                        }
                    }),
                    on_set_independent: Rc::new({
                        let ws = ws_entity.clone();
                        move |checked, _, cx| {
                            ws.update(cx, |w, cx| w.set_independent_only(checked, cx))
                        }
                    }),
                    on_refresh: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_overview(cx))
                    }),
                    on_open_player_insights: Rc::new({
                        let ws = ws_entity.clone();
                        move |name, _, cx| {
                            ws.update(cx, |_, cx| {
                                crate::events::open_player_by_name(name, None, true, cx);
                            })
                        }
                    }),
                    on_open_report: Rc::new({
                        let ws = ws_entity.clone();
                        move |id, window, cx| {
                            ws.update(cx, |w, cx| {
                                w.select_tab(StudyTab::Reports, window, cx);
                                w.open_report_by_id(id, cx);
                            })
                        }
                    }),
                    on_open_reports_tab: Rc::new({
                        let ws = ws_entity.clone();
                        move |window, cx| {
                            ws.update(cx, |w, cx| w.select_tab(StudyTab::Reports, window, cx))
                        }
                    }),
                    on_open_history_tab: Rc::new({
                        let ws = ws_entity.clone();
                        move |window, cx| {
                            ws.update(cx, |w, cx| w.select_tab(StudyTab::History, window, cx))
                        }
                    }),
                };
                let player = self
                    .overview_player_picker
                    .read(cx)
                    .available_player(player);
                let picker = self.overview_player_picker.update(cx, |picker, cx| {
                    picker.render("study-overview-player", player, locale, palette, window, cx)
                });
                render_study_overview(
                    self.overview.read(cx),
                    picker,
                    player,
                    *independent_only,
                    palette,
                    cb,
                    cx,
                )
                .into_any_element()
            }
            TabInputs::Flashcards {
                player,
                recommended,
                round,
                viewport_width_px,
                study_board_width,
                dragging_preview_splitter,
                dragging_board_splitter,
            } => {
                let viewport_width = *viewport_width_px as f32;
                let build_board_resize = || StudyBoardResizeProps {
                    board_width: *study_board_width,
                    viewport_width,
                    dragging: *dragging_board_splitter,
                    splitter_focus: ws_entity.read(cx).board_splitter_focus.clone(),
                    on_start_drag: Rc::new({
                        let ws = ws_entity.clone();
                        move |start_x, start_width, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.dragging_board_splitter = true;
                                w.board_drag_start_x = start_x;
                                w.board_drag_start_width = start_width;
                                cx.notify();
                            })
                        }
                    }),
                    on_reset_width: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| {
                            ws.update(cx, |w, cx| {
                                w.set_study_board_width(DEFAULT_STUDY_BOARD_WIDTH, cx)
                            })
                        }
                    }),
                };
                if self.fsrs.read(cx).active {
                    let cb = FsrsReviewCallbacks {
                        on_focus: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.fsrs.as_mut(cx).session.focus ^= true;
                                    cx.notify();
                                })
                            }
                        }),
                        on_undo_rating: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.undo_last_rating(cx)
                                })
                            }
                        }),
                        on_retry_missed: Rc::new({
                            let ws = ws_entity.clone();
                            move |ids, window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_cards(ids, window, cx);
                                    w.load_decks_and_cards(cx);
                                    w.refresh_study_counts(cx);
                                })
                            }
                        }),
                        on_toggle_original: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.fsrs.update(cx, |s, cx| {
                                        s.show_original = !s.show_original;
                                        s.sync_visuals(cx);
                                    });
                                    w.sync_anki_webview_visibility(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_back: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.fsrs.update(cx, |state, cx| state.stop(cx));
                                    w.load_decks_and_cards(cx);
                                    w.refresh_study_counts(cx);
                                    w.sync_anki_webview_visibility(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_reveal: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.reveal_fsrs_card(cx)
                                })
                            }
                        }),
                        on_check_answer: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.check_fsrs_answer(cx)
                                })
                            }
                        }),
                        on_undo_checker: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    if let Some(c) = w.fsrs.as_mut(cx).checker.as_mut() {
                                        c.undo_step();
                                    }
                                    w.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                                    cx.notify();
                                })
                            }
                        }),
                        on_select_cube_offer: Rc::new({
                            let ws = ws_entity.clone();
                            move |act, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.fsrs.as_mut(cx).selected_cube_offer = Some(act);
                                    cx.notify();
                                })
                            }
                        }),
                        on_select_cube_response: Rc::new({
                            let ws = ws_entity.clone();
                            move |act, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.fsrs.as_mut(cx).selected_cube_response = Some(act);
                                    cx.notify();
                                })
                            }
                        }),
                        on_rate: Rc::new({
                            let ws = ws_entity.clone();
                            move |rating, window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.submit_fsrs_rating(rating, cx)
                                })
                            }
                        }),
                        on_arrow_target: Rc::new({
                            let ws = ws_entity.clone();
                            move |target, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.fsrs.as_mut(cx).arrow_target = target;
                                    w.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                                    cx.notify();
                                })
                            }
                        }),
                        on_preview_mode: Rc::new({
                            let ws = ws_entity.clone();
                            move |mode, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.fsrs.as_mut(cx).preview_mode = mode;
                                    w.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                                    cx.notify();
                                })
                            }
                        }),
                        on_reload: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| ws.update(cx, |w, cx| w.load_next_fsrs_card(cx))
                        }),
                        on_open_in_analysis: StudyWorkspace::analysis_link_callback(
                            ws_entity.downgrade(),
                        ),
                        on_edit_card_tags: Rc::new({
                            let ws = ws_entity.clone();
                            move |card_id, tags_version, window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.open_single_card_tags_modal(card_id, tags_version, window, cx)
                                })
                            }
                        }),
                    };
                    render_fsrs_review(self.fsrs.read(cx), build_board_resize(), palette, cb, cx)
                        .into_any_element()
                } else if self.practice_round.read(cx).round.is_some() {
                    let cb = PracticeRoundCallbacks {
                        on_close: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    w.practice_round.as_mut(cx).round = None;
                                    w.practice_round
                                        .read(cx)
                                        .anki_face_view
                                        .clone()
                                        .update(cx, |v, cx| v.set_request(None, cx));
                                    w.sync_anki_webview_visibility(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_set_confidence: Rc::new({
                            let ws = ws_entity.clone();
                            move |sure, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_round.as_mut(cx).confidence = Some(sure);
                                    cx.notify();
                                })
                            }
                        }),
                        on_set_diagnosis: Rc::new({
                            let ws = ws_entity.clone();
                            move |diag, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_round.as_mut(cx).diagnosis = diag;
                                    cx.notify();
                                })
                            }
                        }),
                        on_submit: Rc::new({
                            let ws = ws_entity.clone();
                            move |check, window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.submit_practice_round_item(check, window, cx)
                                })
                            }
                        }),
                        on_toggle_mark: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.advance_or_mark_round(false, window, cx))
                            }
                        }),
                        on_advance: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.advance_or_mark_round(true, window, cx))
                            }
                        }),
                        on_retry_pass2: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.retry_practice_round(window, cx))
                            }
                        }),
                        on_select_cube_offer: Rc::new({
                            let ws = ws_entity.clone();
                            move |act, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_round.as_mut(cx).selected_cube_offer = Some(act);
                                    cx.notify();
                                })
                            }
                        }),
                        on_select_cube_response: Rc::new({
                            let ws = ws_entity.clone();
                            move |act, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_round.as_mut(cx).selected_cube_response = Some(act);
                                    cx.notify();
                                })
                            }
                        }),
                        on_undo_checker: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    if let Some(c) = w.practice_round.as_mut(cx).checker.as_mut() {
                                        c.undo_step();
                                    }
                                    w.practice_round
                                        .update(cx, |state, cx| state.sync_visuals(cx));
                                    cx.notify();
                                })
                            }
                        }),
                        on_arrow_target: Rc::new({
                            let ws = ws_entity.clone();
                            move |target, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_round.as_mut(cx).arrow_target = target;
                                    w.practice_round
                                        .update(cx, |state, cx| state.sync_visuals(cx));
                                    cx.notify();
                                })
                            }
                        }),
                        on_preview_mode: Rc::new({
                            let ws = ws_entity.clone();
                            move |mode, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.practice_round.as_mut(cx).preview_mode = mode;
                                    w.practice_round
                                        .update(cx, |state, cx| state.sync_visuals(cx));
                                    cx.notify();
                                })
                            }
                        }),
                        on_open_in_analysis: StudyWorkspace::analysis_link_callback(
                            ws_entity.downgrade(),
                        ),
                    };
                    render_practice_round(
                        self.practice_round.read(cx),
                        build_board_resize(),
                        palette,
                        cb,
                        cx,
                    )
                    .into_any_element()
                } else {
                    let transfer_el = if self.flashcards.read(cx).show_tools_drawer {
                        Some(
                            render_transfer_practice_section(
                                self.practice_round.read(cx),
                                player,
                                palette,
                                TransferPracticeCallbacks {
                                    on_set_plan: Rc::new({
                                        let ws = ws_entity.clone();
                                        move |plan, _, cx| {
                                            ws.update(cx, |w, cx| {
                                                w.practice_round.as_mut(cx).transfer_game_plan =
                                                    plan;
                                                cx.notify();
                                            })
                                        }
                                    }),
                                    on_set_kind: Rc::new({
                                        let ws = ws_entity.clone();
                                        move |kind, _, cx| {
                                            ws.update(cx, |w, cx| {
                                                w.practice_round.as_mut(cx).transfer_kind = kind;
                                                cx.notify();
                                            })
                                        }
                                    }),
                                    on_set_follow_up: Rc::new({
                                        let ws = ws_entity.clone();
                                        move |follow_up, _, cx| {
                                            ws.update(cx, |w, cx| {
                                                w.practice_round.as_mut(cx).transfer_follow_up =
                                                    follow_up;
                                                cx.notify();
                                            })
                                        }
                                    }),
                                    on_start: Rc::new({
                                        let ws = ws_entity.clone();
                                        move |window, cx| {
                                            ws.update(cx, |w, cx| {
                                                w.start_transfer_practice(window, cx)
                                            })
                                        }
                                    }),
                                },
                                cx,
                            )
                            .into_any_element(),
                        )
                    } else {
                        None
                    };

                    let cb = FlashcardsCallbacks {
                        on_select_deck: Rc::new({
                            let ws = ws_entity.clone();
                            move |deck_id, _, cx| {
                                ws.update(cx, |w, cx| {
                                    {
                                        let mut flashcards = w.flashcards.as_mut(cx);
                                        flashcards.selected_deck = deck_id.clone();
                                        flashcards.deck_auto_sync = None;
                                        flashcards.page = 1;
                                        flashcards.preview_card_id = None;
                                        flashcards.preview_answer = None;
                                    }
                                    update_local_ui_state(cx, |s| s.study.deck_id = deck_id);
                                    w.load_cards_only(cx);
                                    let deck = w.flashcards.read(cx).selected_deck_uuid();
                                    if let Some(id) = deck {
                                        w.load_deck_auto_sync(id, cx);
                                    }
                                    cx.notify();
                                })
                            }
                        }),
                        on_toggle_create_deck: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).show_create_deck ^= true;
                                    cx.notify();
                                })
                            }
                        }),
                        on_create_deck: Rc::new({
                            let ws = ws_entity.clone();
                            move |name, window, cx| {
                                let Some(facade) = StudyWorkspace::facade(cx) else {
                                    return;
                                };
                                let locale = current_locale(cx);
                                let task = TokioBridge::write(cx, move || async move {
                                    facade.create_deck(name).await
                                });
                                let ws2 = ws.clone();
                                ws2.update(cx, |_, cx| {
                                    cx.spawn_in(window, async move |this, cx| {
                                        let res = task.await;
                                        let _ = this.update_in(cx, |w, window, cx| {
                                            match res {
                                                Ok(Ok(deck)) => {
                                                    w.flashcards.as_mut(cx).show_create_deck =
                                                        false;
                                                    w.flashcards
                                                        .read(cx)
                                                        .new_deck_input
                                                        .clone()
                                                        .update(cx, |i, cx| {
                                                            i.set_value(String::new(), window, cx)
                                                        });
                                                    w.flashcards.as_mut(cx).selected_deck =
                                                        deck.id.to_string();
                                                    update_local_ui_state(cx, |s| {
                                                        s.study.deck_id = deck.id.to_string()
                                                    });
                                                    w.load_decks_and_cards(cx);
                                                }
                                                Ok(Err(err)) => {
                                                    w.flashcards.as_mut(cx).transfer_error =
                                                        Some(format_domain_error(locale, &err));
                                                }
                                                Err(err) => {
                                                    w.flashcards.as_mut(cx).transfer_error =
                                                        Some(err.to_string());
                                                }
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                });
                            }
                        }),
                        on_study_deck: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, window, cx| {
                                ws.update(cx, |w, cx| w.start_fsrs_study(id, window, cx))
                            }
                        }),
                        on_round_size: Rc::new({
                            let ws = ws_entity.clone();
                            move |n, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).round_size = n;
                                    cx.notify();
                                })
                            }
                        }),
                        on_practice_cards: Rc::new({
                            let ws = ws_entity.clone();
                            move |ids, window, cx| {
                                ws.update(cx, |w, cx| w.practice_cards(ids, window, cx))
                            }
                        }),
                        on_family: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, window, cx| {
                                ws.update(cx, |w, cx| {
                                    let mut cards = w.flashcards.as_mut(cx);
                                    cards.selected_deck = common::ALL_CARDS_DECK.into();
                                    cards.deck_auto_sync = None;
                                    cards.page = 1;
                                    cards.filters.clear();
                                    cards.filters.position_id = id;
                                    drop(cards);
                                    w.flashcards
                                        .update(cx, |fc, cx| fc.push_filters_to_inputs(window, cx));
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_start_round: Rc::new({
                            let ws = ws_entity.clone();
                            move |limit, window, cx| {
                                ws.update(cx, |w, cx| w.start_practice_round(limit, window, cx))
                            }
                        }),
                        on_resume_round: Rc::new({
                            let ws = ws_entity.clone();
                            move |rid, window, cx| {
                                ws.update(cx, |w, cx| w.resume_practice_round(rid, window, cx))
                            }
                        }),
                        on_open_manage_decks: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.open_deck_management(window, cx))
                            }
                        }),
                        on_open_duplicates: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.open_duplicates_modal(window, cx))
                            }
                        }),
                        on_open_anki_sync_overview: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.open_anki_sync_overview(window, cx))
                            }
                        }),
                        on_export: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, format, _, cx| {
                                ws.update(cx, |w, cx| w.prompt_and_export_deck(id, format, cx))
                            }
                        }),
                        on_import_deck_apkg: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, _, cx| {
                                ws.update(cx, |w, cx| w.prompt_and_import_apkg(Some(id), false, cx))
                            }
                        }),
                        on_set_reimport_policy: Rc::new({
                            let ws = ws_entity.clone();
                            move |policy, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).reimport_policy = policy;
                                    cx.notify();
                                })
                            }
                        }),
                        on_import_external_apkg: Rc::new({
                            let ws = ws_entity.clone();
                            move |progress, _, cx| {
                                ws.update(cx, |w, cx| w.prompt_and_import_apkg(None, progress, cx))
                            }
                        }),
                        on_send_to_anki: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, _, cx| ws.update(cx, |w, cx| w.send_deck_to_anki(id, cx))
                        }),
                        on_sync_with_anki: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, _, cx| ws.update(cx, |w, cx| w.sync_deck_with_anki(id, cx))
                        }),
                        on_toggle_auto_sync: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, en, _, cx| {
                                ws.update(cx, |w, cx| w.toggle_deck_auto_sync(id, en, cx))
                            }
                        }),
                        on_apply_filters: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards
                                        .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
                                    w.flashcards.as_mut(cx).page = 1;
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_toggle_advanced: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).show_advanced_filters ^= true;
                                    cx.notify();
                                })
                            }
                        }),
                        on_set_kind: Rc::new({
                            let ws = ws_entity.clone();
                            move |kind, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).filters.kind = kind;
                                    w.flashcards.as_mut(cx).page = 1;
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_set_status: Rc::new({
                            let ws = ws_entity.clone();
                            move |st, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).filters.status = st;
                                    w.flashcards.as_mut(cx).page = 1;
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_set_game_plan: Rc::new({
                            let ws = ws_entity.clone();
                            move |gp, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).filters.game_plan = gp;
                                    w.flashcards.as_mut(cx).page = 1;
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_remove_chip: Rc::new({
                            let ws = ws_entity.clone();
                            move |chip_id, window, cx| {
                                ws.update(cx, |w, cx| {
                                    match chip_id.as_str() {
                                        "q" => w.flashcards.as_mut(cx).filters.q.clear(),
                                        "player" => w.flashcards.as_mut(cx).filters.player.clear(),
                                        "kind" => w.flashcards.as_mut(cx).filters.kind = None,
                                        "status" => w.flashcards.as_mut(cx).filters.status = None,
                                        "game_plan" => {
                                            w.flashcards.as_mut(cx).filters.game_plan = None
                                        }
                                        "tag" => w.flashcards.as_mut(cx).filters.tag.clear(),
                                        "topics" => w.flashcards.as_mut(cx).filters.topics.clear(),
                                        "comment" => {
                                            w.flashcards.as_mut(cx).filters.comment.clear()
                                        }
                                        "position_id" => {
                                            w.flashcards.as_mut(cx).filters.position_id.clear()
                                        }
                                        _ => {}
                                    }
                                    w.flashcards.update(cx, |state, cx| {
                                        state.push_filters_to_inputs(window, cx)
                                    });
                                    w.flashcards.as_mut(cx).page = 1;
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_clear_filters: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).filters.clear();
                                    w.flashcards.update(cx, |state, cx| {
                                        state.push_filters_to_inputs(window, cx)
                                    });
                                    w.flashcards.as_mut(cx).page = 1;
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_save_topic: Rc::new({
                            let ws = ws_entity.clone();
                            move |name, window, cx| {
                                let Some(facade) = StudyWorkspace::facade(cx) else {
                                    return;
                                };
                                let query = ws.update(cx, |w, cx| {
                                    w.flashcards
                                        .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
                                    let sel = w.flashcards.read(cx).selected_deck.clone();
                                    let mut q =
                                        w.flashcards.read(cx).filters.to_query(&sel, 1, None);
                                    q.page = None;
                                    q
                                });
                                let locale = current_locale(cx);
                                let task = TokioBridge::write(cx, move || async move {
                                    facade
                                        .save_card_topic(SaveCardTopic {
                                            name,
                                            filter: query,
                                        })
                                        .await
                                });
                                let ws2 = ws.clone();
                                ws2.update(cx, |_, cx| {
                                    cx.spawn_in(window, async move |this, cx| {
                                        let res = task.await;
                                        let _ = this.update_in(cx, |w, window, cx| {
                                            match res {
                                                Ok(Ok(topic)) => {
                                                    w.flashcards
                                                        .as_mut(cx)
                                                        .saved_topics
                                                        .push(topic);
                                                    w.flashcards
                                                        .read(cx)
                                                        .topic_name_input
                                                        .clone()
                                                        .update(cx, |i, cx| {
                                                            i.set_value(String::new(), window, cx)
                                                        });
                                                }
                                                Ok(Err(err)) => {
                                                    w.flashcards.as_mut(cx).transfer_error =
                                                        Some(format_domain_error(locale, &err));
                                                }
                                                Err(err) => {
                                                    w.flashcards.as_mut(cx).transfer_error =
                                                        Some(err.to_string());
                                                }
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                });
                            }
                        }),
                        on_apply_topic: Rc::new({
                            let ws = ws_entity.clone();
                            move |query, window, cx| {
                                ws.update(cx, |w, cx| {
                                    let restored_deck = if query.without_deck == Some(true) {
                                        WITHOUT_DECK_ID.to_string()
                                    } else if let Some(deck_id) = query.deck_id {
                                        deck_id.to_string()
                                    } else {
                                        ALL_CARDS_DECK.to_string()
                                    };
                                    {
                                        let mut fc = w.flashcards.as_mut(cx);
                                        fc.selected_deck = restored_deck.clone();
                                        fc.deck_auto_sync = None;
                                        fc.filters =
                                            flashcards::CardFilterState::from_topic_filter(&query);
                                        fc.page = 1;
                                        fc.preview_card_id = None;
                                        fc.preview_answer = None;
                                    }
                                    update_local_ui_state(cx, |s| s.study.deck_id = restored_deck);
                                    w.flashcards.update(cx, |state, cx| {
                                        state.push_filters_to_inputs(window, cx)
                                    });
                                    w.load_decks_and_cards(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_delete_topic: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, window, cx| {
                                ws.update(cx, |w, cx| w.confirm_delete_topic(id, window, cx))
                            }
                        }),
                        on_select_page: Rc::new({
                            let ws = ws_entity.clone();
                            move |pg, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).page = pg;
                                    w.load_card_page(true, cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_page_size: Rc::new({
                            let ws = ws_entity.clone();
                            move |size, _, cx| {
                                ws.update(cx, |w, cx| {
                                    {
                                        let mut cards = w.flashcards.as_mut(cx);
                                        cards.page_size = size;
                                        cards.page = 1;
                                    }
                                    crate::ui::pagination::save_page_size(
                                        "study-card-browser-table",
                                        size,
                                        cx,
                                    );
                                    w.load_cards_only(cx);
                                    cx.notify();
                                })
                            }
                        }),
                        on_toggle_card_select: Rc::new({
                            let ws = ws_entity.clone();
                            move |meta, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).selection.toggle(meta);
                                    cx.notify();
                                })
                            }
                        }),
                        on_select_all_page: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    let mut cards = w.flashcards.as_mut(cx);
                                    let FlashcardsState {
                                        selection,
                                        card_page,
                                        ..
                                    } = &mut *cards;
                                    if let Some(page) = card_page {
                                        let batch =
                                            page.items.iter().map(|i| common::SelectedCardMeta {
                                                id: i.card.id,
                                                version: i.card.version,
                                                tags_version: i.browse.tags_version,
                                                deck_ids: i
                                                    .browse
                                                    .decks
                                                    .iter()
                                                    .map(|d| d.id)
                                                    .collect(),
                                            });
                                        selection.select_batch(batch);
                                    }
                                })
                            }
                        }),
                        on_clear_selection: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).selection.clear();
                                    cx.notify();
                                })
                            }
                        }),
                        on_preview_card: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, window, cx| {
                                ws.update(cx, |w, cx| {
                                    w.focus_handle.focus(window, cx);
                                    {
                                        let mut flashcards = w.flashcards.as_mut(cx);
                                        flashcards.preview_card_id = Some(id);
                                        flashcards.preview_answer = None;
                                    }
                                    w.flashcards.update(cx, |state, cx| {
                                        state.sync_preview_visuals(
                                            w.visible && w.active_tab == StudyTab::Flashcards,
                                            cx,
                                        )
                                    });
                                    cx.notify();
                                })
                            }
                        }),
                        on_reveal_preview: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, _, cx| {
                                if ws.read(cx).flashcards.read(cx).preview_answer.is_some() {
                                    ws.update(cx, |w, cx| {
                                        w.flashcards.update(cx, |cards, cx| {
                                            cards.preview_answer = None;
                                            cards.sync_preview_visuals(true, cx);
                                        });
                                        cx.notify();
                                    });
                                    return;
                                }
                                let Some(facade) = StudyWorkspace::facade(cx) else {
                                    return;
                                };
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).preview_answer_loading = true;
                                    cx.notify();
                                });
                                let read = TokioBridge::read(cx, move || async move {
                                    facade.preview_card(id).await
                                });
                                let ws2 = ws.clone();
                                cx.spawn(async move |cx| {
                                    let res = read.await;
                                    cx.update(|cx| {
                                        ws2.update(cx, |w, cx| {
                                            w.flashcards.as_mut(cx).preview_answer_loading = false;
                                            if let Ok(Ok(ans)) = res
                                                && w.flashcards.read(cx).preview_card_id == Some(id)
                                            {
                                                w.flashcards.as_mut(cx).preview_answer = Some(ans);
                                                w.flashcards.update(cx, |state, cx| {
                                                    state.sync_preview_visuals(
                                                        w.visible
                                                            && w.active_tab == StudyTab::Flashcards,
                                                        cx,
                                                    )
                                                });
                                            }
                                            cx.notify();
                                        });
                                    });
                                })
                                .detach();
                            }
                        }),
                        on_open_in_analysis: StudyWorkspace::analysis_link_callback(
                            ws_entity.downgrade(),
                        ),
                        on_open_pips_modal: Rc::new({
                            let ws = ws_entity.clone();
                            move |card, window, cx| {
                                ws.update(cx, |w, cx| w.open_pips_modal(card, window, cx))
                            }
                        }),
                        on_open_score_variants: Rc::new({
                            let ws = ws_entity.clone();
                            move |id, window, cx| {
                                ws.update(cx, |w, cx| w.open_score_variants(id, window, cx))
                            }
                        }),
                        on_open_timed_preview: Rc::new({
                            let ws = ws_entity.clone();
                            move |window, cx| {
                                ws.update(cx, |w, cx| w.open_timed_preview(window, cx))
                            }
                        }),
                        on_open_batch_action: Rc::new({
                            let ws = ws_entity.clone();
                            move |action, window, cx| {
                                ws.update(cx, |w, cx| w.open_batch_card_dialog(action, window, cx))
                            }
                        }),
                        on_apply_tags: Rc::new({
                            let ws = ws_entity.clone();
                            move |add_flag, tag, window, cx| {
                                let Some(facade) = StudyWorkspace::facade(cx) else {
                                    return;
                                };
                                let cards: Vec<TagCard> = ws
                                    .read(cx)
                                    .flashcards
                                    .read(cx)
                                    .selection
                                    .metas()
                                    .into_iter()
                                    .map(|m| TagCard {
                                        id: m.id,
                                        tags_version: m.tags_version,
                                    })
                                    .collect();
                                if cards.is_empty() {
                                    return;
                                }
                                let req = EditCardTags {
                                    cards,
                                    add: if add_flag {
                                        vec![tag.clone()]
                                    } else {
                                        Vec::new()
                                    },
                                    remove: if !add_flag { vec![tag] } else { Vec::new() },
                                };
                                let locale = current_locale(cx);
                                let task = TokioBridge::write(cx, move || async move {
                                    facade.update_card_tags(req).await
                                });
                                let ws2 = ws.clone();
                                ws2.update(cx, |_, cx| {
                                    cx.spawn_in(window, async move |this, cx| {
                                        let res = task.await;
                                        let _ = this.update_in(cx, |w, window, cx| {
                                            match res {
                                                Ok(Ok(_)) => {
                                                    w.flashcards
                                                        .read(cx)
                                                        .edit_tag_input
                                                        .clone()
                                                        .update(cx, |i, cx| {
                                                            i.set_value(String::new(), window, cx)
                                                        });
                                                    w.load_cards_only(cx);
                                                }
                                                Ok(Err(err)) => {
                                                    w.flashcards.as_mut(cx).transfer_error =
                                                        Some(format_domain_error(locale, &err));
                                                }
                                                Err(err) => {
                                                    w.flashcards.as_mut(cx).transfer_error =
                                                        Some(err.to_string());
                                                }
                                            }
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                });
                            }
                        }),
                        on_adjust_preview_width: Rc::new({
                            let ws = ws_entity.clone();
                            move |delta, _, cx| {
                                ws.update(cx, |w, cx| w.adjust_preview_width(delta, cx))
                            }
                        }),
                        on_start_preview_drag: Rc::new({
                            let ws = ws_entity.clone();
                            move |start_x, _, cx| {
                                ws.update(cx, |w, cx| {
                                    w.dragging_preview_splitter = true;
                                    w.preview_drag_start_x = start_x;
                                    w.preview_drag_start_width = clamp_preview_width_for_viewport(
                                        w.flashcards.read(cx).preview_width,
                                        w.last_viewport_width,
                                    );
                                    cx.notify();
                                })
                            }
                        }),
                        on_reset_preview_width: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.set_preview_width(DEFAULT_CARD_PREVIEW_WIDTH, cx)
                                })
                            }
                        }),
                        on_toggle_tools: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| {
                                ws.update(cx, |w, cx| {
                                    w.flashcards.as_mut(cx).show_tools_drawer ^= true;
                                    cx.notify();
                                })
                            }
                        }),
                        on_retry_decks: Rc::new({
                            let ws = ws_entity.clone();
                            move |_, cx| ws.update(cx, |w, cx| w.load_decks_and_cards(cx))
                        }),
                    };
                    render_flashcards_browser(
                        self.flashcards.read(cx),
                        *recommended,
                        *round,
                        transfer_el,
                        viewport_width,
                        *dragging_preview_splitter,
                        palette,
                        cb,
                        cx,
                    )
                    .into_any_element()
                }
            }
            TabInputs::Reports {
                find_current,
                find_query,
            } => {
                let cb = ReportsCallbacks {
                    on_refresh: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_reports(false, cx))
                    }),
                    on_load_more: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_reports(true, cx))
                    }),
                    on_set_filter: Rc::new({
                        let ws = ws_entity.clone();
                        move |filter, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.as_mut(cx).archive_filter = filter;
                                cx.notify();
                            })
                        }
                    }),
                    on_open_report: Rc::new({
                        let ws = ws_entity.clone();
                        move |id, _, cx| ws.update(cx, |w, cx| w.open_report_by_id(id, cx))
                    }),
                    on_close_report: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.as_mut(cx).close_open_report();
                                cx.notify();
                            })
                        }
                    }),
                    on_select_detail_tab: Rc::new({
                        let ws = ws_entity.clone();
                        move |tab, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.as_mut(cx).detail_tab = tab;
                                if tab == ReportDetailTab::Decisions {
                                    w.ensure_report_history_positions(cx);
                                }
                                cx.notify();
                            })
                        }
                    }),
                    on_start_assessment: Rc::new({
                        let ws = ws_entity.clone();
                        move |id, _, cx| {
                            ws.update(cx, |w, cx| w.start_assessment_for_open_report(id, cx))
                        }
                    }),
                    on_select_assessment: Rc::new({
                        let ws = ws_entity.clone();
                        move |id, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.as_mut(cx).select_assessment(id);
                                w.report_find_current = 0;
                                cx.notify();
                            })
                        }
                    }),
                    on_retry_assessment: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_assessment_for_open_report(cx))
                    }),
                    on_select_ref: Rc::new({
                        let ws = ws_entity.clone();
                        move |ref_str, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.update(cx, |state, cx| {
                                    state.select_evidence_ref(&ref_str, cx)
                                });
                                w.ensure_report_history_positions(cx);
                                cx.notify();
                            })
                        }
                    }),
                    on_clear_ref: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.as_mut(cx).selected_ref_key = None;
                                cx.notify();
                            })
                        }
                    }),
                    on_preview_mode: Rc::new({
                        let ws = ws_entity.clone();
                        move |mode, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.reports.as_mut(cx).preview_mode = mode;
                                w.reports
                                    .update(cx, |state, cx| state.sync_preview_board(cx));
                                cx.notify();
                            })
                        }
                    }),
                    on_toggle_attempts: Rc::new({
                        let ws = ws_entity.clone();
                        move |key, _, cx| {
                            ws.update(cx, |w, cx| {
                                if w.reports.read(cx).expanded_attempt_key.as_deref()
                                    == Some(key.as_str())
                                {
                                    w.reports.as_mut(cx).expanded_attempt_key = None;
                                } else {
                                    w.reports.as_mut(cx).expanded_attempt_key = Some(key);
                                }
                                cx.notify();
                            })
                        }
                    }),
                    on_open_in_analysis: Rc::new({
                        let ws = ws_entity.clone();
                        move |match_id, game_no, decision_no, _, cx| {
                            ws.update(cx, |_, cx| {
                                cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                    match_id,
                                    game_no,
                                    position_id: None,
                                    decision_no,
                                });
                            })
                        }
                    }),
                };
                let mut text = reports::ReportText {
                    query: self
                        .report_find_query
                        .as_ref()
                        .filter(|_| find_query.is_some()),
                    current: *find_current,
                    count: 0,
                    palette,
                };
                let report =
                    render_study_reports(self.reports.read(cx), palette, cb, &mut text, cx)
                        .into_any_element();
                if self.report_find_count.replace(text.count) != text.count {
                    let _ = self.owner.update(cx, |_, cx| cx.notify());
                }
                if *find_current >= text.count && *find_current != 0 {
                    let _ = self.owner.update(cx, |ws, cx| {
                        ws.report_find_current = 0;
                        cx.notify();
                    });
                }
                report
            }
            TabInputs::Mistakes {
                player,
                independent_only,
                viewport_width_px,
            } => {
                let cb = MistakesCallbacks {
                    on_select_database: Rc::new({
                        let ws = ws_entity.clone();
                        move |db, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.set_mistake_database(db, cx);
                            })
                        }
                    }),
                    on_select_game_plan: Rc::new({
                        let ws = ws_entity.clone();
                        move |gp, _, cx| ws.update(cx, |w, cx| w.set_mistake_game_plan(gp, cx))
                    }),
                    on_select_theme: Rc::new({
                        let ws = ws_entity.clone();
                        move |theme, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.mistakes.as_mut(cx).theme = theme;
                                w.load_mistakes(cx);
                                w.reload_mistake_inspector_if_open(cx);
                                cx.notify();
                            })
                        }
                    }),
                    on_select_score_situation: Rc::new({
                        let ws = ws_entity.clone();
                        move |sit, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.mistakes.as_mut(cx).score_situation = sit;
                                w.load_mistakes(cx);
                                w.reload_mistake_inspector_if_open(cx);
                                cx.notify();
                            })
                        }
                    }),
                    on_reset_min_loss: Rc::new({
                        let ws = ws_entity.clone();
                        move |window, cx| {
                            ws.update(cx, |w, cx| w.reset_mistake_min_loss(window, cx))
                        }
                    }),
                    on_set_rank_mode: Rc::new({
                        let ws = ws_entity.clone();
                        move |mode, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.mistakes.as_mut(cx).rank_mode = mode;
                                cx.notify();
                            })
                        }
                    }),
                    on_set_independent: Rc::new({
                        let ws = ws_entity.clone();
                        move |checked, _, cx| {
                            ws.update(cx, |w, cx| w.set_independent_only(checked, cx))
                        }
                    }),
                    on_refresh: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_mistakes(cx))
                    }),
                    on_select_group: Rc::new({
                        let ws = ws_entity.clone();
                        move |gp, mk, _, cx| {
                            ws.update(cx, |w, cx| w.select_mistake_group(gp, mk, cx))
                        }
                    }),
                    on_clear_selected_group: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| {
                            ws.update(cx, |w, cx| {
                                {
                                    let mut m = w.mistakes.as_mut(cx);
                                    m.selected_group = None;
                                    m.inspector_hits.clear();
                                    m.inspector_error = None;
                                }
                                cx.notify();
                            })
                        }
                    }),
                    on_practice_group: Rc::new({
                        let ws = ws_entity.clone();
                        move |gp, mk, window, cx| {
                            ws.update(cx, |w, cx| {
                                let scope = w.current_mistakes_practice_scope(cx);
                                w.launch_mistake_practice_scoped(gp, mk, scope, window, cx);
                            });
                        }
                    }),
                    on_explore_group: Rc::new({
                        let ws = ws_entity.clone();
                        move |gp, mk, _, cx| {
                            ws.update(cx, |w, cx| w.explore_mistake_group_in_positions(gp, mk, cx))
                        }
                    }),
                    on_add_group_to_deck: Rc::new({
                        let ws = ws_entity.clone();
                        move |gp, mk, window, cx| {
                            ws.update(cx, |w, cx| w.add_mistake_group_to_deck(gp, mk, window, cx))
                        }
                    }),
                    on_select_inspector_hit: Rc::new({
                        let ws = ws_entity.clone();
                        move |idx, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.mistakes.as_mut(cx).inspector_hit_index = idx;
                                w.mistakes
                                    .update(cx, |state, cx| state.sync_inspector_board(cx));
                                cx.notify();
                            })
                        }
                    }),
                    on_toggle_inspector_arrow: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| {
                            ws.update(cx, |w, cx| {
                                w.mistakes.as_mut(cx).inspector_show_best ^= true;
                                w.mistakes
                                    .update(cx, |state, cx| state.sync_inspector_board(cx));
                                cx.notify();
                            })
                        }
                    }),
                    on_add_references_to_deck: Rc::new({
                        let ws = ws_entity.clone();
                        move |refs, window, cx| {
                            ws.update(cx, |w, cx| {
                                w.open_add_decisions_to_deck_modal(refs, window, cx)
                            })
                        }
                    }),
                    on_open_in_analysis: StudyWorkspace::analysis_link_callback(
                        ws_entity.downgrade(),
                    ),
                    on_toggle_unanalyzed: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| {
                            ws.update(cx, |w, cx| {
                                w.mistakes.as_mut(cx).unanalyzed_open ^= true;
                                if w.mistakes.read(cx).unanalyzed_open {
                                    w.load_unanalyzed_matches(cx);
                                }
                                cx.notify();
                            })
                        }
                    }),
                    on_open_match: Rc::new({
                        let ws = ws_entity.clone();
                        move |match_id, _, cx| {
                            ws.update(cx, |_, cx| {
                                cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                    match_id,
                                    game_no: None,
                                    position_id: None,
                                    decision_no: None,
                                });
                            })
                        }
                    }),
                    on_open_player: Rc::new({
                        let ws = ws_entity.clone();
                        move |name, _, cx| {
                            ws.update(cx, |_, cx| {
                                crate::events::open_player_by_name(name, None, true, cx);
                            })
                        }
                    }),
                    on_analyze_matches: Rc::new({
                        let ws = ws_entity.clone();
                        move |match_ids, _, cx| {
                            ws.update(cx, |_, cx| {
                                cx.emit(WorkspaceEvent::StartBulkAnalysis { match_ids });
                            })
                        }
                    }),
                };
                let player = self
                    .mistakes_player_picker
                    .read(cx)
                    .available_player(player);
                let picker = self.mistakes_player_picker.update(cx, |picker, cx| {
                    picker.render("mistakes-player", player, locale, palette, window, cx)
                });
                let databases = self.mistakes.read(cx).databases.clone();
                let database = database_scope_picker(
                    "mistakes-database",
                    &databases,
                    self.mistakes.read(cx).database_id,
                    |view, database, cx| {
                        let _ = view
                            .owner
                            .update(cx, |ws, cx| ws.set_mistake_database(database, cx));
                    },
                    window,
                    cx,
                );
                render_recurring_mistakes(
                    self.mistakes.read(cx),
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(12.))
                        .child(picker)
                        .child(database),
                    player,
                    *independent_only,
                    *viewport_width_px as f32,
                    palette,
                    cb,
                    cx,
                )
                .into_any_element()
            }
            TabInputs::History => {
                let cb = HistoryCallbacks {
                    on_refresh: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_history(cx))
                    }),
                    on_load_more_similar: Rc::new({
                        let ws = ws_entity.clone();
                        move |_, cx| ws.update(cx, |w, cx| w.load_more_similar_history(cx))
                    }),
                    on_select: Rc::new({
                        let ws = ws_entity.clone();
                        move |sel: Option<SelectedHistoryEntry>, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.history.as_mut(cx).selected = sel;
                                cx.notify();
                            })
                        }
                    }),
                    on_set_chart_mode: Rc::new({
                        let ws = ws_entity.clone();
                        move |mode, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.history.as_mut(cx).chart_mode = mode;
                                cx.notify();
                            })
                        }
                    }),
                    on_set_player_filter: Rc::new({
                        let ws = ws_entity.clone();
                        move |player, _, cx| {
                            ws.update(cx, |w, cx| {
                                {
                                    let mut h = w.history.as_mut(cx);
                                    h.mistake_player_filter = player;
                                    h.mistake_group_filter = None;
                                }
                                cx.notify();
                            })
                        }
                    }),
                    on_set_group_filter: Rc::new({
                        let ws = ws_entity.clone();
                        move |group, _, cx| {
                            ws.update(cx, |w, cx| {
                                w.history.as_mut(cx).mistake_group_filter = group;
                                cx.notify();
                            })
                        }
                    }),
                    on_practice_again: Rc::new({
                        let ws = ws_entity.clone();
                        move |player, gp, mk, window, cx| {
                            ws.update(cx, |w, cx| {
                                w.launch_mistake_practice_scoped(
                                    gp,
                                    mk,
                                    MistakePracticeScope::overview_default(&player),
                                    window,
                                    cx,
                                );
                            })
                        }
                    }),
                };
                render_practice_history(self.history.read(cx), palette, cb, cx).into_any_element()
            }
        }
    }
}
