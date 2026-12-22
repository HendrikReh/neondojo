//! Study → Flashcards & Anki sub-tab:
//! - Hierarchical `::` deck selector (with filter input when `> 12` decks, persisted `deck_id`)
//! - `LearningCardBrowser` (50/page pagination, cross-page multi-select capped at 200,
//!   resizable preview pane persisted in `LocalUiState::card_preview_width`, 9 filters +
//!   `AppliedFilterChips`, tag editor, saved `CardTopics`, scoped `AnkiCardFaceView` ONLY for
//!   `card.kind == "anki"`)
//! - `DeckLibraryDialogs` (deck CRUD with 409 refresh, batch add/move/remove/delete,
//!   `DuplicateCardsDialog` merge)
//! - Native `.apkg` file pickers (`cx.prompt_for_new_path` / multi-file `cx.prompt_for_paths`)
//! - AnkiConnect send/sync, per-deck auto-sync, and `AnkiSyncOverview` modal subscribed to
//!   `facade.subscribe_anki_sync_updates()`.

use super::common::{
    ALL_CARDS_DECK, ALL_GAME_PLANS, AnalysisLink, CARD_SELECTION_LIMIT, CardSelectionSet,
    DECK_FILTER_THRESHOLD, DEFAULT_CARD_PREVIEW_WIDTH, DueBadgeTone, SelectedCardMeta, UiAction,
    UiCallback, UiCallback2, UiCallback3, UiCallback4, UiCallback5, WITHOUT_DECK_ID,
    card_kind_label, card_kind_str_label, clamp_preview_width, clamp_preview_width_for_viewport,
    format_card_due_badge, format_card_position_summary, format_cards_count, format_interval,
    game_plan_label, merged_card_tags, position_to_board_position, preview_for_notation,
    render_match_context_strip, study_board_height_px,
};
use crate::anki_webview::{AnkiCardFaceRequest, AnkiCardFaceView, AnkiCardSide};
use crate::i18n::{current_locale, localized_input};
use crate::keybindings::CTX_SPLITTER;
use crate::theme::{CONTROL_HEIGHT, NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::deck_picker::deck_picker;
use crate::ui::filter_chips::{AppliedFilterChip, AppliedFilterChips};
use crate::ui::filter_radios;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::pagination::{NumberedSearchPagination, rows_per_page, saved_page_size};
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use gpui_kit::{
    App, AppContext, Context, CursorStyle, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, Window,
    base::StyledExt,
    component::input::{Input, InputState},
    component::{
        Disableable, WindowExt,
        button::Button,
        checkbox::Checkbox,
        menu::{DropdownMenu, PopupMenuItem},
        switch::Switch,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::game_plan::GamePlan;
use neondojo::learning::{
    AnkiConnectStatus, AnkiReimportPolicy, AnkiSyncHistoryEntry, AutoSyncSettings, CardAnswer,
    CardBrowseItem, CardKind, CardPage, CardQuery, CardQuestion, CardReviewState, CardTopic, Deck,
    DuplicatePage, LinkedAnkiDeck, OverviewStatus, SyncOutcome,
};
use neondojo_board::{BoardView, BoardViewMode};
use neondojo_i18n::{
    I18n, Locale, Param, format_datetime_short_local, format_int, localize_decision,
};
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// Grouped deck hierarchy entry.
#[derive(Debug, Clone)]
pub struct DeckGroup<'a> {
    pub path: String,
    pub decks: Vec<(&'a Deck, String)>,
}

/// Groups decks by Anki `::` parent paths while preserving original order
/// within each group and filtering by `filter` (always keeping `keep_id` visible).
pub fn group_decks<'a>(
    decks: &'a [Deck],
    filter: &str,
    keep_id: Option<Uuid>,
) -> Vec<DeckGroup<'a>> {
    let needle = filter.trim().to_ascii_lowercase();
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, Vec<(&'a Deck, String)>> = HashMap::new();

    for deck in decks {
        if !needle.is_empty()
            && Some(deck.id) != keep_id
            && !deck.name.to_ascii_lowercase().contains(&needle)
        {
            continue;
        }
        let mut parts: Vec<&str> = deck.name.split("::").map(str::trim).collect();
        let label = parts
            .pop()
            .filter(|s| !s.is_empty())
            .unwrap_or(&deck.name)
            .to_string();
        let path = parts
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" › ");
        if !map.contains_key(&path) {
            order.push(path.clone());
        }
        map.entry(path).or_default().push((deck, label));
    }

    let mut groups: Vec<DeckGroup<'a>> = order
        .into_iter()
        .filter_map(|path| {
            let decks = map.remove(&path)?;
            Some(DeckGroup { path, decks })
        })
        .collect();
    // Top-level decks (`path == ""`) first, then hierarchical paths in original order.
    groups.sort_by_key(|g| !g.path.is_empty());
    groups
}

fn review_status_label(locale: Locale, status: CardReviewState) -> &'static str {
    let key = match status {
        CardReviewState::New => "new",
        CardReviewState::Due => "due",
        CardReviewState::Reviewed => "reviewed",
        CardReviewState::Difficult => "difficult",
    };
    I18n::t(locale, "card-search", key)
}

#[derive(Clone, Copy)]
pub enum DeckExport {
    Portable {
        progress: bool,
        all_source_media: bool,
    },
    AnkiCopy,
}

/// Search filters of the learning card browser.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CardFilterState {
    pub q: String,
    pub player: String,
    pub kind: Option<CardKind>,
    pub status: Option<CardReviewState>,
    pub game_plan: Option<GamePlan>,
    pub tag: String,
    pub topics: String,
    pub comment: String,
    pub position_id: String,
}

impl CardFilterState {
    pub fn to_query(&self, selected_deck: &str, page: usize, limit: Option<i64>) -> CardQuery {
        let (deck_id, without_deck) = match selected_deck {
            ALL_CARDS_DECK => (None, None),
            WITHOUT_DECK_ID => (None, Some(true)),
            other => (Uuid::parse_str(other).ok(), None),
        };
        let opt_str = |s: &str| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        };
        CardQuery {
            after: None,
            page: Some(page.max(1) as i64),
            limit,
            deck_id,
            without_deck,
            q: opt_str(&self.q),
            player: opt_str(&self.player),
            tag: opt_str(&self.tag),
            topics: opt_str(&self.topics),
            game_plan: self.game_plan,
            comment: opt_str(&self.comment),
            position_id: opt_str(&self.position_id),
            kind: self.kind,
            status: self.status,
        }
    }

    pub fn from_topic_filter(query: &CardQuery) -> Self {
        Self {
            q: query.q.clone().unwrap_or_default(),
            player: query.player.clone().unwrap_or_default(),
            kind: query.kind,
            status: query.status,
            game_plan: query.game_plan,
            tag: query.tag.clone().unwrap_or_default(),
            topics: query.topics.clone().unwrap_or_default(),
            comment: query.comment.clone().unwrap_or_default(),
            position_id: query.position_id.clone().unwrap_or_default(),
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn applied_chips(&self, locale: Locale) -> Vec<AppliedFilterChip> {
        let mut chips = Vec::new();
        if !self.q.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("q", I18n::t(locale, "card-search", "search"))
                    .value(self.q.clone()),
            );
        }
        if !self.player.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("player", I18n::t(locale, "learning", "player"))
                    .value(self.player.clone()),
            );
        }
        if let Some(kind) = self.kind {
            chips.push(
                AppliedFilterChip::new("kind", I18n::t(locale, "card-search", "kind"))
                    .value(card_kind_label(locale, kind)),
            );
        }
        if let Some(status) = self.status {
            chips.push(
                AppliedFilterChip::new("status", I18n::t(locale, "card-search", "status"))
                    .value(review_status_label(locale, status)),
            );
        }
        if let Some(plan) = self.game_plan {
            chips.push(
                AppliedFilterChip::new("game_plan", I18n::t(locale, "game-plan", "title"))
                    .value(game_plan_label(locale, plan)),
            );
        }
        if !self.tag.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("tag", I18n::t(locale, "learning", "tags"))
                    .value(self.tag.clone()),
            );
        }
        if !self.topics.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("topics", I18n::t(locale, "card-practice", "topics"))
                    .value(self.topics.clone()),
            );
        }
        if !self.comment.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("comment", I18n::t(locale, "learning", "notes"))
                    .value(self.comment.clone()),
            );
        }
        if !self.position_id.trim().is_empty() {
            chips.push(
                AppliedFilterChip::new("position_id", I18n::t(locale, "app", "app.positionId"))
                    .value(self.position_id.clone()),
            );
        }
        chips
    }
}

struct BrowserRow {
    meta: SelectedCardMeta,
    summary: String,
    tags: Vec<String>,
    subtitle: String,
    reviews: i32,
    due: chrono::DateTime<chrono::Utc>,
    hold: Option<neondojo::learning::StudyHold>,
}

impl BrowserRow {
    fn new(item: &CardBrowseItem, locale: Locale) -> Self {
        let mut subtitle_parts = vec![card_kind_str_label(locale, &item.card.kind).to_string()];
        if let Some(plan) = item.card.game_plan {
            subtitle_parts.push(game_plan_label(locale, plan).to_string());
        }
        if let Some(stability) = item.card.stability
            && stability > 0.0
        {
            subtitle_parts.push(format!(
                "S {}",
                format_interval(locale, (stability * 86_400.0).round() as i64)
            ));
        }

        Self {
            meta: SelectedCardMeta {
                id: item.card.id,
                version: item.card.version,
                tags_version: item.browse.tags_version,
                deck_ids: item.browse.decks.iter().map(|d| d.id).collect(),
            },
            summary: format_card_position_summary(item, locale),
            tags: merged_card_tags(item),
            subtitle: subtitle_parts.join(" · "),
            reviews: item.card.review_count,
            due: item.card.due_at,
            hold: item.browse.hold.clone(),
        }
    }
}

type BrowserRows = std::rc::Rc<Vec<BrowserRow>>;

/// Complete Flashcards & Anki browser/deck/sync state.
pub struct FlashcardsState {
    pub decks: Vec<Deck>,
    pub decks_loading: bool,
    pub decks_error: Option<String>,
    pub selected_deck: String,
    pub deck_filter_input: Entity<InputState>,
    pub new_deck_input: Entity<InputState>,
    pub show_create_deck: bool,

    // Card browser + 9 filters + saved topics + tag editor
    pub filters: CardFilterState,
    pub show_advanced_filters: bool,
    pub q_input: Entity<InputState>,
    pub player_input: Entity<InputState>,
    pub tag_input: Entity<InputState>,
    pub topics_input: Entity<InputState>,
    pub comment_input: Entity<InputState>,
    pub position_id_input: Entity<InputState>,
    pub topic_name_input: Entity<InputState>,
    pub edit_tag_input: Entity<InputState>,
    pub page: usize,
    pub page_size: usize,
    pub card_page: Option<CardPage>,
    formatted_rows: std::cell::RefCell<Option<(Locale, BrowserRows)>>,
    row_scroll: gpui_kit::UniformListScrollHandle,
    pub counting: bool,
    pub count_scope: Option<(String, CardFilterState)>,
    pub round_size: i64,
    pub cards_loading: bool,
    pub cards_error: Option<String>,
    pub selection: CardSelectionSet,
    pub saved_topics: Vec<CardTopic>,
    pub suggested_tags: Vec<String>,

    // Resizable preview pane
    pub preview_width: u32,
    pub splitter_focus: FocusHandle,
    pub preview_card_id: Option<Uuid>,
    pub preview_answer: Option<CardAnswer>,
    pub preview_answer_loading: bool,
    pub preview_board_view: Entity<BoardView>,
    pub preview_anki_view: Entity<AnkiCardFaceView>,

    // Anki transfer & AnkiConnect status
    pub transfer_status: Option<String>,
    pub transfer_error: Option<String>,
    pub transfer_busy: bool,
    pub reimport_policy: AnkiReimportPolicy,
    pub anki_connect: Option<AnkiConnectStatus>,
    pub deck_auto_sync: Option<AutoSyncSettings>,
    pub show_tools_drawer: bool,
}

impl FlashcardsState {
    pub fn new(
        initial_deck_id: String,
        initial_preview_width: Option<u32>,
        preview_board_view: Entity<BoardView>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let deck_filter_input = localized_input("learning", "filterDecks", window, cx);
        let new_deck_input = localized_input("learning", "deckName", window, cx);
        let q_input = localized_input("card-search", "search", window, cx);
        let player_input = localized_input("learning", "player", window, cx);
        let tag_input = localized_input("learning", "tags", window, cx);
        let topics_input = localized_input("card-practice", "topicFilter", window, cx);
        let comment_input = localized_input("learning", "notes", window, cx);
        let position_id_input = localized_input("app", "app.positionId", window, cx);
        let topic_name_input = localized_input("card-practice", "topicName", window, cx);
        let edit_tag_input = localized_input("card-practice", "addTag", window, cx);
        let preview_anki_view = cx.new(|cx| AnkiCardFaceView::new(None, cx));

        Self {
            decks: Vec::new(),
            decks_loading: false,
            decks_error: None,
            selected_deck: if initial_deck_id.trim().is_empty() {
                ALL_CARDS_DECK.to_string()
            } else {
                initial_deck_id
            },
            deck_filter_input,
            new_deck_input,
            show_create_deck: false,
            filters: CardFilterState::default(),
            show_advanced_filters: false,
            q_input,
            player_input,
            tag_input,
            topics_input,
            comment_input,
            position_id_input,
            topic_name_input,
            edit_tag_input,
            page: 1,
            page_size: saved_page_size("study-card-browser-table", cx),
            card_page: None,
            formatted_rows: Default::default(),
            row_scroll: gpui_kit::UniformListScrollHandle::new(),
            counting: false,
            count_scope: None,
            round_size: 10,
            cards_loading: false,
            cards_error: None,
            selection: CardSelectionSet::default(),
            saved_topics: Vec::new(),
            suggested_tags: Vec::new(),
            preview_width: clamp_preview_width(
                initial_preview_width.unwrap_or(DEFAULT_CARD_PREVIEW_WIDTH),
            ),
            splitter_focus: cx.focus_handle(),
            preview_card_id: None,
            preview_answer: None,
            preview_answer_loading: false,
            preview_board_view,
            preview_anki_view,
            transfer_status: None,
            transfer_error: None,
            transfer_busy: false,
            reimport_policy: AnkiReimportPolicy::default(),
            anki_connect: None,
            deck_auto_sync: None,
            show_tools_drawer: false,
        }
    }

    /// Returns the concrete UUID of the selected deck, or `None` for All / Without Deck.
    pub fn selected_deck_uuid(&self) -> Option<Uuid> {
        Uuid::parse_str(&self.selected_deck).ok()
    }

    pub fn selected_deck_record(&self) -> Option<&Deck> {
        let id = self.selected_deck_uuid()?;
        self.decks.iter().find(|d| d.id == id)
    }

    pub fn preview_item(&self) -> Option<&CardBrowseItem> {
        let id = self.preview_card_id?;
        self.card_page
            .as_ref()?
            .items
            .iter()
            .find(|item| item.card.id == id)
    }

    pub fn sync_filters_from_inputs(&mut self, cx: &App) {
        self.filters.q = self.q_input.read(cx).value().to_string();
        self.filters.player = self.player_input.read(cx).value().to_string();
        self.filters.tag = self.tag_input.read(cx).value().to_string();
        self.filters.topics = self.topics_input.read(cx).value().to_string();
        self.filters.comment = self.comment_input.read(cx).value().to_string();
        self.filters.position_id = self.position_id_input.read(cx).value().to_string();
    }

    pub fn push_filters_to_inputs(&self, window: &mut Window, cx: &mut App) {
        let f = &self.filters;
        self.q_input
            .update(cx, |s, cx| s.set_value(f.q.clone(), window, cx));
        self.player_input
            .update(cx, |s, cx| s.set_value(f.player.clone(), window, cx));
        self.tag_input
            .update(cx, |s, cx| s.set_value(f.tag.clone(), window, cx));
        self.topics_input
            .update(cx, |s, cx| s.set_value(f.topics.clone(), window, cx));
        self.comment_input
            .update(cx, |s, cx| s.set_value(f.comment.clone(), window, cx));
        self.position_id_input
            .update(cx, |s, cx| s.set_value(f.position_id.clone(), window, cx));
    }

    /// Synchronizes preview `BoardView` or strictly scoped `AnkiCardFaceView` (`kind == "anki"` only).
    pub fn sync_preview_visuals(&self, visible: bool, cx: &mut App) {
        let Some(item) = self.preview_item() else {
            self.preview_anki_view
                .update(cx, |v, cx| v.set_request(None, cx));
            return;
        };
        if item.card.kind == "anki" {
            let side = if self.preview_answer.is_some() {
                AnkiCardSide::Back
            } else {
                AnkiCardSide::Front
            };
            self.preview_anki_view.update(cx, |v, cx| {
                v.set_visible(visible, cx);
                v.set_request(Some(AnkiCardFaceRequest::new(item.card.id, side)), cx);
            });
            return;
        }
        self.preview_anki_view
            .update(cx, |v, cx| v.set_request(None, cx));
        if let Some(pos) = &item.card.position {
            let bp = position_to_board_position(pos);
            let preview = if item.card.kind == "checker" {
                self.preview_answer
                    .as_ref()
                    .and_then(|a| a.solution.as_ref())
                    .and_then(|s| {
                        s.decision
                            .as_ref()
                            .map(|d| d.best.as_str())
                            .or_else(|| s.candidates.first().map(|c| c.notation.as_str()))
                    })
                    .and_then(|n| preview_for_notation(pos, n))
            } else {
                None
            };
            let mode = if preview.is_some() {
                BoardViewMode::Arrows
            } else {
                BoardViewMode::Before
            };
            self.preview_board_view.update(cx, |bv, cx| {
                bv.set_players(
                    item.card.players[0].clone(),
                    item.card.players[1].clone(),
                    cx,
                );
                bv.set_cube_offer_pending(item.card.kind == "cube_response", cx);
                bv.set_show_pip_counts(true, cx);
                bv.set_position(bp, cx);
                bv.set_interaction(None, cx);
                bv.set_preview(preview, mode, cx);
            });
        }
    }

    pub fn last_page(&self) -> usize {
        let total = self.card_page.as_ref().map_or(0, |p| p.total.max(0)) as usize;
        total.div_ceil(self.page_size).max(1)
    }

    pub(super) fn set_page(&mut self, page: CardPage) {
        let keep_position = self.card_page.as_ref().is_some_and(|old| {
            old.items.first().map(|i| i.card.id) == page.items.first().map(|i| i.card.id)
        });
        if !keep_position {
            self.row_scroll = gpui_kit::UniformListScrollHandle::new();
        }
        self.formatted_rows.take();
        self.card_page = Some(page);
    }

    fn rows(&self, page: &CardPage, locale: Locale) -> BrowserRows {
        let mut cache = self.formatted_rows.borrow_mut();
        if let Some((lang, rows)) = cache.as_ref()
            && *lang == locale
        {
            return rows.clone();
        }
        let rows: BrowserRows = std::rc::Rc::new(
            page.items
                .iter()
                .map(|item| BrowserRow::new(item, locale))
                .collect(),
        );
        *cache = Some((locale, rows.clone()));
        rows
    }

    /// Moves the previewed card selection up or down by `delta` rows (`j`/`k`/`↑`/`↓`).
    pub fn step_preview_row(&mut self, delta: isize) -> Option<Uuid> {
        let items = &self.card_page.as_ref()?.items;
        if items.is_empty() {
            return None;
        }
        let next_idx = match self
            .preview_card_id
            .and_then(|id| items.iter().position(|item| item.card.id == id))
        {
            Some(cur) => (cur as isize + delta).clamp(0, (items.len() - 1) as isize) as usize,
            None => 0,
        };
        self.row_scroll
            .scroll_to_item(next_idx, gpui_kit::ScrollStrategy::Nearest);
        let next_id = items[next_idx].card.id;
        self.preview_card_id = Some(next_id);
        self.preview_answer = None;
        Some(next_id)
    }
}

/// Callbacks wired from `StudyWorkspace` into the Flashcards browser renderer.
pub struct FlashcardsCallbacks {
    pub on_select_deck: UiCallback<String>,
    pub on_toggle_create_deck: UiAction,
    pub on_create_deck: UiCallback<String>,
    pub on_study_deck: UiCallback<Uuid>,
    pub on_practice_cards: UiCallback<Vec<Uuid>>,
    pub on_family: UiCallback<String>,
    pub on_round_size: UiCallback<i64>,
    pub on_start_round: UiCallback<i64>,
    pub on_resume_round: UiCallback<Uuid>,
    pub on_open_manage_decks: UiAction,
    pub on_open_duplicates: UiAction,
    pub on_open_anki_sync_overview: UiAction,
    pub on_export: UiCallback2<Uuid, DeckExport>,
    pub on_import_deck_apkg: UiCallback<Uuid>,
    pub on_import_external_apkg: UiCallback<bool>,
    pub on_set_reimport_policy: UiCallback<AnkiReimportPolicy>,
    pub on_send_to_anki: UiCallback<Uuid>,
    pub on_sync_with_anki: UiCallback<Uuid>,
    pub on_toggle_auto_sync: UiCallback2<Uuid, bool>,
    pub on_apply_filters: UiAction,
    pub on_toggle_advanced: UiAction,
    pub on_set_kind: UiCallback<Option<CardKind>>,
    pub on_set_status: UiCallback<Option<CardReviewState>>,
    pub on_set_game_plan: UiCallback<Option<GamePlan>>,
    pub on_remove_chip: UiCallback<String>,
    pub on_clear_filters: UiAction,
    pub on_save_topic: UiCallback<String>,
    pub on_apply_topic: UiCallback<CardQuery>,
    pub on_delete_topic: UiCallback<Uuid>,
    pub on_select_page: UiCallback<usize>,
    pub on_page_size: UiCallback<usize>,
    pub on_toggle_card_select: UiCallback<SelectedCardMeta>,
    pub on_select_all_page: UiAction,
    pub on_clear_selection: UiAction,
    pub on_preview_card: UiCallback<Uuid>,
    pub on_reveal_preview: UiCallback<Uuid>,
    pub on_open_in_analysis: UiCallback<AnalysisLink>,
    pub on_open_pips_modal: UiCallback<CardQuestion>,
    pub on_open_score_variants: UiCallback<Uuid>,
    pub on_open_timed_preview: UiAction,
    pub on_open_batch_action: UiCallback<BatchCardAction>,
    pub on_apply_tags: UiCallback2<bool, String>, // true = add, false = remove
    pub on_adjust_preview_width: UiCallback<i32>,
    pub on_start_preview_drag: UiCallback<f32>,
    pub on_reset_preview_width: UiAction,
    pub on_toggle_tools: UiAction,
    pub on_retry_decks: UiAction,
}

/// Batch card library operations launched from selection toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchCardAction {
    AddToDeck,
    MoveToDeck,
    RemoveFromDeck,
    DeletePermanently,
}

/// Renders Study → Flashcards & Anki (`LearningCardBrowser` + Deck sidebar + Resizable Preview).
#[allow(clippy::too_many_arguments)]
pub fn render_flashcards_browser(
    state: &FlashcardsState,
    recommended_deck: Option<Uuid>,
    resumable_round_id: Option<Uuid>,
    transfer_section: Option<gpui_kit::AnyElement>,
    viewport_width: f32,
    dragging_preview_splitter: bool,
    palette: NeonPalette,
    cb: FlashcardsCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let selected_deck = state.selected_deck_record();
    let deck_uuid = state.selected_deck_uuid();

    // ── Review, practice and the deck actions menu
    let mut toolbar = div()
        .id("study-flashcards-toolbar")
        .test_support()
        .h_flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .pb(px(10.0))
        .border_b_1()
        .border_color(palette.border);

    let mut left_actions = div().h_flex().flex_wrap().items_center().gap(px(6.0));
    // The all-cards collection follows the same FSRS recommendation as Overview.
    let review_deck = if state.selected_deck == ALL_CARDS_DECK {
        recommended_deck.filter(|id| state.decks.iter().any(|deck| deck.id == *id))
    } else {
        selected_deck.map(|deck| deck.id)
    };
    let on_study = cb.on_study_deck.clone();
    let review_label = review_deck
        .and_then(|id| state.decks.iter().find(|d| d.id == id))
        .map(|deck| {
            I18n::format(
                locale,
                "study",
                if deck.today_due_count == 0 {
                    "reviewNamed"
                } else {
                    "deckReady"
                },
                &[
                    ("name", deck.name.as_str().into()),
                    (
                        "count",
                        format_int(locale, deck.today_due_count as i64).into(),
                    ),
                ],
            )
        })
        .unwrap_or_else(|| I18n::t(locale, "study-overview", "studyDue").to_owned());
    left_actions = left_actions.child(
        ActionButton::new("flashcards-study-now")
            .icon(ActionIconName::Cards)
            .label(review_label)
            .primary()
            .tab_stop()
            .disabled(review_deck.is_none())
            .palette(palette)
            .on_click(move |_, window, cx| {
                if let Some(id) = review_deck {
                    on_study(id, window, cx);
                }
            }),
    );
    let size = state.round_size;
    let practice = cb.on_start_round;
    let set_size = cb.on_round_size;
    left_actions = left_actions
        .child(
            ActionButton::new("flashcards-practice")
                .icon(ActionIconName::Play)
                .label(I18n::format(
                    locale,
                    "study",
                    "practiceSize",
                    &[("count", size.into())],
                ))
                .tooltip(I18n::t(locale, "study", "practiceHint"))
                .tab_stop()
                .palette(palette)
                .on_click(move |_, window, cx| practice(size, window, cx)),
        )
        .child(
            Button::new("flashcards-round-size")
                .h(px(CONTROL_HEIGHT))
                .text_control()
                .label(I18n::t(locale, "study", "roundSize"))
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for n in [10_i64, 20] {
                        let set = set_size.clone();
                        menu = menu.item(
                            PopupMenuItem::new(I18n::format(
                                locale,
                                "study",
                                "practiceSize",
                                &[("count", n.into())],
                            ))
                            .checked(size == n)
                            .on_click(move |_, window, cx| set(n, window, cx)),
                        );
                    }
                    menu
                }),
        )
        .when_some(resumable_round_id, |this, rid| {
            let on_resume = cb.on_resume_round.clone();
            this.child(
                ActionButton::new("flashcards-resume-round")
                    .icon(ActionIconName::Resume)
                    .label(I18n::t(locale, "card-practice", "resume"))
                    .palette(palette)
                    .on_click(move |_, window, cx| on_resume(rid, window, cx)),
            )
        })
        .child({
            let on_timed = cb.on_open_timed_preview.clone();
            ActionButton::new("flashcards-timed-preview")
                .icon(ActionIconName::View)
                .label(I18n::t(locale, "card-practice", "preview"))
                .palette(palette)
                .on_click(move |_, window, cx| on_timed(window, cx))
        });

    let busy = state.transfer_busy;
    let policy = state.reimport_policy;
    let files = Button::new("flashcards-file-actions")
        .h(px(CONTROL_HEIGHT))
        .text_control()
        .label(I18n::t(locale, "study", "files"))
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, window, cx| {
            if let Some(id) = deck_uuid {
                for (key, format) in [
                    (
                        "exportNdeck",
                        DeckExport::Portable {
                            progress: false,
                            all_source_media: false,
                        },
                    ),
                    (
                        "exportNdeckProgress",
                        DeckExport::Portable {
                            progress: true,
                            all_source_media: false,
                        },
                    ),
                    (
                        "exportNdeckMedia",
                        DeckExport::Portable {
                            progress: false,
                            all_source_media: true,
                        },
                    ),
                    (
                        "exportNdeckProgressMedia",
                        DeckExport::Portable {
                            progress: true,
                            all_source_media: true,
                        },
                    ),
                    ("exportAnkiCopy", DeckExport::AnkiCopy),
                ] {
                    let export = cb.on_export.clone();
                    menu = menu.item(
                        PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                            .disabled(busy)
                            .on_click(move |_, window, cx| export(id, format, window, cx)),
                    );
                    if matches!(format, DeckExport::AnkiCopy) {
                        menu = menu.label(I18n::t(locale, "card-practice", "ankiCopyExclusions"));
                    }
                }
                let import = cb.on_import_deck_apkg.clone();
                menu = menu.item(
                    PopupMenuItem::new(I18n::t(locale, "card-practice", "ankiImport"))
                        .disabled(busy)
                        .on_click(move |_, window, cx| import(id, window, cx)),
                );
                menu = menu.separator();
            }
            let set_policy = cb.on_set_reimport_policy.clone();
            menu = menu.submenu(
                I18n::t(locale, "card-practice", "ankiExistingNotes"),
                window,
                cx,
                move |mut choices, _, _| {
                    for (key, choice) in [
                        ("ankiUpdateNotes", AnkiReimportPolicy::Update),
                        ("ankiKeepNotes", AnkiReimportPolicy::KeepMine),
                        ("ankiMergeTypes", AnkiReimportPolicy::MergeNoteTypes),
                    ] {
                        let select = set_policy.clone();
                        choices = choices.item(
                            PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                                .checked(choice == policy)
                                .on_click(move |_, window, cx| select(choice, window, cx)),
                        );
                    }
                    choices
                },
            );
            for (key, with_progress) in [
                ("externalAnkiImport", false),
                ("ankiImportWithProgress", true),
            ] {
                let import = cb.on_import_external_apkg.clone();
                menu = menu.item(
                    PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                        .disabled(busy)
                        .on_click(move |_, window, cx| import(with_progress, window, cx)),
                );
            }
            menu
        });
    let menu = Button::new("flashcards-deck-actions")
        .h(px(CONTROL_HEIGHT))
        .text_control()
        .label(I18n::t(locale, "deck-library", "deckActions"))
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for (key, action) in [
                ("decks", cb.on_open_manage_decks.clone()),
                ("duplicates", cb.on_open_duplicates.clone()),
            ] {
                menu = menu.item(
                    PopupMenuItem::new(I18n::t(locale, "deck-library", key))
                        .on_click(move |_, window, cx| action(window, cx)),
                );
            }
            menu
        });
    let sync = Button::new("flashcards-sync-actions")
        .h(px(CONTROL_HEIGHT))
        .text_control()
        .label(I18n::t(locale, "card-practice", "ankiOverview"))
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            let overview = cb.on_open_anki_sync_overview.clone();
            menu = menu.item(
                PopupMenuItem::new(I18n::t(locale, "card-practice", "ankiOverview"))
                    .on_click(move |_, window, cx| overview(window, cx)),
            );
            if let Some(id) = deck_uuid {
                for (key, action) in [
                    ("sendAnki", cb.on_send_to_anki.clone()),
                    ("syncAnkiReviews", cb.on_sync_with_anki.clone()),
                ] {
                    menu = menu.item(
                        PopupMenuItem::new(I18n::t(locale, "card-practice", key))
                            .disabled(busy)
                            .on_click(move |_, window, cx| action(id, window, cx)),
                    );
                }
            }
            menu
        });
    let right_actions = div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(menu)
        .child(files)
        .child(sync)
        .child({
            let on_tools = cb.on_toggle_tools.clone();
            crate::ui::panel_toggle(
                "flashcards-study-tools",
                I18n::t(locale, "card-practice", "studyTools"),
                Some(ActionIconName::Filter),
                state.show_tools_drawer,
            )
            .on_click(move |_, window, cx| on_tools(window, cx))
        });

    toolbar = toolbar.child(left_actions).child(right_actions);

    // ── Left Sidebar: Hierarchical Deck Selector (filter input when > 12 decks)
    let filter_text = state.deck_filter_input.read(cx).value().to_string();
    let deck_groups = group_decks(&state.decks, &filter_text, deck_uuid);

    let mut deck_sidebar = div()
        .id("study-deck-selector")
        .min_h_0()
        .overflow_y_scroll()
        .test_support()
        .v_flex()
        .gap(px(6.0))
        .w(px(230.0))
        .flex_shrink_0()
        .p(px(10.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "learning",
                    "chooseDeck",
                )))
                .child({
                    let on_toggle = cb.on_toggle_create_deck.clone();
                    gpui_kit::component::button::Toggle::new("deck-create-toggle")
                        .icon(ActionIconName::Add)
                        .checked(state.show_create_deck)
                        .tooltip(I18n::t(locale, "learning", "newDeck"))
                        .on_click(move |_, window, cx| on_toggle(window, cx))
                }),
        );

    if state.show_create_deck {
        let on_create = cb.on_create_deck.clone();
        let inp = state.new_deck_input.clone();
        deck_sidebar = deck_sidebar.child(
            div()
                .v_flex()
                .gap(px(6.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .bg(palette.surface_alt)
                .child(Input::new(&state.new_deck_input).id("new-deck-name-input"))
                .child(
                    ActionButton::new("new-deck-submit")
                        .icon(ActionIconName::Confirm)
                        .label(I18n::t(locale, "learning", "create"))
                        .primary()
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            let name = inp.read(cx).value().trim().to_string();
                            if !name.is_empty() {
                                on_create(name, window, cx);
                            }
                        }),
                ),
        );
    }

    // Show deck filter input when > 12 decks (requirement!)
    if state.decks.len() > DECK_FILTER_THRESHOLD {
        deck_sidebar = deck_sidebar.child(
            div()
                .id("deck-filter-wrapper")
                .test_support()
                .child(Input::new(&state.deck_filter_input).id("deck-filter-input")),
        );
    }

    let render_deck_row = |el_id: SharedString,
                           label: String,
                           meta: Option<String>,
                           target: String,
                           active: bool,
                           on_sel: UiCallback<String>| {
        let hover_bg = palette.surface_alt;
        gpui_kit::base::Button::new(el_id)
            .aria_selected(active)
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(if active {
                palette.selected
            } else {
                palette.surface
            })
            .hover(move |s| s.bg(hover_bg))
            .on_click(move |_, window, cx| on_sel(target.clone(), window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_label()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active { palette.accent } else { palette.text })
                    .child(label),
            )
            .when_some(meta, |this, m| {
                this.child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(palette.muted)
                        .child(m),
                )
            })
    };

    deck_sidebar = deck_sidebar
        .child(render_deck_row(
            "deck-option-all".into(),
            I18n::t(locale, "card-search", "allCards").to_string(),
            None,
            ALL_CARDS_DECK.to_string(),
            state.selected_deck == ALL_CARDS_DECK,
            cb.on_select_deck.clone(),
        ))
        .child(render_deck_row(
            "deck-option-none".into(),
            I18n::t(locale, "card-search", "withoutDeck").to_string(),
            None,
            WITHOUT_DECK_ID.to_string(),
            state.selected_deck == WITHOUT_DECK_ID,
            cb.on_select_deck.clone(),
        ));

    for group in deck_groups {
        if !group.path.is_empty() {
            deck_sidebar = deck_sidebar.child(
                div()
                    .pt(px(6.0))
                    .px(px(6.0))
                    .text_micro()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(palette.muted)
                    .child(group.path),
            );
        }
        for (deck, label) in group.decks {
            let id_str = deck.id.to_string();
            let active = state.selected_deck == id_str;
            let meta = {
                I18n::format(
                    locale,
                    "study",
                    "deckTodayTotal",
                    &[
                        (
                            "today",
                            Param::from(format_int(locale, deck.today_due_count as i64)),
                        ),
                        ("total", Param::from(format_int(locale, deck.card_count))),
                    ],
                )
            };
            deck_sidebar = deck_sidebar.child(render_deck_row(
                SharedString::from(format!("deck-option-{}", deck.id)),
                label,
                Some(meta),
                id_str,
                active,
                cb.on_select_deck.clone(),
            ));
        }
    }

    // Auto-sync status strip inside sidebar when a specific deck is chosen
    if let (Some(id), Some(auto)) = (deck_uuid, &state.deck_auto_sync) {
        let enabled = auto.profile.is_some();
        let on_toggle_auto = cb.on_toggle_auto_sync.clone();
        let sync_switch = Switch::new("deck-auto-sync-toggle")
            .label(I18n::t(locale, "card-practice", "ankiAutoSync"))
            .checked(enabled)
            .on_change(move |&checked, window, cx| on_toggle_auto(id, checked, window, cx));
        deck_sidebar = deck_sidebar.child(
            div()
                .v_flex()
                .gap(px(4.0))
                .pt(px(8.0))
                .mt(px(4.0))
                .border_t_1()
                .border_color(palette.border)
                .when(enabled, |col| {
                    let key = match auto.last_outcome {
                        Some(SyncOutcome::Synced) => "ankiUpToDate",
                        Some(SyncOutcome::Failed) => "ankiAutoFailed",
                        Some(SyncOutcome::NoMatches) => "ankiAutoNoMatches",
                        None => "ankiAutoWaiting",
                    };
                    col.child(
                        div()
                            .text_label()
                            .text_color(if matches!(auto.last_outcome, Some(SyncOutcome::Failed)) {
                                palette.warning_text
                            } else {
                                palette.text
                            })
                            .child(I18n::t(locale, "card-practice", key)),
                    )
                    .when_some(auto.last_synced_at, |c, time| {
                        c.child(
                            div()
                                .text_micro()
                                .text_color(palette.muted)
                                .child(format_datetime_short_local(locale, time)),
                        )
                    })
                    .child(
                        div()
                            .text_micro()
                            .text_color(palette.muted)
                            .child(I18n::t(locale, "study", "syncHint")),
                    )
                })
                .child(sync_switch)
                .when_some(auto.profile.as_deref(), |this, profile| {
                    this.child(
                        div()
                            .text_micro()
                            .text_color(palette.muted)
                            .child(I18n::format(
                                locale,
                                "card-practice",
                                "ankiAutoProfile",
                                &[("profile", Param::from(profile))],
                            )),
                    )
                }),
        );
    }

    // ── Center Column: 9-Filter Bar + Topics + Batch Selection Bar + Paginated Table
    let on_apply = cb.on_apply_filters.clone();
    let on_adv = cb.on_toggle_advanced.clone();
    let mut filter_bar = div()
        .v_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.0))
                        .child(Input::new(&state.q_input).id("card-filter-q")),
                )
                .child(
                    div()
                        .w(px(150.0))
                        .child(Input::new(&state.player_input).id("card-filter-player")),
                )
                .child(
                    ActionButton::new("card-filter-apply")
                        .icon(ActionIconName::Search)
                        .label(I18n::t(locale, "card-search", "search"))
                        .primary()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_apply(window, cx)),
                )
                .child(
                    crate::ui::panel_toggle(
                        "card-filter-advanced-toggle",
                        I18n::t(locale, "study", "filters"),
                        Some(ActionIconName::Filter),
                        state.show_advanced_filters,
                    )
                    .on_click(move |_, window, cx| on_adv(window, cx)),
                ),
        );

    if state.show_advanced_filters {
        let kind_row = filter_radios(
            "card-kind-group",
            &[
                CardKind::Checker,
                CardKind::CubeOffer,
                CardKind::CubeResponse,
                CardKind::Anki,
            ],
            state.filters.kind,
            I18n::t(locale, "card-search", "allKinds"),
            |kind| card_kind_label(locale, kind).into(),
            move |&kind, window, cx| (cb.on_set_kind)(kind, window, cx),
        );
        let status_row = filter_radios(
            "card-status-group",
            &[
                CardReviewState::New,
                CardReviewState::Due,
                CardReviewState::Reviewed,
                CardReviewState::Difficult,
            ],
            state.filters.status,
            I18n::t(locale, "card-search", "allStatuses"),
            |status| review_status_label(locale, status).into(),
            move |&status, window, cx| (cb.on_set_status)(status, window, cx),
        );
        let plan_row = filter_radios(
            "card-plan-group",
            ALL_GAME_PLANS,
            state.filters.game_plan,
            I18n::t(locale, "recurring-mistakes", "any"),
            |plan| game_plan_label(locale, plan).into(),
            move |&plan, window, cx| (cb.on_set_game_plan)(plan, window, cx),
        )
        .label(I18n::t(locale, "game-plan", "title"));

        filter_bar = filter_bar
            .child(kind_row)
            .child(status_row)
            .child(plan_row)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(140.0))
                            .child(Input::new(&state.tag_input).id("card-filter-tag")),
                    )
                    .child(
                        div()
                            .w(px(180.0))
                            .child(Input::new(&state.topics_input).id("card-filter-topics")),
                    )
                    .child(
                        div()
                            .w(px(150.0))
                            .child(Input::new(&state.comment_input).id("card-filter-comment")),
                    )
                    .child(
                        div()
                            .w(px(160.0))
                            .child(Input::new(&state.position_id_input).id("card-filter-pos-id")),
                    ),
            );
    }

    let chips = state.filters.applied_chips(locale);
    if !chips.is_empty() {
        let on_rm = cb.on_remove_chip.clone();
        let on_clr = cb.on_clear_filters.clone();
        filter_bar = filter_bar.child(
            AppliedFilterChips::new("card-applied-filters", chips)
                .palette(palette)
                .on_remove(move |id, window, cx| on_rm(id.to_string(), window, cx))
                .on_clear_all(move |window, cx| on_clr(window, cx)),
        );
    }

    // Optional Tools Drawer: Saved CardTopics + Transfer Practice
    let mut tools_section = div().v_flex().gap(px(10.0));
    if state.show_tools_drawer {
        let on_save_topic = cb.on_save_topic.clone();
        let topic_inp = state.topic_name_input.clone();
        let mut topics_card = div()
            .id("study-saved-topics")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
            .child(div().text_panel().text_color(palette.text).child(I18n::t(
                locale,
                "card-practice",
                "topics",
            )))
            .child(
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(220.0))
                            .child(Input::new(&state.topic_name_input).id("card-topic-name-input")),
                    )
                    .child(
                        ActionButton::new("card-topic-save")
                            .icon(ActionIconName::Save)
                            .label(I18n::t(locale, "card-practice", "saveTopic"))
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                let name = topic_inp.read(cx).value().trim().to_string();
                                if !name.is_empty() {
                                    on_save_topic(name, window, cx);
                                }
                            }),
                    ),
            );

        if !state.saved_topics.is_empty() {
            let mut topic_chips = div().h_flex().flex_wrap().gap(px(6.0));
            for topic in &state.saved_topics {
                let apply_cb = cb.on_apply_topic.clone();
                let del_cb = cb.on_delete_topic.clone();
                let filter_clone = CardQuery {
                    after: topic.filter.after,
                    page: topic.filter.page,
                    limit: topic.filter.limit,
                    deck_id: topic.filter.deck_id,
                    without_deck: topic.filter.without_deck,
                    q: topic.filter.q.clone(),
                    player: topic.filter.player.clone(),
                    tag: topic.filter.tag.clone(),
                    topics: topic.filter.topics.clone(),
                    game_plan: topic.filter.game_plan,
                    comment: topic.filter.comment.clone(),
                    position_id: topic.filter.position_id.clone(),
                    kind: topic.filter.kind,
                    status: topic.filter.status,
                };
                let tid = topic.id;
                topic_chips = topic_chips.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.surface_alt)
                        .child(
                            ActionButton::new(SharedString::from(format!("apply-topic-{tid}")))
                                .label(topic.name.clone())
                                .variant(ActionButtonVariant::Ghost)
                                .palette(palette)
                                .on_click(move |_, window, cx| {
                                    let q = CardQuery {
                                        after: filter_clone.after,
                                        page: filter_clone.page,
                                        limit: filter_clone.limit,
                                        deck_id: filter_clone.deck_id,
                                        without_deck: filter_clone.without_deck,
                                        q: filter_clone.q.clone(),
                                        player: filter_clone.player.clone(),
                                        tag: filter_clone.tag.clone(),
                                        topics: filter_clone.topics.clone(),
                                        game_plan: filter_clone.game_plan,
                                        comment: filter_clone.comment.clone(),
                                        position_id: filter_clone.position_id.clone(),
                                        kind: filter_clone.kind,
                                        status: filter_clone.status,
                                    };
                                    apply_cb(q, window, cx)
                                }),
                        )
                        .child(
                            ActionButton::new(SharedString::from(format!("delete-topic-{tid}")))
                                .icon(ActionIconName::Close)
                                .tooltip(I18n::t(locale, "card-practice", "deleteTopic"))
                                .variant(ActionButtonVariant::Ghost)
                                .dense_nav()
                                .palette(palette)
                                .on_click(move |_, window, cx| del_cb(tid, window, cx)),
                        ),
                );
            }
            topics_card = topics_card.child(topic_chips);
        }
        tools_section = tools_section.child(topics_card);
        if let Some(transfer) = transfer_section {
            tools_section = tools_section.child(transfer);
        }
    }

    // Batch Selection Action Bar + Tag Editor
    let selected_count = state.selection.len();
    let mut selection_bar = div()
        .h_flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0));

    let total_cards = state.card_page.as_ref().map_or(0, |p| p.total);
    if state.filters.status == Some(CardReviewState::Difficult) {
        filter_bar = filter_bar.child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "study",
            "difficultHint",
        )));
    }
    selection_bar = selection_bar.child(
        div()
            .h_flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(palette.muted)
                    .child(if state.counting {
                        I18n::t(locale, "study", "counting").to_owned()
                    } else {
                        I18n::format(
                            locale,
                            "card-search",
                            "found",
                            &[("count", total_cards.into())],
                        )
                    }),
            )
            .child({
                let on_all = cb.on_select_all_page.clone();
                ActionButton::new("cards-select-page")
                    .icon(ActionIconName::SelectAll)
                    .label(I18n::t(locale, "position-browser", "selectPage"))
                    .variant(ActionButtonVariant::Ghost)
                    .palette(palette)
                    .on_click(move |_, window, cx| on_all(window, cx))
            }),
    );

    if selected_count > 0 {
        let selected = state.selection.ids();
        let practice = cb.on_practice_cards.clone();
        selection_bar = selection_bar.child(
            ActionButton::new("cards-practice-selection")
                .label(I18n::t(locale, "study", "practiceSelection"))
                .palette(palette)
                .on_click(move |_, window, cx| practice(selected.clone(), window, cx)),
        );
        let on_add = cb.on_open_batch_action.clone();
        let on_move = cb.on_open_batch_action.clone();
        let on_rm = cb.on_open_batch_action.clone();
        let on_del = cb.on_open_batch_action.clone();
        let on_clear = cb.on_clear_selection.clone();
        let on_add_tag = cb.on_apply_tags.clone();
        let on_rm_tag = cb.on_apply_tags.clone();
        let tag_inp_add = state.edit_tag_input.clone();
        let tag_inp_rm = state.edit_tag_input.clone();

        selection_bar = selection_bar.child(
            div()
                .id("card-selection-actions")
                .test_support()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_label()
                        .tabular_nums()
                        .text_color(palette.accent)
                        .child(format!("{selected_count}/{CARD_SELECTION_LIMIT}")),
                )
                .child(
                    ActionButton::new("cards-batch-add")
                        .icon(ActionIconName::Add)
                        .label(I18n::t(locale, "deck-library", "addCards"))
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            on_add(BatchCardAction::AddToDeck, window, cx)
                        }),
                )
                .when(deck_uuid.is_some() && state.decks.len() >= 2, |this| {
                    this.child(
                        ActionButton::new("cards-batch-move")
                            .icon(ActionIconName::Move)
                            .label(I18n::format(
                                locale,
                                "deck-library",
                                "move",
                                &[("count", Param::from(selected_count as i64))],
                            ))
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                on_move(BatchCardAction::MoveToDeck, window, cx)
                            }),
                    )
                })
                .when(deck_uuid.is_some(), |this| {
                    this.child(
                        ActionButton::new("cards-batch-remove")
                            .label(I18n::t(locale, "deck-library", "removeCards"))
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                on_rm(BatchCardAction::RemoveFromDeck, window, cx)
                            }),
                    )
                })
                .child(
                    ActionButton::new("cards-batch-delete")
                        .icon(ActionIconName::Delete)
                        .label(I18n::t(locale, "deck-library", "deleteCards"))
                        .danger()
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            on_del(BatchCardAction::DeletePermanently, window, cx)
                        }),
                )
                .child(
                    div()
                        .w(px(120.0))
                        .child(Input::new(&state.edit_tag_input).id("batch-tag-input")),
                )
                .child(
                    ActionButton::new("cards-tag-add")
                        .icon(ActionIconName::Tags)
                        .label(I18n::t(locale, "card-practice", "addTag"))
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            let tag = tag_inp_add.read(cx).value().trim().to_string();
                            if !tag.is_empty() {
                                on_add_tag(true, tag, window, cx);
                            }
                        }),
                )
                .child(
                    ActionButton::new("cards-tag-remove")
                        .label(I18n::t(locale, "card-practice", "removeTag"))
                        .palette(palette)
                        .on_click(move |_, window, cx| {
                            let tag = tag_inp_rm.read(cx).value().trim().to_string();
                            if !tag.is_empty() {
                                on_rm_tag(false, tag, window, cx);
                            }
                        }),
                )
                .child(
                    ActionButton::new("cards-selection-clear")
                        .icon(ActionIconName::Clear)
                        .variant(ActionButtonVariant::Ghost)
                        .dense_nav()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_clear(window, cx)),
                ),
        );
    }

    // Card table list (50/page)
    let card_status = || {
        div()
            .id("study-card-browser-table")
            .test_support()
            .v_flex()
            .flex_1()
            .rounded(px(6.))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface)
    };
    let browser = if let Some(err) = &state.cards_error {
        let retry = cb.on_retry_decks.clone();
        card_status()
            .p(px(12.0))
            .child(
                StatusBanner::new("cards-load-err", BannerKind::Error, err.clone())
                    .palette(palette)
                    .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                        retry(window, cx);
                    }),
            )
            .into_any_element()
    } else if state.cards_loading && state.card_page.is_none() {
        card_status()
            .p(px(20.0))
            .text_body()
            .text_color(palette.muted)
            .child(I18n::t(locale, "learning", "loading"))
            .into_any_element()
    } else if let Some(page_data) = &state.card_page {
        if page_data.items.is_empty() {
            card_status()
                .p(px(12.0))
                .child(
                    EmptyState::new(
                        "cards-empty-state",
                        I18n::t(locale, "learning", "title"),
                        I18n::t(locale, "card-search", "noResults"),
                    )
                    .icon(ActionIconName::Cards)
                    .palette(palette),
                )
                .into_any_element()
        } else {
            let now = chrono::Utc::now();
            let layout = table::Layout::new("study-card-browser-table", cx);
            let columns = layout.columns([
                (Fixed(22.), ""),
                (Fill(0.), I18n::t(locale, "learning", "question")),
                (Fixed(88.), I18n::t(locale, "card-search", "status")),
                (Fixed(64.), I18n::t(locale, "study", "reviewsColumn")),
                (Fixed(130.), I18n::t(locale, "learning", "tags")),
            ]);
            let table =
                table::sized(
                    "study-card-browser-table",
                    palette,
                    columns.map(|(width, _)| width),
                    6.,
                )
                .accessibility_label(I18n::t(locale, "study", "cards"))
                .row_count(page_data.items.len() + 1)
                .column_count(columns.len())
                .child(
                    table::header("heading", palette)
                        .child(
                            columns[0]
                                .0
                                .apply(layout.head(0, palette))
                                .aria_label(I18n::t(locale, "library", "selection")),
                        )
                        .children(columns.iter().enumerate().skip(1).map(
                            |(idx, (width, label))| {
                                let reload = cb.on_select_page.clone();
                                width.apply(layout.heading_with(
                                    table::head(idx + 1),
                                    idx,
                                    label,
                                    palette,
                                    move |window, cx| reload(1, window, cx),
                                ))
                            },
                        )),
                );
            let rows = state.rows(page_data, locale);
            let selection = state.selection.clone();
            let preview = state.preview_card_id;
            let toggle = cb.on_toggle_card_select.clone();
            let show = cb.on_preview_card.clone();
            let list = gpui_kit::uniform_list("study-card-rows", rows.len(), move |range, _, _| {
                let cell = table::cells(&columns);
                range
                    .map(|idx| {
                        let row = &rows[idx];
                        let meta = row.meta.clone();
                        let card_id = meta.id;
                        let checked = selection.contains(card_id);
                        let active = preview == Some(card_id);
                        let on_toggle = toggle.clone();
                        let on_prev = show.clone();
                        let hover_bg = palette.surface_alt;
                        let position_summary = row.summary.clone();
                        let all_tags = &row.tags;
                        let (due_label, due_tone) = match &row.hold {
                            Some(neondojo::learning::StudyHold::Suspended) => (
                                I18n::t(locale, "study", "suspended").to_owned(),
                                DueBadgeTone::Upcoming,
                            ),
                            Some(neondojo::learning::StudyHold::BuriedUntil(_)) => (
                                I18n::t(locale, "study", "buried").to_owned(),
                                DueBadgeTone::Upcoming,
                            ),
                            None => format_card_due_badge(row.reviews, row.due, now, locale),
                        };
                        let (due_fg, due_bg) = match due_tone {
                            DueBadgeTone::New => (palette.accent, palette.selected),
                            DueBadgeTone::DueNow => (palette.warning_text, palette.warning_bg),
                            DueBadgeTone::Upcoming => (palette.muted, palette.surface_alt),
                        };
                        // Only two lines fit the fixed row. Keep the count outside the wrap.
                        const MAX_VISIBLE_TAGS: usize = 2;
                        let mut chips = div()
                            .h_flex()
                            .min_w_0()
                            .flex_wrap()
                            .gap(px(3.0))
                            .overflow_hidden();
                        for tag in all_tags.iter().take(MAX_VISIBLE_TAGS) {
                            chips = chips.child(
                                div()
                                    .text_micro()
                                    .truncate()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(palette.surface_alt)
                                    .border_1()
                                    .border_color(palette.border)
                                    .text_color(palette.muted)
                                    .child(tag.clone()),
                            );
                        }
                        let mut tags_cell = cell(5).h_flex().gap(px(3.0)).child(chips);
                        if all_tags.len() > MAX_VISIBLE_TAGS {
                            tags_cell = tags_cell.child(
                                div()
                                    .flex_shrink_0()
                                    .text_micro()
                                    .text_color(palette.muted)
                                    .child(format!("+{}", all_tags.len() - MAX_VISIBLE_TAGS)),
                            );
                        }

                        table::row(
                            SharedString::from(format!("card-row-{card_id}")),
                            idx + 2,
                            palette,
                        )
                        .h(px(56.))
                        .overflow_hidden()
                        .aria_selected(active)
                        .bg(if active {
                            palette.selected
                        } else {
                            palette.surface
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| on_prev(card_id, window, cx))
                        .child(
                            cell(1).child(
                                Checkbox::new(SharedString::from(format!("card-select-{card_id}")))
                                    .checked(checked)
                                    .accessibility_label(I18n::format(
                                        locale,
                                        "library",
                                        "select",
                                        &[("name", position_summary.as_str().into())],
                                    ))
                                    .on_change(move |_, window, cx| {
                                        cx.stop_propagation();
                                        on_toggle(meta.clone(), window, cx);
                                    }),
                            ),
                        )
                        .child(
                            cell(2)
                                .v_flex()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_table()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.text)
                                        .truncate()
                                        .child(position_summary),
                                )
                                .child(
                                    div()
                                        .text_meta()
                                        .text_color(palette.muted)
                                        .truncate()
                                        .child(row.subtitle.clone()),
                                ),
                        )
                        .child(
                            cell(3).h_flex().items_center().child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(due_bg)
                                    .text_micro()
                                    .font_weight(FontWeight::MEDIUM)
                                    .tabular_nums()
                                    .text_color(due_fg)
                                    .child(due_label),
                            ),
                        )
                        .child(
                            cell(4)
                                .text_right()
                                .tabular_nums()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(format_int(locale, i64::from(row.reviews))),
                        )
                        .child(tags_cell)
                    })
                    .collect()
            })
            .track_scroll(&state.row_scroll)
            .flex_1()
            .min_h_0()
            .w_full();
            div()
                .id("study-card-browser-scroll")
                .test_support()
                .w_full()
                .min_w_0()
                .max_w_full()
                .overflow_x_scroll()
                .flex_1()
                .min_h(px(144.0))
                .child(table.h_full().child(list))
                .into_any_element()
        }
    } else {
        card_status()
            .p(px(12.0))
            .child(
                EmptyState::new(
                    "cards-disconnected-state",
                    I18n::t(locale, "learning", "title"),
                    I18n::t(locale, "learning", "description"),
                )
                .icon(ActionIconName::Cards)
                .palette(palette),
            )
            .into_any_element()
    };

    let last_page = state.last_page();
    let on_page = cb.on_select_page.clone();
    let on_page_size = cb.on_page_size.clone();
    let center_col = div()
        .id("study-card-center")
        .v_flex()
        .min_h_0()
        .overflow_y_scroll()
        .flex_1()
        .min_w(px(240.0))
        .gap(px(10.0))
        .child(filter_bar.flex_shrink_0())
        .when(state.show_tools_drawer, |this| {
            this.child(tools_section.flex_shrink_0())
        })
        .when(state.selection.cap_hit(), |this| {
            this.child(
                StatusBanner::new(
                    "card-selection-cap-banner",
                    BannerKind::Warning,
                    I18n::format(
                        locale,
                        "deck-library",
                        "selectionLimitReached",
                        &[("count", (CARD_SELECTION_LIMIT as i64).into())],
                    ),
                )
                .palette(palette),
            )
        })
        .child(selection_bar.flex_shrink_0())
        .child(browser)
        .child(
            div()
                .id("study-card-pager")
                .test_support()
                .flex_shrink_0()
                .h_flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(rows_per_page(
                    "cards-page-size",
                    state.page_size,
                    palette,
                    cx,
                    move |&size, window, cx| on_page_size(size, window, cx),
                ))
                .when(last_page > 1 && !state.counting, |footer| {
                    footer.child(
                        NumberedSearchPagination::new("cards-pagination", state.page, last_page)
                            .disabled(state.cards_loading)
                            .palette(palette)
                            .on_select(move |p, window, cx| on_page(p, window, cx)),
                    )
                }),
        );

    // ── Resizable Splitter Handle (`CTX_SPLITTER`, persists `LocalUiState::card_preview_width`)
    let on_shrink = cb.on_adjust_preview_width.clone();
    let on_grow = cb.on_adjust_preview_width.clone();
    let on_drag = cb.on_start_preview_drag.clone();
    let on_reset = cb.on_reset_preview_width.clone();
    let splitter_focus = state.splitter_focus.clone();
    let splitter = div()
        .id("card-preview-splitter")
        .test_support()
        .role(gpui_kit::accesskit::Role::Splitter)
        .aria_orientation(gpui_kit::accesskit::Orientation::Vertical)
        .aria_label(I18n::t(locale, "card-search", "resizePreview"))
        .key_context(CTX_SPLITTER)
        .track_focus(&state.splitter_focus.clone().tab_stop(true))
        .tab_index(0)
        .rounded(px(4.0))
        .border_1()
        .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
        .focus_visible(move |s| s.border_2().border_color(palette.accent))
        .v_flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .w(px(28.0))
        .flex_shrink_0()
        .cursor(CursorStyle::ResizeLeftRight)
        .on_mouse_down(gpui_kit::MouseButton::Left, move |ev, window, cx| {
            splitter_focus.focus(window, cx);
            if ev.click_count >= 2 {
                on_reset(window, cx);
            } else {
                on_drag(f32::from(ev.position.x), window, cx);
            }
        })
        .child(
            ActionButton::new("card-preview-grow")
                .icon(ActionIconName::Back)
                .tooltip(I18n::t(locale, "card-search", "resizePreview"))
                .variant(ActionButtonVariant::Ghost)
                .dense_nav()
                .palette(palette)
                .on_click(move |_, window, cx| on_grow(40, window, cx)),
        )
        .child(
            div()
                .id("card-preview-splitter-handle")
                .flex_1()
                .min_h(px(64.0))
                .w(px(if dragging_preview_splitter { 3.0 } else { 2.0 }))
                .rounded(px(1.5))
                .bg(if dragging_preview_splitter {
                    palette.accent
                } else {
                    palette.control_border
                }),
        )
        .child(
            ActionButton::new("card-preview-shrink")
                .icon(ActionIconName::Next)
                .tooltip(I18n::t(locale, "card-search", "resizePreview"))
                .variant(ActionButtonVariant::Ghost)
                .dense_nav()
                .palette(palette)
                .on_click(move |_, window, cx| on_shrink(-40, window, cx)),
        );

    // ── Right Resizable Preview Pane
    let preview_width = clamp_preview_width_for_viewport(state.preview_width, viewport_width);
    let preview_board_h = study_board_height_px((preview_width as f32 - 24.0).max(200.0));
    let mut preview_pane = div()
        .id("study-card-preview-pane")
        .min_h_0()
        .overflow_y_scroll()
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .w(px(preview_width as f32))
        .flex_shrink_0()
        .p(px(12.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(div().h_flex().items_center().justify_between().child(
            div().text_panel().text_color(palette.text).child(I18n::t(
                locale,
                "learning",
                "cardPreview",
            )),
        ));

    if let Some(item) = state.preview_item() {
        let card = &item.card;
        let card_id = card.id;
        let card_clone = card.clone();
        let on_reveal = cb.on_reveal_preview.clone();
        let on_pips = cb.on_open_pips_modal.clone();
        let on_score = cb.on_open_score_variants.clone();
        let on_open_analysis = cb.on_open_in_analysis.clone();
        let practice = cb.on_practice_cards.clone();
        let family = cb.on_family.clone();
        let analysis_source = AnalysisLink::from_card(card);
        let all_tags = merged_card_tags(item);

        if card.kind != "anki"
            && let Some(pos) = &card.position
            && let Some(ctx_strip) = render_match_context_strip(
                "study-preview-match-context",
                pos,
                &card.players,
                &card.kind,
                card.source.as_ref().and_then(|s| s.xg2anki.as_ref()),
                card.game_plan,
                locale,
                palette,
            )
        {
            preview_pane = preview_pane.child(ctx_strip);
        }

        preview_pane = preview_pane
            .child(if card.kind == "anki" {
                state.preview_anki_view.clone().into_any_element()
            } else {
                div()
                    .id("study-preview-board-frame")
                    .test_support()
                    .h(px(preview_board_h))
                    .flex_shrink_0()
                    .w_full()
                    .rounded(px(8.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.surface_alt)
                    .child(state.preview_board_view.clone())
                    .into_any_element()
            })
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(
                        ActionButton::new("preview-show-answer")
                            .icon(ActionIconName::Solution)
                            .label(if state.preview_answer.is_some() {
                                I18n::t(locale, "study", "hideAnswer")
                            } else {
                                I18n::t(locale, "learning", "reveal")
                            })
                            .disabled(state.preview_answer_loading)
                            .palette(palette)
                            .on_click(move |_, window, cx| on_reveal(card_id, window, cx)),
                    )
                    .child(
                        ActionButton::new("preview-review-card")
                            .icon(ActionIconName::Play)
                            .label(I18n::t(locale, "study", "practiceOne"))
                            .tab_stop()
                            .palette(palette)
                            .on_click(move |_, window, cx| practice(vec![card_id], window, cx)),
                    )
                    .when_some(card.position.as_ref(), |row, pos| {
                        let id = pos.position_id.clone();
                        row.child(
                            ActionButton::new("preview-family")
                                .label(I18n::t(locale, "study", "family"))
                                .tooltip(I18n::t(locale, "study", "familyHint"))
                                .palette(palette)
                                .on_click(move |_, window, cx| family(id.clone(), window, cx)),
                        )
                    })
                    .when_some(analysis_source, |this, link| {
                        this.child(
                            ActionButton::new("preview-open-analysis")
                                .icon(ActionIconName::Open)
                                .label(I18n::t(locale, "study", "openInAnalysis"))
                                .variant(ActionButtonVariant::Ghost)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_open_analysis(link, window, cx)),
                        )
                    })
                    .when(card.kind != "anki" && card.position.is_some(), |this| {
                        this.child(
                            ActionButton::new("preview-pips-practice")
                                .label(I18n::t(locale, "card-practice", "pips"))
                                .palette(palette)
                                .on_click(move |_, window, cx| {
                                    on_pips(card_clone.clone(), window, cx)
                                }),
                        )
                    })
                    .when(
                        matches!(card.kind.as_str(), "cube_offer" | "cube_response"),
                        |this| {
                            this.child(
                                ActionButton::new("preview-score-variants")
                                    .icon(ActionIconName::Double)
                                    .label(I18n::t(locale, "card-practice", "score"))
                                    .palette(palette)
                                    .on_click(move |_, window, cx| on_score(card_id, window, cx)),
                            )
                        },
                    ),
            );

        // Card metadata: decks, tags, FSRS stats, and comment excerpt
        let mut meta_box = div()
            .id("study-preview-metadata")
            .test_support()
            .v_flex()
            .gap(px(6.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(palette.border);

        let mut fsrs_parts = vec![I18n::format(
            locale,
            "learning",
            "reviewCount",
            &[("count", Param::from(i64::from(card.review_count)))],
        )];
        if let Some(stability) = card.stability
            && stability > 0.0
        {
            fsrs_parts.push(format!(
                "S {}",
                format_interval(locale, (stability * 86_400.0).round() as i64)
            ));
        }
        fsrs_parts.push(match &item.browse.hold {
            Some(neondojo::learning::StudyHold::Suspended) => {
                I18n::t(locale, "study", "suspended").to_owned()
            }
            Some(neondojo::learning::StudyHold::BuriedUntil(date)) => I18n::format(
                locale,
                "study",
                "buriedUntil",
                &[("date", format_datetime_short_local(locale, *date).into())],
            ),
            None => I18n::format(
                locale,
                "learning",
                "nextDue",
                &[(
                    "date",
                    format_datetime_short_local(locale, card.due_at).into(),
                )],
            ),
        });
        fsrs_parts.insert(
            0,
            if card.source.as_ref().is_some_and(|s| s.xg2anki.is_some()) {
                "XG2Anki".to_owned()
            } else if card.kind == "anki" {
                "Anki".to_owned()
            } else {
                I18n::t(locale, "study", "original").to_owned()
            },
        );
        meta_box = meta_box.child(
            div()
                .text_micro()
                .tabular_nums()
                .text_color(palette.muted)
                .child(fsrs_parts.join(" · ")),
        );

        if !item.browse.decks.is_empty() {
            let mut decks_row = div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_micro()
                        .text_color(palette.muted)
                        .child(format!("{}:", I18n::t(locale, "deck-library", "decks"))),
                );
            for d in &item.browse.decks {
                decks_row = decks_row.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(palette.surface_alt)
                        .border_1()
                        .border_color(palette.border)
                        .text_micro()
                        .text_color(palette.text)
                        .child(d.name.clone()),
                );
            }
            meta_box = meta_box.child(decks_row);
        }

        if !all_tags.is_empty() {
            let mut tags_row = div()
                .id("study-preview-tags")
                .test_support()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_micro()
                        .text_color(palette.muted)
                        .child(format!("{}:", I18n::t(locale, "learning", "tags"))),
                );
            for tag in &all_tags {
                tags_row = tags_row.child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(palette.selected)
                        .text_micro()
                        .text_color(palette.accent)
                        .child(tag.clone()),
                );
            }
            meta_box = meta_box.child(tags_row);
        }

        if !item.browse.comment_excerpt.trim().is_empty() {
            meta_box = meta_box.child(
                div()
                    .id("study-preview-comment-excerpt")
                    .test_support()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(palette.surface_alt)
                    .text_meta()
                    .text_color(palette.text)
                    .child(item.browse.comment_excerpt.clone()),
            );
        }

        preview_pane = preview_pane.child(meta_box);

        if let Some(ans) = &state.preview_answer {
            let best_str = ans
                .solution
                .as_ref()
                .and_then(|s| {
                    s.decision
                        .as_ref()
                        .map(|d| d.best.as_str())
                        .or_else(|| s.candidates.first().map(|c| c.notation.as_str()))
                })
                .unwrap_or("");
            if !best_str.is_empty() {
                preview_pane = preview_pane.child(
                    div()
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(palette.surface_alt)
                        .text_body()
                        .text_color(palette.text)
                        .child(format!(
                            "{}: {}",
                            I18n::t(locale, "learning", "best"),
                            localize_decision(locale, best_str)
                        )),
                );
            }
            if !ans.notes.trim().is_empty() {
                preview_pane = preview_pane.child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(ans.notes.clone()),
                );
            }
        }
    } else {
        preview_pane =
            preview_pane.child(div().text_body().text_color(palette.muted).child(I18n::t(
                locale,
                "learning",
                "previewHint",
            )));
    }

    let mut root = div()
        .id("study-flashcards-panel")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .w_full()
        .flex_1()
        .min_h_0()
        .child(toolbar.flex_shrink_0());

    if let Some(status) = &state.transfer_status {
        root = root.child(
            StatusBanner::new(
                "flashcards-transfer-status",
                BannerKind::Success,
                status.clone(),
            )
            .palette(palette),
        );
    }
    if let Some(err) = &state.decks_error {
        let on_retry = cb.on_retry_decks.clone();
        root = root.child(
            StatusBanner::new("flashcards-decks-err", BannerKind::Error, err.clone())
                .palette(palette)
                .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                    on_retry(window, cx)
                }),
        );
    }
    if let Some(err) = &state.transfer_error {
        root = root.child(
            StatusBanner::new("flashcards-transfer-err", BannerKind::Error, err.clone())
                .palette(palette),
        );
    }
    if let Some(deck) = selected_deck {
        root = root.child(
            div()
                .h_flex()
                .items_center()
                .gap(px(10.0))
                .text_meta()
                .text_color(palette.muted)
                .child(deck.name.clone())
                .child("·")
                .child(format_cards_count(locale, deck.card_count))
                .child("·")
                .child(I18n::format(
                    locale,
                    "study",
                    "ready",
                    &[(
                        "count",
                        format_int(locale, deck.today_due_count as i64).into(),
                    )],
                ))
                .child(I18n::format(
                    locale,
                    "study",
                    "queueDetails",
                    &[
                        (
                            "reviews",
                            format_int(locale, deck.review_due_count as i64).into(),
                        ),
                        (
                            "new",
                            format_int(
                                locale,
                                deck.today_due_count.saturating_sub(deck.review_due_count) as i64,
                            )
                            .into(),
                        ),
                        (
                            "held",
                            format_int(
                                locale,
                                deck.due_count.saturating_sub(deck.today_due_count as i64),
                            )
                            .into(),
                        ),
                    ],
                )),
        );
    }

    // Measure wrapped controls, notices and the deck summary before allocating
    // the remaining height to the three independently scrolling panes.
    root.child(
        div()
            .h_flex()
            .flex_1()
            .min_h(px(280.0))
            .items_stretch()
            .gap(px(12.0))
            .w_full()
            .child(deck_sidebar)
            .child(center_col)
            .child(splitter)
            .child(preview_pane),
    )
}

// ── Deck Library Dialogs (Deck CRUD, Batch Operations, Duplicates) ───────────

pub(super) struct BatchDeckPicker {
    decks: Vec<Deck>,
    selected_id: Option<Uuid>,
}

impl BatchDeckPicker {
    pub(super) fn new(decks: Vec<Deck>) -> Self {
        Self {
            selected_id: decks.first().map(|deck| deck.id),
            decks,
        }
    }

    pub(super) fn selected_deck(&self) -> Option<&Deck> {
        self.decks
            .iter()
            .find(|deck| Some(deck.id) == self.selected_id)
    }
}

impl Render for BatchDeckPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        deck_picker(
            "batch-deck-picker",
            &self.decks,
            self.selected_id,
            false,
            |picker, id, _, _| picker.selected_id = Some(id),
            window,
            cx,
        )
    }
}

/// State entity for Deck Management dialog (rename / delete with 409 refresh).
pub struct DeckManageModalState {
    pub decks: Vec<Deck>,
    pub selected_id: Option<Uuid>,
    pub rename_input: Entity<InputState>,
    pub confirm_delete: bool,
    pub busy: bool,
    pub notice: Option<String>,
    pub error: Option<String>,
}

pub fn open_deck_management_dialog(
    state: Entity<DeckManageModalState>,
    on_rename: UiCallback4<Entity<DeckManageModalState>, Uuid, String, i64>,
    on_delete: UiCallback3<Entity<DeckManageModalState>, Uuid, i64>,
    on_refresh: UiCallback<Entity<DeckManageModalState>>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let st_body = state.clone();
    let config =
        ModalConfig::new(I18n::t(locale, "deck-library", "decks")).size(ModalSize::Standard);

    open_modal_dialog(
        window,
        cx,
        config,
        move |window, cx| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            let picker = st_body.update(cx, |st, cx| {
                deck_picker(
                    "manage-deck-picker",
                    &st.decks,
                    st.selected_id,
                    false,
                    |st, id, window, cx| {
                        if let Some(deck) = st.decks.iter().find(|deck| deck.id == id) {
                            st.selected_id = Some(id);
                            st.confirm_delete = false;
                            st.error = None;
                            st.rename_input.update(cx, |input, cx| {
                                input.set_value(deck.name.clone(), window, cx);
                            });
                        }
                    },
                    window,
                    cx,
                )
            });
            let st = st_body.read(cx);
            let selected = st
                .selected_id
                .and_then(|id| st.decks.iter().find(|d| d.id == id))
                .cloned();

            let mut body = div()
                .id("deck-management-modal")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(picker);

            if let Some(notice) = &st.notice {
                body = body.child(
                    StatusBanner::new("deck-manage-notice", BannerKind::Info, notice.clone())
                        .palette(p),
                );
            }
            if let Some(err) = &st.error {
                let on_ref = on_refresh.clone();
                let st_ref = st_body.clone();
                body = body.child(
                    StatusBanner::new("deck-manage-err", BannerKind::Error, err.clone())
                        .palette(p)
                        .on_retry(
                            I18n::t(locale, "deck-management", "refresh"),
                            move |_, window, cx| on_ref(st_ref.clone(), window, cx),
                        ),
                );
            }

            if let Some(deck) = selected {
                let did = deck.id;
                let ver = deck.version;
                let on_ren = on_rename.clone();
                let st_ren = st_body.clone();
                let on_del = on_delete.clone();
                let st_del = st_body.clone();
                let st_conf = st_body.clone();
                let st_disarm = st_body.clone();
                let current_rename = st.rename_input.read(cx).value().trim().to_string();
                let can_rename =
                    !st.busy && !current_rename.is_empty() && current_rename != deck.name;
                body = body
                    .child(
                        crate::ui::modal::dialog_section_card(
                            I18n::t(locale, "deck-management", "rename"),
                            None,
                            p,
                        )
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&st.rename_input)
                                            .id("deck-rename-input")
                                            .disabled(st.busy),
                                    ),
                                )
                                .child(
                                    ActionButton::new("deck-rename-save")
                                        .icon(ActionIconName::Save)
                                        .label(I18n::t(locale, "deck-management", "save"))
                                        .primary()
                                        .disabled(!can_rename)
                                        .palette(p)
                                        .on_click(move |_, window, cx| {
                                            let name = st_ren
                                                .read(cx)
                                                .rename_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            if !name.is_empty() {
                                                on_ren(st_ren.clone(), did, name, ver, window, cx);
                                            }
                                        }),
                                ),
                        ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap(px(8.0))
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(if st.confirm_delete {
                                p.danger_border
                            } else {
                                p.border
                            })
                            .bg(if st.confirm_delete {
                                p.danger_bg
                            } else {
                                p.surface_alt
                            })
                            .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                locale,
                                "deck-management",
                                "keep",
                            )))
                            .when(st.confirm_delete, |card| {
                                card.child(div().text_body().text_color(p.danger_text).child(
                                    I18n::format(
                                        locale,
                                        "deck-management",
                                        "confirm",
                                        &[
                                            ("name", Param::from(deck.name.as_str())),
                                            ("count", Param::from(deck.card_count)),
                                        ],
                                    ),
                                ))
                            })
                            .child(if st.confirm_delete {
                                div()
                                    .h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(8.0))
                                    .child(
                                        ActionButton::new("deck-delete-disarm")
                                            .label(I18n::t(locale, "deck-management", "cancel"))
                                            .disabled(st.busy)
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                st_disarm.update(cx, |s, cx| {
                                                    s.confirm_delete = false;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .child(
                                        ActionButton::new("deck-delete-confirm")
                                            .icon(ActionIconName::Delete)
                                            .label(I18n::t(locale, "deck-management", "delete"))
                                            .danger_solid()
                                            .disabled(st.busy)
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                on_del(st_del.clone(), did, ver, window, cx)
                                            }),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .h_flex()
                                    .child(
                                        ActionButton::new("deck-delete-arm")
                                            .icon(ActionIconName::Delete)
                                            .label(I18n::t(locale, "deck-management", "delete"))
                                            .danger()
                                            .disabled(st.busy)
                                            .palette(p)
                                            .on_click(move |_, _, cx| {
                                                st_conf.update(cx, |s, cx| {
                                                    s.confirm_delete = true;
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                    .into_any_element()
                            }),
                    );
            }

            body.into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            ActionButton::new("deck-manage-close")
                .label(I18n::t(locale, "recurring-mistakes", "close"))
                .palette(p)
                .on_click(|_, window, cx| window.close_dialog(cx))
                .into_any_element()
        }),
        None,
    );
}

/// State entity for `DuplicateCardsDialog` merge workflow.
pub struct DuplicateCardsModalState {
    pub page: usize,
    pub data: Option<DuplicatePage>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// Selected `keep_id` per `duplicate_key`.
    pub keep_choice: BTreeMap<String, Uuid>,
    pub load_gen: u64,
    pub load_task: Option<gpui_kit::Task<()>>,
}

pub fn open_duplicate_cards_dialog(
    state: Entity<DuplicateCardsModalState>,
    on_merge: UiCallback5<Entity<DuplicateCardsModalState>, Uuid, i64, Uuid, i64>,
    on_page: UiCallback2<Entity<DuplicateCardsModalState>, usize>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let st_body = state.clone();
    let config =
        ModalConfig::new(I18n::t(locale, "deck-library", "duplicates")).size(ModalSize::Wide);

    open_modal_dialog(
        window,
        cx,
        config,
        move |_, cx| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            let st = st_body.read(cx);
            let mut body = div()
                .id("duplicate-cards-modal")
                .test_support()
                .v_flex()
                .gap(px(10.0));

            if st.loading {
                return body
                    .child(
                        div()
                            .text_body()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "learning", "loading")),
                    )
                    .into_any_element();
            }
            if let Some(err) = &st.error {
                body = body.child(
                    StatusBanner::new("duplicates-err", BannerKind::Error, err.clone()).palette(p),
                );
            }
            let Some(data) = &st.data else {
                return body.into_any_element();
            };
            if data.items.is_empty() {
                return body
                    .child(div().text_body().text_color(p.muted).child(I18n::t(
                        locale,
                        "deck-library",
                        "empty",
                    )))
                    .into_any_element();
            }

            let mut list = div()
                .id("duplicate-cards-list")
                .v_flex()
                .gap(px(8.0))
                .max_h(px(440.0))
                .overflow_y_scroll();

            for (idx, dup) in data.items.iter().enumerate() {
                let mut row = div()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_alt)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_body()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.text)
                                    .child(dup.card.prompt.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(p.surface)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_meta()
                                    .text_color(p.muted)
                                    .child(if dup.copies > 1 {
                                        I18n::format(
                                            locale,
                                            "deck-library",
                                            "exact",
                                            &[("count", Param::from(dup.copies))],
                                        )
                                    } else {
                                        I18n::t(locale, "deck-library", "shared").to_string()
                                    }),
                            ),
                    );

                if let Some(key) = &dup.duplicate_key
                    && let Some(peers) = data.peers.get(key)
                    && peers.len() >= 2
                {
                    let keep_id = st.keep_choice.get(key).copied().unwrap_or(peers[0].id);
                    let mut peer_chips = div().h_flex().flex_wrap().items_center().gap(px(6.0));
                    for (pidx, peer) in peers.iter().enumerate() {
                        let pid = peer.id;
                        let key_clone = key.clone();
                        let st_pick = st_body.clone();
                        let short_id: String = pid.to_string().chars().take(8).collect();
                        let chip_label = format!("#{} · {short_id}", pidx + 1);
                        peer_chips = peer_chips.child(crate::ui::modal::dialog_preset_chip(
                            SharedString::from(format!("dup-keep-{idx}-{pidx}")),
                            chip_label,
                            pid == keep_id,
                            st.busy,
                            p,
                            move |_, _, cx| {
                                st_pick.update(cx, |s, cx| {
                                    s.keep_choice.insert(key_clone.clone(), pid);
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    if let Some(keep_peer) = peers.iter().find(|x| x.id == keep_id)
                        && let Some(del_peer) = peers.iter().find(|x| x.id != keep_id)
                    {
                        let on_m = on_merge.clone();
                        let st_m = st_body.clone();
                        let (kid, kver, did, dver) = (
                            keep_peer.id,
                            keep_peer.version,
                            del_peer.id,
                            del_peer.version,
                        );
                        row = row.child(
                            div()
                                .h_flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(peer_chips)
                                .child(
                                    ActionButton::new(SharedString::from(format!(
                                        "dup-merge-{idx}"
                                    )))
                                    .icon(ActionIconName::Merge)
                                    .label(I18n::t(locale, "deck-library", "delete"))
                                    .danger()
                                    .disabled(st.busy)
                                    .palette(p)
                                    .on_click(
                                        move |_, window, cx| {
                                            on_m(st_m.clone(), kid, kver, did, dver, window, cx)
                                        },
                                    ),
                                ),
                        );
                    }
                }
                list = list.child(row);
            }
            body = body.child(list);

            let last_page = data.total.unwrap_or(data.items.len() as i64).max(1) as usize;
            let total_pages = last_page.div_ceil(50).max(1);
            if total_pages > 1 {
                let on_p = on_page.clone();
                let st_p = st_body.clone();
                body = body.child(
                    NumberedSearchPagination::new("dups-pagination", st.page, total_pages)
                        .palette(p)
                        .on_select(move |pg, window, cx| on_p(st_p.clone(), pg, window, cx)),
                );
            }

            body.into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            ActionButton::new("dups-close")
                .label(I18n::t(locale, "recurring-mistakes", "close"))
                .palette(p)
                .on_click(|_, window, cx| window.close_dialog(cx))
                .into_any_element()
        }),
        None,
    );
}

// ── AnkiSyncOverview Modal (live push via subscribe_anki_sync_updates) ───────

/// State entity for `AnkiSyncOverview` modal.
pub struct AnkiSyncOverviewModalState {
    pub decks: Vec<LinkedAnkiDeck>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub status_notice: Option<String>,
    pub only_open_errors: bool,
    pub history_generation: u64,
    pub expanded_history_deck: Option<Uuid>,
    pub history_rows: Vec<AnkiSyncHistoryEntry>,
    pub history_loading: bool,
    pub history_error: Option<String>,
    pub history_open_only: bool,
    pub retry_progress: Option<(usize, usize)>,
}

impl AnkiSyncOverviewModalState {
    pub(super) fn toggle_history(&mut self, deck: Uuid) -> Option<u64> {
        self.history_generation = self.history_generation.wrapping_add(1);
        self.expanded_history_deck = (self.expanded_history_deck != Some(deck)).then_some(deck);
        self.history_loading = self.expanded_history_deck.is_some();
        self.history_error = None;
        self.history_rows.clear();
        self.history_loading.then_some(self.history_generation)
    }

    /// Applies a finished history load. A result for a deck that is no longer expanded is
    /// dropped; a failure ends the loading state and is shown instead of an empty history.
    pub fn finish_history_load(
        &mut self,
        generation: u64,
        result: Result<Vec<AnkiSyncHistoryEntry>, String>,
    ) {
        if self.history_generation != generation || !self.history_loading {
            return;
        }
        self.history_loading = false;
        match result {
            Ok(rows) => {
                self.history_rows = rows;
                self.history_error = None;
            }
            Err(message) => {
                self.history_rows.clear();
                self.history_error = Some(message);
            }
        }
    }
}

fn overview_status_label(locale: Locale, status: OverviewStatus) -> &'static str {
    let key = match status {
        OverviewStatus::Checking => "ankiChecking",
        OverviewStatus::Paused => "ankiPausedManually",
        OverviewStatus::Unreachable => "ankiPausedOffline",
        OverviewStatus::OtherProfile => "ankiPausedProfile",
        OverviewStatus::Waiting => "ankiAutoWaiting",
        OverviewStatus::Synced => "ankiUpToDate",
        OverviewStatus::NoMatches => "ankiAutoNoMatches",
        OverviewStatus::InvalidDeck => "ankiInvalidDeck",
        OverviewStatus::Conflict => "ankiSyncConflict",
        OverviewStatus::Timeout => "ankiSyncTimeout",
        OverviewStatus::AnkiError => "ankiConnectionError",
        OverviewStatus::InternalError => "ankiSyncInternalError",
        OverviewStatus::Failed => "ankiAutoFailed",
    };
    I18n::t(locale, "card-practice", key)
}

pub struct AnkiSyncOverviewCallbacks {
    pub on_sync_now: UiCallback<Uuid>,
    pub on_pause_resume: UiCallback2<Uuid, bool>, // true = pause
    pub on_toggle_history: UiCallback<Uuid>,
    pub on_retry_entry: UiCallback2<Uuid, Uuid>,
    pub on_retry_all_open: UiAction,
    pub on_refresh: UiAction,
}

fn background_sync_switch(
    deck_id: Uuid,
    deck_name: &str,
    paused: bool,
    busy: bool,
    locale: Locale,
    on_pause_resume: UiCallback2<Uuid, bool>,
) -> Switch {
    let label = I18n::t(locale, "card-practice", "ankiBackgroundSync");
    Switch::new(SharedString::from(format!("anki-pause-{deck_id}")))
        .label(label)
        .accessibility_label(format!("{label} · {deck_name}"))
        .checked(!paused)
        .disabled(busy)
        .on_change(move |&enabled, window, cx| on_pause_resume(deck_id, !enabled, window, cx))
}

pub fn open_anki_sync_overview_modal(
    state: Entity<AnkiSyncOverviewModalState>,
    cb: AnkiSyncOverviewCallbacks,
    window: &mut Window,
    cx: &mut App,
) {
    let locale = current_locale(cx);
    let st_body = state.clone();
    let config = ModalConfig::new(I18n::t(locale, "card-practice", "ankiOverview"))
        .size(ModalSize::ExtraWide);

    open_modal_dialog(
        window,
        cx,
        config,
        move |_, cx| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            let st = st_body.read(cx);

            let open_error_decks = st.decks.iter().filter(|d| d.open_errors > 0).count();
            let visible_decks: Vec<&LinkedAnkiDeck> = st
                .decks
                .iter()
                .filter(|d| !st.only_open_errors || d.open_errors > 0)
                .collect();

            let st_filter = st_body.clone();
            let on_retry_all = cb.on_retry_all_open.clone();
            let on_ref = cb.on_refresh.clone();

            let mut body = div()
                .id("anki-sync-overview-modal")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            Checkbox::new("anki-sync-open-errors-filter")
                                .label(I18n::t(
                                    locale,
                                    "card-practice",
                                    "ankiOverviewOnlyDecksWithOpenErrors",
                                ))
                                .checked(st.only_open_errors)
                                .on_change(move |&checked, _, cx| {
                                    st_filter.update(cx, |s, cx| {
                                        s.only_open_errors = checked;
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(
                            div()
                                .h_flex()
                                .gap(px(6.0))
                                .when(open_error_decks > 0, |this| {
                                    this.child(
                                        ActionButton::new("anki-sync-retry-all")
                                            .icon(ActionIconName::Refresh)
                                            .label(I18n::t(
                                                locale,
                                                "card-practice",
                                                "ankiOverviewRetryAll",
                                            ))
                                            .primary()
                                            .disabled(st.busy)
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                on_retry_all(window, cx)
                                            }),
                                    )
                                })
                                .child(
                                    ActionButton::new("anki-sync-refresh")
                                        .icon(ActionIconName::Refresh)
                                        .tooltip(I18n::t(locale, "deck-management", "refresh"))
                                        .variant(ActionButtonVariant::Ghost)
                                        .dense_nav()
                                        .palette(p)
                                        .on_click(move |_, window, cx| on_ref(window, cx)),
                                ),
                        ),
                );

            if let Some((done, total)) = st.retry_progress {
                body = body.child(div().text_meta().text_color(p.accent).child(I18n::format(
                    locale,
                    "card-practice",
                    "ankiOverviewRetryAllProgress",
                    &[
                        ("completed", Param::from(done as i64)),
                        ("total", Param::from(total as i64)),
                    ],
                )));
            }
            if let Some(notice) = &st.status_notice {
                body = body.child(
                    StatusBanner::new("anki-sync-notice", BannerKind::Success, notice.clone())
                        .palette(p),
                );
            }
            if let Some(err) = &st.error {
                body = body.child(
                    StatusBanner::new("anki-sync-err", BannerKind::Error, err.clone()).palette(p),
                );
            }

            if st.loading && st.decks.is_empty() {
                body = body.child(div().text_body().text_color(p.muted).child(I18n::t(
                    locale,
                    "card-practice",
                    "ankiOverviewLoading",
                )));
            } else if visible_decks.is_empty() {
                body = body.child(div().text_body().text_color(p.muted).child(I18n::t(
                    locale,
                    "card-practice",
                    if st.only_open_errors {
                        "ankiOverviewNoDecksWithOpenErrors"
                    } else {
                        "ankiOverviewEmpty"
                    },
                )));
            } else {
                let mut decks_list = div()
                    .id("anki-sync-decks-scroll")
                    .v_flex()
                    .gap(px(8.0))
                    .max_h(px(460.0))
                    .overflow_y_scroll();
                for deck in visible_decks {
                    let did = deck.deck_id;
                    let expanded = st.expanded_history_deck == Some(did);
                    let on_sync = cb.on_sync_now.clone();
                    let on_pause = cb.on_pause_resume.clone();
                    let on_hist = cb.on_toggle_history.clone();

                    let mut card = div()
                        .v_flex()
                        .gap(px(6.0))
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.surface_alt)
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .v_flex()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_body()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.text)
                                                .child(format!(
                                                    "{} · {}",
                                                    deck.deck_name, deck.profile
                                                )),
                                        )
                                        .child(
                                            div()
                                                .text_meta()
                                                .tabular_nums()
                                                .text_color(p.muted)
                                                .child(format!(
                                                    "{} · ↓{} ↑{} · {}: {}",
                                                    overview_status_label(locale, deck.status),
                                                    format_int(locale, deck.received_reviews),
                                                    format_int(locale, deck.sent_reviews),
                                                    I18n::t(
                                                        locale,
                                                        "card-practice",
                                                        "ankiOverviewOpenErrors"
                                                    ),
                                                    deck.open_errors
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .h_flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            ActionButton::new(SharedString::from(format!(
                                                "anki-sync-now-{did}"
                                            )))
                                            .label(I18n::t(locale, "card-practice", "ankiSyncNow"))
                                            .disabled(st.busy)
                                            .palette(p)
                                            .on_click(move |_, window, cx| {
                                                on_sync(did, window, cx)
                                            }),
                                        )
                                        .child(background_sync_switch(
                                            did,
                                            &deck.deck_name,
                                            deck.paused,
                                            st.busy,
                                            locale,
                                            on_pause,
                                        ))
                                        .child(
                                            crate::ui::panel_toggle(
                                                SharedString::from(format!("anki-hist-{did}")),
                                                I18n::t(locale, "card-practice", "ankiHistory"),
                                                None,
                                                expanded,
                                            )
                                            .on_click(
                                                move |_, window, cx| on_hist(did, window, cx),
                                            ),
                                        ),
                                ),
                        );

                    if expanded {
                        let st_hfilter = st_body.clone();
                        let mut hist_box = div()
                            .v_flex()
                            .gap(px(4.0))
                            .pt(px(6.0))
                            .border_t_1()
                            .border_color(p.border)
                            .child(
                                Checkbox::new("anki-hist-open-filter")
                                    .label(I18n::t(locale, "card-practice", "ankiHistoryOpenOnly"))
                                    .checked(st.history_open_only)
                                    .on_change(move |&checked, _, cx| {
                                        st_hfilter.update(cx, |s, cx| {
                                            s.history_open_only = checked;
                                            cx.notify();
                                        });
                                    }),
                            );
                        let rows: Vec<&AnkiSyncHistoryEntry> = st
                            .history_rows
                            .iter()
                            .filter(|h| {
                                !st.history_open_only
                                    || (h.outcome == SyncOutcome::Failed && h.resolved_at.is_none())
                            })
                            .take(15)
                            .collect();
                        if st.history_loading {
                            hist_box = hist_box.child(
                                div().text_meta().text_color(p.muted).child(I18n::t(
                                    locale,
                                    "card-practice",
                                    "ankiHistoryLoading",
                                )),
                            );
                        } else if let Some(err) = &st.history_error {
                            hist_box = hist_box.child(
                                StatusBanner::new(
                                    "anki-history-err",
                                    BannerKind::Error,
                                    err.clone(),
                                )
                                .palette(p),
                            );
                        } else if rows.is_empty() {
                            hist_box = hist_box.child(
                                div().text_meta().text_color(p.muted).child(I18n::t(
                                    locale,
                                    "card-practice",
                                    "ankiHistoryEmpty",
                                )),
                            );
                        } else {
                            let layout = table::Layout::new("anki-history-table", cx);
                            let columns = layout.columns([
                                (
                                    Fixed(136.),
                                    I18n::t(locale, "card-practice", "ankiHistoryTime"),
                                ),
                                (
                                    Fixed(134.),
                                    I18n::t(locale, "card-practice", "ankiOverviewStatus"),
                                ),
                                (
                                    Fixed(74.),
                                    I18n::t(locale, "card-practice", "ankiOverviewReceived"),
                                ),
                                (
                                    Fixed(74.),
                                    I18n::t(locale, "card-practice", "ankiOverviewSent"),
                                ),
                                (
                                    Fill(0.),
                                    I18n::t(locale, "card-practice", "ankiHistoryDetails"),
                                ),
                                (Fixed(140.), I18n::t(locale, "library", "actions")),
                            ]);
                            let cell = table::cells(&columns);
                            let mut history = table::sized(
                                "anki-history-table",
                                p,
                                columns.map(|(width, _)| width),
                                6.,
                            )
                            .accessibility_label(I18n::t(locale, "card-practice", "ankiHistory"))
                            .column_count(columns.len())
                            .row_count(rows.len() + 1)
                            .child(
                                table::header("heading", p).children(
                                    columns.iter().enumerate().map(|(index, (width, label))| {
                                        width.apply(if index < 5 {
                                            layout.heading(index, label, p)
                                        } else {
                                            layout.head(index, p).child(*label)
                                        })
                                    }),
                                ),
                            );
                            let rows = layout.sorted(rows, |entry, col| match col {
                                0 => table::SortKey::number(
                                    entry.finished_at.timestamp_millis() as f64
                                ),
                                1 => table::SortKey::number(match entry.outcome {
                                    SyncOutcome::Synced => 0,
                                    SyncOutcome::NoMatches => 1,
                                    SyncOutcome::Failed => 2,
                                }),
                                2 => table::SortKey::number(entry.received_reviews as f64),
                                3 => table::SortKey::number(entry.sent_reviews as f64),
                                4 => entry
                                    .error_detail
                                    .as_ref()
                                    .map_or(table::SortKey::Missing, table::SortKey::text),
                                _ => table::SortKey::Missing,
                            });
                            for (idx, entry) in rows.into_iter().enumerate() {
                                let eid = entry.id;
                                let is_open_fail = entry.outcome == SyncOutcome::Failed
                                    && entry.resolved_at.is_none();
                                let outcome = match entry.outcome {
                                    SyncOutcome::Synced => "ankiHistorySucceeded",
                                    SyncOutcome::NoMatches => "ankiOverviewRetryNoMatches",
                                    SyncOutcome::Failed => "ankiOverviewRetryFailed",
                                };
                                let on_retry = cb.on_retry_entry.clone();
                                history = history.child(
                                    table::row(
                                        SharedString::from(format!("anki-history-row-{eid}")),
                                        idx + 2,
                                        p,
                                    )
                                    .tabular_nums()
                                    .child(cell(1).child(format_datetime_short_local(
                                        locale,
                                        entry.finished_at,
                                    )))
                                    .child(cell(2).child(I18n::t(locale, "card-practice", outcome)))
                                    .child(
                                        cell(3).child(format_int(locale, entry.received_reviews)),
                                    )
                                    .child(cell(4).child(format_int(locale, entry.sent_reviews)))
                                    .child(
                                        cell(5)
                                            .child(entry.error_detail.clone().unwrap_or_default()),
                                    )
                                    .child(cell(6).when(
                                        is_open_fail,
                                        |this| {
                                            this.child(
                                                ActionButton::new(SharedString::from(format!(
                                                    "anki-retry-entry-{eid}"
                                                )))
                                                .label(I18n::t(
                                                    locale,
                                                    "card-practice",
                                                    "ankiHistoryRetry",
                                                ))
                                                .disabled(st.busy)
                                                .palette(p)
                                                .on_click(move |_, window, cx| {
                                                    on_retry(did, eid, window, cx)
                                                }),
                                            )
                                        },
                                    )),
                                );
                            }
                            hist_box =
                                hist_box.child(table::scroll("anki-history-scroll", history));
                        }
                        card = card.child(hist_box);
                    }
                    decks_list = decks_list.child(card);
                }
                body = body.child(decks_list);
            }

            body.into_any_element()
        },
        Some(move |_: &mut Window, cx: &mut App| {
            let p = NeonTheme::current_palette(cx);
            let locale = current_locale(cx);
            ActionButton::new("anki-sync-overview-close")
                .label(I18n::t(locale, "recurring-mistakes", "close"))
                .palette(p)
                .on_click(|_, window, cx| window.close_dialog(cx))
                .into_any_element()
        }),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{TestAppContext, WindowOptions, test::TestWindowExt};
    use std::{cell::Cell, rc::Rc};

    #[gpui_kit::test]
    fn anki_background_sync_switch_routes_pause_and_resume_to_its_deck(cx: &mut TestAppContext) {
        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| gpui_kit::Empty)
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            let requested = Rc::new(Cell::new(None));
            let record = requested.clone();
            let callback: UiCallback2<Uuid, bool> =
                Rc::new(move |id, paused, _, _| record.set(Some((id, paused))));
            let decks = [
                (Uuid::new_v4(), "Race", false, false),
                (Uuid::new_v4(), "Blitz", true, false),
                (Uuid::new_v4(), "Prime", false, true),
            ];
            window.open_dialog(cx, move |dialog, _, _| {
                dialog.child(
                    div()
                        .v_flex()
                        .children(decks.map(|(id, name, paused, busy)| {
                            background_sync_switch(
                                id,
                                name,
                                paused,
                                busy,
                                Locale::En,
                                callback.clone(),
                            )
                        })),
                )
            });
            window.render_frame(cx);
            for (id, name, paused, busy) in decks {
                let key = SharedString::from(format!("anki-pause-{id}"));
                let switch = window.find(key.clone());
                assert_eq!(switch.checked(), Some(!paused));
                assert_eq!(
                    switch.label(),
                    Some(format!("Background sync · {name}").as_str())
                );
                requested.set(None);
                window.click(key, cx);
                assert_eq!(requested.get(), (!busy).then_some((id, !paused)));
            }
        })
        .unwrap();
    }
}
