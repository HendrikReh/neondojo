//! Deck review actions, from fetching the next due card to grading its shared FSRS schedule.
use super::StudyWorkspace;
use super::common::{StudyTab, update_local_ui_state};
use crate::i18n::{current_locale, format_domain_error};
use crate::tokio_bridge::TokioBridge;
use gpui_kit::Context;
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::learning::{CardAttemptRequest, Rating, ReviewCard};
use uuid::Uuid;

fn review_result<T>(
    result: Result<Result<T, DomainError>, tokio::task::JoinError>,
) -> Result<T, DomainError> {
    result.map_err(|err| DomainError::new(ErrorKind::Internal, err.to_string()))?
}

impl StudyWorkspace {
    pub(super) fn start_fsrs_study(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        self.active_tab = StudyTab::Flashcards;
        self.practice_round.as_mut(cx).round = None;
        self.flashcards.as_mut(cx).selected_deck = deck_id.to_string();
        update_local_ui_state(cx, |s| s.study.deck_id = deck_id.to_string());

        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Deck".into());

        self.fsrs.update(cx, |review, cx| {
            review.stop(cx);
            review.active = true;
            review.deck_id = Some(deck_id);
            review.deck_name = deck_name;
            review.last_review = None;
            review.conflict_notice = None;
        });
        self.fsrs_action_gen = self.fsrs_action_gen.wrapping_add(1);
        self.fsrs_action_task = None;
        self.load_next_fsrs_card(cx);
        self.sync_anki_webview_visibility(cx);
        cx.notify();
    }

    pub(super) fn load_next_fsrs_card(&mut self, cx: &mut Context<Self>) {
        let Some(deck_id) = self.fsrs.read(cx).deck_id else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut fsrs = self.fsrs.as_mut(cx);
            fsrs.loading = true;
            fsrs.error = None;
        }
        self.fsrs_next_gen = self.fsrs_next_gen.wrapping_add(1);
        let seq = self.fsrs_next_gen;
        let locale = current_locale(cx);
        let facade_for_turns = facade.clone();

        let read = TokioBridge::read(
            cx,
            move || async move { facade.next_fsrs_card(deck_id).await },
        );
        self.fsrs_next_task = Some(cx.spawn(async move |this, cx| {
            let res = review_result(read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.fsrs_next_gen != seq
                    || !ws.fsrs.read(cx).active
                    || ws.fsrs.read(cx).deck_id != Some(deck_id)
                {
                    return;
                }
                match res {
                    Ok(next) => {
                        ws.fsrs.update(cx, |state, cx| {
                            state.apply_next_card(next, Some(&facade_for_turns), cx)
                        });
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) => {
                        let mut fsrs = ws.fsrs.as_mut(cx);
                        fsrs.loading = false;
                        fsrs.error = Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn handle_fsrs_board_click(&mut self, point: i32, cx: &mut Context<Self>) {
        if !self.fsrs.read(cx).active || self.fsrs.read(cx).effective_revealed().is_some() {
            return;
        }
        if self
            .fsrs
            .as_mut(cx)
            .checker
            .as_mut()
            .is_some_and(|ctrl| ctrl.handle_point_click(point))
        {
            self.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }
    }

    pub(super) fn reveal_fsrs_card(&mut self, cx: &mut Context<Self>) {
        if !self.fsrs.read(cx).can_answer() {
            return;
        }
        let Some(deck_id) = self.fsrs.read(cx).deck_id else {
            return;
        };
        let Some(card) = self.fsrs.read(cx).current_card().cloned() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.fsrs.as_mut(cx).busy = true;
        cx.notify();
        self.fsrs.as_mut(cx).error = None;
        self.fsrs_action_gen = self.fsrs_action_gen.wrapping_add(1);
        let seq = self.fsrs_action_gen;
        let card_id = card.id;
        let locale = current_locale(cx);

        let task = TokioBridge::write(cx, move || async move {
            facade.reveal_fsrs_card(card.id, card.version).await
        });
        self.fsrs_action_task = Some(cx.spawn(async move |this, cx| {
            let res = review_result(task.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.fsrs_action_gen != seq
                    || !ws.fsrs.read(cx).active
                    || ws.fsrs.read(cx).deck_id != Some(deck_id)
                    || ws.fsrs.read(cx).current_card().map(|c| c.id) != Some(card_id)
                {
                    return;
                }
                match res {
                    Ok(rev) => {
                        ws.fsrs
                            .update(cx, |state, cx| state.apply_revealed(rev, cx));
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) if err.kind == ErrorKind::Conflict => {
                        ws.fsrs.update(cx, |state, cx| {
                            state.handle_conflict_reload(format_domain_error(locale, &err), cx)
                        });
                        ws.load_next_fsrs_card(cx);
                    }
                    Err(err) => {
                        let mut fsrs = ws.fsrs.as_mut(cx);
                        fsrs.busy = false;
                        fsrs.error = Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn check_fsrs_answer(&mut self, cx: &mut Context<Self>) {
        if !self.fsrs.read(cx).can_answer() {
            return;
        }
        let Some(deck_id) = self.fsrs.read(cx).deck_id else {
            return;
        };
        let Some(card) = self.fsrs.read(cx).current_card().cloned() else {
            return;
        };
        let Some(answer) = self.fsrs.read(cx).build_pending_answer() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let request_id = self
            .fsrs
            .as_mut(cx)
            .idempotency
            .attempt_request_id(card.id, card.version);
        self.fsrs.as_mut(cx).busy = true;
        cx.notify();
        self.fsrs.as_mut(cx).error = None;
        self.fsrs_action_gen = self.fsrs_action_gen.wrapping_add(1);
        let seq = self.fsrs_action_gen;
        let card_id = card.id;
        let locale = current_locale(cx);

        let task = TokioBridge::write(cx, move || async move {
            facade
                .submit_fsrs_attempt(
                    card.id,
                    CardAttemptRequest {
                        expected_version: card.version,
                        request_id,
                        answer,
                    },
                )
                .await
        });

        self.fsrs_action_task = Some(cx.spawn(async move |this, cx| {
            let res = review_result(task.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.fsrs_action_gen != seq
                    || !ws.fsrs.read(cx).active
                    || ws.fsrs.read(cx).deck_id != Some(deck_id)
                    || ws.fsrs.read(cx).current_card().map(|c| c.id) != Some(card_id)
                {
                    return;
                }
                match res {
                    Ok(attempted) => {
                        ws.fsrs
                            .update(cx, |state, cx| state.apply_attempt(attempted, cx));
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) if err.kind == ErrorKind::Conflict => {
                        ws.fsrs.update(cx, |state, cx| {
                            state.handle_conflict_reload(format_domain_error(locale, &err), cx)
                        });
                        ws.load_next_fsrs_card(cx);
                    }
                    Err(err) => {
                        let mut fsrs = ws.fsrs.as_mut(cx);
                        fsrs.busy = false;
                        fsrs.error = Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn submit_fsrs_rating(&mut self, rating: Rating, cx: &mut Context<Self>) {
        if !self.fsrs.read(cx).can_submit_rating() {
            return;
        }
        let Some(deck_id) = self.fsrs.read(cx).deck_id else {
            return;
        };
        let Some((card_id, session_id)) = self
            .fsrs
            .read(cx)
            .effective_revealed()
            .map(|r| (r.card_id, r.session_id))
        else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let request_id = self
            .fsrs
            .as_mut(cx)
            .idempotency
            .grade_request_id(session_id, rating);
        self.fsrs.as_mut(cx).busy = true;
        cx.notify();
        self.fsrs.as_mut(cx).error = None;
        self.fsrs_action_gen = self.fsrs_action_gen.wrapping_add(1);
        let seq = self.fsrs_action_gen;
        let locale = current_locale(cx);

        let task = TokioBridge::write(cx, move || async move {
            facade
                .submit_fsrs_grade(
                    card_id,
                    ReviewCard {
                        session_id,
                        request_id,
                        rating,
                    },
                )
                .await
        });

        self.fsrs_action_task = Some(cx.spawn(async move |this, cx| {
            let res = review_result(task.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.fsrs_action_gen != seq
                    || !ws.fsrs.read(cx).active
                    || ws.fsrs.read(cx).deck_id != Some(deck_id)
                    || ws.fsrs.read(cx).current_card().map(|c| c.id) != Some(card_id)
                {
                    return;
                }
                ws.fsrs.as_mut(cx).busy = false;
                match res {
                    Ok(result) => {
                        {
                            let mut fsrs = ws.fsrs.as_mut(cx);
                            fsrs.last_review = Some(result);
                            fsrs.conflict_notice = None;
                        }
                        ws.fsrs.as_mut(cx).idempotency.reset();
                        ws.load_next_fsrs_card(cx);
                        ws.load_overview(cx);
                    }
                    Err(err) if err.kind == ErrorKind::Conflict => {
                        ws.fsrs.update(cx, |state, cx| {
                            state.handle_conflict_reload(format_domain_error(locale, &err), cx)
                        });
                        ws.load_next_fsrs_card(cx);
                    }
                    Err(err) => {
                        ws.fsrs.as_mut(cx).error = Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        }));
    }
}
