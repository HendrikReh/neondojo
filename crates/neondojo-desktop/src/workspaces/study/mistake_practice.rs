//! Mistake filters, analysis coverage and practice sessions.

use super::*;

impl StudyWorkspace {
    pub(super) fn set_mistake_database(&mut self, db: Option<Uuid>, cx: &mut Context<Self>) {
        self.mistakes.as_mut(cx).database_id = db;
        update_local_ui_state(cx, |s| {
            s.study.mistakes_database_id = db.map(|id| id.to_string());
        });
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn set_mistake_game_plan(&mut self, gp: Option<GamePlan>, cx: &mut Context<Self>) {
        self.mistakes.as_mut(cx).game_plan = gp;
        update_local_ui_state(cx, |s| {
            s.study.mistakes_game_plan = gp.map(|p| game_plan_slug(p).to_string());
        });
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn on_mistake_min_loss_changed(
        &mut self,
        canonical: String,
        cx: &mut Context<Self>,
    ) {
        self.mistakes.as_mut(cx).min_loss_canonical = canonical.clone();
        update_local_ui_state(cx, |s| {
            s.study.mistakes_min_loss = (!canonical.trim().is_empty()).then_some(canonical);
        });
        self.min_loss_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.load_mistakes(cx);
                ws.reload_mistake_inspector_if_open(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn reset_mistake_min_loss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.min_loss_debounce_task = None;
        let inp = self.mistakes.read(cx).min_loss_input.clone();
        inp.update(cx, |d, cx| d.set_canonical_value("0.08", window, cx));
        self.mistakes.as_mut(cx).min_loss_canonical = "0.08".to_string();
        update_local_ui_state(cx, |s| s.study.mistakes_min_loss = None);
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn load_mistakes(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut mistakes = self.mistakes.as_mut(cx);
            mistakes.loading = true;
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
            let _ = this.update(cx, |ws, cx| ws.apply_mistakes(res, cx));
        }));
        if self.mistakes.read(cx).unanalyzed_open {
            self.load_unanalyzed_matches(cx);
        }
    }

    pub(super) fn apply_mistakes(
        &mut self,
        result: Result<neondojo::recurring_mistakes::Mistakes, String>,
        cx: &mut Context<Self>,
    ) {
        self.mistakes.as_mut(cx).loading = false;
        match result {
            Ok(mut data) => {
                let players = std::mem::take(&mut data.players);
                let adopted = self.adopt_default_player(data.resolved_player.as_deref(), &players);
                self.mistakes_player_picker.as_mut(cx).set_players(players);
                if adopted {
                    self.load_mistakes(cx);
                    self.reload_mistake_inspector_if_open(cx);
                } else {
                    self.mistakes.as_mut(cx).data = Some(data);
                }
            }
            Err(err) => self.mistakes.as_mut(cx).error = Some(err),
        }
        cx.notify();
    }

    pub(super) fn select_mistake_group(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        cx: &mut Context<Self>,
    ) {
        self.mistakes.as_mut(cx).selected_group = Some((game_plan, mistake_kind));
        self.mistakes.as_mut(cx).inspector_hit_index = 0;
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn analysis_link_callback(
        ws: gpui_kit::WeakEntity<Self>,
    ) -> common::UiCallback<common::AnalysisLink> {
        Rc::new(move |link, _, cx| {
            let _ = ws.update(cx, |_, cx| cx.emit(link.event()));
        })
    }

    pub(super) fn mistake_group_query(
        &self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        cx: &App,
    ) -> DecisionSearchQuery {
        let m = self.mistakes.read(cx);
        DecisionSearchQuery {
            player: Some(self.selected_player.trim().to_string()),
            database_id: m.database_id,
            mistake_kind: Some(mistake_kind),
            game_plan: Some(game_plan),
            min_loss: m.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            direction: Some(LossDirection::Desc),
            page: Some(1),
            limit: Some(20),
            independent_only: Some(self.independent_only),
            theme: m.theme,
            score_situation: m.score_situation,
            ..Default::default()
        }
    }

    pub(super) fn reload_mistake_inspector_if_open(&mut self, cx: &mut Context<Self>) {
        let Some((game_plan, mistake_kind)) = self.mistakes.read(cx).selected_group else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if self.selected_player.trim().is_empty() {
            return;
        }
        self.inspector_load_gen = self.inspector_load_gen.wrapping_add(1);
        let load_gen = self.inspector_load_gen;
        let query = self.mistake_group_query(game_plan, mistake_kind, cx);
        {
            let mut m = self.mistakes.as_mut(cx);
            m.inspector_hits.clear();
            m.inspector_loading = true;
            m.inspector_error = None;
        }
        let locale = current_locale(cx);
        let read = TokioBridge::read(
            cx,
            move || async move { facade.search_decisions(query).await },
        );
        self.inspector_load_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.inspector_load_gen != load_gen {
                    return;
                }
                ws.mistakes.as_mut(cx).inspector_loading = false;
                match res {
                    Ok(page) => {
                        let hits: Vec<InspectorHit> = page
                            .items
                            .iter()
                            .filter_map(InspectorHit::from_json)
                            .collect();
                        {
                            let mut m = ws.mistakes.as_mut(cx);
                            m.inspector_hits = hits;
                            if m.inspector_hit_index >= m.inspector_hits.len() {
                                m.inspector_hit_index = 0;
                            }
                        }
                        ws.mistakes
                            .update(cx, |state, cx| state.sync_inspector_board(cx));
                    }
                    Err(err) => {
                        ws.mistakes.as_mut(cx).inspector_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn explore_mistake_group_in_positions(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        cx: &mut Context<Self>,
    ) {
        let m = self.mistakes.read(cx);
        let preset = DecisionSearchPreset {
            player_name: (!self.selected_player.trim().is_empty())
                .then(|| self.selected_player.trim().to_string()),
            database_id: m.database_id,
            kind: None,
            mistake_kind: Some(mistake_kind),
            game_plan: Some(game_plan),
            checker_theme: m.theme,
            coach_note: None,
            cube_error: (mistake_kind != MistakeKind::Checker).then_some(mistake_kind),
            independent_only: Some(self.independent_only),
            period: None,
            min_loss: m.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            score_situation: m.score_situation,
            ..Default::default()
        };
        cx.emit(WorkspaceEvent::SearchDecisions(preset));
    }

    pub(super) fn add_mistake_group_to_deck(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Reuse already-loaded inspector hits if this group is active; otherwise fetch top 20.
        if self.mistakes.read(cx).selected_group == Some((game_plan, mistake_kind))
            && !self.mistakes.read(cx).inspector_hits.is_empty()
        {
            let refs: Vec<MistakeReference> = self
                .mistakes
                .read(cx)
                .inspector_hits
                .iter()
                .map(|h| h.hit.question.reference.clone())
                .collect();
            self.open_add_decisions_to_deck_modal(refs, window, cx);
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if self.selected_player.trim().is_empty() {
            return;
        }
        let query = self.mistake_group_query(game_plan, mistake_kind, cx);
        let read = TokioBridge::read(
            cx,
            move || async move { facade.search_decisions(query).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(page)) = read.await {
                let refs: Vec<MistakeReference> = page
                    .items
                    .iter()
                    .filter_map(InspectorHit::from_json)
                    .map(|h| h.hit.question.reference)
                    .collect();
                if !refs.is_empty() {
                    let _ = this.update_in(cx, |ws, window, cx| {
                        ws.open_add_decisions_to_deck_modal(refs, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn open_add_decisions_to_deck_modal(
        &mut self,
        references: Vec<MistakeReference>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if references.is_empty() {
            return;
        }
        let locale = current_locale(cx);
        let decks = self.flashcards.read(cx).decks.clone();
        let initial_deck = self
            .flashcards
            .read(cx)
            .selected_deck_uuid()
            .or_else(|| decks.first().map(|d| d.id));
        let chosen_deck: Entity<Option<Uuid>> = cx.new(|_| initial_deck);
        let new_deck_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(locale, "learning", "deckName"))
        });
        let status: Entity<Option<String>> = cx.new(|_| None);
        let busy: Entity<bool> = cx.new(|_| false);
        let refs_rc = Rc::new(references);
        let ws_weak = cx.weak_entity();

        let decks_body = decks.clone();
        let chosen_body = chosen_deck.clone();
        let new_inp_body = new_deck_input.clone();
        let status_body = status.clone();
        let count = refs_rc.len() as i64;

        let chosen_footer = chosen_deck.clone();
        let new_inp_footer = new_deck_input.clone();
        let status_footer = status.clone();
        let busy_footer = busy.clone();
        let refs_footer = refs_rc.clone();

        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "player-insights", "addToDeck"))
                .size(ModalSize::Compact),
            move |_window, cx| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let selected_id = *chosen_body.read(cx);
                let notice = status_body.read(cx).clone();
                let mut deck_list = div()
                    .id("add-decisions-deck-list")
                    .v_flex()
                    .gap(px(4.0))
                    .max_h(px(200.0))
                    .overflow_y_scroll();
                for deck in &decks_body {
                    let did = deck.id;
                    let active = selected_id == Some(did);
                    let chosen_c = chosen_body.clone();
                    deck_list = deck_list.child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "add-decisions-deck-{did}"
                        )))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(if active { p.accent } else { p.border })
                        .bg(if active { p.selected } else { p.surface_alt })
                        .text_table()
                        .text_color(if active { p.accent } else { p.text })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            chosen_c.update(cx, |s, cx| {
                                *s = Some(did);
                                cx.notify();
                            });
                        })
                        .child(deck.name.clone()),
                    );
                }
                div()
                    .id("study-add-decisions-to-deck-modal")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .child(div().text_meta().text_color(p.muted).child(I18n::format(
                        locale,
                        "player-insights",
                        "decisionsCount",
                        &[("count", Param::from(count))],
                    )))
                    .when(!decks_body.is_empty(), |this| this.child(deck_list))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_micro()
                                    .text_color(p.muted)
                                    .child(I18n::t(locale, "learning", "newDeck")),
                            )
                            .child(
                                gpui_kit::component::input::Input::new(&new_inp_body)
                                    .id("add-decisions-new-deck-input"),
                            ),
                    )
                    .when_some(notice, |this, msg| {
                        this.child(div().text_meta().text_color(p.muted).child(msg))
                    })
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let is_busy = *busy_footer.read(cx);
                let has_target = chosen_footer.read(cx).is_some()
                    || !new_inp_footer.read(cx).value().trim().is_empty();
                let chosen_c = chosen_footer.clone();
                let new_inp_c = new_inp_footer.clone();
                let status_c = status_footer.clone();
                let busy_c = busy_footer.clone();
                let refs_c = refs_footer.clone();
                let ws_c = ws_weak.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("add-decisions-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("add-decisions-confirm")
                            .label(I18n::t(locale, "card-suggestion", "add"))
                            .primary()
                            .disabled(is_busy || !has_target)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let Some(facade) = StudyWorkspace::facade(cx) else {
                                    return;
                                };
                                let new_name = new_inp_c.read(cx).value().trim().to_string();
                                let selected_id = *chosen_c.read(cx);
                                let decisions = (*refs_c).clone();
                                busy_c.update(cx, |b, cx| {
                                    *b = true;
                                    cx.notify();
                                });
                                let task = TokioBridge::write(cx, move || async move {
                                    let deck_id = if !new_name.is_empty() {
                                        facade.create_deck(new_name).await?.id
                                    } else if let Some(id) = selected_id {
                                        id
                                    } else {
                                        return Err(DomainError::invalid("Choose a deck"));
                                    };
                                    facade.add_decisions_to_deck(deck_id, decisions).await
                                });
                                let status_r = status_c.clone();
                                let busy_r = busy_c.clone();
                                let ws_r = ws_c.clone();
                                window
                                    .spawn(cx, async move |cx| {
                                        let res = task.await;
                                        let _ = cx.update(|window, cx| {
                                            busy_r.update(cx, |b, _| *b = false);
                                            match res {
                                                Ok(Ok(outcome)) => {
                                                    let _ = ws_r.update(cx, |w, cx| {
                                                        w.load_decks_and_cards(cx);
                                                        w.load_overview(cx);
                                                    });
                                                    let msg = I18n::format(
                                                        locale,
                                                        "card-suggestion",
                                                        "cardsAdded",
                                                        &[
                                                            ("added", Param::from(outcome.added)),
                                                            (
                                                                "updated",
                                                                Param::from(outcome.updated),
                                                            ),
                                                            ("total", Param::from(outcome.total)),
                                                        ],
                                                    );
                                                    status_r.update(cx, |s, cx| {
                                                        *s = Some(msg);
                                                        cx.notify();
                                                    });
                                                    window.close_dialog(cx);
                                                }
                                                Ok(Err(err)) => {
                                                    status_r.update(cx, |s, cx| {
                                                        *s =
                                                            Some(format_domain_error(locale, &err));
                                                        cx.notify();
                                                    });
                                                }
                                                Err(err) => {
                                                    status_r.update(cx, |s, cx| {
                                                        *s = Some(err.to_string());
                                                        cx.notify();
                                                    });
                                                }
                                            }
                                        });
                                    })
                                    .detach();
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    pub(super) fn current_mistakes_practice_scope(&self, cx: &App) -> MistakePracticeScope {
        let m = self.mistakes.read(cx);
        MistakePracticeScope {
            player: self.selected_player.clone(),
            database_id: m.database_id,
            min_loss: m.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            theme: m.theme,
            score_situation: m.score_situation,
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

    #[allow(dead_code)]
    pub(super) fn launch_mistake_practice(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MistakePracticeModalState> {
        let scope = self.current_mistakes_practice_scope(cx);
        self.launch_mistake_practice_scoped(game_plan, mistake_kind, scope, window, cx)
    }

    pub(super) fn launch_mistake_practice_scoped(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        scope: MistakePracticeScope,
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
            arrow_target: fsrs_review::ArrowComparisonTarget::BestPlay,
            preview_mode: neondojo_board::BoardViewMode::Arrows,
            outcomes: Vec::new(),
            board_view: board_view.clone(),
            board_width: initial_board_width,
            modal_focus: cx.focus_handle(),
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
                player: scope.player,
                database_id: scope.database_id,
                game_plan,
                min_loss: scope.min_loss.or(Some(DEFAULT_MIN_LOSS)),
                mistake_kind,
                independent_only: self.independent_only,
                theme: scope.theme,
                score_situation: scope.score_situation,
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
                            Err(err) => s.error = Some(format_task_interruption(locale, &err)),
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
                                    s.record_current_outcome();
                                    s.sync_board(cx);
                                }
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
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
                                    s.record_current_outcome();
                                    s.sync_board(cx);
                                }
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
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
                    s.record_current_outcome();
                    s.index += 1;
                    s.load_current_question(facade.as_ref(), cx);
                    cx.notify();
                });
            },
        );

        let ws_add = cx.entity().downgrade();
        let on_add_references_to_deck = Rc::new(
            move |refs: Vec<MistakeReference>, window: &mut Window, cx: &mut App| {
                let _ = ws_add.update(cx, |ws, cx| {
                    ws.open_add_decisions_to_deck_modal(refs, window, cx);
                });
            },
        );
        let on_open_in_analysis = Self::analysis_link_callback(cx.entity().downgrade());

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
                on_add_references_to_deck,
                on_open_in_analysis,
                on_board_width_commit,
                on_close,
            },
            window,
            cx,
        );
        modal_state
    }
}
