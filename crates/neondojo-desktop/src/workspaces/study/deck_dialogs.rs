//! Deck management, duplicates and batch card operations.

use super::*;

impl StudyWorkspace {
    pub(super) fn open_deck_management(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_id = self
            .flashcards
            .read(cx)
            .selected_deck_uuid()
            .or_else(|| self.flashcards.read(cx).decks.first().map(|d| d.id));
        let initial_name = selected_id
            .and_then(|id| {
                self.flashcards
                    .read(cx)
                    .decks
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| d.name.clone())
            })
            .unwrap_or_default();
        let rename_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_name));
        let state = cx.new(|cx| DeckManageModalState {
            decks: self.flashcards.read(cx).decks.clone(),
            selected_id,
            rename_input,
            confirm_delete: false,
            busy: false,
            notice: None,
            error: None,
        });

        let ws_entity = cx.entity();
        let on_rename = Rc::new({
            let ws = ws_entity.clone();
            move |st: Entity<DeckManageModalState>,
                  id: Uuid,
                  name: String,
                  ver: i64,
                  _window: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade.update_deck(id, name, ver).await
                });
                let ws2 = ws.clone();
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(updated)) => {
                                    if let Some(slot) =
                                        s.decks.iter_mut().find(|d| d.id == updated.id)
                                    {
                                        *slot = updated;
                                    }
                                    s.notice = Some(
                                        I18n::t(locale, "play-mode", "thresholdSaved").to_string(),
                                    );
                                }
                                Ok(Err(err)) if err.kind == ErrorKind::Conflict => {
                                    s.error = Some(
                                        I18n::t(locale, "deck-management", "changed").to_string(),
                                    );
                                }
                                Ok(Err(err)) => {
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
                            }
                            cx.notify();
                        });
                        ws2.update(cx, |w, cx| w.load_decks_and_cards(cx));
                    });
                })
                .detach();
            }
        });

        let on_delete = Rc::new({
            let ws = ws_entity.clone();
            move |st: Entity<DeckManageModalState>,
                  id: Uuid,
                  ver: i64,
                  _window: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task =
                    TokioBridge::write(
                        cx,
                        move || async move { facade.delete_deck(id, ver).await },
                    );
                let ws2 = ws.clone();
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        let deleted = matches!(res, Ok(Ok(())));
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(())) => {
                                    s.decks.retain(|d| d.id != id);
                                    s.selected_id = s.decks.first().map(|d| d.id);
                                    s.confirm_delete = false;
                                }
                                Ok(Err(err)) if err.kind == ErrorKind::Conflict => {
                                    s.error = Some(
                                        I18n::t(locale, "deck-management", "changed").to_string(),
                                    );
                                }
                                Ok(Err(err)) => {
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
                            }
                            cx.notify();
                        });
                        ws2.update(cx, |w, cx| {
                            if deleted && w.flashcards.read(cx).selected_deck_uuid() == Some(id) {
                                w.flashcards.as_mut(cx).selected_deck = ALL_CARDS_DECK.to_string();
                                update_local_ui_state(cx, |u| {
                                    u.study.deck_id = ALL_CARDS_DECK.to_string()
                                });
                            }
                            if deleted {
                                w.load_overview(cx);
                            }
                            w.load_decks_and_cards(cx);
                        });
                    });
                })
                .detach();
            }
        });

        let on_refresh = Rc::new(
            move |st: Entity<DeckManageModalState>, _: &mut Window, cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                let read = TokioBridge::read(cx, move || async move { facade.list_decks().await });
                cx.spawn(async move |cx| {
                    let res = read.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            match res {
                                Ok(Ok(decks)) => {
                                    s.decks = decks;
                                    s.error = None;
                                    s.notice = Some(
                                        I18n::t(locale, "deck-management", "refreshed").to_string(),
                                    );
                                }
                                Ok(Err(err)) => {
                                    s.notice = None;
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                Err(err) => {
                                    s.notice = None;
                                    s.error = Some(err.to_string());
                                }
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        open_deck_management_dialog(state, on_rename, on_delete, on_refresh, window, cx);
    }

    pub(super) fn open_duplicates_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|_| DuplicateCardsModalState {
            page: 1,
            data: None,
            loading: true,
            busy: false,
            error: None,
            keep_choice: Default::default(),
            load_gen: 0,
            load_task: None,
        });

        let load_page = Rc::new(
            move |st: Entity<DuplicateCardsModalState>,
                  page: usize,
                  _: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    st.update(cx, |s, cx| {
                        s.loading = false;
                        cx.notify();
                    });
                    return;
                };
                let locale = current_locale(cx);
                let read = TokioBridge::read(cx, move || async move {
                    facade
                        .list_duplicate_cards(DuplicateQuery {
                            after: None,
                            page: Some(page as i64),
                        })
                        .await
                });
                st.update(cx, |s, cx| {
                    s.page = page;
                    s.loading = true;
                    s.error = None;
                    s.load_gen = s.load_gen.wrapping_add(1);
                    let seq = s.load_gen;
                    s.load_task = Some(cx.spawn(async move |this, cx| {
                        let res = read.await;
                        let _ = this.update(cx, |s, cx| {
                            if s.load_gen != seq {
                                return;
                            }
                            s.loading = false;
                            match res {
                                Ok(Ok(data)) => s.data = Some(data),
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(err) => s.error = Some(format_task_interruption(locale, &err)),
                            }
                            cx.notify();
                        });
                    }));
                    cx.notify();
                });
            },
        );

        load_page(state.clone(), 1, window, cx);

        let ws_entity = cx.entity();
        let load_after_merge = load_page.clone();
        let on_merge = Rc::new(
            move |st: Entity<DuplicateCardsModalState>,
                  keep_id: Uuid,
                  keep_version: i64,
                  delete_id: Uuid,
                  delete_version: i64,
                  window: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade
                        .merge_duplicate_cards(ResolveDuplicate {
                            keep_id,
                            keep_version,
                            delete_id,
                            delete_version,
                        })
                        .await
                });
                let ws2 = ws_entity.clone();
                let load2 = load_after_merge.clone();
                let page = st.read(cx).page;
                ws2.update(cx, |_, cx| {
                    cx.spawn_in(window, async move |this, cx| {
                        let res = task.await;
                        let _ = this.update_in(cx, |w, window, cx| {
                            st.update(cx, |s, cx| {
                                s.busy = false;
                                if let Ok(Err(err)) = &res {
                                    s.error = Some(format_domain_error(locale, err));
                                }
                                cx.notify();
                            });
                            if matches!(res, Ok(Ok(()))) {
                                load2(st.clone(), page, window, cx);
                                w.load_decks_and_cards(cx);
                                w.load_overview(cx);
                            }
                        });
                    })
                    .detach();
                });
            },
        );

        open_duplicate_cards_dialog(state, on_merge, load_page, window, cx);
    }

    pub(super) fn open_batch_card_dialog(
        &mut self,
        action: BatchCardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.flashcards.read(cx).selection.len();
        if count == 0 {
            return;
        }
        let locale = current_locale(cx);
        let title = match action {
            BatchCardAction::AddToDeck => I18n::t(locale, "deck-library", "addCards"),
            BatchCardAction::MoveToDeck => I18n::t(locale, "library", "move"),
            BatchCardAction::RemoveFromDeck => I18n::t(locale, "deck-library", "removeCards"),
            BatchCardAction::DeletePermanently => I18n::t(locale, "deck-library", "deleteCards"),
        };
        let modal_size = match action {
            BatchCardAction::RemoveFromDeck | BatchCardAction::DeletePermanently => {
                ModalSize::Compact
            }
            BatchCardAction::AddToDeck | BatchCardAction::MoveToDeck => ModalSize::Standard,
        };
        let source_deck = self.flashcards.read(cx).selected_deck_record().cloned();
        let target_picker = matches!(
            action,
            BatchCardAction::AddToDeck | BatchCardAction::MoveToDeck
        )
        .then(|| {
            let decks = self
                .flashcards
                .read(cx)
                .decks
                .iter()
                .filter(|deck| {
                    action != BatchCardAction::MoveToDeck
                        || Some(deck.id) != source_deck.as_ref().map(|source| source.id)
                })
                .cloned()
                .collect();
            cx.new(|_| BatchDeckPicker::new(decks))
        });
        let picker_body = target_picker.clone();
        let ws_entity = cx.entity();
        let source_name = source_deck
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_default();

        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(title)
                .subtitle(I18n::t(locale, "deck-library", "actions"))
                .size(modal_size),
            move |_, cx| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let help = match action {
                    BatchCardAction::AddToDeck => I18n::format(
                        locale,
                        "deck-library",
                        "addCardsHelp",
                        &[("count", Param::from(count as i64))],
                    ),
                    BatchCardAction::MoveToDeck => I18n::format(
                        locale,
                        "deck-library",
                        "moveHelp",
                        &[
                            ("count", Param::from(count as i64)),
                            ("name", Param::from(source_name.as_str())),
                        ],
                    ),
                    BatchCardAction::RemoveFromDeck => I18n::format(
                        locale,
                        "deck-library",
                        "removeCardsHelp",
                        &[
                            ("count", Param::from(count as i64)),
                            ("name", Param::from(source_name.as_str())),
                        ],
                    ),
                    BatchCardAction::DeletePermanently => I18n::format(
                        locale,
                        "deck-library",
                        "deleteCardsHelp",
                        &[("count", Param::from(count as i64))],
                    ),
                };

                let help_block = if action == BatchCardAction::DeletePermanently {
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.danger_border)
                        .bg(p.danger_bg)
                        .text_body()
                        .text_color(p.danger_text)
                        .child(help)
                } else {
                    crate::ui::modal::dialog_card(p)
                        .child(div().text_body().text_color(p.text).child(help))
                };

                div()
                    .id("batch-card-action-modal")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(help_block)
                    .children(picker_body.clone())
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let ws_run = ws_entity.clone();
                let picker = target_picker.clone();
                let src = source_deck.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("batch-cancel")
                            .label(I18n::t(locale, "deck-management", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("batch-confirm")
                            .disabled(
                                picker
                                    .as_ref()
                                    .is_some_and(|view| view.read(cx).selected_deck().is_none()),
                            )
                            .label(title)
                            .variant(if action == BatchCardAction::DeletePermanently {
                                crate::ui::action_button::ActionButtonVariant::DangerSolid
                            } else {
                                crate::ui::action_button::ActionButtonVariant::Primary
                            })
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let target_deck = picker
                                    .as_ref()
                                    .and_then(|view| view.read(cx).selected_deck().cloned());
                                window.close_dialog(cx);
                                ws_run.update(cx, |ws, cx| {
                                    ws.execute_batch_card_action(
                                        action,
                                        src.clone(),
                                        target_deck,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    pub(super) fn execute_batch_card_action(
        &mut self,
        action: BatchCardAction,
        source: Option<neondojo::learning::Deck>,
        target: Option<neondojo::learning::Deck>,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let ids = self.flashcards.read(cx).selection.ids();
        let metas = self.flashcards.read(cx).selection.metas();
        if ids.is_empty() {
            return;
        }
        let locale = current_locale(cx);

        let task = TokioBridge::write(cx, move || async move {
            match action {
                BatchCardAction::AddToDeck => {
                    let Some(tgt) = target else {
                        return Ok(String::new());
                    };
                    let res = facade
                        .add_deck_cards(
                            tgt.id,
                            AddDeckCards {
                                expected_version: tgt.version,
                                card_ids: ids,
                            },
                        )
                        .await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "addedCards",
                        &[
                            ("name", Param::from(tgt.name.as_str())),
                            ("count", Param::from(res.added as i64)),
                            ("existing", Param::from(res.already_in_target as i64)),
                        ],
                    ))
                }
                BatchCardAction::MoveToDeck => {
                    let (Some(src), Some(tgt)) = (source, target) else {
                        return Ok(String::new());
                    };
                    let res = facade
                        .move_cards(
                            src.id,
                            MoveCards {
                                source_version: src.version,
                                target_id: tgt.id,
                                target_version: tgt.version,
                                card_ids: ids,
                            },
                        )
                        .await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "moved",
                        &[
                            ("count", Param::from(res.moved as i64)),
                            ("name", Param::from(tgt.name.as_str())),
                        ],
                    ))
                }
                BatchCardAction::RemoveFromDeck => {
                    let Some(src) = source else {
                        return Ok(String::new());
                    };
                    let n = ids.len() as i64;
                    facade
                        .remove_deck_cards(
                            src.id,
                            RemoveCards {
                                expected_version: src.version,
                                card_ids: ids,
                            },
                        )
                        .await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "removedCards",
                        &[
                            ("name", Param::from(src.name.as_str())),
                            ("count", Param::from(n)),
                        ],
                    ))
                }
                BatchCardAction::DeletePermanently => {
                    let n = metas.len() as i64;
                    let cards = metas
                        .into_iter()
                        .map(|m| DeleteCard {
                            id: m.id,
                            version: m.version,
                            deck_ids: m.deck_ids,
                        })
                        .collect();
                    facade.delete_cards(DeleteCards { cards }).await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "deletedCards",
                        &[("count", Param::from(n))],
                    ))
                }
            }
        });

        cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                match res {
                    Ok(msg) => {
                        ws.flashcards.as_mut(cx).selection.clear();
                        if !msg.is_empty() {
                            ws.flashcards.as_mut(cx).transfer_status = Some(msg);
                        }
                        ws.flashcards.as_mut(cx).transfer_error = None;
                        ws.load_decks_and_cards(cx);
                        ws.load_overview(cx);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn create_deck_from_input(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move { facade.create_deck(name).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(deck)) => {
                        w.flashcards.as_mut(cx).show_create_deck = false;
                        w.flashcards
                            .read(cx)
                            .new_deck_input
                            .clone()
                            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
                        w.flashcards.as_mut(cx).selected_deck = deck.id.to_string();
                        update_local_ui_state(cx, |s| s.study.deck_id = deck.id.to_string());
                        w.load_decks_and_cards(cx);
                    }
                    Ok(Err(err)) => {
                        w.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                    Err(err) => {
                        w.flashcards.as_mut(cx).transfer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_topic_from_input(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.flashcards
            .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
        let sel = self.flashcards.read(cx).selected_deck.clone();
        let mut query = self.flashcards.read(cx).filters.to_query(&sel, 1, None);
        query.page = None;
        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move {
            facade
                .save_card_topic(SaveCardTopic {
                    name,
                    filter: query,
                })
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(topic)) => {
                        w.flashcards.as_mut(cx).saved_topics.push(topic);
                        w.flashcards
                            .read(cx)
                            .topic_name_input
                            .clone()
                            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
                    }
                    Ok(Err(err)) => {
                        w.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                    Err(err) => {
                        w.flashcards.as_mut(cx).transfer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_tag_to_selection(
        &mut self,
        add_flag: bool,
        tag: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let cards: Vec<TagCard> = self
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
        let task = TokioBridge::write(
            cx,
            move || async move { facade.update_card_tags(req).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(_)) => {
                        w.flashcards
                            .read(cx)
                            .edit_tag_input
                            .clone()
                            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
                        w.load_cards_only(cx);
                    }
                    Ok(Err(err)) => {
                        w.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                    Err(err) => {
                        w.flashcards.as_mut(cx).transfer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_single_card_tags_modal(
        &mut self,
        card_id: Uuid,
        tags_version: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        let tag_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(I18n::t(locale, "learning", "tags")));
        let status: Entity<Option<String>> = cx.new(|_| None);
        let version_holder: Entity<i64> = cx.new(|_| tags_version);
        let ws_weak = cx.weak_entity();
        let apply_tag = move |add_flag: bool,
                              input: Entity<InputState>,
                              status: Entity<Option<String>>,
                              ver: Entity<i64>,
                              ws: gpui_kit::WeakEntity<StudyWorkspace>,
                              window: &mut Window,
                              cx: &mut App| {
            let tag = input.read(cx).value().trim().to_string();
            if tag.is_empty() {
                return;
            }
            let Some(facade) = StudyWorkspace::facade(cx) else {
                return;
            };
            let current_ver = *ver.read(cx);
            let req = EditCardTags {
                cards: vec![TagCard {
                    id: card_id,
                    tags_version: current_ver,
                }],
                add: if add_flag {
                    vec![tag.clone()]
                } else {
                    Vec::new()
                },
                remove: if !add_flag { vec![tag] } else { Vec::new() },
            };
            let locale = current_locale(cx);
            let task = TokioBridge::write(
                cx,
                move || async move { facade.update_card_tags(req).await },
            );
            let input_c = input.clone();
            let status_c = status.clone();
            let ver_c = ver.clone();
            let ws_c = ws.clone();
            window
                .spawn(cx, async move |cx| {
                    let res = task.await;
                    let _ = cx.update(|window, cx| match res {
                        Ok(Ok(updated)) => {
                            if let Some(first) = updated.first() {
                                ver_c.update(cx, |v, _| *v = first.tags_version);
                            }
                            input_c.update(cx, |i, cx| i.set_value(String::new(), window, cx));
                            status_c.update(cx, |s, cx| {
                                *s = Some(I18n::t(locale, "study", "tagsUpdated").to_string());
                                cx.notify();
                            });
                            let _ = ws_c.update(cx, |w, cx| {
                                w.load_cards_only(cx);
                                if w.fsrs.read(cx).active {
                                    w.load_next_fsrs_card(cx);
                                }
                            });
                        }
                        Ok(Err(err)) => {
                            status_c.update(cx, |s, cx| {
                                *s = Some(format_domain_error(locale, &err));
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            status_c.update(cx, |s, cx| {
                                *s = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    });
                })
                .detach();
        };

        let input_body = tag_input.clone();
        let status_body = status.clone();
        let ver_body = version_holder.clone();
        let ws_body = ws_weak.clone();
        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "study", "editTags")).size(ModalSize::Compact),
            move |_window, cx| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let notice = status_body.read(cx).clone();
                let inp_add = input_body.clone();
                let st_add = status_body.clone();
                let ver_add = ver_body.clone();
                let ws_add = ws_body.clone();
                let inp_rm = input_body.clone();
                let st_rm = status_body.clone();
                let ver_rm = ver_body.clone();
                let ws_rm = ws_body.clone();
                div()
                    .id("study-single-card-tags-modal")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .child(
                        gpui_kit::component::input::Input::new(&input_body)
                            .id("single-card-tag-input"),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap(px(8.0))
                            .child(
                                ActionButton::new("single-card-tag-add")
                                    .label(I18n::t(locale, "card-practice", "addTag"))
                                    .primary()
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        apply_tag(
                                            true,
                                            inp_add.clone(),
                                            st_add.clone(),
                                            ver_add.clone(),
                                            ws_add.clone(),
                                            window,
                                            cx,
                                        )
                                    }),
                            )
                            .child(
                                ActionButton::new("single-card-tag-remove")
                                    .label(I18n::t(locale, "card-practice", "removeTag"))
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        apply_tag(
                                            false,
                                            inp_rm.clone(),
                                            st_rm.clone(),
                                            ver_rm.clone(),
                                            ws_rm.clone(),
                                            window,
                                            cx,
                                        )
                                    }),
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
                ActionButton::new("single-card-tags-close")
                    .label(I18n::t(locale, "library", "close"))
                    .palette(p)
                    .on_click(|_, window, cx| window.close_dialog(cx))
                    .into_any_element()
            }),
            None,
        );
    }
}
