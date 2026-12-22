//! Writes that the Flashcards browser starts directly.

use super::*;

impl StudyWorkspace {
    pub(super) fn create_deck(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let task = TokioBridge::write(cx, move || async move { facade.create_deck(name).await });
        self.finish_card_write(task, window, cx, |w, deck, window, cx| {
            w.flashcards.as_mut(cx).show_create_deck = false;
            let input = w.flashcards.read(cx).new_deck_input.clone();
            input.update(cx, |i, cx| i.set_value(String::new(), window, cx));
            w.flashcards.as_mut(cx).selected_deck = deck.id.to_string();
            update_local_ui_state(cx, |s| s.study.deck_id = deck.id.to_string());
            w.load_decks_and_cards(cx);
        });
    }

    /// Saves the current filters as a topic.
    pub(super) fn save_topic(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.flashcards
            .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
        let cards = self.flashcards.read(cx);
        let mut filter = cards.filters.to_query(&cards.selected_deck, 1, None);
        filter.page = None;
        let task = TokioBridge::write(cx, move || async move {
            facade.save_card_topic(SaveCardTopic { name, filter }).await
        });
        self.finish_card_write(task, window, cx, |w, topic, window, cx| {
            w.flashcards.as_mut(cx).saved_topics.push(topic);
            let input = w.flashcards.read(cx).topic_name_input.clone();
            input.update(cx, |i, cx| i.set_value(String::new(), window, cx));
        });
    }

    /// Adds a tag to the selected cards, or removes it from them.
    pub(super) fn edit_selection_tag(
        &mut self,
        add: bool,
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
        let (add, remove) = if add {
            (vec![tag], Vec::new())
        } else {
            (Vec::new(), vec![tag])
        };
        let req = EditCardTags { cards, add, remove };
        let task = TokioBridge::write(
            cx,
            move || async move { facade.update_card_tags(req).await },
        );
        self.finish_card_write(task, window, cx, |w, _, window, cx| {
            let input = w.flashcards.read(cx).edit_tag_input.clone();
            input.update(cx, |i, cx| i.set_value(String::new(), window, cx));
            w.load_cards_only(cx);
        });
    }

    /// Applies a finished write, or shows its error above the browser.
    fn finish_card_write<T: 'static>(
        &self,
        task: Task<Result<Result<T, DomainError>, tokio::task::JoinError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        saved: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let locale = current_locale(cx);
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(value)) => saved(w, value, window, cx),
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

    /// Shows the answer of the previewed card, or hides it again.
    pub(super) fn toggle_preview_answer(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.flashcards.read(cx).preview_answer.is_some() {
            self.flashcards.update(cx, |cards, cx| {
                cards.preview_answer = None;
                cards.sync_preview_visuals(true, cx);
            });
            cx.notify();
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.flashcards.as_mut(cx).preview_answer_loading = true;
        cx.notify();
        let read = TokioBridge::read(cx, move || async move { facade.preview_card(id).await });
        cx.spawn(async move |this, cx| {
            let res = read.await;
            let _ = this.update(cx, |w, cx| {
                w.flashcards.as_mut(cx).preview_answer_loading = false;
                if let Ok(Ok(ans)) = res
                    && w.flashcards.read(cx).preview_card_id == Some(id)
                {
                    w.flashcards.as_mut(cx).preview_answer = Some(ans);
                    w.flashcards.update(cx, |state, cx| {
                        state.sync_preview_visuals(
                            w.visible && w.active_tab == StudyTab::Flashcards,
                            cx,
                        )
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }
}
