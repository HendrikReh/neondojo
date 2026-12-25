//! Study overview, player scope, decks, card pages and practice history loading.

use super::*;

impl StudyWorkspace {
    pub(super) fn load_overview(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut overview = self.overview.as_mut(cx);
            overview.summary_loading = true;
            overview.mistakes_loading = true;
            overview.summary_error = None;
            overview.mistakes_error = None;
        }
        cx.notify();

        let player = self.selected_player.clone();
        let indep = self.independent_only;
        let configured = self.configured_player.clone();
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            let summary = facade.study_overview().await;
            let prefs = facade.get_learning_preferences().await;
            let cfg_player = if configured.is_empty() {
                facade
                    .get_settings()
                    .await
                    .ok()
                    .map(|s| s.player_name)
                    .unwrap_or_default()
            } else {
                configured
            };
            let query = neondojo::recurring_mistakes::MistakesQuery {
                player: (!player.is_empty()).then_some(player),
                database_id: None,
                game_plan: None,
                min_loss: Some(DEFAULT_MIN_LOSS),
                independent_only: Some(indep),
                resolve: (!cfg_player.is_empty()).then_some(cfg_player.clone()),
                theme: None,
                score_situation: None,
            };
            let mistakes = facade.list_recurring_mistakes(query).await;
            let recent_reports = facade
                .list_study_reports(ReportQuery {
                    limit: Some(3),
                    after: None,
                    group_by: None,
                })
                .await
                .ok()
                .map(|p| p.items)
                .unwrap_or_default();
            let recent_practice = facade
                .list_mistake_practice_history()
                .await
                .ok()
                .map(|h| h.items.into_iter().take(3).collect::<Vec<_>>())
                .unwrap_or_default();
            (
                summary,
                prefs,
                cfg_player,
                mistakes,
                recent_reports,
                recent_practice,
                facade.transfer_practice_history().await,
            )
        });

        self.overview_read = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                {
                    let mut overview = ws.overview.as_mut(cx);
                    overview.summary_loading = false;
                    overview.mistakes_loading = false;
                }
                let (
                    summary,
                    prefs,
                    cfg_player,
                    mistakes,
                    recent_reports,
                    recent_practice,
                    transfers,
                ) = match result {
                    Ok(data) => data,
                    Err(error) => {
                        let message = format_task_interruption(locale, &error);
                        let mut overview = ws.overview.as_mut(cx);
                        overview.summary_error = Some(message.clone());
                        overview.mistakes_error = Some(message);
                        drop(overview);
                        cx.notify();
                        return;
                    }
                };
                ws.overview.as_mut(cx).transfers = transfers.unwrap_or_default();
                if !cfg_player.is_empty() {
                    ws.configured_player = cfg_player;
                }
                let mut synced_limit = None;
                match summary {
                    Ok(s) => {
                        let clamped = clamp_new_cards_per_day(s.new_cards_per_day);
                        synced_limit = Some(clamped);
                        ws.overview.as_mut(cx).new_cards_per_day = clamped;
                        ws.overview.as_mut(cx).summary = Some(s);
                    }
                    Err(err) => {
                        ws.overview.as_mut(cx).summary_error =
                            Some(format_domain_error(locale, &err));
                    }
                }
                if let Ok(p) = prefs {
                    let clamped = clamp_new_cards_per_day(p.new_cards_per_day);
                    synced_limit = Some(clamped);
                    ws.overview.as_mut(cx).new_cards_per_day = clamped;
                }
                if let Some(val) = synced_limit {
                    ws.overview.as_mut(cx).pending_input_sync = Some(val);
                }
                {
                    let mut ov = ws.overview.as_mut(cx);
                    ov.recent_reports = recent_reports;
                    ov.recent_practice_days = recent_practice;
                }
                match mistakes {
                    Ok(mut m) => {
                        let players = std::mem::take(&mut m.players);
                        let adopted =
                            ws.adopt_default_player(m.resolved_player.as_deref(), &players);
                        ws.overview_player_picker.as_mut(cx).set_players(players);
                        if adopted {
                            ws.load_overview(cx);
                            if ws.active_tab == StudyTab::Mistakes {
                                ws.load_mistakes(cx);
                            }
                            return;
                        }
                        ws.overview.as_mut(cx).mistakes = Some(m);
                    }
                    Err(err) => {
                        ws.overview.as_mut(cx).mistakes_error =
                            Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Reconcile the collection badge after leaving a deck, without fetching reports or mistakes.
    pub(super) fn refresh_study_counts(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move { facade.study_overview().await });
        self.overview_read = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                let mut ov = ws.overview.as_mut(cx);
                ov.summary_loading = false;
                ov.mistakes_loading = false;
                match res {
                    Ok(summary) => {
                        ov.summary = Some(summary);
                        ov.summary_error = None;
                    }
                    Err(err) => ov.summary_error = Some(err),
                }
                drop(ov);
                cx.notify();
            });
        }));
    }

    pub(super) fn save_new_cards_per_day(
        &mut self,
        value: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = clamp_new_cards_per_day(value);
        self.overview.update(cx, |state, cx| {
            state.sync_new_cards_input(clamped, window, cx)
        });
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut overview = self.overview.as_mut(cx);
            overview.saving_preferences = true;
            overview.preferences_notice = None;
            overview.summary_error = None;
        }
        let locale = current_locale(cx);
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            let saved = facade
                .update_learning_preferences(LearningPreferences {
                    new_cards_per_day: clamped,
                })
                .await?;
            let summary = facade.study_overview().await.ok();
            Ok::<_, neondojo::domain_error::DomainError>((saved, summary))
        });

        cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.overview.as_mut(cx).saving_preferences = false;
                match res {
                    Ok((prefs, summary)) => {
                        ws.overview.as_mut(cx).new_cards_per_day =
                            clamp_new_cards_per_day(prefs.new_cards_per_day);
                        if let Some(s) = summary {
                            ws.overview.as_mut(cx).summary = Some(s);
                        }
                        ws.overview.as_mut(cx).preferences_notice =
                            Some(I18n::t(locale, "play-mode", "thresholdSaved").to_string());
                    }
                    Err(err) => {
                        ws.overview.as_mut(cx).summary_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Follows My player profile until the user picks a player. Without one, an
    /// empty selection falls back to the player name from Settings.
    /// Returns whether the selection changed and its data must be reloaded.
    pub(super) fn adopt_default_player(
        &mut self,
        resolved: Option<&str>,
        players: &[String],
    ) -> bool {
        if self.player_chosen_manually {
            return false;
        }
        let player = match resolved {
            Some(player) => player.to_string(),
            None if self.selected_player.is_empty() => {
                default_study_player(&self.configured_player, players)
            }
            None => return false,
        };
        if player.is_empty() || player == self.selected_player {
            return false;
        }
        self.selected_player = player;
        true
    }

    pub(super) fn set_selected_player(&mut self, player: String, cx: &mut Context<Self>) {
        if self.selected_player == player {
            return;
        }
        self.player_chosen_manually = true;
        self.selected_player = player.clone();
        update_local_ui_state(cx, |s| {
            s.study.selected_player = (!player.trim().is_empty()).then_some(player);
        });
        self.load_overview(cx);
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn set_independent_only(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.independent_only = checked;
        update_local_ui_state(cx, |s| s.study.independent_only = checked);
        self.load_overview(cx);
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn load_databases(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let read = TokioBridge::read(cx, move || async move { facade.list_databases().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(dbs)) = read.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.mistakes.as_mut(cx).databases = dbs.into();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn select_flashcard_deck(&mut self, deck_id: String, cx: &mut Context<Self>) {
        {
            let mut cards = self.flashcards.as_mut(cx);
            cards.selected_deck = deck_id.clone();
            cards.deck_auto_sync = None;
            cards.page = 1;
            cards.preview_card_id = None;
            cards.preview_answer = None;
        }
        update_local_ui_state(cx, |s| s.study.deck_id = deck_id);
        self.load_selected_deck(cx);
    }

    fn load_selected_deck(&mut self, cx: &mut Context<Self>) {
        self.load_cards_only(cx);
        let deck_id = self
            .flashcards
            .read(cx)
            .selected_deck_record()
            .map(|deck| deck.id);
        if let Some(deck_id) = deck_id {
            self.load_deck_auto_sync(deck_id, cx);
        } else {
            self.auto_sync_task = None;
            self.flashcards.as_mut(cx).deck_auto_sync = None;
        }
    }

    pub(super) fn load_decks_and_cards(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.flashcards.as_mut(cx).decks_loading = true;
        // The saved deck can come from another library. Until the list confirms
        // it belongs to this one, its cards and Anki settings wait.
        let cards = self.flashcards.read(cx);
        let selected = cards.selected_deck_uuid();
        let pending = cards.needs_deck_lookup();
        self.load_selected_deck(cx);
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move {
            let decks = facade.list_decks().await;
            let topics = facade.list_card_topics().await;
            let tags = facade.suggest_card_tags().await;
            let transfer_hist = facade.transfer_practice_history().await;
            (decks, topics, tags, transfer_hist)
        });

        self.decks_load_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).decks_loading = false;
                let (decks, topics, tags, transfer_hist) = match result {
                    Ok(metadata) => metadata,
                    Err(err) => {
                        ws.flashcards.as_mut(cx).decks_error =
                            Some(format_task_interruption(locale, &err));
                        cx.notify();
                        return;
                    }
                };
                // A failed list keeps what was loaded before and reports the first failure,
                // instead of showing an empty list as if nothing existed.
                let mut first_error = None;
                let mut keep = |err: DomainError| {
                    first_error.get_or_insert_with(|| format_domain_error(locale, &err));
                };
                match decks {
                    Ok(list) => {
                        ws.flashcards.as_mut(cx).decks = list;
                        let cards = ws.flashcards.read(cx);
                        // A newer selection owns its own page request.
                        if cards.selected_deck_uuid() == selected {
                            if cards.needs_deck_lookup() {
                                ws.select_flashcard_deck(ALL_CARDS_DECK.into(), cx);
                            } else if pending {
                                ws.load_selected_deck(cx);
                            }
                        }
                    }
                    Err(err) => keep(err),
                }
                {
                    let mut flashcards = ws.flashcards.as_mut(cx);
                    match topics {
                        Ok(list) => flashcards.saved_topics = list,
                        Err(err) => keep(err),
                    }
                    match tags {
                        Ok(list) => flashcards.suggested_tags = list,
                        Err(err) => keep(err),
                    }
                }
                match transfer_hist {
                    Ok(list) => ws.practice_round.as_mut(cx).transfer_history = list,
                    Err(err) => keep(err),
                }
                ws.flashcards.as_mut(cx).decks_error = first_error;
                cx.notify();
            });
        }));
    }

    pub(super) fn load_cards_only(&mut self, cx: &mut Context<Self>) {
        self.load_card_page(false, cx);
    }

    pub(super) fn load_card_page(&mut self, reuse_count: bool, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let waiting;
        {
            let mut flashcards = self.flashcards.as_mut(cx);
            // The deck list callback loads the page with the filters set by then.
            waiting = flashcards.decks_loading && flashcards.needs_deck_lookup();
            flashcards.cards_loading = !waiting;
            flashcards.cards_error = None;
        }
        self.card_count_task = None;
        // Also while waiting: an earlier page belongs to another selection.
        self.cards_load_gen = self.cards_load_gen.wrapping_add(1);
        if waiting {
            self.flashcards.as_mut(cx).counting = false;
            return;
        }
        let seq = self.cards_load_gen;
        let locale = current_locale(cx);
        let cards = self.flashcards.read(cx);
        let query = cards.filters.to_query(
            &cards.selected_deck,
            cards.page,
            Some(cards.page_size as i64),
        );
        let scope = (cards.selected_deck.clone(), cards.filters.clone());
        let cached = cards
            .card_page
            .as_ref()
            .filter(|_| {
                reuse_count
                    && !cards.counting
                    && cards.filters.status.is_none()
                    && cards.count_scope.as_ref() == Some(&scope)
            })
            .map(|page| page.total);
        let end = (cards.page * cards.page_size) as i64;
        let paged = cards.page > 1;
        let count_facade = facade.clone();
        let count_query = query.clone();

        let order = crate::ui::table::Layout::new("study-card-browser-table", cx).sort();
        let sort = order.and_then(|(column, descending)| {
            use neondojo::learning::CardTableSort;
            match column {
                1 => Some((CardTableSort::Question, descending)),
                2 => Some((CardTableSort::DueAt, descending)),
                3 => Some((CardTableSort::ReviewCount, descending)),
                4 => Some((CardTableSort::Tags, descending)),
                _ => None,
            }
        });
        let read = TokioBridge::read(
            cx,
            move || async move { facade.card_window(query, sort).await },
        );
        self.cards_load_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.cards_load_gen != seq {
                    return;
                }
                ws.flashcards.as_mut(cx).cards_loading = false;
                ws.flashcards.as_mut(cx).counting = false;
                match res {
                    Ok(mut page) => {
                        if paged && page.items.is_empty() {
                            ws.flashcards.as_mut(cx).page = 1;
                            ws.load_cards_only(cx);
                            cx.notify();
                            return;
                        }
                        if page.total > end {
                            if let Some(total) = cached.filter(|&n| n >= page.total) {
                                page.total = total;
                            } else {
                                ws.flashcards.as_mut(cx).counting = true;
                                ws.count_matches(count_facade, count_query, seq, cx);
                            }
                        }
                        ws.flashcards
                            .as_mut(cx)
                            .selection
                            .refresh_from_page(&page.items);
                        ws.flashcards.as_mut(cx).count_scope = Some(scope);
                        ws.flashcards.as_mut(cx).set_page(page);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).cards_error = Some(err);
                    }
                }
                ws.flashcards.update(cx, |state, cx| {
                    state.sync_preview_visuals(
                        ws.visible
                            && ws.active_tab == StudyTab::Flashcards
                            && !ws.fsrs.read(cx).active,
                        cx,
                    )
                });
                cx.notify();
            });
        }));
    }

    fn count_matches(
        &mut self,
        facade: BackendFacade,
        query: neondojo::learning::CardQuery,
        seq: u64,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move { facade.count_cards(query).await });
        self.card_count_task = Some(cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if seq != ws.cards_load_gen {
                    return;
                }
                let mut cards = ws.flashcards.as_mut(cx);
                cards.counting = false;
                match result {
                    Ok(n) => {
                        if let Some(page) = &mut cards.card_page {
                            page.total = n;
                        }
                    }
                    Err(message) => {
                        cards.count_scope = None;
                        cards.transfer_error = Some(message);
                    }
                }
                drop(cards);
                cx.notify();
            });
        }));
    }

    pub(super) fn load_deck_auto_sync(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.auto_sync_gen = self.auto_sync_gen.wrapping_add(1);
        let seq = self.auto_sync_gen;
        let read = TokioBridge::read(cx, move || async move {
            facade.get_anki_auto_sync(deck_id).await.ok()
        });
        self.auto_sync_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(settings) = read.await {
                let _ = this.update(cx, |ws, cx| {
                    if ws.auto_sync_gen == seq
                        && ws.flashcards.read(cx).selected_deck_uuid() == Some(deck_id)
                    {
                        ws.flashcards.as_mut(cx).deck_auto_sync = settings;
                        cx.notify();
                    }
                });
            }
        }));
    }

    pub(super) fn load_history(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let seq = self.history.as_mut(cx).begin_refresh();
        cx.notify();
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            let mistakes = facade.list_mistake_practice_history().await;
            let similar = facade.list_similar_practice_history(None).await;
            let transfer = facade.transfer_practice_history().await;
            (mistakes, similar, transfer)
        });
        self.history_load_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.history.read(cx).generation != seq {
                    return;
                }
                ws.history.as_mut(cx).loading = false;
                let (mistakes, similar, transfer) = match result {
                    Ok(lists) => lists,
                    Err(err) => {
                        ws.history.as_mut(cx).error = Some(format_task_interruption(locale, &err));
                        cx.notify();
                        return;
                    }
                };
                // Each failed list keeps what was shown before; the first failure is reported.
                let mut first_error = None;
                let mut keep = |err: DomainError| {
                    first_error.get_or_insert_with(|| format_domain_error(locale, &err));
                };
                match mistakes {
                    Ok(h) => ws.history.as_mut(cx).mistake_days = h.items,
                    Err(err) => keep(err),
                }
                match similar {
                    Ok(sim) => ws
                        .history
                        .update(cx, |state, cx| state.apply_similar_page(sim, false, cx)),
                    Err(err) => keep(err),
                }
                match transfer {
                    Ok(tr) => ws.history.as_mut(cx).transfer_rounds = tr,
                    Err(err) => keep(err),
                }
                ws.history.as_mut(cx).error = first_error;
                cx.notify();
            });
        }));
    }

    pub(super) fn load_more_similar_history(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.history.read(cx).next_similar_page() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut history = self.history.as_mut(cx);
            history.loading_more_similar = true;
            history.similar_more_error = None;
        }
        cx.notify();
        let seq = self.history.read(cx).generation;
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move {
            facade.list_similar_practice_history(Some(cursor)).await
        });
        cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                ws.history
                    .update(cx, |state, cx| state.finish_more_similar(seq, result, cx));
                cx.notify();
            });
        })
        .detach();
    }
}
