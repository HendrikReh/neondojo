//! Modal dialog views for All Analyzed Decisions:
//! - [`DecisionDeckDialogView`]: Add single or page-batch decisions to a study deck.
//! - [`DecisionPracticeDialogView`]: Interactive up-to-20-errors practice modal.

use super::decision_search::{DecisionHitRow, DecisionSearchView};
use super::practice_board::{CheckerPracticeDraft, position_to_board_position};
use super::{spawn_facade_read, spawn_facade_write};
use crate::app_context::themed_board;
use crate::i18n::current_locale;
use crate::keybindings::{
    SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset, SplitterShrink,
    SplitterShrinkFast,
};
use crate::local_state::LocalUiState;
use crate::review::cube_details::{CubeDecisionDetailsView, CubeEquityUnit, CubeEvaluationData};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::deck_picker::deck_picker;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, ModalConfig, ModalSize, open_modal_dialog};
use crate::workspaces::study::common::{
    DEFAULT_STUDY_BOARD_WIDTH, MAX_STUDY_BOARD_WIDTH, MIN_STUDY_BOARD_WIDTH,
    MISTAKE_PRACTICE_CONTROLS_WIDTH, clamp_mistake_practice_board_width_for_viewport,
    clamp_study_board_width, mistake_practice_modal_width_px, study_board_height_px,
    update_local_ui_state,
};
use crate::workspaces::study::fsrs_review::{StudyBoardResizeProps, render_study_board_splitter};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::WindowExt,
    component::input::{Input, InputState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::facade::BackendFacade;
use neondojo::learning::{AddDecisionsResult, DecisionAddStatus, Deck};
use neondojo::match_analysis::CubeEquityUnit as BackendCubeEquityUnit;
use neondojo::model::Position;
use neondojo::practice::evaluation::{
    CubeOfferAction, CubeResponseAction, PracticeAnswer, PracticeEvaluation, PracticeVerdict,
};
use neondojo::recurring_mistakes::{
    MistakeAnswer, MistakeAttempt, MistakeAttemptRequest, MistakeReference,
};
use neondojo_board::{BoardEvent, BoardView, BoardViewMode};
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_equity, localize_decision};
use std::rc::Rc;
use uuid::Uuid;

// ── Add Decisions to Deck Dialog ─────────────────────────────────────────────

pub(super) struct DecisionDeckDialogView {
    facade: Option<BackendFacade>,
    references: Vec<MistakeReference>,
    busy: ModalBusyLock,
    parent: Entity<DecisionSearchView>,
    decks: Vec<Deck>,
    selected_deck_id: Option<Uuid>,
    new_deck_input: Entity<InputState>,
    submitting: bool,
    creating: bool,
    error: Option<SharedString>,
}

impl DecisionDeckDialogView {
    pub(super) fn new(
        facade: Option<BackendFacade>,
        references: Vec<MistakeReference>,
        busy: ModalBusyLock,
        parent: Entity<DecisionSearchView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = current_locale(cx);
        let new_deck_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(locale, "position-browser", "deckName"))
        });
        let mut view = Self {
            facade,
            references,
            busy,
            parent,
            decks: Vec::new(),
            selected_deck_id: None,
            new_deck_input,
            submitting: false,
            creating: false,
            error: None,
        };
        view.load_decks(cx);
        view
    }

    fn load_decks(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(task) = spawn_facade_read(cx, move || async move { facade.list_decks().await })
        else {
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let Ok(Ok(decks)) = task.await else {
                return;
            };
            let _ = weak.update(cx, |v, cx| {
                if v.selected_deck_id.is_none() {
                    v.selected_deck_id = decks.first().map(|d| d.id);
                }
                v.decks = decks;
                cx.notify();
            });
        })
        .detach();
    }

    fn create_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_deck_input.read(cx).value().trim().to_string();
        if name.is_empty() || self.creating || self.submitting {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.creating = true;
        self.error = None;
        let Some(task) =
            spawn_facade_write(cx, move || async move { facade.create_deck(name).await })
        else {
            self.creating = false;
            return;
        };
        self.busy
            .run_task(task, window, cx, |v: &mut Self, result, window, cx| {
                v.creating = false;
                match result {
                    Ok(deck) => {
                        v.selected_deck_id = Some(deck.id);
                        v.decks.push(deck);
                        v.new_deck_input
                            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
                    }
                    Err(failure) => v.error = Some(failure.message),
                }
            })
            .detach();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deck_id) = self.selected_deck_id else {
            return;
        };
        if self.submitting || self.creating {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            window.close_dialog(cx);
            return;
        };
        self.submitting = true;
        self.error = None;
        let refs = self.references.clone();
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.add_decisions_to_deck(deck_id, refs).await
        }) else {
            self.submitting = false;
            return;
        };
        self.busy
            .run_task(task, window, cx, |v: &mut Self, result, window, cx| {
                v.submitting = false;
                match result {
                    Ok(outcome) => {
                        let summary = format_decision_deck_outcome(current_locale(cx), &outcome);
                        v.parent.update(cx, |parent, cx| {
                            parent.deck_outcome_banner = Some(summary.into());
                            cx.notify();
                        });
                        window.close_dialog(cx);
                    }
                    Err(failure) => v.error = Some(failure.message),
                }
            })
            .detach();
    }
}

impl Render for DecisionDeckDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let disabled = self.submitting || self.creating;
        let ent = cx.entity();

        let decks_row = deck_picker(
            "ds-deck-picker",
            &self.decks,
            self.selected_deck_id,
            disabled,
            |view, id, _, _| view.selected_deck_id = Some(id),
            window,
            cx,
        );

        let add_lbl = if self.submitting {
            ds("addingDecisions").to_string()
        } else {
            I18n::format(
                locale,
                "decision-search",
                "addDecisions",
                &[("count", Param::from(self.references.len() as i64))],
            )
        };

        div()
            .v_flex()
            .gap(px(12.0))
            .child(crate::ui::modal::dialog_card(p).child(decks_row))
            .child(
                crate::ui::modal::dialog_section_card(pb("createDeck"), None, p).child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&self.new_deck_input)
                                    .id("ds-new-deck-in")
                                    .disabled(disabled),
                            ),
                        )
                        .child({
                            let ent_c = ent.clone();
                            ActionButton::new("ds-create-deck-btn")
                                .icon(ActionIconName::Add)
                                .label(pb("createDeck"))
                                .disabled(
                                    disabled
                                        || self.new_deck_input.read(cx).value().trim().is_empty(),
                                )
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    ent_c.update(cx, |v, cx| v.create_deck(window, cx));
                                })
                        }),
                ),
            )
            .when_some(self.error.clone(), |this, err| {
                this.child(StatusBanner::new("ds-deck-err", BannerKind::Error, err).palette(p))
            })
            .child(
                crate::ui::modal::dialog_footer_row(p)
                    .child(
                        ActionButton::new("ds-deck-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .disabled(disabled)
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child({
                        let ent_s = ent.clone();
                        ActionButton::new("ds-deck-submit")
                            .icon(ActionIconName::Add)
                            .label(add_lbl)
                            .primary()
                            .disabled(disabled || self.selected_deck_id.is_none())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_s.update(cx, |v, cx| v.submit(window, cx));
                            })
                    }),
            )
    }
}

/// Summary of adding decisions to a deck, shared with the player insights dialog.
pub(crate) fn format_decision_deck_outcome(locale: Locale, outcome: &AddDecisionsResult) -> String {
    let duplicate = outcome
        .items
        .iter()
        .filter(|i| i.status == DecisionAddStatus::Duplicate)
        .count() as i64;
    let unavailable = outcome
        .items
        .iter()
        .filter(|i| {
            matches!(
                i.status,
                DecisionAddStatus::Unavailable | DecisionAddStatus::NotFound
            )
        })
        .count() as i64;
    I18n::format(
        locale,
        "decision-search",
        "deckOutcome",
        &[
            ("added", Param::from(outcome.added)),
            ("updated", Param::from(outcome.updated)),
            ("duplicate", Param::from(duplicate)),
            ("unavailable", Param::from(unavailable)),
        ],
    )
}

// ── Launch Practice Modal (Up to 20 Errors from Current Page) ────────────────

enum DecisionPracticeOutcome {
    Attempt(Box<MistakeAttempt>),
    Revealed(MistakeAnswer),
}

#[derive(Clone)]
struct RoundQuestion {
    kind: String,
    position: Position,
    players: [String; 2],
    game_no: i32,
    event: i32,
    reference: MistakeReference,
}

pub(crate) struct DecisionPracticeDialogView {
    facade: Option<BackendFacade>,
    questions: Vec<RoundQuestion>,
    index: usize,
    board: Entity<BoardView>,
    board_width: u32,
    splitter_focus: FocusHandle,
    dragging_splitter: bool,
    drag_start_x: f32,
    drag_start_width: u32,
    checker_draft: Option<CheckerPracticeDraft>,
    outcome: Option<DecisionPracticeOutcome>,
    busy: ModalBusyLock,
    submitting: bool,
    error: Option<SharedString>,
    _board_sub: Subscription,
}

impl DecisionPracticeDialogView {
    pub(crate) fn open_modal(
        dialog: Entity<Self>,
        busy: ModalBusyLock,
        window: &mut Window,
        cx: &mut App,
    ) {
        let title = I18n::t(current_locale(cx), "recurring-mistakes", "practiceTitle");
        let width_view = dialog.clone();
        let cancel_view = dialog.clone();
        let body = dialog;
        let cfg = ModalConfig::new(title)
            .size(ModalSize::ExtraWide)
            .dynamic_width(move |window, cx| width_view.read(cx).modal_width_px(window))
            .on_request_close(Rc::new(move |_, window, cx| {
                let canceled = cancel_view.update(cx, |v, cx| v.cancel_drag(cx));
                if !canceled {
                    window.close_dialog(cx);
                }
            }))
            .busy_lock(busy);
        open_modal_dialog(
            window,
            cx,
            cfg,
            move |_, _| body.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            None,
        );
    }

    pub(crate) fn new(
        facade: Option<BackendFacade>,
        questions: Vec<DecisionHitRow>,
        busy: ModalBusyLock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let questions = questions
            .into_iter()
            .map(|row| RoundQuestion {
                kind: row.kind,
                position: row.position,
                players: row.players,
                game_no: row.reference.game_no,
                event: row.reference.decision_no,
                reference: row.reference,
            })
            .collect();
        Self::with_questions(facade, questions, busy, window, cx)
    }

    fn with_questions(
        facade: Option<BackendFacade>,
        questions: Vec<RoundQuestion>,
        busy: ModalBusyLock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let board = cx.new(|cx| themed_board("decision-practice-board", cx));

        let board_sub = cx.subscribe_in(&board, window, |this, _, event: &BoardEvent, _, cx| {
            if this.outcome.is_some() || this.submitting {
                return;
            }
            let Some(draft) = &mut this.checker_draft else {
                return;
            };
            match *event {
                BoardEvent::PointClicked(pt) => {
                    if draft.click_point(pt, this.submitting) {
                        this.sync_board(cx);
                    }
                }
                BoardEvent::SourceHovered(src) => {
                    if draft.set_hover(src) {
                        this.sync_board(cx);
                    }
                }
                BoardEvent::DiceClicked => {
                    if draft.swap_dice(this.submitting) {
                        this.sync_board(cx);
                    }
                }
                BoardEvent::CubeClicked => {}
                BoardEvent::RightClicked => {
                    if !this.submitting && draft.undo_step() {
                        this.sync_board(cx);
                    }
                }
            }
        });

        let initial_board_width = clamp_study_board_width(
            cx.try_global::<LocalUiState>()
                .and_then(|s| s.study_board_width)
                .unwrap_or(DEFAULT_STUDY_BOARD_WIDTH),
        );
        let mut view = Self {
            facade,
            questions,
            index: 0,
            board,
            board_width: initial_board_width,
            splitter_focus: cx.focus_handle(),
            dragging_splitter: false,
            drag_start_x: 0.0,
            drag_start_width: initial_board_width,
            checker_draft: None,
            outcome: None,
            busy,
            submitting: false,
            error: None,
            _board_sub: board_sub,
        };
        view.prepare_current_question(cx);
        view
    }

    fn effective_board_width(&self, window: &Window) -> u32 {
        let vp = window.viewport_size();
        clamp_mistake_practice_board_width_for_viewport(
            self.board_width,
            f32::from(vp.width),
            f32::from(vp.height),
        )
    }

    fn modal_width_px(&self, window: &Window) -> f32 {
        mistake_practice_modal_width_px(self.effective_board_width(window))
    }

    fn set_board_width(&mut self, width: u32, window: &Window) -> u32 {
        let vp = window.viewport_size();
        let next = clamp_mistake_practice_board_width_for_viewport(
            width,
            f32::from(vp.width),
            f32::from(vp.height),
        );
        self.board_width = next;
        next
    }

    fn adjust_board_width(&mut self, delta: i32, window: &Window, cx: &mut Context<Self>) {
        let base = self.effective_board_width(window);
        let target = (base as i32 + delta).max(MIN_STUDY_BOARD_WIDTH as i32) as u32;
        self.commit_board_width(target, window, cx);
    }

    fn commit_board_width(&mut self, width: u32, window: &Window, cx: &mut Context<Self>) {
        let next = self.set_board_width(width, window);
        update_local_ui_state(cx, |s| s.study_board_width = Some(next));
        cx.notify();
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if !self.dragging_splitter {
            return;
        }
        self.dragging_splitter = false;
        let width = clamp_study_board_width(self.board_width);
        update_local_ui_state(cx, |s| s.study_board_width = Some(width));
        cx.notify();
    }

    fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.dragging_splitter {
            return false;
        }
        self.dragging_splitter = false;
        self.board_width = self.drag_start_width;
        cx.notify();
        true
    }

    fn current(&self) -> Option<&RoundQuestion> {
        self.questions.get(self.index)
    }

    fn prepare_current_question(&mut self, cx: &mut Context<Self>) {
        self.outcome = None;
        self.error = None;
        if let Some(q) = self.current().cloned() {
            if q.kind == "checker" {
                self.checker_draft = Some(CheckerPracticeDraft::from_position_in_locale(
                    &q.position,
                    current_locale(cx),
                ));
            } else {
                self.checker_draft = None;
            }
            self.sync_board(cx);
        }
    }

    fn sync_board(&mut self, cx: &mut Context<Self>) {
        let Some(q) = self.current().cloned() else {
            return;
        };
        let (bp, interaction, preview) = if let Some(draft) = &self.checker_draft {
            let preview = self.outcome.as_ref().map(|o| {
                let best = match o {
                    DecisionPracticeOutcome::Attempt(a) => &a.evaluation.best,
                    DecisionPracticeOutcome::Revealed(r) => &r.best,
                };
                draft.project_notation_preview(best)
            });
            let inter = if self.outcome.is_none() {
                Some(draft.interaction_state(self.submitting))
            } else {
                None
            };
            (draft.board_position(), inter, preview)
        } else {
            (position_to_board_position(&q.position, true), None, None)
        };

        let pending_cube = q.kind == "cube_response";
        let white = q.players[0].clone();
        let black = q.players[1].clone();
        self.board.update(cx, |bv, cx| {
            bv.set_position(bp, cx);
            bv.set_players(white, black, cx);
            bv.set_cube_offer_pending(pending_cube, cx);
            bv.set_interaction(interaction, cx);
            let mode = if preview.is_some() {
                BoardViewMode::Arrows
            } else {
                BoardViewMode::Before
            };
            bv.set_preview(preview, mode, cx);
        });
        cx.notify();
    }

    fn submit_answer(
        &mut self,
        answer: PracticeAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(q) = self.current().cloned() else {
            return;
        };
        if self.submitting || self.outcome.is_some() {
            return;
        }
        self.error = None;
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let reference = q.reference;
        let Some(task) = spawn_facade_write(cx, move || async move {
            let attempt = facade
                .attempt_recurring_mistake(MistakeAttemptRequest { reference, answer })
                .await?;
            Ok(DecisionPracticeOutcome::Attempt(Box::new(attempt)))
        }) else {
            return;
        };
        self.submitting = true;
        self.busy
            .run_task(task, window, cx, |v: &mut Self, result, _, cx| {
                v.submitting = false;
                match result {
                    Ok(outcome) => {
                        v.outcome = Some(outcome);
                        v.sync_board(cx);
                    }
                    Err(failure) => v.error = Some(failure.message),
                }
            })
            .detach();
    }

    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.current().cloned() else {
            return;
        };
        if self.submitting || self.outcome.is_some() {
            return;
        }
        self.error = None;
        let reference = q.reference;
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.submitting = true;
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.reveal_recurring_mistake(&reference).await
        }) else {
            self.submitting = false;
            return;
        };
        self.busy
            .run_task(task, window, cx, |v: &mut Self, result, _, cx| {
                v.submitting = false;
                match result {
                    Ok(answer) => {
                        v.outcome = Some(DecisionPracticeOutcome::Revealed(answer));
                        v.sync_board(cx);
                    }
                    Err(failure) => v.error = Some(failure.message),
                }
            })
            .detach();
    }

    fn next_question(&mut self, cx: &mut Context<Self>) {
        self.index += 1;
        self.prepare_current_question(cx);
    }
}

impl Render for DecisionPracticeDialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let rm = |k: &'static str| I18n::t(locale, "recurring-mistakes", k);
        let ent = cx.entity();

        let Some(q) = self.current().cloned() else {
            return div()
                .v_flex()
                .gap(px(12.0))
                .child(
                    div()
                        .text_subject()
                        .text_color(p.text)
                        .child(rm("complete")),
                )
                .child(
                    div().h_flex().justify_end().child(
                        ActionButton::new("ds-practice-close-done")
                            .icon(ActionIconName::Close)
                            .label(rm("close"))
                            .primary()
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
                .into_any_element();
        };

        let progress = format!("{} / {}", self.index + 1, self.questions.len());
        let loc = I18n::format(
            locale,
            "recurring-mistakes",
            "location",
            &[
                ("game", Param::from(i64::from(q.game_no))),
                ("decision", Param::from(i64::from(q.event))),
            ],
        );

        let mut controls = div().h_flex().flex_wrap().gap(px(8.0));
        if self.outcome.is_none() {
            if q.kind == "checker" {
                let can_undo = self
                    .checker_draft
                    .as_ref()
                    .is_some_and(CheckerPracticeDraft::can_undo);
                let can_submit = self
                    .checker_draft
                    .as_ref()
                    .is_some_and(CheckerPracticeDraft::can_submit);
                let steps = self
                    .checker_draft
                    .as_ref()
                    .map(CheckerPracticeDraft::play_steps)
                    .unwrap_or_default();
                let ent_u = ent.clone();
                let ent_c = ent.clone();
                controls = controls
                    .child(
                        ActionButton::new("ds-prac-undo")
                            .icon(ActionIconName::Undo)
                            .label(I18n::t(locale, "play", "undo"))
                            .shortcut("Z")
                            .disabled(self.submitting || !can_undo)
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_u.update(cx, |v, cx| {
                                    if let Some(d) = &mut v.checker_draft
                                        && d.undo_step()
                                    {
                                        v.sync_board(cx);
                                    }
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("ds-prac-check")
                            .icon(ActionIconName::Confirm)
                            .label(I18n::t(locale, "position-browser", "practiceCheckMove"))
                            .shortcut("Enter")
                            .primary()
                            .disabled(self.submitting || !can_submit)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_c.update(cx, |v, cx| {
                                    v.submit_answer(
                                        PracticeAnswer::Checker {
                                            steps: steps.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
            } else if q.kind == "cube_offer" {
                let ent_nd = ent.clone();
                let ent_d = ent.clone();
                controls = controls
                    .child(
                        ActionButton::new("ds-prac-no-double")
                            .label(localize_decision(locale, "no double"))
                            .shortcut("N")
                            .disabled(self.submitting)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_nd.update(cx, |v, cx| {
                                    v.submit_answer(
                                        PracticeAnswer::CubeOffer {
                                            action: CubeOfferAction::NoDouble,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("ds-prac-double")
                            .icon(ActionIconName::Double)
                            .label(localize_decision(locale, "double"))
                            .shortcut("D")
                            .primary()
                            .disabled(self.submitting)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_d.update(cx, |v, cx| {
                                    v.submit_answer(
                                        PracticeAnswer::CubeOffer {
                                            action: CubeOfferAction::Double,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
            } else {
                let ent_t = ent.clone();
                let ent_p = ent.clone();
                controls = controls
                    .child(
                        ActionButton::new("ds-prac-take")
                            .icon(ActionIconName::Take)
                            .label(localize_decision(locale, "take"))
                            .shortcut("T")
                            .primary()
                            .disabled(self.submitting)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_t.update(cx, |v, cx| {
                                    v.submit_answer(
                                        PracticeAnswer::CubeResponse {
                                            action: CubeResponseAction::Take,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("ds-prac-drop")
                            .icon(ActionIconName::Drop)
                            .label(localize_decision(locale, "drop"))
                            .shortcut("P")
                            .disabled(self.submitting)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_p.update(cx, |v, cx| {
                                    v.submit_answer(
                                        PracticeAnswer::CubeResponse {
                                            action: CubeResponseAction::Drop,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }),
                    );
            }

            let ent_rev = ent.clone();
            controls = controls.child(
                ActionButton::new("ds-prac-reveal")
                    .icon(ActionIconName::View)
                    .label(rm("reveal"))
                    .disabled(self.submitting)
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        ent_rev.update(cx, |v, cx| v.reveal(window, cx))
                    }),
            );
        } else {
            let ent_nxt = ent.clone();
            let last = self.index + 1 >= self.questions.len();
            controls = controls.child(
                ActionButton::new("ds-prac-next")
                    .icon(ActionIconName::Next)
                    .label(rm(if last { "finish" } else { "next" }))
                    .primary()
                    .palette(p)
                    .on_click(move |_, _, cx| ent_nxt.update(cx, |v, cx| v.next_question(cx))),
            );
        }

        let feedback = self.outcome.as_ref().map(|outcome| match outcome {
            DecisionPracticeOutcome::Attempt(attempt) => {
                render_attempt_feedback(locale, p, &q, &attempt.evaluation)
            }
            DecisionPracticeOutcome::Revealed(ans) => div()
                .v_flex()
                .gap(px(4.0))
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(p.surface_alt)
                .border_1()
                .border_color(p.border)
                .child(div().text_body().text_color(p.text).child(format!(
                    "{}: {} · {}: {} · {}: {}",
                    rm("best"),
                    localize_decision(locale, &ans.best),
                    rm("played"),
                    localize_decision(locale, &ans.played),
                    rm("loss"),
                    format_decimal(locale, ans.equity_loss, 3, 3)
                )))
                .into_any_element(),
        });

        let vp = window.viewport_size();
        let board_width = self.effective_board_width(window);
        let board_h = study_board_height_px(board_width as f32);

        let board_pane = div()
            .id("decision-practice-board-pane")
            .test_support()
            .v_flex()
            .w(px(board_width as f32))
            .flex_shrink_0()
            .child(
                div()
                    .id("decision-practice-board-canvas-frame")
                    .test_support()
                    .h(px(board_h))
                    .w_full()
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(self.board.clone()),
            );

        let resize = StudyBoardResizeProps {
            board_width,
            viewport_width: f32::from(vp.width),
            dragging: self.dragging_splitter,
            splitter_focus: self.splitter_focus.clone(),
            on_start_drag: Rc::new({
                let ent = ent.clone();
                move |start_x, start_width, _, cx| {
                    ent.update(cx, |v, cx| {
                        v.dragging_splitter = true;
                        v.drag_start_x = start_x;
                        v.drag_start_width = start_width;
                        cx.notify();
                    });
                }
            }),
            on_reset_width: Rc::new({
                let ent = ent.clone();
                move |window, cx| {
                    ent.update(cx, |v, cx| {
                        v.commit_board_width(DEFAULT_STUDY_BOARD_WIDTH, window, cx);
                    });
                }
            }),
        };
        let splitter = render_study_board_splitter(
            "decision-practice-board-splitter",
            board_width,
            &resize,
            locale,
            p,
        );

        let side_panel = div()
            .id("ds-prac-side-scroll")
            .v_flex()
            .gap(px(10.0))
            .w(px(MISTAKE_PRACTICE_CONTROLS_WIDTH))
            .max_h(px(board_h))
            .overflow_y_scroll()
            .flex_shrink_0()
            .child(controls)
            .when_some(self.error.clone(), |this, err| {
                this.child(StatusBanner::new("ds-prac-err", BannerKind::Error, err).palette(p))
            })
            .when_some(feedback, |this, fb| this.child(fb));

        div()
            .id("decision-practice-modal")
            .test_support()
            .on_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if stroke.modifiers.platform || stroke.modifiers.control || stroke.modifiers.alt
                    {
                        return;
                    }
                    let Some(q) = this.questions.get(this.index).cloned() else {
                        return;
                    };
                    if this.submitting {
                        return;
                    }
                    if this.outcome.is_some() {
                        if stroke.key == "enter" {
                            cx.stop_propagation();
                            this.next_question(cx);
                        }
                        return;
                    }
                    match q.kind.as_str() {
                        "checker" => {
                            if stroke.key.eq_ignore_ascii_case("z") {
                                if let Some(d) = &mut this.checker_draft
                                    && d.undo_step()
                                {
                                    cx.stop_propagation();
                                    this.sync_board(cx);
                                }
                            } else if stroke.key == "enter"
                                && let Some(d) = this.checker_draft.as_ref()
                                && d.can_submit()
                            {
                                let steps = d.play_steps();
                                cx.stop_propagation();
                                this.submit_answer(PracticeAnswer::Checker { steps }, window, cx);
                            }
                        }
                        "cube_offer" => {
                            if stroke.key.eq_ignore_ascii_case("n") {
                                cx.stop_propagation();
                                this.submit_answer(
                                    PracticeAnswer::CubeOffer {
                                        action: CubeOfferAction::NoDouble,
                                    },
                                    window,
                                    cx,
                                );
                            } else if stroke.key.eq_ignore_ascii_case("d") {
                                cx.stop_propagation();
                                this.submit_answer(
                                    PracticeAnswer::CubeOffer {
                                        action: CubeOfferAction::Double,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }
                        "cube_response" => {
                            if stroke.key.eq_ignore_ascii_case("t") {
                                cx.stop_propagation();
                                this.submit_answer(
                                    PracticeAnswer::CubeResponse {
                                        action: CubeResponseAction::Take,
                                    },
                                    window,
                                    cx,
                                );
                            } else if stroke.key.eq_ignore_ascii_case("p") {
                                cx.stop_propagation();
                                this.submit_answer(
                                    PracticeAnswer::CubeResponse {
                                        action: CubeResponseAction::Drop,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }
                        _ => {}
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &SplitterShrink, window, cx| {
                this.adjust_board_width(-24, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitterGrow, window, cx| {
                this.adjust_board_width(24, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitterShrinkFast, window, cx| {
                this.adjust_board_width(-80, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitterGrowFast, window, cx| {
                this.adjust_board_width(80, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitterMin, window, cx| {
                this.commit_board_width(MIN_STUDY_BOARD_WIDTH, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitterMax, window, cx| {
                this.commit_board_width(MAX_STUDY_BOARD_WIDTH, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitterReset, window, cx| {
                this.commit_board_width(DEFAULT_STUDY_BOARD_WIDTH, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if !this.dragging_splitter {
                    return;
                }
                let dx = f32::from(ev.position.x) - this.drag_start_x;
                // The centered dialog grows/shrinks symmetrically with board_width,
                // so a 2× width delta keeps the splitter handle 1:1 under the cursor.
                let target = (this.drag_start_width as f32 + dx * 2.0).round().max(0.0) as u32;
                this.set_board_width(target, window);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_drag(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    this.finish_drag(cx);
                }),
            )
            .v_flex()
            .gap(px(12.0))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_panel()
                            .tabular_nums()
                            .text_color(p.text)
                            .child(format!(
                                "{progress} · {} – {} · {loc}",
                                q.players[0], q.players[1]
                            )),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_meta()
                            .text_color(p.muted)
                            .child(rm("practiceHelp")),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap(px(12.0))
                    .w_full()
                    .child(board_pane)
                    .child(splitter)
                    .child(side_panel),
            )
            .into_any_element()
    }
}

fn render_attempt_feedback(
    locale: Locale,
    p: NeonPalette,
    q: &RoundQuestion,
    eval: &PracticeEvaluation,
) -> gpui_kit::AnyElement {
    let rm = |k: &'static str| I18n::t(locale, "recurring-mistakes", k);
    let (verdict_bg, verdict_fg) = match eval.verdict {
        PracticeVerdict::Best | PracticeVerdict::Forced => (p.success_bg, p.success_text),
        PracticeVerdict::Playable => (p.warning_bg, p.warning_text),
        PracticeVerdict::Error => (p.danger_bg, p.danger_text),
    };

    let verdict_label = match eval.verdict {
        PracticeVerdict::Best => rm("best"),
        PracticeVerdict::Playable => I18n::t(locale, "learning", "verdictPlayable"),
        PracticeVerdict::Error => I18n::t(locale, "learning", "verdictError"),
        PracticeVerdict::Forced => I18n::t(locale, "app", "decision.cannotMove"),
    };
    let chosen_text = format!(
        "{} ({})",
        localize_decision(locale, &eval.chosen),
        eval.chosen_equity
            .map(|e| format_equity(locale, e))
            .unwrap_or_else(|| "—".into())
    );
    let best_text = format!(
        "{} ({})",
        localize_decision(locale, &eval.best),
        eval.best_equity
            .map(|e| format_equity(locale, e))
            .unwrap_or_else(|| "—".into())
    );
    let loss_text = format_decimal(locale, eval.equity_loss, 3, 3);
    let summary = format!(
        "{}: {chosen_text} · {}: {best_text} · {}: {loss_text}",
        I18n::t(locale, "position-browser", "practiceYourMove"),
        rm("best"),
        rm("loss"),
    );
    let kv_row = |lbl: &'static str, val: String| {
        div()
            .h_flex()
            .items_baseline()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_shrink_0()
                    .text_meta()
                    .text_color(p.muted)
                    .child(lbl),
            )
            .child(
                div()
                    .text_body()
                    .tabular_nums()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text)
                    .child(val),
            )
    };
    let mut box_el = div()
        .id("ds-prac-attempt-feedback")
        .role(gpui_kit::accesskit::Role::Group)
        .aria_label(summary)
        .v_flex()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(p.surface_alt)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .px(px(7.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(verdict_bg)
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(verdict_fg)
                        .child(verdict_label),
                )
                .child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(format!("{}: {loss_text}", rm("loss"))),
                ),
        )
        .child(kv_row(
            I18n::t(locale, "position-browser", "practiceYourMove"),
            chosen_text,
        ))
        .child(kv_row(rm("best"), best_text));

    if let Some(cube_eval) = &eval.cube_evaluation {
        let unit = match cube_eval.unit {
            BackendCubeEquityUnit::Mwc => CubeEquityUnit::MatchWinningChance,
            BackendCubeEquityUnit::Cubeful => CubeEquityUnit::NormalizedCubeful,
        };
        let details = CubeDecisionDetailsView::new(
            "ds-prac-cube-details",
            usize::try_from(q.position.player).unwrap_or(0),
            q.kind == "cube_response",
            [
                SharedString::from(q.players[0].clone()),
                SharedString::from(q.players[1].clone()),
            ],
        )
        .match_id(q.position.gnubg_match_id.clone())
        .evaluation(Some(CubeEvaluationData {
            jacoby_cash: cube_eval.jacoby_cash.is_some(),
            no_double: cube_eval.no_double,
            double_take: cube_eval.double_take,
            double_pass: cube_eval.double_pass,
            unit,
            probabilities: cube_eval.probabilities,
        }))
        .palette(p);
        box_el = box_el.child(details);
    }

    box_el.test_support().into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Bounds, InputEvent, MouseDownEvent, WindowBounds, WindowOptions, base::Root, point, size,
        test::TestWindowExt,
    };

    fn sample_question() -> RoundQuestion {
        RoundQuestion {
            kind: "checker".into(),
            position: Position {
                cube_enabled: Some(true),
                id: Uuid::new_v4(),
                match_uuid: Uuid::new_v4(),
                ordinal: 1,
                game_no: 1,
                ply: 1,
                player: 0,
                dice: vec![3, 1],
                board: neondojo::backgammon::initial_board().to_vec(),
                position_id: "4HPwATDgc/ABMA".into(),
                gnubg_match_id: "cAgAAAAAAAAA".into(),
                notation: String::new(),
            },
            players: ["Alice".into(), "Bob".into()],
            game_no: 1,
            event: 1,
            reference: MistakeReference {
                job_id: Some(Uuid::new_v4()),
                imported_analysis_id: None,
                game_no: 1,
                decision_no: 1,
            },
        }
    }

    #[gpui_kit::test]
    fn interrupted_practice_calls_unlock_the_dialog(cx: &mut gpui_kit::TestAppContext) {
        let (window, facade) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            crate::i18n::set_locale(neondojo_i18n::Locale::De, cx);
            let (window, _) = gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
            .unwrap();
            (
                window,
                crate::app_context::connect_interrupted_test_backend(cx),
            )
        });
        let message = I18n::t(neondojo_i18n::Locale::De, "app", "error.taskInterrupted");
        let (dialog, busy) = cx
            .update_window(window, |_, window, cx| {
                let busy = ModalBusyLock::new_entity(false, cx);
                let lock = busy.clone();
                let dialog = cx.new(|cx| {
                    DecisionPracticeDialogView::with_questions(
                        Some(facade),
                        vec![sample_question()],
                        lock,
                        window,
                        cx,
                    )
                });
                (dialog, busy)
            })
            .unwrap();
        for reveal in [false, true] {
            cx.update_window(window, |_, window, cx| {
                dialog.update(cx, |view, cx| {
                    if reveal {
                        view.reveal(window, cx);
                    } else {
                        let answer = PracticeAnswer::Checker { steps: Vec::new() };
                        view.submit_answer(answer, window, cx);
                    }
                    assert!(view.submitting && view.error.is_none());
                });
                assert!(busy.is_busy_cx(cx));
            })
            .unwrap();
            cx.run_until_parked();
            cx.read(|cx| {
                let view = dialog.read(cx);
                assert!(!view.submitting && view.outcome.is_none());
                assert!(!busy.is_busy_cx(cx));
                assert_eq!(view.error.as_deref(), Some(message));
            });
        }
    }

    #[gpui_kit::test]
    async fn decision_practice_modal_board_resizes_smoothly_and_persists(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        struct DialogHost;
        impl Render for DialogHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().id("decision-practice-host").size_full()
            }
        }

        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(1920.0), px(1080.0)),
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let host = cx.new(|_| DialogHost);
                cx.new(|cx| Root::new(host, window, cx))
            })
            .expect("open decision practice host window")
        });

        let sample_question = sample_question();

        cx.update_window(window, |_, window, cx| {
            let busy = ModalBusyLock::new_entity(false, cx);
            let dialog = cx.new(|cx| {
                DecisionPracticeDialogView::with_questions(
                    None,
                    vec![sample_question],
                    busy.clone(),
                    window,
                    cx,
                )
            });
            DecisionPracticeDialogView::open_modal(dialog, busy, window, cx);
            window.render_frame(cx);

            let initial_pane = window.find("decision-practice-board-pane").bounds();
            let initial_board = window.find("decision-practice-board-canvas-frame").bounds();
            assert_eq!(initial_pane.size.width, px(DEFAULT_STUDY_BOARD_WIDTH as f32));

            let start = window
                .find("decision-practice-board-splitter")
                .bounds()
                .center();
            let finish = point(start.x + px(100.0), start.y);
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: start,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseMoveEvent {
                    pressed_button: Some(MouseButton::Left),
                    position: finish,
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);

            let grown_pane = window.find("decision-practice-board-pane").bounds();
            let grown_board = window.find("decision-practice-board-canvas-frame").bounds();
            let moved_splitter = window
                .find("decision-practice-board-splitter")
                .bounds()
                .center();
            assert_eq!(
                grown_pane.size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
            );
            assert!(
                (f32::from(moved_splitter.x) - f32::from(finish.x)).abs() <= 2.0,
                "splitter handle should track pointer 1:1 while centered modal expands: splitter={:?}, pointer={:?}",
                moved_splitter.x,
                finish.x
            );
            assert!(
                grown_board.size.height >= initial_board.size.height + px(130.0),
                "decision practice modal board height must scale proportionally with width: initial={:?}, grown={:?}",
                initial_board.size.height,
                grown_board.size.height
            );

            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: finish,
                    modifiers: Default::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            assert_eq!(
                cx.global::<LocalUiState>().study_board_width,
                Some(DEFAULT_STUDY_BOARD_WIDTH + 200)
            );

            // Pressing Escape mid-drag cancels the drag without dismissing the modal.
            let mid_start = window
                .find("decision-practice-board-splitter")
                .bounds()
                .center();
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: mid_start,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseMoveEvent {
                    pressed_button: Some(MouseButton::Left),
                    position: point(mid_start.x + px(60.0), mid_start.y),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("decision-practice-board-pane")
                    .bounds()
                    .size
                    .width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 320) as f32)
            );
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(
                window.has_active_dialog(cx),
                "Escape during splitter drag must cancel the drag without closing the modal"
            );
            assert_eq!(
                window
                    .find("decision-practice-board-pane")
                    .bounds()
                    .size
                    .width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
            );

            // Keyboard resize and double-click reset persist to LocalUiState::study_board_width.
            window.press("right", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("decision-practice-board-pane")
                    .bounds()
                    .size
                    .width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 224) as f32)
            );
            assert_eq!(
                cx.global::<LocalUiState>().study_board_width,
                Some(DEFAULT_STUDY_BOARD_WIDTH + 224)
            );

            let reset_center = window
                .find("decision-practice-board-splitter")
                .bounds()
                .center();
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: reset_center,
                    modifiers: Default::default(),
                    click_count: 2,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(
                window
                    .find("decision-practice-board-pane")
                    .bounds()
                    .size
                    .width,
                px(DEFAULT_STUDY_BOARD_WIDTH as f32)
            );
            assert_eq!(
                cx.global::<LocalUiState>().study_board_width,
                Some(DEFAULT_STUDY_BOARD_WIDTH)
            );
        })
        .expect("decision practice modal resize test");
    }
}
