//! The filled button of **Review**: saves the decision as a card, then leads to the next
//! mistake. **Collect cards…** holds everything that saves more than one decision.
use super::*;
use crate::{
    theme::{CONTROL_HEIGHT, NeonPalette, NeonTypographyExt},
    ui::{
        action_button::ActionButton,
        modal::{ModalConfig, ModalSize, open_modal_dialog},
    },
};
use gpui_kit::{Anchor, ClickEvent, component::button::Button, component::menu::PopupMenuItem};
use neondojo::{
    domain_error::{DomainError, ErrorKind},
    facade::BackendFacade,
    learning::{DecisionAddStatus, RemoveCards},
    recurring_mistakes::MistakeReference,
};
use neondojo_i18n::{I18n, Locale};
use std::time::{Duration, Instant};

/// Cuts off long deck names. The tooltip has the full one.
const ACTION_LABEL_WIDTH: f32 = 260.;

/// The second click of a double-click finds the button after it changed its meaning.
const DOUBLE_CLICK: Duration = Duration::from_millis(300);

/// A decision that a card can be made of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum CardSource {
    Play(Uuid),
    Cube(MistakeReference),
}

/// What became of the last click that saved a decision.
#[derive(Debug)]
pub(super) struct CardSave {
    pub message: UiText,
    /// The deck has the decision, so the button leads on.
    pub saved: bool,
    /// The deck and the card that **Undo** takes out of it. Only this click added it.
    pub undo: Option<AddedCard>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct AddedCard {
    deck_id: Uuid,
    card_id: Uuid,
}

/// What the filled button does for the decision on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReviewAction {
    /// Save it in the chosen deck, once the decks are known.
    Save(CardSource),
    /// There is no deck yet.
    CreateDeck,
    NextMistake,
}

/// Adds one decision to a deck. Returns the size of the deck and the card, if it is new
/// in this deck.
async fn add_decision(
    facade: BackendFacade,
    deck_id: Uuid,
    request: Result<AddCards, MistakeReference>,
) -> Result<(i64, Option<Uuid>), DomainError> {
    let reference = match request {
        Ok(cards) => {
            let result = facade.add_cards(deck_id, cards).await?;
            return Ok((result.total, result.added_cards.first().copied()));
        }
        Err(reference) => reference,
    };
    let result = facade
        .add_decisions_to_deck(deck_id, vec![reference])
        .await?;
    let item = result.items.into_iter().next();
    match item {
        Some(item) if item.status == DecisionAddStatus::Added => Ok((result.total, item.card_id)),
        Some(item)
            if matches!(
                item.status,
                DecisionAddStatus::Unavailable | DecisionAddStatus::NotFound
            ) =>
        {
            Err(DomainError::invalid(
                item.message
                    .unwrap_or_else(|| "Cube decision unavailable".into()),
            ))
        }
        _ => Ok((result.total, None)),
    }
}

/// Takes a card out of its deck again, as **Study** does. Everything else that happened to
/// the deck since then stays. A deck or card that is already gone needs nothing.
pub(super) async fn take_back(
    facade: BackendFacade,
    AddedCard { deck_id, card_id }: AddedCard,
) -> Result<(), DomainError> {
    let mut refused = None;
    loop {
        let decks = facade.list_decks().await?;
        let Some(deck) = decks.iter().find(|deck| deck.id == deck_id) else {
            return Ok(());
        };
        if refused == Some(deck.version) {
            // The deck is still the one that refused, so it no longer has the card.
            return Ok(());
        }
        let request = RemoveCards {
            expected_version: deck.version,
            card_ids: vec![card_id],
        };
        match facade.remove_deck_cards(deck_id, request).await {
            Err(error) if error.kind == ErrorKind::Conflict => refused = Some(deck.version),
            result => return result,
        }
    }
}

impl AnalysisWorkspace {
    /// Reads the decks again. **Study** and **Positions** change them as well.
    pub(super) fn load_decks(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let read = TokioBridge::read(cx, move || async move { facade.list_decks().await });
        self.decks_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(decks) => ws.set_decks(decks, cx),
                    Err(err) => cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                        "decks-load",
                        BannerKind::Error,
                        err,
                    ))),
                }
                cx.notify();
            });
        }));
    }

    fn set_decks(&mut self, decks: Vec<Deck>, cx: &mut Context<Self>) {
        self.decks = decks;
        self.decks_read = true;
        if !self
            .decks
            .iter()
            .any(|deck| Some(deck.id) == self.selected_deck_id)
        {
            self.invalidate_card_suggestions();
            self.selected_deck_id = self.decks.first().map(|deck| deck.id);
            if self.collecting_cards {
                self.refresh_card_suggestions(cx);
            }
        }
    }

    fn selected_deck(&self) -> Option<&Deck> {
        self.decks
            .iter()
            .find(|deck| Some(deck.id) == self.selected_deck_id)
    }

    /// The decision on screen, if its analysis can answer a card.
    pub(super) fn card_source(&self, locale: Locale) -> Option<CardSource> {
        if let Some(cube) = self.active_cube_decision() {
            return cube.cube_card_reference().map(CardSource::Cube);
        }
        let id = self.selected_checker_decision()?;
        let prepared = self.prepared(self.active_position()?, locale);
        (!prepared.candidates.is_empty()).then_some(CardSource::Play(id))
    }

    /// The one next step for the decision on screen. A decision without an analysis is
    /// analyzed first, and its answer offers that.
    pub(super) fn review_action(&self, can_analyze: bool, locale: Locale) -> Option<ReviewAction> {
        if let Some(source) = self.card_source(locale)
            && !self.card_saves.get(&source).is_some_and(|save| save.saved)
        {
            return Some(if self.decks_read && self.decks.is_empty() {
                ReviewAction::CreateDeck
            } else {
                ReviewAction::Save(source)
            });
        }
        // An answer that is read again stays on screen, so the button and its focus stay too.
        let reading = self.position_result_loading && self.position_result.is_none();
        if can_analyze || reading {
            return None;
        }
        let rows = self.listed_mistakes();
        let leads_on = match rows.as_slice() {
            [] => false,
            [only] => !only.is_shown(self),
            _ => true,
        };
        leads_on.then_some(ReviewAction::NextMistake)
    }

    pub(super) fn on_add_to_deck(
        &mut self,
        _: &AddToDeck,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A test hides the answer and this button with it.
        if self.active_tab != AnalysisDetailTab::Review || self.session.testing {
            return;
        }
        if let Some(action @ (ReviewAction::Save(_) | ReviewAction::CreateDeck)) =
            self.review_action(false, current_locale(cx))
        {
            self.run_review_action(action, window, cx);
        }
    }

    fn run_review_action(
        &mut self,
        action: ReviewAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ReviewAction::Save(source) => self.save_card(source, cx),
            ReviewAction::CreateDeck => self.name_new_deck(window, cx),
            ReviewAction::NextMistake => self.step_mistake(true, window, cx),
        }
    }

    /// What a click on the button does. It carries out what the button said.
    fn click_review_action(
        &mut self,
        action: &ReviewAction,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        let last = self.review_action_clicked.replace(now);
        if event.click_count() > 1 && last.is_some_and(|last| now - last < DOUBLE_CLICK) {
            return;
        }
        self.run_review_action(action.clone(), window, cx);
    }

    pub(super) fn play_card_request(&self, position_id: Uuid) -> AddCards {
        AddCards {
            analysis_id: self
                .active_position_result()
                .map(|result| result.analysis_id.clone())
                .or_else(|| self.catalog_selected_id.clone()),
            match_id: self.match_id,
            game_no: self.current_game_no,
            position_id: Some(position_id),
            min_loss: None,
            player: None,
            tags: Vec::new(),
        }
    }

    fn save_card(&mut self, source: CardSource, cx: &mut Context<Self>) {
        if self.cards_busy {
            return;
        }
        if !self.decks_read {
            // Reading them failed or is not done yet. The next click finds the deck.
            self.load_decks(cx);
            return;
        }
        let (Some(deck), Some(facade)) = (
            self.selected_deck(),
            cx.try_global::<DesktopAppContext>()
                .and_then(|ctx| ctx.facade()),
        ) else {
            return;
        };
        let (deck_id, deck_name) = (deck.id, deck.name.clone());
        let request = match &source {
            CardSource::Play(id) => Ok(self.play_card_request(*id)),
            CardSource::Cube(reference) => Err(reference.clone()),
        };
        self.cards_busy = true;
        let epoch = self.match_epoch;
        let write = TokioBridge::write(cx, move || add_decision(facade, deck_id, request));
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = this.update(cx, |ws, cx| {
                ws.cards_busy = false;
                let result = match result {
                    Ok(result) => result.map_err(UiText::from),
                    Err(err) => Err(format_task_interruption(current_locale(cx), &err).into()),
                };
                let save = match result {
                    Ok((total, card_id)) => {
                        ws.cards_changed(deck_id, total, cx);
                        let key = if card_id.is_some() {
                            "addedToDeck"
                        } else {
                            "alreadyInDeck"
                        };
                        CardSave {
                            message: UiText::formatted(
                                "candidate",
                                key,
                                [("name", deck_name.as_str().into())],
                            ),
                            saved: true,
                            undo: card_id.map(|card_id| AddedCard { deck_id, card_id }),
                        }
                    }
                    Err(message) => {
                        ws.report_card_failure(&source, &message, cx);
                        // The deck can be gone.
                        ws.load_decks(cx);
                        CardSave {
                            message,
                            saved: false,
                            undo: None,
                        }
                    }
                };
                ws.remember_card_save(epoch, source, save, cx);
            });
        })
        .detach();
    }

    fn undo_card(&mut self, source: CardSource, cx: &mut Context<Self>) {
        if self.cards_busy {
            return;
        }
        let (Some(card), Some(facade)) = (
            self.card_saves.get(&source).and_then(|save| save.undo),
            cx.try_global::<DesktopAppContext>()
                .and_then(|ctx| ctx.facade()),
        ) else {
            return;
        };
        self.cards_busy = true;
        let epoch = self.match_epoch;
        let write = TokioBridge::write(cx, move || take_back(facade, card));
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = this.update(cx, |ws, cx| {
                ws.cards_busy = false;
                let message = match result {
                    Ok(Ok(())) => {
                        ws.card_saves.remove(&source);
                        ws.invalidate_card_suggestions();
                        ws.load_decks(cx);
                        ws.load_marks(cx);
                        cx.notify();
                        return;
                    }
                    Ok(Err(err)) => err.into(),
                    Err(err) => format_task_interruption(current_locale(cx), &err).into(),
                };
                ws.report_card_failure(&source, &message, cx);
                let save = CardSave {
                    message,
                    saved: true,
                    undo: Some(card),
                };
                ws.remember_card_save(epoch, source, save, cx);
            });
        })
        .detach();
    }

    /// Tells about a failure when another decision is already on screen. On its own decision
    /// it stands beside the button.
    fn report_card_failure(&self, source: &CardSource, message: &UiText, cx: &mut Context<Self>) {
        if self.card_source(current_locale(cx)).as_ref() != Some(source) {
            cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                "card-save",
                BannerKind::Error,
                message.resolve(cx),
            )));
        }
    }

    fn remember_card_save(
        &mut self,
        epoch: u64,
        source: CardSource,
        save: CardSave,
        cx: &mut Context<Self>,
    ) {
        // Another match can be open by now.
        if self.match_epoch == epoch {
            self.card_saves.insert(source, save);
        }
        cx.notify();
    }

    /// Follows a deck that got cards: its size, the signs in the list and the suggestions.
    pub(super) fn cards_changed(&mut self, deck_id: Uuid, total: i64, cx: &mut Context<Self>) {
        if let Some(deck) = self.decks.iter_mut().find(|deck| deck.id == deck_id) {
            deck.card_count = total;
        }
        self.load_marks(cx);
        self.invalidate_card_suggestions();
        if self.collecting_cards {
            self.refresh_card_suggestions(cx);
        }
    }
}

// ── The button and its confirmation ──────────────────────────────────────────

impl AnalysisWorkspace {
    /// What the last click did, with **Undo**.
    pub(super) fn card_confirmation(
        &self,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let source = self.card_source(locale)?;
        let save = self.card_saves.get(&source)?;
        let undo = save.undo.is_some().then(|| {
            answer::link(
                "review-card-undo",
                I18n::t(locale, "candidate", "undoCard").into(),
                p,
                cx.listener(move |ws, _, _, cx| ws.undo_card(source.clone(), cx)),
            )
        });
        let message = save.message.resolve(cx);
        Some(
            div()
                .h_flex()
                .flex_1()
                .min_w_0()
                .flex_wrap()
                .gap_x(px(12.))
                .child(
                    div()
                        .id("review-card-feedback")
                        .test_support()
                        .role(gpui_kit::accesskit::Role::Status)
                        .aria_label(message.clone())
                        // A long deck name wraps instead of leaving the pane.
                        .max_w_full()
                        .text_meta()
                        .text_color(p.text)
                        .child(message),
                )
                .children(undo),
        )
    }

    pub(super) fn review_action_button(
        &self,
        action: ReviewAction,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let deck = self.selected_deck();
        let (label, key) = match (&action, deck) {
            (ReviewAction::Save(_), Some(deck)) => (
                I18n::format(
                    locale,
                    "candidate",
                    "addToNamedDeck",
                    &[("name", deck.name.as_str().into())],
                ),
                "D",
            ),
            (ReviewAction::Save(_), None) => {
                (I18n::t(locale, "deck-library", "addCards").into(), "D")
            }
            (ReviewAction::CreateDeck, _) => (I18n::t(locale, "learning", "create").into(), "D"),
            (ReviewAction::NextMistake, _) => {
                (I18n::t(locale, "workspace", "nextError").into(), "E")
            }
        };
        let decks = matches!(action, ReviewAction::Save(_))
            .then(|| self.deck_choice(locale, cx))
            .filter(|_| deck.is_some());
        div()
            .h_flex()
            .gap(px(2.))
            // One name for every step, so the keyboard focus stays on the button.
            .child(
                ActionButton::new("review-action")
                    .tooltip(label.clone())
                    .label(label)
                    .max_label_width(ACTION_LABEL_WIDTH)
                    .shortcut(key)
                    .primary()
                    .palette(p)
                    .on_click(cx.listener(move |ws, event, window, cx| {
                        ws.click_review_action(&action, event, window, cx)
                    })),
            )
            .children(decks)
    }

    /// Saves in another deck, or opens the way to a new one.
    fn deck_choice(&self, locale: Locale, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use gpui_kit::component::menu::DropdownMenu;
        let decks: Vec<_> = self.decks.iter().map(|d| (d.id, d.name.clone())).collect();
        let selected = self.selected_deck_id;
        let workspace = cx.weak_entity();
        Button::new("review-action-decks")
            .h(px(CONTROL_HEIGHT))
            .dropdown_caret(true)
            .accessibility_label(I18n::t(locale, "learning", "chooseDeck"))
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let menu = menu
                    .scrollable(true)
                    .label(I18n::t(locale, "deck-library", "addCards"));
                let menu = decks.iter().fold(menu, |menu, (id, name)| {
                    let (id, workspace) = (*id, workspace.clone());
                    menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(Some(id) == selected)
                            .on_click(move |_, _, cx| {
                                let _ = workspace.update(cx, |ws, cx| ws.save_card_in(id, cx));
                            }),
                    )
                });
                let workspace = workspace.clone();
                menu.separator().item(
                    PopupMenuItem::new(format!("{}…", I18n::t(locale, "learning", "newDeck")))
                        .on_click(move |_, window, cx| {
                            let _ = workspace.update(cx, |ws, cx| ws.name_new_deck(window, cx));
                        }),
                )
            })
    }

    fn save_card_in(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        self.select_card_deck(deck_id);
        if let Some(ReviewAction::Save(source)) = self.review_action(false, current_locale(cx)) {
            self.save_card(source, cx);
        }
        cx.notify();
    }
}

// ── New deck and Collect cards ───────────────────────────────────────────────

impl AnalysisWorkspace {
    /// Asks for nothing but a name. The button names the new deck afterwards.
    fn name_new_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming_deck = true;
        self.cards_status = None;
        // The window gives the focus back to whatever has it now. A menu would be gone by then.
        self.focus_handle.focus(window, cx);
        let body = cx.weak_entity();
        let closed = cx.weak_entity();
        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(UiText::localized("learning", "newDeck")),
            move |_, cx| {
                body.update(cx, |ws, cx| {
                    let p = NeonTheme::current_palette(cx);
                    let on_create = callbacks::cards_callbacks(&cx.entity()).on_create_deck;
                    let row = notes_cards::new_deck_row(
                        &ws.new_deck_input,
                        ws.cards_busy,
                        on_create,
                        current_locale(cx),
                        p,
                    );
                    let status = ws.cards_status.as_ref();
                    div()
                        .v_flex()
                        .gap(px(8.))
                        .child(row)
                        .children(status.map(|text| notes_cards::cards_status_line(text, p, cx)))
                        .into_any_element()
                })
                .unwrap_or_else(|_| div().into_any_element())
            },
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            Some(Rc::new(move |_, _, cx| {
                let _ = closed.update(cx, |ws, _| ws.naming_deck = false);
            })),
        );
        self.new_deck_input
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Opens the decks, all errors of the match and the suggestions in their own window.
    pub(super) fn collect_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.collecting_cards = true;
        self.cards_status = None;
        self.focus_handle.focus(window, cx);
        self.load_decks(cx);
        if self.card_suggestions.is_none() {
            self.refresh_card_suggestions(cx);
        }
        let config =
            ModalConfig::new(UiText::localized("workspace", "collectCards")).size(ModalSize::Wide);
        let body = cx.weak_entity();
        let closed = cx.weak_entity();
        open_modal_dialog(
            window,
            cx,
            config,
            move |window, cx| {
                body.update(cx, |ws, cx| ws.cards_inspector(window, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
            Some(Rc::new(move |_, _, cx| {
                let _ = closed.update(cx, |ws, _| ws.collecting_cards = false);
            })),
        );
        cx.notify();
    }
}
