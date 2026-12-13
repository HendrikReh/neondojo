//! Mistake filters, analysis coverage and practice sessions.

use super::*;

impl StudyWorkspace {
    pub(super) fn set_mistake_database(&mut self, db: Option<Uuid>, cx: &mut Context<Self>) {
        self.mistakes.as_mut(cx).database_id = db;
        self.load_mistakes(cx);
        cx.notify();
    }

    pub(super) fn load_mistakes(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut mistakes = self.mistakes.as_mut(cx);
            mistakes.loading = true;
            mistakes.data = None;
            mistakes.error = None;
        }
        let query = self.mistakes.read(cx).build_query(
            &self.selected_player,
            self.independent_only,
            (!self.configured_player.is_empty()).then(|| self.configured_player.clone()),
            cx,
        );
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            facade.list_recurring_mistakes(query).await
        });
        self.mistakes_read = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                ws.mistakes.as_mut(cx).loading = false;
                match res {
                    Ok(mut data) => {
                        ws.mistakes_player_picker
                            .as_mut(cx)
                            .set_players(std::mem::take(&mut data.players));
                        ws.mistakes.as_mut(cx).data = Some(data);
                    }
                    Err(err) => ws.mistakes.as_mut(cx).error = Some(err),
                }
                cx.notify();
            });
        }));
        if self.mistakes.read(cx).unanalyzed_open {
            self.load_unanalyzed_matches(cx);
        }
    }

    pub(super) fn load_unanalyzed_matches(&mut self, cx: &mut Context<Self>) {
        self.unanalyzed_read = None;
        self.mistakes.as_mut(cx).unanalyzed.clear();
        self.mistakes.as_mut(cx).unanalyzed_loading = false;
        self.mistakes.as_mut(cx).unanalyzed_error = None;
        if self.selected_player.trim().is_empty() {
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let player = self.selected_player.clone();
        let db = self.mistakes.read(cx).database_id;
        let indep = self.independent_only;
        self.mistakes.as_mut(cx).unanalyzed_loading = true;
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            facade
                .list_unanalyzed_matches(&player, db, indep, Some(100))
                .await
        });
        self.unanalyzed_read = Some(cx.spawn(async move |this, cx| {
            let result = match read.await {
                Ok(Ok(items)) => Ok(items),
                Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                Err(err) => Err(err.to_string()),
            };
            let _ = this.update(cx, |ws, cx| {
                ws.mistakes
                    .update(cx, |state, _| state.finish_unanalyzed(result));
                cx.notify();
            });
        }));
    }

    pub(super) fn launch_mistake_practice(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MistakePracticeModalState> {
        let locale = current_locale(cx);
        let title = format!(
            "{} · {}",
            game_plan_label(locale, game_plan),
            mistake_kind_label(locale, mistake_kind)
        );
        let board_view = cx.new(|cx| themed_board("study-mistake-practice-board", cx));
        let initial_board_width = self.study_board_width;
        let modal_state = cx.new(|cx| MistakePracticeModalState {
            title,
            items: Vec::new(),
            index: 0,
            loading: true,
            busy: false,
            error: None,
            checker: None,
            selected_cube_offer: None,
            selected_cube_response: None,
            attempt: None,
            revealed: None,
            board_view: board_view.clone(),
            board_width: initial_board_width,
            splitter_focus: cx.focus_handle(),
            dragging_splitter: false,
            drag_start_x: 0.0,
            drag_start_width: initial_board_width,
        });
        self.mistake_practice_modal = Some(modal_state.downgrade());

        // Subscribe board clicks directly to modal_state
        let ms_board = modal_state.clone();
        let sub = cx.subscribe(&board_view, move |_, _, event: &BoardEvent, cx| {
            ms_board.update(cx, |s, cx| {
                if s.attempt.is_some() || s.revealed.is_some() {
                    return;
                }
                let Some(ctrl) = s.checker.as_mut() else {
                    return;
                };
                match event {
                    BoardEvent::PointClicked(pt) => {
                        if ctrl.handle_point_click(*pt) {
                            s.sync_board(cx);
                            cx.notify();
                        }
                    }
                    BoardEvent::DiceClicked => {
                        if ctrl.swap_dice() {
                            s.sync_board(cx);
                            cx.notify();
                        }
                    }
                    BoardEvent::SourceHovered(src) => {
                        if ctrl.set_hover(*src) {
                            s.sync_board(cx);
                        }
                    }
                    BoardEvent::CubeClicked => {}
                    BoardEvent::RightClicked => {
                        if ctrl.undo_step() {
                            s.sync_board(cx);
                            cx.notify();
                        }
                    }
                }
            });
        });
        self.mistake_practice_board_sub = Some(sub);

        if let Some(facade) = Self::facade(cx) {
            let req = MistakePracticeRequest {
                player: self.selected_player.clone(),
                database_id: self.mistakes.read(cx).database_id,
                game_plan,
                min_loss: self.mistakes.read(cx).parsed_min_loss(cx).or(Some(0.08)),
                mistake_kind,
                independent_only: self.independent_only,
            };
            let facade_turns = facade.clone();
            let ms_load = modal_state.clone();
            let task = TokioBridge::write(cx, move || async move {
                facade.practice_recurring_mistake(req).await
            });
            cx.spawn(async move |_, cx| {
                let res = task.await;
                cx.update(|cx| {
                    ms_load.update(cx, |s, cx| {
                        s.loading = false;
                        match res {
                            Ok(Ok(practice)) => {
                                s.items = practice.items;
                                s.index = 0;
                                s.load_current_question(Some(&facade_turns), cx);
                            }
                            Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                            Err(_) => {}
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        } else {
            modal_state.update(cx, |s, _| s.loading = false);
        }

        let on_check = Rc::new(
            move |st: Entity<MistakePracticeModalState>, _: &mut Window, cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let (reference, answer) = {
                    let s = st.read(cx);
                    let Some(q) = s.current() else {
                        return;
                    };
                    let Some(ans) = s.build_pending_answer() else {
                        return;
                    };
                    (q.reference.clone(), ans)
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade
                        .attempt_recurring_mistake(MistakeAttemptRequest { reference, answer })
                        .await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(att)) => {
                                    s.attempt = Some(att);
                                    s.sync_board(cx);
                                }
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        let on_reveal = Rc::new(
            move |st: Entity<MistakePracticeModalState>, _: &mut Window, cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let Some(reference) = st.read(cx).current().map(|q| q.reference.clone()) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade.reveal_recurring_mistake(&reference).await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(ans)) => {
                                    s.revealed = Some(ans);
                                    s.sync_board(cx);
                                }
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        let on_next = Rc::new(
            move |st: Entity<MistakePracticeModalState>, _: &mut Window, cx: &mut App| {
                let facade = Self::facade(cx);
                st.update(cx, |s, cx| {
                    s.index += 1;
                    s.load_current_question(facade.as_ref(), cx);
                    cx.notify();
                });
            },
        );

        let ws_width = cx.entity().downgrade();
        let on_board_width_commit: crate::workspaces::study::common::UiCallback<u32> =
            Rc::new(move |width: u32, _: &mut Window, cx: &mut App| {
                let next = clamp_study_board_width(width);
                if ws_width
                    .update(cx, |ws, cx| {
                        ws.study_board_width = next;
                        update_local_ui_state(cx, |s| s.study_board_width = Some(next));
                        cx.notify();
                    })
                    .is_err()
                {
                    update_local_ui_state(cx, |s| s.study_board_width = Some(next));
                }
            });

        let ws_close = cx.entity().downgrade();
        let on_close = Some(Rc::new(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = ws_close.update(cx, |ws, _| {
                    ws.mistake_practice_modal = None;
                    ws.mistake_practice_board_sub = None;
                });
            },
        )
            as Rc<dyn Fn(&gpui_kit::ClickEvent, &mut Window, &mut App)>);

        open_mistake_practice_modal(
            modal_state.clone(),
            MistakePracticeCallbacks {
                on_check,
                on_reveal,
                on_next,
                on_board_width_commit,
                on_close,
            },
            window,
            cx,
        );
        modal_state
    }
}
