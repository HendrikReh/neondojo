//! Shared domain helpers, interactive checker-turn controller, selection cap,
//! formatting, and Tokio/SQLx-safe facade dispatch for the Study workspace.

use crate::local_state::LocalUiState;
use crate::review::checker_turn::{InteractiveCheckerTurn, compute_checker_turns};
use crate::review::cube_details::{CubeEquityUnit, CubeEvaluationData};
use gpui_kit::{
    App, BorrowAppContext, Styled, Window,
    component::{
        checkbox::Checkbox,
        radio::{Radio, RadioGroup},
    },
};
use std::collections::btree_map::Entry;
use std::rc::Rc;

/// Zero-argument GPUI UI callback alias.
pub type UiAction = Rc<dyn Fn(&mut Window, &mut App)>;
/// Single-argument GPUI UI callback alias.
pub type UiCallback<A> = Rc<dyn Fn(A, &mut Window, &mut App)>;
/// Two-argument GPUI UI callback alias.
pub type UiCallback2<A, B> = Rc<dyn Fn(A, B, &mut Window, &mut App)>;
/// Three-argument GPUI UI callback alias.
pub type UiCallback3<A, B, C> = Rc<dyn Fn(A, B, C, &mut Window, &mut App)>;
/// Four-argument GPUI UI callback alias.
pub type UiCallback4<A, B, C, D> = Rc<dyn Fn(A, B, C, D, &mut Window, &mut App)>;
/// Five-argument GPUI UI callback alias.
pub type UiCallback5<A, B, C, D, E> = Rc<dyn Fn(A, B, C, D, E, &mut Window, &mut App)>;
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::learning::{CardBrowseItem, CardKind, Rating};
use neondojo::match_analysis::{CubeEquityUnit as BackendCubeUnit, CubeEvaluation};
use neondojo::match_assessment::TopicName;
use neondojo::model::Position;
use neondojo::play::{PlayMode, PlayStep};
use neondojo::practice::evaluation::{CubeOfferAction, CubeResponseAction, PracticeVerdict};
use neondojo::recurring_mistakes::MistakeKind;
use neondojo_board::{
    BoardInteractionState, BoardPosition, MovePreview, apply_absolute_steps, project_move,
};
use neondojo_i18n::{I18n, Locale, Param, format_int, localize_decision};
use std::collections::BTreeMap;
use uuid::Uuid;

fn cube_answer_radio(
    locale: Locale,
    decision: &'static str,
    shortcut: Option<&'static str>,
) -> Radio {
    let label = localize_decision(locale, decision);
    let Some(shortcut) = shortcut else {
        return Radio::new(decision).label(label);
    };
    let hint = format!("{label} ({shortcut})");
    Radio::new(decision)
        .label(hint.clone())
        .tooltip(hint)
        .accessibility_label(label)
}

pub(super) fn cube_offer_radios(
    locale: Locale,
    selected: Option<CubeOfferAction>,
    show_shortcuts: bool,
    on_select: UiCallback<CubeOfferAction>,
) -> RadioGroup {
    use CubeOfferAction::{Double, NoDouble};
    RadioGroup::horizontal("study-cube-offer")
        .flex_none()
        .selected_index(selected.map(|action| match action {
            NoDouble => 0,
            Double => 1,
        }))
        .child(cube_answer_radio(
            locale,
            "no double",
            show_shortcuts.then_some("N"),
        ))
        .child(cube_answer_radio(
            locale,
            "double",
            show_shortcuts.then_some("D"),
        ))
        .on_change(move |&index, window, cx| on_select([NoDouble, Double][index], window, cx))
}

pub(super) fn cube_response_radios(
    locale: Locale,
    selected: Option<CubeResponseAction>,
    show_shortcuts: bool,
    on_select: UiCallback<CubeResponseAction>,
) -> RadioGroup {
    use CubeResponseAction::{Drop, Take};
    RadioGroup::horizontal("study-cube-response")
        .flex_none()
        .selected_index(selected.map(|action| match action {
            Take => 0,
            Drop => 1,
        }))
        .child(cube_answer_radio(
            locale,
            "take",
            show_shortcuts.then_some("T"),
        ))
        .child(cube_answer_radio(
            locale,
            "drop",
            show_shortcuts.then_some("P"),
        ))
        .on_change(move |&index, window, cx| on_select([Take, Drop][index], window, cx))
}

pub(super) fn independent_only_checkbox(
    id: &'static str,
    checked: bool,
    locale: Locale,
    on_change: UiCallback<bool>,
) -> Checkbox {
    Checkbox::new(id)
        .label(I18n::t(locale, "recurring-mistakes", "independentOnly"))
        .checked(checked)
        .on_change(move |&checked, window, cx| on_change(checked, window, cx))
}

/// Sentinel deck ID representing all cards across the collection.
pub const ALL_CARDS_DECK: &str = "__all__";
/// Sentinel deck ID representing cards without any deck membership.
pub const WITHOUT_DECK_ID: &str = "__none__";
/// Cards fetched per browser page.
pub const CARDS_PER_PAGE: i64 = 50;
/// Strict cross-page multi-select cap matching backend `MAX_SELECTION = 200`.
pub const CARD_SELECTION_LIMIT: usize = 200;
/// Maximum daily new-card allowance matching `backend/src/learning/daily.rs`.
pub const MAX_NEW_CARDS_PER_DAY: i32 = 1000;
/// Default card preview pane width in logical pixels.
pub const DEFAULT_CARD_PREVIEW_WIDTH: u32 = 440;
/// Allowed bounds for the resizable card preview pane.
pub const MIN_CARD_PREVIEW_WIDTH: u32 = 240;
pub const MAX_CARD_PREVIEW_WIDTH: u32 = 1680;
/// Default board pane width in logical pixels for FSRS review and practice rounds.
pub const DEFAULT_STUDY_BOARD_WIDTH: u32 = 680;
/// Allowed bounds for the resizable Study review board pane.
pub const MIN_STUDY_BOARD_WIDTH: u32 = 360;
pub const MAX_STUDY_BOARD_WIDTH: u32 = 1680;
/// Horizontal width of the vertical splitter between the Study board and controls pane.
pub const STUDY_BOARD_SPLITTER_WIDTH: f32 = 12.0;
/// Fixed width of the right-hand controls column in the Practice recurring mistakes modal.
pub const MISTAKE_PRACTICE_CONTROLS_WIDTH: f32 = 340.0;
/// Horizontal modal chrome outside the board pane in Practice recurring mistakes:
/// modal padding (`40px`) + border (`2px`) + controls (`340px`) + splitter (`12px`) + gaps (`24px`).
pub const MISTAKE_PRACTICE_MODAL_CHROME_W: f32 =
    42.0 + MISTAKE_PRACTICE_CONTROLS_WIDTH + STUDY_BOARD_SPLITTER_WIDTH + 24.0;
/// Horizontal margin kept around the Practice recurring mistakes modal inside the window.
const MISTAKE_PRACTICE_VIEWPORT_MARGIN_X: f32 = 48.0;
/// Vertical space reserved for modal margins, header, padding, and footer chrome.
const MISTAKE_PRACTICE_VERTICAL_CHROME: f32 = 248.0;
/// Deck count threshold above which the deck filter input is displayed.
pub const DECK_FILTER_THRESHOLD: usize = 12;

/// The 5 canonical sub-tabs inside the Study workspace.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StudyTab {
    #[default]
    Overview,
    Flashcards,
    Reports,
    Mistakes,
    History,
}

impl StudyTab {
    pub const ALL: &'static [Self] = &[
        Self::Overview,
        Self::Flashcards,
        Self::Reports,
        Self::Mistakes,
        Self::History,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Flashcards => "flashcards",
            Self::Reports => "reports",
            Self::Mistakes => "mistakes",
            Self::History => "history",
        }
    }

    pub const fn element_id(self) -> &'static str {
        match self {
            Self::Overview => "study-tab-overview",
            Self::Flashcards => "study-tab-flashcards",
            Self::Reports => "study-tab-reports",
            Self::Mistakes => "study-tab-mistakes",
            Self::History => "study-tab-history",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|t| t.id() == id)
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Overview => I18n::t(locale, "study-overview", "tab"),
            Self::Flashcards => I18n::t(locale, "study", "cards"),
            Self::Reports => I18n::t(locale, "study", "reports"),
            Self::Mistakes => I18n::t(locale, "study", "mistakes"),
            Self::History => I18n::t(locale, "position-browser", "practiceHistory"),
        }
    }
}

/// Clamps `new_cards_per_day` strictly into the backend-enforced `0..=1000` range.
pub fn clamp_new_cards_per_day(value: i32) -> i32 {
    value.clamp(0, MAX_NEW_CARDS_PER_DAY)
}

/// Parses user input for `new_cards_per_day`, clamping values into `0..=1000`.
pub fn parse_and_clamp_new_cards_per_day(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed: i32 = trimmed.parse().ok()?;
    Some(clamp_new_cards_per_day(parsed))
}

/// Clamps the resizable card preview pane width into `240..=1680` px.
pub fn clamp_preview_width(width: u32) -> u32 {
    width.clamp(MIN_CARD_PREVIEW_WIDTH, MAX_CARD_PREVIEW_WIDTH)
}

/// Clamps the card preview pane width to fit within the available viewport width
/// while preserving room for the deck sidebar (`230px`), card browser (`240px`),
/// splitter (`28px`), gaps (`36px`), and workspace padding (`40px`).
pub fn clamp_preview_width_for_viewport(width: u32, viewport_width: f32) -> u32 {
    let clamped = clamp_preview_width(width);
    if viewport_width <= 0.0 {
        return clamped;
    }
    let max_fit = ((viewport_width - 574.0).floor().max(0.0) as u32)
        .clamp(MIN_CARD_PREVIEW_WIDTH, MAX_CARD_PREVIEW_WIDTH);
    clamped.min(max_fit)
}

/// Clamps the resizable FSRS / Practice Round board pane width into `360..=1680` px.
pub fn clamp_study_board_width(width: u32) -> u32 {
    width.clamp(MIN_STUDY_BOARD_WIDTH, MAX_STUDY_BOARD_WIDTH)
}

/// Clamps the FSRS / Practice Round board width to fit alongside the right control
/// panel (`>= 320px`), splitter (`12px`), gaps (`24px`), and workspace padding (`40px`).
pub fn clamp_study_board_width_for_viewport(width: u32, viewport_width: f32) -> u32 {
    let clamped = clamp_study_board_width(width);
    if viewport_width <= 0.0 {
        return clamped;
    }
    let max_fit = ((viewport_width - 396.0).floor().max(0.0) as u32)
        .clamp(MIN_STUDY_BOARD_WIDTH, MAX_STUDY_BOARD_WIDTH);
    clamped.min(max_fit)
}

/// Computes proportional board canvas height from its inner width using the
/// built-in board aspect ratio, with a floor for very narrow panes.
pub fn study_board_height_px(inner_width_px: f32) -> f32 {
    (inner_width_px.max(200.0) / neondojo_board::BoardGeometry::BuiltIn.aspect_ratio())
        .round()
        .max(200.0)
}

/// Clamps the Practice recurring mistakes modal board width so the centered modal
/// fits within both the available viewport width and height without clipping.
pub fn clamp_mistake_practice_board_width_for_viewport(
    width: u32,
    viewport_width: f32,
    viewport_height: f32,
) -> u32 {
    let clamped = clamp_study_board_width(width);
    let mut max_fit = MAX_STUDY_BOARD_WIDTH;
    if viewport_width > 0.0 {
        let max_by_w = ((viewport_width
            - MISTAKE_PRACTICE_VIEWPORT_MARGIN_X
            - MISTAKE_PRACTICE_MODAL_CHROME_W)
            .floor()
            .max(0.0) as u32)
            .clamp(MIN_STUDY_BOARD_WIDTH, MAX_STUDY_BOARD_WIDTH);
        max_fit = max_fit.min(max_by_w);
    }
    if viewport_height > 0.0 {
        let avail_h = (viewport_height - MISTAKE_PRACTICE_VERTICAL_CHROME).max(200.0);
        let aspect = neondojo_board::BoardGeometry::BuiltIn.aspect_ratio();
        let max_by_h = ((avail_h * aspect).floor().max(0.0) as u32)
            .clamp(MIN_STUDY_BOARD_WIDTH, MAX_STUDY_BOARD_WIDTH);
        max_fit = max_fit.min(max_by_h);
    }
    clamped.min(max_fit)
}

/// Total dialog width for the Practice recurring mistakes modal given its effective board width.
pub fn mistake_practice_modal_width_px(board_width: u32) -> f32 {
    board_width as f32 + MISTAKE_PRACTICE_MODAL_CHROME_W
}

/// Metadata retained per selected card across paginated browser pages so batch
/// delete and tag mutations supply optimistic-concurrency versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedCardMeta {
    pub id: Uuid,
    pub version: i64,
    pub tags_version: i64,
    pub deck_ids: Vec<Uuid>,
}

/// Cross-page multi-select state enforcing the strict 200-card backend cap.
#[derive(Debug, Default, Clone)]
pub struct CardSelectionSet {
    items: BTreeMap<Uuid, SelectedCardMeta>,
    cap_hit: bool,
}

impl CardSelectionSet {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn contains(&self, id: Uuid) -> bool {
        self.items.contains_key(&id)
    }

    pub fn cap_hit(&self) -> bool {
        self.cap_hit
    }

    pub fn clear_cap_warning(&mut self) {
        self.cap_hit = false;
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.cap_hit = false;
    }

    /// Toggles selection of a card, returning `true` if now selected.
    /// Enforces [`CARD_SELECTION_LIMIT`] (`200`).
    pub fn toggle(&mut self, meta: SelectedCardMeta) -> bool {
        if self.items.remove(&meta.id).is_some() {
            self.cap_hit = false;
            return false;
        }
        if self.items.len() >= CARD_SELECTION_LIMIT {
            self.cap_hit = true;
            return false;
        }
        self.items.insert(meta.id, meta);
        self.cap_hit = false;
        true
    }

    /// Selects every card on the current page up to the 200-card cap.
    /// Returns how many additional cards were added.
    pub fn select_batch(&mut self, batch: impl IntoIterator<Item = SelectedCardMeta>) -> usize {
        let mut added = 0;
        for meta in batch {
            let at_cap = self.items.len() >= CARD_SELECTION_LIMIT;
            match self.items.entry(meta.id) {
                Entry::Occupied(mut occupied) => {
                    occupied.insert(meta);
                }
                Entry::Vacant(vacant) => {
                    if at_cap {
                        self.cap_hit = true;
                        break;
                    }
                    vacant.insert(meta);
                    added += 1;
                }
            }
        }
        added
    }

    /// Deselects a list of card IDs (for example all rows on the current page).
    pub fn deselect_ids(&mut self, ids: impl IntoIterator<Item = Uuid>) {
        for id in ids {
            self.items.remove(&id);
        }
        if self.items.len() < CARD_SELECTION_LIMIT {
            self.cap_hit = false;
        }
    }

    /// Updates retained versions/decks for cards visible on the freshly loaded page.
    pub fn refresh_from_page(&mut self, page_items: &[CardBrowseItem]) {
        for item in page_items {
            if let Some(entry) = self.items.get_mut(&item.card.id) {
                entry.version = item.card.version;
                entry.tags_version = item.browse.tags_version;
                entry.deck_ids = item.browse.decks.iter().map(|d| d.id).collect();
            }
        }
    }

    pub fn ids(&self) -> Vec<Uuid> {
        self.items.keys().copied().collect()
    }

    pub fn metas(&self) -> Vec<SelectedCardMeta> {
        self.items.values().cloned().collect()
    }
}

/// Persists the updated `LocalUiState` global (atomic disk save in production,
/// in-memory only under `#[cfg(test)]` so tests never touch user App Support).
pub fn update_local_ui_state(cx: &mut App, mutate: impl FnOnce(&mut LocalUiState)) {
    if cx.has_global::<LocalUiState>() {
        cx.update_global::<LocalUiState, _>(|state, _| mutate(state));
        #[cfg(not(test))]
        {
            let snapshot = cx.global::<LocalUiState>().clone();
            snapshot.save_debounced(LocalUiState::default_path());
        }
    }
}

/// Converts a backend [`Position`] into a [`BoardPosition`] for [`neondojo_board::BoardView`].
pub fn position_to_board_position(pos: &Position) -> BoardPosition {
    crate::review::position_to_board_position(pos)
}

/// Converts a backend [`CubeEvaluation`] into shared [`CubeEvaluationData`].
pub fn cube_eval_to_view_data(eval: &CubeEvaluation) -> CubeEvaluationData {
    CubeEvaluationData {
        no_double: eval.no_double,
        double_take: eval.double_take,
        double_pass: eval.double_pass,
        unit: match eval.unit {
            BackendCubeUnit::Cubeful => CubeEquityUnit::NormalizedCubeful,
            BackendCubeUnit::Mwc => CubeEquityUnit::MatchWinningChance,
        },
        probabilities: eval.probabilities,
    }
}

/// Converts a backend `Position` + move notation into a [`MovePreview`] for arrows.
pub fn preview_for_notation(pos: &Position, notation: &str) -> Option<MovePreview> {
    let bp = position_to_board_position(pos);
    let trimmed = notation.trim();
    if trimmed.is_empty() {
        return None;
    }
    let preview = project_move(&bp.board, bp.player, &bp.dice, trimmed);
    preview.is_ok().then_some(preview)
}

/// Maps internal engine identifiers (`gnubg`, `neongammon`) to user-facing engine names.
pub fn engine_display_name(engine_id: &str) -> &'static str {
    match crate::review::engine_display_name(engine_id) {
        "NeonGammon (native)" => "NeonGammon (native)",
        _ => "GNUbg",
    }
}

/// Interactive click-to-move checker turn controller shared by FSRS Review,
/// Practice Rounds, Transfer Practice, and Recurring Mistake Practice.
#[derive(Debug, Clone, Default)]
pub struct CheckerExerciseController {
    pub board_before: [i32; 26],
    pub player: u8,
    pub dice: [i32; 2],
    turn: InteractiveCheckerTurn,
}

impl CheckerExerciseController {
    /// Initializes interactive legal turns synchronously from `position` using `facade`
    /// (or directly from `neondojo_rules::backgammon::checker_paths` without DB access).
    pub fn from_position(position: &Position, facade: Option<&BackendFacade>) -> Self {
        let bp = position_to_board_position(position);
        let dice = [
            position.dice.first().copied().unwrap_or(0),
            position.dice.get(1).copied().unwrap_or(0),
        ];
        let legal_turns = if (1..=6).contains(&dice[0]) && (1..=6).contains(&dice[1]) {
            if let Some(f) = facade {
                f.checker_turns(&bp.board, i32::from(bp.player), dice)
                    .unwrap_or_default()
            } else {
                compute_checker_turns(&bp.board, i32::from(bp.player), dice).unwrap_or_default()
            }
        } else {
            Vec::new()
        };

        Self {
            board_before: bp.board,
            player: bp.player,
            dice,
            turn: InteractiveCheckerTurn::new(bp.dice, legal_turns),
        }
    }

    /// Returns `true` if no legal checker moves exist (forced pass / dance).
    pub fn is_forced_pass(&self) -> bool {
        self.turn.is_forced_pass()
    }

    /// Returns `true` if the current prefix forms a complete legal turn.
    pub fn is_complete(&self) -> bool {
        self.turn.is_complete()
    }

    /// Returns `true` if at least one checker step has been entered.
    pub fn has_steps(&self) -> bool {
        !self.turn.steps().is_empty()
    }

    /// Returns the entered steps in backend [`PlayStep`] form.
    pub fn play_steps(&self) -> Vec<PlayStep> {
        self.turn.play_steps()
    }

    /// Active dice in display order (accounting for dice swap).
    pub fn displayed_dice(&self) -> Vec<u8> {
        self.turn.dice()
    }

    /// Returns the board state after applying the entered steps.
    pub fn current_board(&self) -> [i32; 26] {
        apply_absolute_steps(&self.board_before, &self.turn.step_pairs(), self.player)
    }

    /// Pops the last entered checker step (`Z` shortcut).
    pub fn undo_step(&mut self) -> bool {
        self.turn.undo().is_some()
    }

    /// Clears all entered steps.
    pub fn reset(&mut self) {
        self.turn.reset();
    }

    /// Swaps the priority order of two non-double dice before any step is played.
    pub fn swap_dice(&mut self) -> bool {
        self.turn.swap_dice(true)
    }

    /// Updates hovered checker source for live move-preview arrows.
    pub fn set_hover(&mut self, point: Option<i32>) -> bool {
        self.turn.set_hover(point)
    }

    /// Handles a board point click, advancing one step using the preferred (or sole legal) die.
    pub fn handle_point_click(&mut self, point: i32) -> bool {
        self.turn.click_point(point).is_some()
    }

    /// Builds [`BoardInteractionState`] for rendering clickable points, hover
    /// destinations, dice swap, and used-die indicators on [`neondojo_board::BoardView`].
    pub fn interaction_state(&self) -> BoardInteractionState {
        self.turn.interaction_state(true)
    }
}

/// Formats an FSRS interval in seconds into concise localized units (e.g. `10m`, `4d`, `2mo`).
pub fn format_interval(locale: Locale, seconds: i64) -> String {
    let secs = seconds.max(0);
    if secs < 60 {
        I18n::format(
            locale,
            "analysis-duration-units",
            "seconds",
            &[("n", Param::from(secs))],
        )
    } else if secs < 3600 {
        let mins = (secs + 30) / 60;
        I18n::format(
            locale,
            "analysis-duration-units",
            "minutes",
            &[("n", Param::from(mins))],
        )
    } else if secs < 86_400 {
        let hours = (secs + 1800) / 3600;
        I18n::format(
            locale,
            "analysis-duration-units",
            "hours",
            &[("n", Param::from(hours))],
        )
    } else if secs < 86_400 * 30 {
        let days = (secs + 43_200) / 86_400;
        I18n::format(
            locale,
            "analysis-duration-units",
            "days",
            &[("n", Param::from(days))],
        )
    } else {
        let months = (secs + 86_400 * 15) / (86_400 * 30);
        I18n::format(
            locale,
            "analysis-duration-units",
            "months",
            &[("n", Param::from(months))],
        )
    }
}

pub fn game_plan_label(locale: Locale, plan: GamePlan) -> &'static str {
    let key = match plan {
        GamePlan::Opening => "opening",
        GamePlan::PureRace => "pure_race",
        GamePlan::Racing => "racing",
        GamePlan::Attacking => "attacking",
        GamePlan::Priming => "priming",
        GamePlan::Anchoring => "anchoring",
    };
    I18n::t(locale, "game-plan", key)
}

pub fn game_plan_from_str(raw: &str) -> Option<GamePlan> {
    match raw {
        "opening" => Some(GamePlan::Opening),
        "pure_race" => Some(GamePlan::PureRace),
        "racing" => Some(GamePlan::Racing),
        "attacking" => Some(GamePlan::Attacking),
        "priming" => Some(GamePlan::Priming),
        "anchoring" => Some(GamePlan::Anchoring),
        _ => None,
    }
}

pub const ALL_GAME_PLANS: &[GamePlan] = &[
    GamePlan::Opening,
    GamePlan::PureRace,
    GamePlan::Racing,
    GamePlan::Attacking,
    GamePlan::Priming,
    GamePlan::Anchoring,
];

pub fn mistake_kind_label(locale: Locale, kind: MistakeKind) -> &'static str {
    let key = match kind {
        MistakeKind::Checker => "checker",
        MistakeKind::MissedDouble => "missed_double",
        MistakeKind::PrematureDouble => "premature_double",
        MistakeKind::WrongTake => "wrong_take",
        MistakeKind::WrongPass => "wrong_pass",
        MistakeKind::UnclassifiedCube => "unclassified_cube",
    };
    I18n::t(locale, "recurring-mistakes", key)
}

pub fn mistake_kind_from_str(raw: &str) -> Option<MistakeKind> {
    match raw {
        "checker" => Some(MistakeKind::Checker),
        "missed_double" => Some(MistakeKind::MissedDouble),
        "premature_double" => Some(MistakeKind::PrematureDouble),
        "wrong_take" => Some(MistakeKind::WrongTake),
        "wrong_pass" => Some(MistakeKind::WrongPass),
        "unclassified_cube" => Some(MistakeKind::UnclassifiedCube),
        _ => None,
    }
}

pub fn card_kind_label(locale: Locale, kind: CardKind) -> &'static str {
    let key = match kind {
        CardKind::Anki => "anki",
        CardKind::Checker => "checker",
        CardKind::CubeOffer => "cube_offer",
        CardKind::CubeResponse => "cube_response",
    };
    I18n::t(locale, "card-search", key)
}

pub fn card_kind_str_label(locale: Locale, kind: &str) -> &'static str {
    match kind {
        "anki" => I18n::t(locale, "card-search", "anki"),
        "checker" => I18n::t(locale, "card-search", "checker"),
        "cube_offer" => I18n::t(locale, "card-search", "cube_offer"),
        "cube_response" => I18n::t(locale, "card-search", "cube_response"),
        _ => I18n::t(locale, "card-search", "allKinds"),
    }
}

pub fn topic_name_label(locale: Locale, topic: TopicName) -> &'static str {
    let key = match topic {
        TopicName::Cube => "cube",
        TopicName::Checker => "checker",
        TopicName::Opening => "opening",
        TopicName::BearOff => "bear_off",
        TopicName::Hit => "hit",
        TopicName::Backgame => "backgame",
        TopicName::Race => "race",
        TopicName::Prime => "prime",
        TopicName::Contact => "contact",
        TopicName::Anchor => "anchor",
    };
    I18n::t(locale, "match-assessment", key)
}

pub fn play_mode_str_label(locale: Locale, mode: &str) -> &'static str {
    match mode {
        "training" => I18n::t(locale, "play-mode", "training"),
        "coach" => I18n::t(locale, "play-mode", "coach"),
        "tutor" => I18n::t(locale, "play-mode", "tutor"),
        _ => I18n::t(locale, "play-mode", "competition"),
    }
}

pub fn play_mode_label(locale: Locale, mode: PlayMode) -> &'static str {
    match mode {
        PlayMode::Competition => I18n::t(locale, "play-mode", "competition"),
        PlayMode::Training => I18n::t(locale, "play-mode", "training"),
        PlayMode::Coach => I18n::t(locale, "play-mode", "coach"),
        PlayMode::Tutor => I18n::t(locale, "play-mode", "tutor"),
    }
}

pub fn rating_label(locale: Locale, rating: Rating) -> &'static str {
    match rating {
        Rating::Again => I18n::t(locale, "learning", "again"),
        Rating::Hard => I18n::t(locale, "learning", "hard"),
        Rating::Good => I18n::t(locale, "learning", "good"),
        Rating::Easy => I18n::t(locale, "learning", "easy"),
    }
}

pub fn verdict_label(locale: Locale, verdict: PracticeVerdict) -> &'static str {
    match verdict {
        PracticeVerdict::Best => I18n::t(locale, "recurring-mistakes", "best"),
        PracticeVerdict::Playable => I18n::t(locale, "learning", "verdictPlayable"),
        PracticeVerdict::Error => I18n::t(locale, "learning", "verdictError"),
        PracticeVerdict::Forced => I18n::t(locale, "app", "decision.cannotMove"),
    }
}

pub fn format_cards_count(locale: Locale, count: i64) -> String {
    I18n::format(
        locale,
        "learning",
        "cards",
        &[("count", Param::from(count))],
    )
}

pub fn format_due_count(locale: Locale, count: i64) -> String {
    I18n::format(
        locale,
        "learning",
        "due",
        &[("count", Param::from(format_int(locale, count)))],
    )
}
