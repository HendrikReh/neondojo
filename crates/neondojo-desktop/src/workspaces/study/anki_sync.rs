//! AnkiConnect transfers, automatic sync settings and the sync overview.

use super::*;

impl StudyWorkspace {
    pub(super) fn send_deck_to_anki(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let cfg_locale = Some(locale_to_config_locale(locale));
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.flashcards.as_mut(cx).transfer_status =
            Some(I18n::t(locale, "card-practice", "sendingAnki").to_string());
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade.send_deck_to_anki(deck_id, cfg_locale).await
        });
        cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(()) => {
                        ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                            locale,
                            "card-practice",
                            "ankiSent",
                            &[("deck", Param::from(deck_name.as_str()))],
                        ));
                        ws.load_deck_auto_sync(deck_id, cx);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).transfer_status = None;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    pub(super) fn sync_deck_with_anki(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.flashcards.as_mut(cx).transfer_status =
            Some(I18n::t(locale, "card-practice", "syncingAnkiReviews").to_string());
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade.sync_deck_with_anki(deck_id).await
        });
        cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(sync) => {
                        ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                            locale,
                            "card-practice",
                            "ankiReviewsSynced",
                            &[
                                ("deck", Param::from(deck_name.as_str())),
                                ("profile", Param::from(sync.profile.as_str())),
                                ("received", Param::from(sync.received_reviews as i64)),
                                ("sent", Param::from(sync.sent_reviews as i64)),
                                ("matched", Param::from(sync.matched_cards as i64)),
                                ("unmatched", Param::from(sync.unmatched_cards as i64)),
                            ],
                        ));
                        ws.load_decks_and_cards(cx);
                        ws.load_overview(cx);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).transfer_status = None;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    pub(super) fn toggle_deck_auto_sync(
        &mut self,
        deck_id: Uuid,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.auto_sync_gen = self.auto_sync_gen.wrapping_add(1);
        let seq = self.auto_sync_gen;
        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move {
            facade.update_anki_auto_sync(deck_id, enabled).await
        });
        self.auto_sync_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.auto_sync_gen != seq
                    || ws.flashcards.read(cx).selected_deck_uuid() != Some(deck_id)
                {
                    return;
                }
                match res {
                    Ok(settings) => ws.flashcards.as_mut(cx).deck_auto_sync = Some(settings),
                    Err(err) => ws.flashcards.as_mut(cx).transfer_error = Some(err),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn open_anki_sync_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modal_state = cx.new(|_| AnkiSyncOverviewModalState {
            decks: Vec::new(),
            loading: true,
            busy: false,
            error: None,
            status_notice: None,
            only_open_errors: false,
            history_generation: 0,
            expanded_history_deck: None,
            history_rows: Vec::new(),
            history_loading: false,
            history_error: None,
            history_open_only: false,
            retry_progress: None,
        });
        self.anki_sync_modal = Some(modal_state.clone());
        self.refresh_anki_sync_modal(cx);

        let ws_entity = cx.entity();
        let cb = AnkiSyncOverviewCallbacks {
            on_sync_now: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |deck_id, _, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    ms.update(cx, |s, cx| {
                        s.busy = true;
                        s.error = None;
                        cx.notify();
                    });
                    let locale = current_locale(cx);
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .anki_auto_sync_action(
                                deck_id,
                                SyncActionRequest {
                                    action: SyncAction::SyncNow,
                                    retry_of: None,
                                    include_result: false,
                                },
                            )
                            .await
                    });
                    let ms2 = ms.clone();
                    let ws2 = ws.clone();
                    cx.spawn(async move |cx| {
                        let res = task.await;
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.busy = false;
                                if let Ok(Err(err)) = res {
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                cx.notify();
                            });
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_pause_resume: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |deck_id, pause, _, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let action = if pause {
                        SyncAction::Pause
                    } else {
                        SyncAction::Resume
                    };
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .anki_auto_sync_action(
                                deck_id,
                                SyncActionRequest {
                                    action,
                                    retry_of: None,
                                    include_result: false,
                                },
                            )
                            .await
                    });
                    let ws2 = ws.clone();
                    let ms2 = ms.clone();
                    let locale = current_locale(cx);
                    cx.spawn(async move |cx| {
                        let res = task.await;
                        cx.update(|cx| {
                            if let Ok(Err(err)) = res {
                                ms2.update(cx, |s, cx| {
                                    s.error = Some(format_domain_error(locale, &err));
                                    cx.notify();
                                });
                            }
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_toggle_history: Rc::new({
                let ms = modal_state.clone();
                move |deck_id, _, cx| {
                    let Some(generation) = ms.update(cx, |s, cx| {
                        let generation = s.toggle_history(deck_id);
                        cx.notify();
                        generation
                    }) else {
                        return;
                    };
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let locale = current_locale(cx);
                    let read = TokioBridge::read(cx, move || async move {
                        facade.anki_sync_history(deck_id).await
                    });
                    let ms2 = ms.clone();
                    cx.spawn(async move |cx| {
                        let result = match read.await {
                            Ok(Ok(rows)) => Ok(rows),
                            Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                            Err(err) => Err(err.to_string()),
                        };
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.finish_history_load(generation, result);
                                cx.notify();
                            });
                        });
                    })
                    .detach();
                }
            }),
            on_retry_entry: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |deck_id, entry_id, _, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let locale = current_locale(cx);
                    ms.update(cx, |s, cx| {
                        s.busy = true;
                        cx.notify();
                    });
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .retry_anki_sync_error(deck_id, Some(entry_id), false)
                            .await
                    });
                    let ms2 = ms.clone();
                    let ws2 = ws.clone();
                    cx.spawn(async move |cx| {
                        let res = task.await;
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.busy = false;
                                match res {
                                    Ok(Ok(_)) => {
                                        s.status_notice = Some(
                                            I18n::t(
                                                locale,
                                                "card-practice",
                                                "ankiHistoryRetryCompleted",
                                            )
                                            .to_string(),
                                        );
                                    }
                                    Ok(Err(err)) => {
                                        s.error = Some(format_domain_error(locale, &err));
                                    }
                                    Err(err) => {
                                        s.error = Some(format_task_interruption(locale, &err))
                                    }
                                }
                                cx.notify();
                            });
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_retry_all_open: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |_, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let targets: Vec<Uuid> = ms
                        .read(cx)
                        .decks
                        .iter()
                        .filter(|d| d.open_errors > 0)
                        .map(|d| d.deck_id)
                        .collect();
                    if targets.is_empty() {
                        return;
                    }
                    let total = targets.len();
                    let locale = current_locale(cx);
                    ms.update(cx, |s, cx| {
                        s.busy = true;
                        s.error = None;
                        s.retry_progress = Some((0, total));
                        cx.notify();
                    });
                    let ms2 = ms.clone();
                    let ws2 = ws.clone();
                    cx.spawn(async move |cx| {
                        let mut succeeded = 0i64;
                        let mut failed = 0i64;
                        for (idx, did) in targets.into_iter().enumerate() {
                            let f = facade.clone();
                            let step = cx.update(|cx| {
                                TokioBridge::write(cx, move || async move {
                                    f.retry_anki_sync_error(did, None, true).await
                                })
                            });
                            match step.await {
                                Ok(Ok(Some(res))) if res.open_errors == 0 => succeeded += 1,
                                Ok(Ok(None)) => succeeded += 1,
                                _ => failed += 1,
                            }
                            cx.update(|cx| {
                                ms2.update(cx, |s, cx| {
                                    s.retry_progress = Some((idx + 1, total));
                                    cx.notify();
                                });
                            });
                        }
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.busy = false;
                                s.retry_progress = None;
                                s.status_notice = Some(I18n::format(
                                    locale,
                                    "card-practice",
                                    "ankiOverviewRetryAllResult",
                                    &[
                                        ("succeeded", Param::from(succeeded)),
                                        ("failed", Param::from(failed)),
                                    ],
                                ));
                                cx.notify();
                            });
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_refresh: Rc::new({
                let ws = ws_entity.clone();
                move |_, cx| {
                    ws.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                }
            }),
        };

        open_anki_sync_overview_modal(modal_state, cb, window, cx);
    }

    pub(super) fn refresh_anki_sync_modal(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.anki_sync_modal.clone() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            modal.update(cx, |s, cx| {
                s.loading = false;
                cx.notify();
            });
            return;
        };
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move { facade.anki_sync_overview().await });
        cx.spawn(async move |_, cx| {
            let res = format_facade_task_result(locale, read.await);
            cx.update(|cx| {
                modal.update(cx, |s, cx| {
                    s.loading = false;
                    match res {
                        Ok(decks) => s.decks = decks,
                        Err(err) => s.error = Some(err),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }
}
