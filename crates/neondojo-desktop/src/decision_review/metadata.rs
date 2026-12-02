use super::Review;
use crate::{
    i18n::current_locale,
    theme::NeonTheme,
    tokio_bridge::TokioBridge,
    ui::{
        action_button::{ActionButton, ActionButtonVariant},
        modal::{ModalBusyLock, ModalConfig, open_modal_dialog},
    },
};
use chrono::NaiveDate;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    component::{
        WindowExt,
        input::{Input, InputState},
    },
    div,
};
use neondojo::{
    decision_library::{DecisionLibrary, MatchDetails},
    domain_error::{DomainError, ErrorKind},
};
use neondojo_i18n::I18n;
use std::{sync::Arc, time::Instant};
use uuid::Uuid;

impl Review {
    pub(super) fn edit_match_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(db), Some(decision)) = (self.db.clone(), self.decision.as_ref()) else {
            return;
        };
        if self.busy {
            return;
        }
        let id = decision.played.match_uuid;
        self.busy = true;
        self.error = None;
        let work = TokioBridge::spawn_read(cx, {
            let db = db.clone();
            async move { db.match_details(id).await }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = work
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let review = this.clone();
            let _ = this.update_in(cx, |view, window, cx| {
                view.busy = false;
                match result {
                    Ok(details) => MatchDetailsEditor::open(review, db, id, details, window, cx),
                    Err(error) => view.fail(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

struct MatchDetailsEditor {
    review: WeakEntity<Review>,
    db: Arc<DecisionLibrary>,
    id: Uuid,
    version: i64,
    name: Entity<InputState>,
    date: Entity<InputState>,
    event: Entity<InputState>,
    busy: ModalBusyLock,
    error: Option<SharedString>,
}

impl MatchDetailsEditor {
    fn open(
        review: WeakEntity<Review>,
        db: Arc<DecisionLibrary>,
        id: Uuid,
        details: MatchDetails,
        window: &mut Window,
        cx: &mut App,
    ) {
        let busy = ModalBusyLock::new_entity(false, cx);
        let editor = cx.new(|cx| {
            let mut field =
                |value: String| cx.new(|cx| InputState::new(window, cx).default_value(value));
            Self {
                review,
                db,
                id,
                version: details.version,
                name: field(details.display_name),
                date: field(
                    details
                        .played_on
                        .map(|day| day.to_string())
                        .unwrap_or_default(),
                ),
                event: field(details.tournament.unwrap_or_default()),
                busy: busy.clone(),
                error: None,
            }
        });
        let title = I18n::t(current_locale(cx), "library", "editMatch");
        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(title).busy_lock(busy),
            move |_, _| editor.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> AnyElement>,
            None,
        );
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_busy_cx(cx) {
            return;
        }
        let locale = current_locale(cx);
        let date = self.date.read(cx).value();
        let date = date.trim();
        let played_on = if date.is_empty() {
            None
        } else if date.len() == 10
            && !date.starts_with("0000")
            && let Ok(day) = date.parse::<NaiveDate>()
            && day.to_string() == date
        {
            Some(day)
        } else {
            self.error = Some(I18n::t(locale, "decisionReview", "invalidMetadataDate").into());
            cx.notify();
            return;
        };
        let id = self.id;
        let db = self.db.clone();
        let storage = self
            .review
            .update(cx, |view, cx| {
                if view.busy
                    || !view
                        .db
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(active, &db))
                {
                    return None;
                }
                view.busy = true;
                cx.notify();
                Some(view.name)
            })
            .ok()
            .flatten();
        let Some(storage) = storage else {
            self.error = Some(I18n::t(locale, "decisionReview", "metadataConflict").into());
            cx.notify();
            return;
        };
        let update = MatchDetails {
            version: self.version,
            display_name: self.name.read(cx).value().to_string(),
            played_on,
            tournament: Some(self.event.read(cx).value().to_string()),
        };
        self.error = None;
        self.busy.set_busy_cx(true, cx);
        let start = Instant::now();
        let task = TokioBridge::write(cx, move || async move {
            db.update_match_details(id, update).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update_in(cx, |editor, window, cx| {
                let _ = editor.review.update(cx, |view, cx| {
                    view.busy = false;
                    cx.notify();
                });
                editor.busy.set_busy_cx(false, cx);
                match result {
                    Ok(saved) => {
                        tracing::info!(
                            storage,
                            operation = "match_details_save",
                            version = saved.version,
                            elapsed_us = start.elapsed().as_micros() as u64,
                            "decision review"
                        );
                        window.close_dialog(cx);
                    }
                    Err(error) => {
                        let message =
                            match error.downcast_ref::<DomainError>().map(|error| error.kind) {
                                Some(ErrorKind::Conflict) => {
                                    I18n::t(locale, "decisionReview", "metadataConflict").to_owned()
                                }
                                Some(ErrorKind::UnprocessableEntity) => {
                                    I18n::t(locale, "decisionReview", "invalidMetadata").to_owned()
                                }
                                _ => error.to_string(),
                            };
                        editor.error = Some(message.into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for MatchDetailsEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let label = |key| I18n::t(locale, "library", key);
        let busy = self.busy.is_busy_cx(cx);
        let palette = NeonTheme::current_palette(cx);
        let field = |id, title, input| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(title)
                .child(Input::new(input).id(id).aria_label(title).disabled(busy))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(field("review-meta-name", label("matchName"), &self.name))
            .child(field("review-meta-date", label("played"), &self.date))
            .child(field("review-meta-event", label("tournament"), &self.event))
            .children(self.error.clone().map(|message| {
                div()
                    .id("review-meta-error")
                    .test_support()
                    .aria_label(message.clone())
                    .text_color(palette.danger_text)
                    .child(message)
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        ActionButton::new("review-meta-cancel")
                            .label(label("cancel"))
                            .disabled(busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("review-meta-save")
                            .label(label("save"))
                            .disabled(busy)
                            .variant(ActionButtonVariant::Primary)
                            .on_click(
                                cx.listener(|editor, _, window, cx| editor.submit(window, cx)),
                            ),
                    ),
            )
    }
}
