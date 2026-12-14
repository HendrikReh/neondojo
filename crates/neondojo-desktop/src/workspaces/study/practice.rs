//! Practice rounds, saved topics and transfer practice.

use super::*;

impl StudyWorkspace {
    fn show_practice_round(
        &mut self,
        round: neondojo::learning::PracticeRound,
        facade: &BackendFacade,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_tab == StudyTab::Flashcards && self.visible {
            self.focus_handle.focus(window, cx);
        }
        self.practice_round.update(cx, |state, cx| {
            state.apply_round(round, Some(facade), window, cx)
        });
        self.sync_anki_webview_visibility(cx);
    }

    pub(super) fn start_practice_round(
        &mut self,
        limit: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_practice(limit, None, false, window, cx);
    }

    pub(super) fn practice_cards(
        &mut self,
        ids: Vec<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_practice(ids.len() as i64, Some(ids), false, window, cx);
    }

    pub(super) fn launch_practice(
        &mut self,
        limit: i64,
        ids: Option<Vec<Uuid>>,
        blind: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if self.practice_round.read(cx).loading {
            return;
        }
        let targeted = ids.is_some();
        {
            let mut practice_round = self.practice_round.as_mut(cx);
            if !targeted && !blind {
                practice_round.round_size = limit;
            }
            practice_round.loading = true;
        }
        let deck_sel = self.flashcards.read(cx).selected_deck.clone();
        let mut query = self.flashcards.read(cx).filters.to_query(
            &deck_sel,
            1,
            Some(if limit == 20 { 20 } else { 10 }),
        );
        query.page = None;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            match ids {
                Some(ids) => facade.practice_cards(ids).await,
                None if blind => facade.practice_mixed().await,
                None => facade.start_practice_round(query).await,
            }
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(round) => {
                        ws.fsrs.update(cx, |state, cx| state.stop(cx));
                        ws.practice_round.as_mut(cx).blind_id = blind.then_some(round.id);
                        if !targeted && !blind {
                            let rid = round.id;
                            ws.resumable_round_id = Some(rid);
                            update_local_ui_state(cx, |s| {
                                s.study.practice_round_id = Some(rid.to_string())
                            });
                        }
                        ws.show_practice_round(round, &facade_turns, window, cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).loading = false;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn resume_practice_round(
        &mut self,
        round_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.fsrs.update(cx, |state, cx| state.stop(cx));
        self.practice_round.as_mut(cx).loading = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();
        let read = TokioBridge::read(cx, move || async move {
            facade.get_practice_round(round_id).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = read.await;
            let _ = this.update_in(cx, |ws, window, cx| match res {
                Ok(Ok(round)) => {
                    ws.show_practice_round(round, &facade_turns, window, cx);
                    cx.notify();
                }
                Ok(Err(err)) => ws.resume_failed(Ok(err), locale, cx),
                Err(err) => ws.resume_failed(Err(err), locale, cx),
            });
        })
        .detach();
    }

    /// Asks before a saved topic is deleted, because the deletion cannot be undone.
    pub(super) fn confirm_delete_topic(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .flashcards
            .read(cx)
            .saved_topics
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.clone())
        else {
            return;
        };
        let locale = current_locale(cx);
        let workspace = cx.entity();
        let busy = crate::ui::modal::ModalBusyLock::new_entity(false, cx);
        let details = I18n::format(
            locale,
            "card-practice",
            "deleteTopicDetails",
            &[("name", Param::from(name))],
        );
        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "card-practice", "deleteTopic"))
                .size(ModalSize::Compact)
                .busy_lock(busy),
            move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                crate::ui::modal::dialog_card(p)
                    .child(div().text_body().text_color(p.text).child(details.clone()))
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                use crate::ui::icons::ActionIconName;
                let palette = NeonTheme::current_palette(cx);
                let workspace = workspace.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("keep-topic")
                            .icon(ActionIconName::Cancel)
                            .label(I18n::t(locale, "card-practice", "keepTopic"))
                            .palette(palette)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("confirm-delete-topic")
                            .icon(ActionIconName::Delete)
                            .label(I18n::t(locale, "card-practice", "deleteTopic"))
                            .danger_solid()
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                workspace.update(cx, |ws, cx| ws.delete_topic(id, cx));
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    fn delete_topic(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        self.flashcards.as_mut(cx).transfer_error = None;
        let task = TokioBridge::write(
            cx,
            move || async move { facade.delete_card_topic(id).await },
        );
        cx.spawn(async move |this, cx| {
            let result = match task.await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                Err(err) => Err(err.to_string()),
            };
            let _ = this.update(cx, |ws, cx| ws.finish_delete_topic(id, result, cx));
        })
        .detach();
    }

    /// Removes the topic chip only after the backend deleted it; a failure keeps it and is shown.
    pub(super) fn finish_delete_topic(
        &mut self,
        id: Uuid,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let mut flashcards = self.flashcards.as_mut(cx);
        match result {
            Ok(()) => flashcards.saved_topics.retain(|t| t.id != id),
            Err(message) => flashcards.transfer_error = Some(message),
        }
        drop(flashcards);
        cx.notify();
    }

    /// A failed resume keeps the saved round unless the backend says it no longer exists, so a
    /// temporary failure can be retried with **Resume**.
    pub(super) fn resume_failed(
        &mut self,
        failure: Result<DomainError, tokio::task::JoinError>,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        self.practice_round.as_mut(cx).loading = false;
        let message = match failure {
            Ok(err) => {
                if err.kind == ErrorKind::NotFound {
                    self.resumable_round_id = None;
                    update_local_ui_state(cx, |s| s.study.practice_round_id = None);
                }
                format_domain_error(locale, &err)
            }
            Err(err) => err.to_string(),
        };
        self.flashcards.as_mut(cx).transfer_error = Some(message);
        cx.notify();
    }

    pub(super) fn handle_round_board_click(&mut self, point: i32, cx: &mut Context<Self>) {
        if self
            .practice_round
            .read(cx)
            .round
            .as_ref()
            .is_none_or(|r| r.result.is_some())
        {
            return;
        }
        if self
            .practice_round
            .as_mut(cx)
            .checker
            .as_mut()
            .is_some_and(|ctrl| ctrl.handle_point_click(point))
        {
            self.practice_round
                .update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }
    }

    pub(super) fn submit_practice_round_item(
        &mut self,
        check_answer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let practice = self.practice_round.read(cx);
        let Some(round) = practice.round.as_ref() else {
            return;
        };
        let Some(card) = round.card.as_ref() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let answer = if check_answer {
            let Some(a) = self.practice_round.read(cx).build_pending_answer() else {
                return;
            };
            Some(a)
        } else {
            None
        };
        let payload = RoundAnswer {
            version: round.version,
            card_version: card.version,
            request_id: self.practice_round.read(cx).request_id,
            answer,
            confidence: self.practice_round.read(cx).confidence,
        };
        let rid = round.id;
        self.practice_round.as_mut(cx).busy = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.submit_practice_round_item(rid, payload).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(updated) => {
                        ws.show_practice_round(updated, &facade_turns, window, cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).busy = false;
                        ws.practice_round.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn advance_or_mark_round(
        &mut self,
        advance: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let practice = self.practice_round.read(cx);
        let Some(round) = practice.round.as_ref() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let lesson_raw = self.practice_round.read(cx).lesson_input.read(cx).value();
        let lesson = (!lesson_raw.trim().is_empty()).then(|| lesson_raw.trim().to_string());
        let body = RoundAdvance {
            version: round.version,
            marked: if advance { round.marked } else { !round.marked },
            diagnosis: self
                .practice_round
                .read(cx)
                .diagnosis
                .map(|d| d.as_str().to_string()),
            lesson,
        };
        let rid = round.id;
        self.practice_round.as_mut(cx).busy = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            if advance {
                facade.advance_practice_round(rid, body).await
            } else {
                facade.mark_practice_round(rid, body).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(updated) => {
                        ws.show_practice_round(updated, &facade_turns, window, cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).busy = false;
                        ws.practice_round.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn retry_practice_round(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let practice = self.practice_round.read(cx);
        let Some(round) = practice.round.as_ref() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let (rid, ver) = (round.id, round.version);
        self.practice_round.as_mut(cx).busy = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.retry_practice_round(rid, ver).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(updated) => {
                        ws.show_practice_round(updated, &facade_turns, window, cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).busy = false;
                        ws.practice_round.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_transfer_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_player.trim().is_empty() {
            return;
        }
        let req = TransferRequest {
            player: self.selected_player.clone(),
            database_id: self.mistakes.read(cx).database_id,
            game_plan: self.practice_round.read(cx).transfer_game_plan,
            kind: self.practice_round.read(cx).transfer_kind,
            follow_up: self.practice_round.read(cx).transfer_follow_up,
        };
        self.launch_transfer(req, window, cx);
    }

    pub(super) fn launch_transfer(
        &mut self,
        req: TransferRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.practice_round.read(cx).loading || req.player != self.selected_player {
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.fsrs.update(cx, |state, cx| state.stop(cx));
        self.practice_round.as_mut(cx).loading = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.start_transfer_practice(req).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(round) => {
                        ws.show_practice_round(round, &facade_turns, window, cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).loading = false;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
