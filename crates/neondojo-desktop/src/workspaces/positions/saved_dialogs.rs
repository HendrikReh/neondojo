//! Modal dialog views for Saved Positions:
//! - [`SaveSearchDialogView`]: Save or update a named position search filter.
//! - [`PositionDeckTransferDialog`]: Analysis readiness pre-check + deck transfer
//!   with inline Create Deck and per-position outcome reporting.

use super::saved_positions::{SavedPositionsView, clone_saved_filter};
use super::{spawn_facade_read, spawn_facade_write};
use crate::i18n::{
    current_locale, format_domain_error, format_facade_task_result, format_task_interruption,
};
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::deck_picker::deck_picker;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::ModalBusyLock;
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    base::StyledExt,
    component::WindowExt,
    component::input::{Input, InputState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::domain_error::ErrorKind;
use neondojo::facade::BackendFacade;
use neondojo::learning::Deck;
use neondojo::position_browser::{
    CreatePositionFilter, PositionAnalysisReadiness, PositionFilterDefinition, SavedPositionFilter,
    UpdatePositionFilter,
};
use neondojo_i18n::{I18n, Param};
use std::collections::HashMap;
use uuid::Uuid;

// ── Save / Update Named Search Modal ─────────────────────────────────────────

pub(super) struct SaveSearchDialogView {
    facade: Option<BackendFacade>,
    definition: PositionFilterDefinition,
    active: Option<SavedPositionFilter>,
    name_input: Entity<InputState>,
    busy: ModalBusyLock,
    saving: bool,
    error: Option<SharedString>,
    parent: Entity<SavedPositionsView>,
}

impl SaveSearchDialogView {
    pub(super) fn new(
        facade: Option<BackendFacade>,
        definition: PositionFilterDefinition,
        active: Option<SavedPositionFilter>,
        busy: ModalBusyLock,
        parent: Entity<SavedPositionsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_name = active.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        let locale = current_locale(cx);
        let name_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(I18n::t(
                locale,
                "position-browser",
                "searchName",
            ));
            if !initial_name.is_empty() {
                s = s.default_value(initial_name);
            }
            s
        });
        Self {
            facade,
            definition,
            active,
            name_input,
            busy,
            saving: false,
            error: None,
            parent,
        }
    }

    fn submit(&mut self, update_existing: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let name = self.name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            window.close_dialog(cx);
            return;
        };
        self.saving = true;
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        let def = self.definition.clone();
        let active = self.active.as_ref().map(clone_saved_filter);

        let Some(task) = spawn_facade_write(cx, move || async move {
            if update_existing && let Some(existing) = active {
                facade
                    .update_saved_search(
                        existing.id,
                        UpdatePositionFilter {
                            name,
                            definition: def,
                            expected_version: existing.version,
                        },
                    )
                    .await
            } else {
                facade
                    .save_position_search(CreatePositionFilter {
                        name,
                        definition: def,
                    })
                    .await
            }
        }) else {
            self.saving = false;
            self.busy.set_busy_cx(false, cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.saving = false;
                view.busy.set_busy_cx(false, cx);
                let locale = current_locale(cx);
                match res {
                    Ok(Ok(saved)) => {
                        view.parent.update(cx, |parent, cx| {
                            parent.saved_searches.upsert_saved(saved);
                            cx.notify();
                        });
                        window.close_dialog(cx);
                    }
                    Ok(Err(err)) => {
                        if err.kind == ErrorKind::Conflict {
                            view.parent.update(cx, |parent, cx| {
                                parent.saved_searches.record_error(locale, &err);
                                cx.notify();
                            });
                        }
                        view.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(err) => {
                        view.error = Some(format_task_interruption(locale, &err).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for SaveSearchDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let name_empty = self.name_input.read(cx).value().trim().is_empty();
        let ent = cx.entity();

        div()
            .v_flex()
            .gap(px(12.0))
            .child(
                crate::ui::modal::dialog_card(p)
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(pb("searchName")),
                    )
                    .child(
                        Input::new(&self.name_input)
                            .id("save-search-name-input")
                            .disabled(self.saving),
                    ),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(
                    StatusBanner::new("save-search-error", BannerKind::Error, err).palette(p),
                )
            })
            .child(
                crate::ui::modal::dialog_footer_row(p)
                    .child(
                        ActionButton::new("save-search-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(self.saving)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child({
                        let ent_new = ent.clone();
                        let mut btn = ActionButton::new("save-search-new")
                            .icon(ActionIconName::Save)
                            .label(pb("saveNew"))
                            .disabled(name_empty || self.saving)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_new.update(cx, |v, cx| v.submit(false, window, cx));
                            });
                        if self.active.is_none() {
                            btn = btn.primary();
                        }
                        btn
                    })
                    .when(self.active.is_some(), |this| {
                        let ent_upd = ent.clone();
                        this.child(
                            ActionButton::new("save-search-update")
                                .icon(ActionIconName::Save)
                                .label(pb("updateSearch"))
                                .primary()
                                .disabled(name_empty || self.saving)
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    ent_upd.update(cx, |v, cx| v.submit(true, window, cx));
                                }),
                        )
                    }),
            )
    }
}

// ── Readiness Pre-check + Deck Transfer Dialog ───────────────────────────────

pub(super) struct PositionDeckTransferDialog {
    facade: Option<BackendFacade>,
    position_ids: Vec<Uuid>,
    names: HashMap<Uuid, String>,
    busy: ModalBusyLock,
    parent: Option<Entity<SavedPositionsView>>,

    readiness: Option<PositionAnalysisReadiness>,
    readiness_error: Option<SharedString>,
    checking: bool,

    decks: Vec<Deck>,
    selected_deck_id: Option<Uuid>,
    new_deck_input: Entity<InputState>,
    transferring: bool,
    creating_deck: bool,
    error: Option<SharedString>,
}

impl PositionDeckTransferDialog {
    pub(super) fn new(
        facade: Option<BackendFacade>,
        position_ids: Vec<Uuid>,
        names: HashMap<Uuid, String>,
        busy: ModalBusyLock,
        parent: Option<Entity<SavedPositionsView>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let new_deck_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(locale, "position-browser", "deckName"))
        });
        let mut view = Self {
            facade,
            position_ids,
            names,
            busy,
            parent,
            readiness: None,
            readiness_error: None,
            checking: false,
            decks: Vec::new(),
            selected_deck_id: None,
            new_deck_input,
            transferring: false,
            creating_deck: false,
            error: None,
        };
        view.load_initial(cx);
        view
    }

    fn load_initial(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.checking = true;
        self.readiness_error = None;
        let ids = self.position_ids.clone();
        let Some(task) = spawn_facade_read(cx, move || async move {
            let ready = facade.position_analysis_readiness(ids).await;
            let decks = facade.list_decks().await;
            (ready, decks)
        }) else {
            self.checking = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.checking = false;
                let locale = current_locale(cx);
                let (ready_res, decks_res) = match res {
                    Ok(results) => results,
                    Err(err) => {
                        view.readiness_error = Some(format_task_interruption(locale, &err).into());
                        cx.notify();
                        return;
                    }
                };
                match ready_res {
                    Ok(summary) => view.readiness = Some(summary),
                    Err(err) => {
                        view.readiness_error = Some(format_domain_error(locale, &err).into());
                    }
                }
                if let Ok(decks) = decks_res {
                    if view.selected_deck_id.is_none() {
                        view.selected_deck_id = decks.first().map(|d| d.id);
                    }
                    view.decks = decks;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn create_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating_deck || self.transferring {
            return;
        }
        let name = self.new_deck_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.creating_deck = true;
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        let Some(task) =
            spawn_facade_write(cx, move || async move { facade.create_deck(name).await })
        else {
            self.creating_deck = false;
            self.busy.set_busy_cx(false, cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.creating_deck = false;
                view.busy.set_busy_cx(false, cx);
                match format_facade_task_result(current_locale(cx), res) {
                    Ok(deck) => {
                        view.selected_deck_id = Some(deck.id);
                        view.decks.push(deck);
                        view.new_deck_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                    }
                    Err(err) => {
                        view.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn transfer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck_id) = self.selected_deck_id else {
            return;
        };
        if self.transferring || self.creating_deck {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            window.close_dialog(cx);
            return;
        };
        self.transferring = true;
        self.busy.set_busy_cx(true, cx);
        self.error = None;
        let ids = self.position_ids.clone();
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.add_positions_to_deck(deck_id, ids).await
        }) else {
            self.transferring = false;
            self.busy.set_busy_cx(false, cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.transferring = false;
                view.busy.set_busy_cx(false, cx);
                match format_facade_task_result(current_locale(cx), res) {
                    Ok(outcome) => {
                        let names = view.names.clone();
                        if let Some(parent) = &view.parent {
                            parent.update(cx, |parent, cx| {
                                parent.transfer_outcome = Some((outcome, names));
                                parent.load_page(parent.page, cx);
                                cx.notify();
                            });
                        }
                        window.close_dialog(cx);
                    }
                    Err(err) => {
                        view.error = Some(err.into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for PositionDeckTransferDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let ent = cx.entity();

        let total = self.position_ids.len() as i64;
        let ready = self
            .readiness
            .as_ref()
            .map_or(0, |r| (total - r.analysis_required - r.unavailable).max(0));
        let first_needed = self
            .readiness
            .as_ref()
            .and_then(|r| r.first_analysis_required);
        let disabled = self.transferring || self.creating_deck;

        let mut body = div().v_flex().gap(px(12.0));

        if let Some(err) = self.readiness_error.clone() {
            let ent_r = ent.clone();
            body = body.child(
                StatusBanner::new("transfer-readiness-err", BannerKind::Error, err)
                    .palette(p)
                    .on_retry(pb("retrySimilar"), move |_, _, cx| {
                        ent_r.update(cx, |v, cx| v.load_initial(cx));
                    }),
            );
        } else if self.checking {
            body = body.child(
                div()
                    .text_body()
                    .text_color(p.muted)
                    .child(pb("checkingAnalysis")),
            );
        } else if let Some(summary) = &self.readiness {
            if ready == 0 {
                body = body.child(
                    StatusBanner::new("transfer-none-ready", BannerKind::Warning, pb("noneReady"))
                        .palette(p),
                );
            }
            if summary.analysis_required > 0 {
                body = body.child(div().text_body().text_color(p.warning_text).child(
                    I18n::format(
                        locale,
                        "position-browser",
                        "needsLocalAnalysis",
                        &[
                            ("count", Param::from(summary.analysis_required)),
                            ("total", Param::from(total)),
                        ],
                    ),
                ));
            }
            if summary.unavailable > 0 {
                body = body.child(div().text_meta().text_color(p.muted).child(I18n::format(
                    locale,
                    "position-browser",
                    "unavailablePositions",
                    &[("count", Param::from(summary.unavailable))],
                )));
            }
        }

        if ready > 0 {
            let deck_list = deck_picker(
                "transfer-deck-picker",
                &self.decks,
                self.selected_deck_id,
                disabled,
                |view, id, _, _| view.selected_deck_id = Some(id),
                window,
                cx,
            );

            body = body
                .child(crate::ui::modal::dialog_card(p).child(deck_list))
                .child(
                    crate::ui::modal::dialog_section_card(pb("createDeck"), None, p).child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.new_deck_input)
                                        .id("transfer-new-deck-in")
                                        .disabled(disabled),
                                ),
                            )
                            .child({
                                let ent_cr = ent.clone();
                                ActionButton::new("transfer-create-deck-btn")
                                    .icon(ActionIconName::Add)
                                    .label(pb("createDeck"))
                                    .disabled(
                                        disabled
                                            || self
                                                .new_deck_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .is_empty(),
                                    )
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        ent_cr.update(cx, |v, cx| v.create_deck(window, cx));
                                    })
                            }),
                    ),
                );
        }

        if let Some(err) = self.error.clone() {
            body = body.child(
                StatusBanner::new("transfer-submit-error", BannerKind::Error, err).palette(p),
            );
        }

        // Action footer
        body = body.child(
            crate::ui::modal::dialog_footer_row(p)
                .child(
                    ActionButton::new("transfer-cancel-btn")
                        .label(I18n::t(locale, "library", "cancel"))
                        .disabled(disabled)
                        .palette(p)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .when(ready > 0, |this| {
                    let ent_go = ent.clone();
                    let lbl = if self.transferring {
                        pb("transfer").to_string()
                    } else if ready == 1 {
                        pb("addOne").to_string()
                    } else {
                        I18n::format(
                            locale,
                            "position-browser",
                            "addCount",
                            &[("count", Param::from(ready))],
                        )
                    };
                    this.child(
                        ActionButton::new("transfer-confirm-btn")
                            .icon(ActionIconName::Add)
                            .label(lbl)
                            .primary()
                            .disabled(disabled || self.selected_deck_id.is_none())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_go.update(cx, |v, cx| v.transfer(window, cx));
                            }),
                    )
                })
                .when(
                    ready == 0 && first_needed.is_some() && self.parent.is_some(),
                    |this| {
                        let pid = first_needed.unwrap();
                        let parent = self.parent.clone().unwrap();
                        this.child(
                            ActionButton::new("transfer-open-analysis-btn")
                                .icon(ActionIconName::Analysis)
                                .label(pb("openAnalysis"))
                                .primary()
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    parent.update(cx, |p_view, cx| {
                                        p_view.open_position_by_id(pid, cx)
                                    });
                                }),
                        )
                    },
                ),
        );

        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::modal::open_library_dialog;
    use gpui_kit::{AnyElement, App, Role, WindowOptions, test::TestWindowExt};

    fn deck(name: &str) -> Deck {
        Deck {
            id: Uuid::new_v4(),
            name: name.into(),
            card_count: 1,
            due_count: 0,
            review_due_count: 0,
            new_count: 0,
            today_due_count: 0,
            version: 1,
            created_at: chrono::Utc::now(),
        }
    }

    #[gpui_kit::test]
    async fn interrupted_tasks_unlock_the_saved_position_dialogs(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, parent, facade) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            let (window, parent) =
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| SavedPositionsView::new(None, window, cx))
                })
                .unwrap();
            let facade = crate::app_context::connect_interrupted_test_backend(cx);
            (window, parent, facade)
        });
        let message = I18n::t(neondojo_i18n::Locale::En, "app", "error.taskInterrupted");
        let (transfer_busy, save_busy) = cx.update(|cx| {
            (
                ModalBusyLock::new_entity(false, cx),
                ModalBusyLock::new_entity(false, cx),
            )
        });
        let (transfer, save) = cx
            .update_window(window, |_, window, cx| {
                (
                    cx.new(|cx| {
                        PositionDeckTransferDialog::new(
                            Some(facade.clone()),
                            vec![Uuid::new_v4()],
                            HashMap::new(),
                            transfer_busy.clone(),
                            Some(parent.clone()),
                            window,
                            cx,
                        )
                    }),
                    cx.new(|cx| {
                        SaveSearchDialogView::new(
                            Some(facade),
                            PositionFilterDefinition::default(),
                            None,
                            save_busy.clone(),
                            parent,
                            window,
                            cx,
                        )
                    }),
                )
            })
            .unwrap();
        cx.read(|cx| assert!(transfer.read(cx).checking));
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!transfer.read(cx).checking);
            assert_eq!(transfer.read(cx).readiness_error.as_deref(), Some(message));
        });

        cx.update_window(window, |_, window, cx| {
            transfer.update(cx, |view, cx| {
                view.new_deck_input
                    .update(cx, |input, cx| input.set_value("Openings", window, cx));
                view.create_deck(window, cx);
                assert!(view.creating_deck);
            });
            save.update(cx, |view, cx| {
                view.name_input
                    .update(cx, |input, cx| input.set_value("Blunders", window, cx));
                view.submit(false, window, cx);
                assert!(view.saving);
            });
            assert!(transfer_busy.is_busy_cx(cx) && save_busy.is_busy_cx(cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!transfer.read(cx).creating_deck && !save.read(cx).saving);
            assert!(!transfer_busy.is_busy_cx(cx) && !save_busy.is_busy_cx(cx));
            assert_eq!(transfer.read(cx).error.as_deref(), Some(message));
            assert_eq!(save.read(cx).error.as_deref(), Some(message));
        });

        cx.update_window(window, |_, window, cx| {
            transfer.update(cx, |view, cx| {
                view.selected_deck_id = Some(Uuid::new_v4());
                view.transfer(window, cx);
                assert!(view.transferring && view.error.is_none());
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!transfer.read(cx).transferring && !transfer_busy.is_busy_cx(cx));
            assert_eq!(transfer.read(cx).error.as_deref(), Some(message));
        });
    }

    #[gpui_kit::test]
    async fn position_deck_picker_switches_to_search_and_keeps_the_chosen_deck(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let picker = "transfer-deck-picker";
        let (window, parent) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SavedPositionsView::new(None, window, cx))
            })
            .unwrap()
        });
        let dialog = cx
            .update_window(window, |_, window, cx| {
                let busy = ModalBusyLock::new_entity(false, cx);
                let dialog = cx.new(|cx| {
                    PositionDeckTransferDialog::new(
                        None,
                        vec![Uuid::new_v4()],
                        HashMap::new(),
                        busy.clone(),
                        Some(parent),
                        window,
                        cx,
                    )
                });
                let body = dialog.clone();
                open_library_dialog(
                    window,
                    cx,
                    "Add to deck",
                    busy,
                    move |_, _| body.clone().into_any_element(),
                    None::<fn(&mut Window, &mut App) -> AnyElement>,
                );
                window.render_frame(cx);
                assert!(window.try_find(picker).is_none());
                dialog.update(cx, |view, cx| {
                    view.readiness = Some(PositionAnalysisReadiness {
                        analysis_required: 0,
                        unavailable: 0,
                        first_analysis_required: None,
                    });
                    view.decks = ["Openings", "Blitz", "Holding", "Race"].map(deck).into();
                    view.selected_deck_id = Some(view.decks[0].id);
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(
                    window
                        .within(picker)
                        .find_all_by_role(Role::RadioButton)
                        .len(),
                    4
                );
                window.within(picker).click(1usize, cx);
                assert_eq!(
                    dialog.read(cx).selected_deck_id,
                    Some(dialog.read(cx).decks[1].id)
                );
                assert_eq!(
                    window
                        .within(picker)
                        .find_by_label("Blitz (1 card in deck)")
                        .checked(),
                    Some(true)
                );
                dialog.update(cx, |view, cx| {
                    let new_deck = deck("Bearoff");
                    view.selected_deck_id = Some(new_deck.id);
                    view.decks.push(new_deck);
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(
                    window.find(picker).value(),
                    Some("Bearoff (1 card in deck)")
                );
                window.click(picker, cx);
                window.input("hold", cx);
                dialog
            })
            .unwrap();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| {
            assert_eq!(
                dialog.read(cx).selected_deck_id,
                Some(dialog.read(cx).decks[4].id)
            );
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(picker).value(),
                Some("Holding (1 card in deck)")
            );
            assert_eq!(
                dialog.read(cx).selected_deck_id,
                Some(dialog.read(cx).decks[2].id)
            );
            assert!(window.has_active_dialog(cx));
            dialog.update(cx, |view, cx| {
                view.transferring = true;
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find(picker).disabled(), Some(true));
        })
        .unwrap();
    }
}
