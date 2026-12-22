//! Saved Positions sub-view.
//!
//! Features:
//! - 4 filter groups (Match, Position, Analysis, Tags & Comments) + `AppliedFilterChips`
//! - Named Saved Searches with Save / Update / Delete, Undo delete, missing-DB alert, and
//!   explicit 409 revision conflict banner with Reload trigger
//! - 13 sortable, hideable, mouse-resizable columns persisted in `LocalUiState::positions`
//! - Cross-page selection capped strictly at 200 items (`POSITION_SELECTION_LIMIT`)
//! - Batch bookmark removal + Undo restoration banner
//! - Right-hand `BoardView` preview + retained-position badge + metadata + notes/tags
//! - Analysis readiness pre-check + Deck Transfer dialog with inline Create Deck and
//!   per-position outcome breakdown

use super::columns::{
    POSITION_SELECTION_LIMIT, SavedDataColumn, SavedPositionColumn, SavedTableLayout,
    effective_sort_direction, toggle_position_selection, toggled_sort_direction,
};
use super::practice_board::position_to_board_position;
use super::saved_dialogs::{PositionDeckTransferDialog, SaveSearchDialogView};
use super::saved_grid::{SavedPositionsGrid, SavedPositionsTableHost};
use super::{
    ALL_GAME_PLANS, PreviewSplitterState, game_plan_label, spawn_facade_read, spawn_facade_write,
};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::i18n::{
    current_locale, format_domain_error, format_facade_task_result, format_task_interruption,
    localized_input,
};
use crate::local_state::LocalUiState;
use crate::review::severity::SeverityStyle;
use crate::shell::{AppNotice, AppNoticeText};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::choice::ChoiceGroup;
use crate::ui::decimal_input::{DecimalInput, DecimalInputConfig};
use crate::ui::filter_chips::{AppliedFilterChip, AppliedFilterChips};
use crate::ui::filter_radios;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, open_library_dialog};
use crate::ui::pagination::{
    NumberedSearchPagination, rows_per_page, save_page_size, saved_page_size,
};
use crate::workspaces::scope_picker::database_scope_choices;
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::input::{Input, InputEvent, InputState},
    component::{Disableable, checkbox::Checkbox, switch::Switch},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::annotations::{AnnotationKind, AnnotationTagStyle};
use neondojo::databases::Database;
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::learning::{AddPositionsResult, PositionAddStatus};
use neondojo::model::Position;
use neondojo::position_browser::{
    CreatePositionFilter, PositionAnalysisState, PositionBrowserDirection, PositionBrowserHit,
    PositionBrowserSort, PositionFilterDefinition, SavedPositionFilter,
};
use neondojo_board::BoardView;
use neondojo_i18n::{I18n, Locale, Param, format_decimal, localize_decision};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

/// Events emitted by [`SavedPositionsView`] to [`super::PositionsWorkspace`].
#[derive(Debug, Clone)]
pub enum SavedPositionsEvent {
    OpenInAnalysis {
        match_id: Uuid,
        game_no: i32,
        position_id: Uuid,
    },
    FindSimilar {
        position: Position,
        match_name: String,
    },
    ShowNotice(AppNotice),
}

/// Editable text/select draft for all 4 Saved Positions filter groups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedFilterDraft {
    pub database_id: Option<Uuid>,
    pub q: String,
    pub player: String,
    // Group 1: Match
    pub match_name: String,
    pub tournament: String,
    pub round: String,
    pub match_points_min: String,
    pub match_points_max: String,
    // Group 2: Position
    pub game_plan: Option<GamePlan>,
    pub die1: String,
    pub die2: String,
    pub white_score: String,
    pub black_score: String,
    pub away: String,
    pub opponent_away: String,
    pub crawford: Option<bool>,
    pub cube_value: String,
    pub position_id: String,
    // Group 3: Analysis
    pub analysis_state: Option<PositionAnalysisState>,
    pub min_loss: String,
    pub max_loss: String,
    // Group 4: Tags & Notes
    pub tag: String,
    pub comment: String,
    // Sort
    pub sort: PositionBrowserSort,
    pub direction: Option<PositionBrowserDirection>,
}

impl SavedFilterDraft {
    pub fn from_definition(def: &PositionFilterDefinition) -> Self {
        Self {
            database_id: def.database_id,
            q: def.q.clone().unwrap_or_default(),
            player: def.player.clone().unwrap_or_default(),
            match_name: def.match_name.clone().unwrap_or_default(),
            tournament: def.tournament.clone().unwrap_or_default(),
            round: def.round.clone().unwrap_or_default(),
            match_points_min: def
                .match_points_min
                .map(|v| v.to_string())
                .unwrap_or_default(),
            match_points_max: def
                .match_points_max
                .map(|v| v.to_string())
                .unwrap_or_default(),
            game_plan: def.game_plan,
            die1: def.die1.map(|v| v.to_string()).unwrap_or_default(),
            die2: def.die2.map(|v| v.to_string()).unwrap_or_default(),
            white_score: def.white_score.map(|v| v.to_string()).unwrap_or_default(),
            black_score: def.black_score.map(|v| v.to_string()).unwrap_or_default(),
            away: def.away.map(|v| v.to_string()).unwrap_or_default(),
            opponent_away: def.opponent_away.map(|v| v.to_string()).unwrap_or_default(),
            crawford: def.crawford,
            cube_value: def.cube_value.map(|v| v.to_string()).unwrap_or_default(),
            position_id: def.position_id.clone().unwrap_or_default(),
            analysis_state: def.analysis_state,
            min_loss: def.min_loss.map(|v| v.to_string()).unwrap_or_default(),
            max_loss: def.max_loss.map(|v| v.to_string()).unwrap_or_default(),
            tag: def.tag.clone().unwrap_or_default(),
            comment: def.comment.clone().unwrap_or_default(),
            sort: def.sort,
            direction: def.direction,
        }
    }

    /// Validates and compiles the draft into a [`PositionFilterDefinition`].
    pub fn to_definition(&self) -> Option<PositionFilterDefinition> {
        let opt_text = |s: &str| {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        };
        let opt_i32 = |s: &str, min: i32, max: i32| -> Option<Option<i32>> {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Some(None);
            }
            let parsed = trimmed.parse::<i32>().ok()?;
            if !(min..=max).contains(&parsed) {
                return None;
            }
            Some(Some(parsed))
        };
        let opt_f64 = |s: &str| -> Option<Option<f64>> {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Some(None);
            }
            let canonical = neondojo_i18n::canonical_decimal(trimmed);
            let parsed = canonical.parse::<f64>().ok()?;
            if !parsed.is_finite() || !(0.0..=1000.0).contains(&parsed) {
                return None;
            }
            Some(Some(parsed))
        };

        let match_points_min = opt_i32(&self.match_points_min, 0, 32767)?;
        let match_points_max = opt_i32(&self.match_points_max, 0, 32767)?;
        if let (Some(lo), Some(hi)) = (match_points_min, match_points_max)
            && lo > hi
        {
            return None;
        }

        let mut die1 = opt_i32(&self.die1, 1, 6)?;
        let mut die2 = opt_i32(&self.die2, 1, 6)?;
        if let (Some(a), Some(b)) = (die1, die2)
            && a > b
        {
            std::mem::swap(&mut die1, &mut die2);
        }

        let white_score = opt_i32(&self.white_score, 0, 32767)?;
        let black_score = opt_i32(&self.black_score, 0, 32767)?;
        let away = opt_i32(&self.away, 1, 64)?;
        let opponent_away = opt_i32(&self.opponent_away, 1, 64)?;
        let cube_value = opt_i32(&self.cube_value, 1, 32768)?;
        if let Some(cv) = cube_value
            && !cv.unsigned_abs().is_power_of_two()
        {
            return None;
        }

        let min_loss = opt_f64(&self.min_loss)?;
        let max_loss = opt_f64(&self.max_loss)?;
        if let (Some(lo), Some(hi)) = (min_loss, max_loss)
            && lo > hi
        {
            return None;
        }

        let position_id = opt_text(&self.position_id);
        if let Some(pid) = &position_id
            && pid.len() != 14
        {
            return None;
        }

        Some(PositionFilterDefinition {
            schema_version: 1,
            game_plan: self.game_plan,
            database_id: self.database_id,
            q: opt_text(&self.q),
            player: opt_text(&self.player),
            match_name: opt_text(&self.match_name),
            tournament: opt_text(&self.tournament),
            round: opt_text(&self.round),
            tag: opt_text(&self.tag),
            comment: opt_text(&self.comment),
            position_id,
            match_points_min,
            match_points_max,
            die1,
            die2,
            white_score,
            black_score,
            away,
            opponent_away,
            crawford: self.crawford,
            cube_value,
            analysis_state: self.analysis_state,
            min_loss,
            max_loss,
            sort: self.sort,
            direction: self.direction,
        })
    }

    pub fn remove_key(&mut self, key: &str) {
        match key {
            "database_id" => self.database_id = None,
            "q" => self.q.clear(),
            "player" => self.player.clear(),
            "match_name" => self.match_name.clear(),
            "tournament" => self.tournament.clear(),
            "round" => self.round.clear(),
            "match_points_min" => self.match_points_min.clear(),
            "match_points_max" => self.match_points_max.clear(),
            "game_plan" => self.game_plan = None,
            "dice" | "die1" | "die2" => {
                self.die1.clear();
                self.die2.clear();
            }
            "white_score" => self.white_score.clear(),
            "black_score" => self.black_score.clear(),
            "away" => self.away.clear(),
            "opponent_away" => self.opponent_away.clear(),
            "crawford" => self.crawford = None,
            "cube_value" => self.cube_value.clear(),
            "position_id" => self.position_id.clear(),
            "analysis_state" => self.analysis_state = None,
            "min_loss" => self.min_loss.clear(),
            "max_loss" => self.max_loss.clear(),
            "tag" => self.tag.clear(),
            "comment" => self.comment.clear(),
            _ => {}
        }
    }

    /// Builds active [`AppliedFilterChip`]s for the currently applied definition.
    pub fn build_chips(&self, locale: Locale, databases: &[Database]) -> Vec<AppliedFilterChip> {
        let p = |k: &'static str| I18n::t(locale, "position-browser", k);
        let mut chips = Vec::new();
        if let Some(db_id) = self.database_id {
            let val = databases
                .iter()
                .find(|d| d.id == db_id)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| format!("{} ({db_id})", p("missing")));
            chips.push(AppliedFilterChip::new("database_id", p("database")).value(val));
        }
        let push_text = |chips: &mut Vec<AppliedFilterChip>,
                         id: &'static str,
                         label: &'static str,
                         val: &str| {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                chips.push(AppliedFilterChip::new(id, label).value(trimmed.to_string()));
            }
        };
        push_text(&mut chips, "q", p("q"), &self.q);
        push_text(&mut chips, "player", p("player"), &self.player);
        push_text(&mut chips, "match_name", p("matchName"), &self.match_name);
        push_text(&mut chips, "tournament", p("tournament"), &self.tournament);
        push_text(&mut chips, "round", p("round"), &self.round);
        push_text(
            &mut chips,
            "match_points_min",
            p("minPoints"),
            &self.match_points_min,
        );
        push_text(
            &mut chips,
            "match_points_max",
            p("maxPoints"),
            &self.match_points_max,
        );
        if let Some(plan) = self.game_plan {
            chips.push(
                AppliedFilterChip::new("game_plan", I18n::t(locale, "game-plan", "title"))
                    .value(game_plan_label(locale, plan)),
            );
        }
        if !self.die1.trim().is_empty() || !self.die2.trim().is_empty() {
            let parts: Vec<&str> = [self.die1.trim(), self.die2.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            chips.push(AppliedFilterChip::new("dice", p("dice")).value(parts.join("–")));
        }
        push_text(
            &mut chips,
            "white_score",
            p("whiteScore"),
            &self.white_score,
        );
        push_text(
            &mut chips,
            "black_score",
            p("blackScore"),
            &self.black_score,
        );
        push_text(&mut chips, "away", p("awayOwn"), &self.away);
        push_text(
            &mut chips,
            "opponent_away",
            p("awayOpponent"),
            &self.opponent_away,
        );
        if let Some(crawford) = self.crawford {
            chips.push(
                AppliedFilterChip::new("crawford", p("crawford")).value(p(if crawford {
                    "yes"
                } else {
                    "no"
                })),
            );
        }
        push_text(&mut chips, "cube_value", p("cube"), &self.cube_value);
        push_text(&mut chips, "position_id", p("checkerId"), &self.position_id);
        if let Some(state) = self.analysis_state {
            let val = match state {
                PositionAnalysisState::Ready => p("ready"),
                PositionAnalysisState::Missing => p("missing"),
            };
            chips.push(AppliedFilterChip::new("analysis_state", p("analysis")).value(val));
        }
        push_text(&mut chips, "min_loss", p("minLoss"), &self.min_loss);
        push_text(&mut chips, "max_loss", p("maxLoss"), &self.max_loss);
        push_text(&mut chips, "tag", p("tag"), &self.tag);
        push_text(&mut chips, "comment", p("comment"), &self.comment);
        chips
    }
}

/// Checks whether two [`PositionFilterDefinition`] values are semantically equal.
pub fn same_position_definition(
    a: &PositionFilterDefinition,
    b: &PositionFilterDefinition,
) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// Named Saved Searches state with optimistic concurrency (409 conflict) & Undo delete.
#[derive(Debug, Default)]
pub struct SavedSearchesState {
    pub items: Vec<SavedPositionFilter>,
    pub active_id: Option<Uuid>,
    pub deleted_undo: Option<SavedPositionFilter>,
    pub busy: bool,
    pub conflict_error: Option<SharedString>,
    pub error: Option<SharedString>,
    pub notice_key: Option<&'static str>,
}

impl SavedSearchesState {
    pub fn active(&self) -> Option<&SavedPositionFilter> {
        let id = self.active_id?;
        self.items.iter().find(|item| item.id == id)
    }

    pub fn is_dirty(&self, draft: &SavedFilterDraft) -> bool {
        let Some(active) = self.active() else {
            return false;
        };
        match draft.to_definition() {
            Some(def) => !same_position_definition(&active.definition, &def),
            None => true,
        }
    }

    /// Records a backend mutation error, separating 409 revision conflicts so the UI
    /// renders an explicit conflict banner with a Reload action.
    pub fn record_error(&mut self, locale: Locale, err: &DomainError) {
        let msg = SharedString::from(format_domain_error(locale, err));
        if err.kind == ErrorKind::Conflict {
            self.conflict_error = Some(msg);
            self.error = None;
        } else {
            self.error = Some(msg);
            self.conflict_error = None;
        }
    }

    /// Reports a save or delete whose backend task never returned a result.
    fn record_interruption(&mut self, locale: Locale, err: &tokio::task::JoinError) {
        self.error = Some(format_task_interruption(locale, err).into());
        self.conflict_error = None;
    }

    /// Applies a locally completed deletion, saving the item for one-click Undo.
    pub fn apply_deleted(&mut self, removed: SavedPositionFilter) {
        self.items.retain(|i| i.id != removed.id);
        if self.active_id == Some(removed.id) {
            self.active_id = None;
        }
        self.deleted_undo = Some(removed);
        self.conflict_error = None;
        self.error = None;
        self.notice_key = Some("deleted");
    }

    /// Upserts a saved search into the alphabetically sorted catalog.
    pub fn upsert_saved(&mut self, saved: SavedPositionFilter) {
        self.items.retain(|i| i.id != saved.id);
        let id = saved.id;
        self.items.push(saved);
        self.items.sort_by_key(|a| a.name.to_lowercase());
        self.active_id = Some(id);
        self.deleted_undo = None;
        self.conflict_error = None;
        self.error = None;
        self.notice_key = Some("saved");
    }
}

/// Clones a [`SavedPositionFilter`] without modifying the backend crate.
pub fn clone_saved_filter(filter: &SavedPositionFilter) -> SavedPositionFilter {
    SavedPositionFilter {
        id: filter.id,
        name: filter.name.clone(),
        definition: filter.definition.clone(),
        version: filter.version,
        created_at: filter.created_at,
        updated_at: filter.updated_at,
        database_missing: filter.database_missing,
    }
}

/// Compact metadata retained across pages for selected positions (up to 200 items).
#[derive(Debug, Clone)]
struct SelectedPositionMeta {
    checker: bool,
    match_id: Uuid,
    game_no: i32,
    ply: i32,
    position_id: Uuid,
    database_name: String,
    display_name: String,
}

impl SelectedPositionMeta {
    fn from_hit(hit: &PositionBrowserHit) -> Self {
        Self {
            checker: matches!(hit.position.dice.as_slice(), [1..=6, 1..=6]),
            match_id: hit.position.match_uuid,
            game_no: hit.position.game_no,
            ply: hit.position.ply,
            position_id: hit.position.id,
            database_name: hit.database_name.clone(),
            display_name: hit.display_name.clone(),
        }
    }
}

/// Text inputs bound to [`SavedFilterDraft`].
struct SavedFilterInputs {
    q: Entity<InputState>,
    player: Entity<InputState>,
    match_name: Entity<InputState>,
    tournament: Entity<InputState>,
    round: Entity<InputState>,
    match_points_min: Entity<InputState>,
    match_points_max: Entity<InputState>,
    die1: Entity<InputState>,
    die2: Entity<InputState>,
    white_score: Entity<InputState>,
    black_score: Entity<InputState>,
    away: Entity<InputState>,
    opponent_away: Entity<InputState>,
    cube_value: Entity<InputState>,
    position_id: Entity<InputState>,
    min_loss: Entity<DecimalInput>,
    max_loss: Entity<DecimalInput>,
    tag: Entity<InputState>,
    comment: Entity<InputState>,
}

/// Complete GPUI Saved Positions sub-view.
pub struct SavedPositionsView {
    facade: Option<BackendFacade>,
    persist_path: Option<PathBuf>,
    visible: bool,
    loaded_once: bool,
    dirty: bool,
    table_focus: gpui_kit::FocusHandle,

    // Filters & saved searches
    pub(super) definition: PositionFilterDefinition,
    draft: SavedFilterDraft,
    inputs: SavedFilterInputs,
    filters_expanded: bool,
    saved_searches_open: bool,
    score_mode_away: bool,
    invalid_filter: bool,
    databases: Vec<Database>,
    pub(super) saved_searches: SavedSearchesState,

    // Results & pagination
    pub(super) page: i64,
    page_size: usize,
    total: i64,
    pub(super) items: Vec<PositionBrowserHit>,
    tag_styles: Vec<AnnotationTagStyle>,
    loading: bool,
    load_error: Option<SharedString>,
    preview_id: Option<Uuid>,
    preview_details_expanded: bool,
    pub(super) blind: bool,
    revealed: bool,
    preview_board: Entity<BoardView>,
    splitter: PreviewSplitterState,

    // 13-column layout & DataTable host
    pub(super) table_layout: SavedTableLayout,
    pub(super) table_state: Entity<gpui_kit::component::table::TableState<SavedPositionsGrid>>,
    pub(super) table_host: Entity<SavedPositionsTableHost>,
    column_picker_open: bool,

    // Cross-page selection (max 200), batch remove + Undo
    selected_ids: Vec<Uuid>,
    selected_cache: HashMap<Uuid, SelectedPositionMeta>,
    removing: bool,
    restoring: bool,
    remove_error: Option<SharedString>,
    last_removed_ids: Vec<Uuid>,

    // Last deck transfer outcome displayed inline
    pub(super) transfer_outcome: Option<(AddPositionsResult, HashMap<Uuid, String>)>,

    // In-flight abortable read tasks (replacing drops prior ReadTask -> AbortHandle::abort)
    search_task: Option<gpui_kit::Task<()>>,
    meta_task: Option<gpui_kit::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SavedPositionsEvent> for SavedPositionsView {}

impl SavedPositionsView {
    pub fn new(persist_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = current_locale(cx);
        let sep = locale.decimal_separator();
        let app_ctx = cx.try_global::<DesktopAppContext>().cloned();
        let facade = app_ctx.as_ref().and_then(|c| c.facade());
        let local_state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let table_layout = SavedTableLayout::from_prefs(&local_state.positions);
        let mut definition = PositionFilterDefinition::default();
        if let Some(sort) = local_state
            .tables
            .get("saved-positions")
            .and_then(|prefs| prefs.sort.as_ref())
            && let Ok(column) =
                serde_json::from_value(serde_json::Value::String(sort.column.clone()))
        {
            definition.sort = column;
            definition.direction = Some(if sort.descending {
                PositionBrowserDirection::Desc
            } else {
                PositionBrowserDirection::Asc
            });
        }
        let draft = SavedFilterDraft::from_definition(&definition);

        let preview_board = cx.new(|cx| themed_board("saved-positions-preview-board", cx));

        let make_input =
            |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
            };

        let p = |k: &'static str| I18n::t(locale, "position-browser", k);
        let q = localized_input("position-browser", "q", window, cx);
        let player = localized_input("position-browser", "player", window, cx);
        let match_name = localized_input("position-browser", "matchName", window, cx);
        let tournament = localized_input("position-browser", "tournament", window, cx);
        let round = localized_input("position-browser", "round", window, cx);
        let match_points_min = localized_input("position-browser", "minPoints", window, cx);
        let match_points_max = localized_input("position-browser", "maxPoints", window, cx);
        let die1 = make_input("1–6", window, cx);
        let die2 = make_input("1–6", window, cx);
        let white_score = localized_input("position-browser", "whiteScore", window, cx);
        let black_score = localized_input("position-browser", "blackScore", window, cx);
        let away = make_input("1–64", window, cx);
        let opponent_away = make_input("1–64", window, cx);
        let cube_value = make_input("1, 2, 4…", window, cx);
        let position_id = make_input("14 chars", window, cx);
        let tag = localized_input("position-browser", "tag", window, cx);
        let comment = localized_input("position-browser", "comment", window, cx);

        let weak = cx.weak_entity();
        let min_loss = cx.new(|cx| {
            let weak_min = weak.clone();
            DecimalInput::new(
                DecimalInputConfig::new("saved-filter-min-loss", 0.005)
                    .min(0.0)
                    .max(1000.0)
                    .separator(sep)
                    .placeholder(p("minLoss"))
                    .width(104.0),
                "",
                Some(Rc::new(move |val, _, cx| {
                    let s = val.to_string();
                    let _ = weak_min.update(cx, |this, cx| {
                        this.draft.min_loss = s;
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });
        let max_loss = cx.new(|cx| {
            let weak_max = weak.clone();
            DecimalInput::new(
                DecimalInputConfig::new("saved-filter-max-loss", 0.005)
                    .min(0.0)
                    .max(1000.0)
                    .separator(sep)
                    .placeholder(p("maxLoss"))
                    .width(104.0),
                "",
                Some(Rc::new(move |val, _, cx| {
                    let s = val.to_string();
                    let _ = weak_max.update(cx, |this, cx| {
                        this.draft.max_loss = s;
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });

        let mut subscriptions = Vec::new();
        macro_rules! bind_text {
            ($ent:expr, $field:ident) => {
                subscriptions.push(cx.subscribe_in(
                    &$ent,
                    window,
                    |this, state, event: &InputEvent, _window, cx| match event {
                        InputEvent::Change => {
                            this.draft.$field = state.read(cx).value().to_string();
                            cx.notify();
                        }
                        InputEvent::PressEnter { .. } => {
                            this.apply_draft(cx);
                        }
                        _ => {}
                    },
                ));
            };
        }
        bind_text!(q, q);
        bind_text!(player, player);
        bind_text!(match_name, match_name);
        bind_text!(tournament, tournament);
        bind_text!(round, round);
        bind_text!(match_points_min, match_points_min);
        bind_text!(match_points_max, match_points_max);
        bind_text!(die1, die1);
        bind_text!(die2, die2);
        bind_text!(white_score, white_score);
        bind_text!(black_score, black_score);
        bind_text!(away, away);
        bind_text!(opponent_away, opponent_away);
        bind_text!(cube_value, cube_value);
        bind_text!(position_id, position_id);
        bind_text!(tag, tag);
        bind_text!(comment, comment);

        let min_loss_state = min_loss.read(cx).input_state().clone();
        subscriptions.push(cx.subscribe_in(
            &min_loss_state,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.apply_draft(cx);
                }
            },
        ));
        let max_loss_state = max_loss.read(cx).input_state().clone();
        subscriptions.push(cx.subscribe_in(
            &max_loss_state,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.apply_draft(cx);
                }
            },
        ));

        let inputs = SavedFilterInputs {
            q,
            player,
            match_name,
            tournament,
            round,
            match_points_min,
            match_points_max,
            die1,
            die2,
            white_score,
            black_score,
            away,
            opponent_away,
            cube_value,
            position_id,
            min_loss,
            max_loss,
            tag,
            comment,
        };

        let table_state = cx.new(|cx| {
            gpui_kit::component::table::TableState::new(
                SavedPositionsGrid::new(weak.clone(), locale),
                window,
                cx,
            )
            .col_resizable(true)
            .col_movable(false)
            .sortable(false)
        });
        let table_host = cx.new(|cx| SavedPositionsTableHost::new(table_state.clone(), cx));
        subscriptions.push(cx.subscribe(&table_state, Self::on_table_event));
        subscriptions.push(cx.observe_global::<crate::i18n::LocaleGlobal>(|this, cx| {
            this.sync_table(cx);
        }));

        let splitter = PreviewSplitterState::new(persist_path.clone(), cx);

        let view = Self {
            facade,
            persist_path,
            visible: false,
            loaded_once: false,
            dirty: false,
            table_focus: cx.focus_handle(),
            definition,
            draft,
            inputs,
            filters_expanded: false,
            saved_searches_open: false,
            score_mode_away: false,
            invalid_filter: false,
            databases: Vec::new(),
            saved_searches: SavedSearchesState::default(),
            page: 1,
            page_size: saved_page_size("saved-positions", cx),
            total: 0,
            items: Vec::new(),
            tag_styles: Vec::new(),
            loading: false,
            load_error: None,
            preview_id: None,
            preview_details_expanded: false,
            blind: false,
            revealed: false,
            preview_board,
            splitter,
            table_layout,
            table_state,
            table_host,
            column_picker_open: false,
            selected_ids: Vec::new(),
            selected_cache: HashMap::new(),
            removing: false,
            restoring: false,
            remove_error: None,
            last_removed_ids: Vec::new(),
            transfer_outcome: None,
            search_task: None,
            meta_task: None,
            _subscriptions: subscriptions,
        };
        view.sync_table(cx);
        view
    }

    /// Focuses the primary saved-positions search input (`⌘F`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs
            .q
            .update(cx, |input, cx| input.focus(window, cx));
    }

    fn move_preview_to(&mut self, next: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.items.get(next) else {
            return;
        };
        self.preview_id = Some(hit.position.id);
        self.table_state.update(cx, |t, cx| {
            t.set_selected_row(next, cx);
            t.scroll_to_row(next, cx);
        });
        self.table_host.update(cx, |_, cx| cx.notify());
        self.sync_preview_board(cx);
        cx.notify();
    }

    fn handle_table_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.items.is_empty() {
            return;
        }
        let current = self
            .preview_id
            .and_then(|id| self.items.iter().position(|h| h.position.id == id))
            .unwrap_or(0);
        match event.keystroke.key.as_str() {
            "up" | "k" => {
                self.move_preview_to(current.saturating_sub(1), cx);
                cx.stop_propagation();
            }
            "down" | "j" => {
                self.move_preview_to((current + 1).min(self.items.len() - 1), cx);
                cx.stop_propagation();
            }
            "home" => {
                self.move_preview_to(0, cx);
                cx.stop_propagation();
            }
            "end" => {
                self.move_preview_to(self.items.len() - 1, cx);
                cx.stop_propagation();
            }
            "space" => {
                if let Some(hit) = self.items.get(current) {
                    let id = hit.position.id;
                    let checked = !self.selected_ids.contains(&id);
                    self.toggle_selection(&[id], checked, cx);
                    cx.stop_propagation();
                }
            }
            "enter" => {
                if let Some(hit) = self.items.get(current) {
                    let mid = hit.position.match_uuid;
                    let gno = hit.position.game_no;
                    let pid = hit.position.id;
                    self.emit_open_position(mid, gno, pid, cx);
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let became_visible = visible && !self.visible;
        self.visible = visible;
        if visible {
            self.splitter.reload(cx);
            if self.facade.is_none() {
                self.facade = cx
                    .try_global::<DesktopAppContext>()
                    .and_then(|c| c.facade());
            }
            if self.facade.is_some() && (became_visible || !self.loaded_once || self.dirty) {
                let refresh_meta = !self.loaded_once || self.dirty;
                self.loaded_once = true;
                self.dirty = false;
                if refresh_meta {
                    self.load_metadata(cx);
                }
                self.load_page(self.page, cx);
            }
        }
        cx.notify();
    }

    /// Marks metadata and results stale after library, analysis, or annotation
    /// mutations; reloads immediately when visible, or on next `set_visible(true)`.
    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        if self.visible && self.facade.is_some() {
            self.dirty = false;
            self.load_metadata(cx);
            self.load_page(self.page, cx);
        } else {
            self.dirty = true;
        }
    }

    pub fn reload_preview_width(&mut self, cx: &mut Context<Self>) {
        self.splitter.reload(cx);
        cx.notify();
    }

    pub fn toggle_preview_bookmark_shortcut(&mut self, cx: &mut Context<Self>) {
        if let Some(hit) = self.active_preview() {
            let id = hit.position.id;
            self.batch_remove(vec![id], cx);
        }
    }

    /// Public getters/mutators for headless tests and workspace coordination.
    pub fn table_layout(&self) -> &SavedTableLayout {
        &self.table_layout
    }

    pub(super) fn batch_ids(&self) -> Vec<Uuid> {
        self.selected_ids
            .iter()
            .copied()
            .filter(|id| self.selected_cache.get(id).is_some_and(|m| m.checker))
            .collect()
    }
    pub fn selected_ids(&self) -> &[Uuid] {
        &self.selected_ids
    }

    pub fn saved_searches(&self) -> &SavedSearchesState {
        &self.saved_searches
    }

    pub fn saved_searches_mut(&mut self) -> &mut SavedSearchesState {
        &mut self.saved_searches
    }

    pub fn set_items_for_test(&mut self, items: Vec<PositionBrowserHit>, cx: &mut Context<Self>) {
        self.total = items.len() as i64;
        self.items = items;
        self.sync_table(cx);
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub(super) fn active_preview_id(&self) -> Option<Uuid> {
        self.active_preview().map(|h| h.position.id)
    }

    pub(super) fn select_preview_row(
        &mut self,
        hit_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.table_focus.focus(window, cx);
        self.preview_id = Some(hit_id);
        self.table_host.update(cx, |_, cx| cx.notify());
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub(super) fn emit_open_position_for_grid(
        &self,
        match_id: Uuid,
        game_no: i32,
        position_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        self.emit_open_position(match_id, game_no, position_id, cx);
    }

    pub fn set_filters_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.filters_expanded = expanded;
        cx.notify();
    }

    pub fn toggle_column_visibility(
        &mut self,
        col: SavedDataColumn,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        if self.table_layout.toggle_column(col, visible) {
            self.persist_table_prefs(cx);
            self.sync_table(cx);
            cx.notify();
        }
    }

    pub fn set_show_played(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.table_layout.show_played != show {
            self.table_layout.show_played = show;
            self.persist_table_prefs(cx);
            self.sync_table(cx);
            self.sync_preview_board(cx);
            cx.notify();
        }
    }

    pub fn set_column_width(
        &mut self,
        col: SavedPositionColumn,
        width: u32,
        cx: &mut Context<Self>,
    ) {
        self.table_layout.set_width(col, width);
        self.persist_table_prefs(cx);
        self.sync_table(cx);
        cx.notify();
    }

    pub fn reset_column_widths(&mut self, cx: &mut Context<Self>) {
        self.table_layout.reset_widths();
        self.persist_table_prefs(cx);
        self.sync_table(cx);
        cx.notify();
    }

    pub fn toggle_selection(&mut self, ids: &[Uuid], checked: bool, cx: &mut Context<Self>) {
        for hit in &self.items {
            self.selected_cache
                .insert(hit.position.id, SelectedPositionMeta::from_hit(hit));
        }
        self.selected_ids =
            toggle_position_selection(&self.selected_ids, ids, checked, POSITION_SELECTION_LIMIT);
        let active: std::collections::HashSet<Uuid> = self.selected_ids.iter().copied().collect();
        self.selected_cache.retain(|id, _| active.contains(id));
        self.table_host.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected_ids.clear();
        self.selected_cache.clear();
        self.table_host.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub(super) fn persist_table_prefs(&self, cx: &mut App) {
        let mut state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let _ = self
            .table_layout
            .save_to_local_state(&mut state, self.persist_path.as_deref());
        cx.set_global(state);
    }

    fn sync_inputs_from_draft(&self, window: &mut Window, cx: &mut Context<Self>) {
        macro_rules! set_val {
            ($ent:expr, $val:expr) => {
                let v = $val.clone();
                $ent.update(cx, |s, cx| s.set_value(v, window, cx));
            };
        }
        set_val!(self.inputs.q, self.draft.q);
        set_val!(self.inputs.player, self.draft.player);
        set_val!(self.inputs.match_name, self.draft.match_name);
        set_val!(self.inputs.tournament, self.draft.tournament);
        set_val!(self.inputs.round, self.draft.round);
        set_val!(self.inputs.match_points_min, self.draft.match_points_min);
        set_val!(self.inputs.match_points_max, self.draft.match_points_max);
        set_val!(self.inputs.die1, self.draft.die1);
        set_val!(self.inputs.die2, self.draft.die2);
        set_val!(self.inputs.white_score, self.draft.white_score);
        set_val!(self.inputs.black_score, self.draft.black_score);
        set_val!(self.inputs.away, self.draft.away);
        set_val!(self.inputs.opponent_away, self.draft.opponent_away);
        set_val!(self.inputs.cube_value, self.draft.cube_value);
        set_val!(self.inputs.position_id, self.draft.position_id);
        set_val!(self.inputs.tag, self.draft.tag);
        set_val!(self.inputs.comment, self.draft.comment);
        let min_l = self.draft.min_loss.clone();
        self.inputs
            .min_loss
            .update(cx, |d, cx| d.set_canonical_value(&min_l, window, cx));
        let max_l = self.draft.max_loss.clone();
        self.inputs
            .max_loss
            .update(cx, |d, cx| d.set_canonical_value(&max_l, window, cx));
    }

    pub fn apply_draft(&mut self, cx: &mut Context<Self>) {
        match self.draft.to_definition() {
            Some(def) => {
                self.invalid_filter = false;
                if !same_position_definition(&def, &self.definition) {
                    self.clear_selection(cx);
                    self.items.clear();
                    self.preview_id = None;
                    self.sync_table(cx);
                }
                self.definition = def;
                self.persist_sort(cx);
                self.load_page(1, cx);
            }
            None => {
                self.invalid_filter = true;
            }
        }
        cx.notify();
    }

    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = SavedFilterDraft {
            sort: self.definition.sort,
            direction: self.definition.direction,
            ..SavedFilterDraft::default()
        };
        self.sync_inputs_from_draft(window, cx);
        self.apply_draft(cx);
    }

    pub fn remove_filter_chip(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.draft = SavedFilterDraft::from_definition(&self.definition);
        self.draft.remove_key(key);
        self.sync_inputs_from_draft(window, cx);
        self.apply_draft(cx);
    }

    pub fn apply_sort(&mut self, clicked: PositionBrowserSort, cx: &mut Context<Self>) {
        if self.blind {
            return;
        }
        if self.removing || self.restoring {
            return;
        }
        let next_dir =
            toggled_sort_direction(self.definition.sort, self.definition.direction, clicked);
        self.draft.sort = clicked;
        self.draft.direction = Some(next_dir);
        self.definition.sort = clicked;
        self.definition.direction = Some(next_dir);
        self.persist_sort(cx);
        self.sync_table(cx);
        self.load_page(1, cx);
        cx.notify();
    }

    fn persist_sort(&self, cx: &mut Context<Self>) {
        if let Ok(serde_json::Value::String(column)) = serde_json::to_value(self.definition.sort) {
            let descending =
                effective_sort_direction(self.definition.sort, self.definition.direction)
                    == PositionBrowserDirection::Desc;
            crate::ui::table::update_preferences("saved-positions", cx, |prefs| {
                prefs.sort = Some(crate::local_state::TableSort::new(column, descending));
            });
        }
    }

    pub fn choose_saved_search(
        &mut self,
        id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saved_searches.active_id = id;
        self.saved_searches.notice_key = None;
        self.saved_searches.conflict_error = None;
        self.saved_searches.error = None;
        if let Some(def) = self
            .saved_searches
            .active()
            .map(|saved| saved.definition.clone())
        {
            self.draft = SavedFilterDraft::from_definition(&def);
            self.sync_inputs_from_draft(window, cx);
            self.apply_draft(cx);
        }
        cx.notify();
    }

    pub(super) fn active_preview(&self) -> Option<&PositionBrowserHit> {
        self.preview_id
            .and_then(|id| self.items.iter().find(|h| h.position.id == id))
            .or_else(|| self.items.first())
    }

    pub(super) fn set_blind(&mut self, blind: bool, cx: &mut Context<Self>) {
        self.blind = blind;
        self.sync_preview_board(cx);
        self.sync_table(cx);
        if self.visible {
            self.load_page(self.page, cx);
        }
        cx.notify();
    }

    fn sync_preview_board(&mut self, cx: &mut Context<Self>) {
        self.revealed = false;
        self.update_board(cx);
    }

    fn update_board(&mut self, cx: &mut Context<Self>) {
        let hide_notation = if self.blind {
            !self.revealed
        } else {
            !self.table_layout.show_played
        };
        let Some((bp, white, black)) = self.active_preview().map(|hit| {
            (
                position_to_board_position(&hit.position, hide_notation),
                hit.match_info.white.clone(),
                hit.match_info.black.clone(),
            )
        }) else {
            return;
        };
        self.preview_board.update(cx, |bv, cx| {
            bv.set_position(bp, cx);
            bv.set_players(white, black, cx);
        });
    }

    pub fn load_metadata(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(task) = spawn_facade_read(cx, move || async move {
            tokio::join!(
                facade.list_databases(),
                facade.list_saved_searches(),
                facade.annotation_tag_styles()
            )
        }) else {
            return;
        };
        let weak = cx.weak_entity();
        self.meta_task = Some(cx.spawn(async move |_this, cx| {
            let Ok((dbs_res, filters_res, styles)) = task.await else {
                return;
            };
            let _ = weak.update(cx, |view, cx| {
                let locale = current_locale(cx);
                if let Ok(styles) = styles {
                    view.tag_styles = styles;
                }
                if let Ok(dbs) = dbs_res {
                    view.databases = dbs;
                }
                match filters_res {
                    Ok(list) => {
                        view.saved_searches.items = list;
                        view.saved_searches.conflict_error = None;
                        view.saved_searches.error = None;
                    }
                    Err(err) => {
                        view.saved_searches.record_error(locale, &err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub fn load_page(&mut self, page: i64, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        self.page = page.max(1);
        self.loading = true;
        self.load_error = None;
        let mut filters = self.definition.clone();
        if self.blind {
            filters.sort = PositionBrowserSort::Match;
            filters.direction = None;
        }
        let req_page = self.page;
        let limit = self.page_size as i64;

        let Some(task) = spawn_facade_read(cx, move || async move {
            facade
                .search_saved_positions(filters, None, Some(req_page), Some(limit))
                .await
        }) else {
            self.loading = false;
            return;
        };
        let weak = cx.weak_entity();
        self.search_task = Some(cx.spawn(async move |_this, cx| {
            let res = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.loading = false;
                let result = match res {
                    Ok(result) => {
                        result.map_err(|err| format_domain_error(current_locale(cx), &err))
                    }
                    Err(_) => {
                        Err(I18n::t(current_locale(cx), "app", "error.invalidResponse").to_string())
                    }
                };
                match result {
                    Ok(page_data) => {
                        view.total = page_data.total.unwrap_or(page_data.items.len() as i64);
                        view.items = page_data.items;
                        if let Some(pid) = view.preview_id
                            && !view.items.iter().any(|h| h.position.id == pid)
                        {
                            view.preview_id = view.items.first().map(|h| h.position.id);
                        }
                        view.sync_table(cx);
                        view.sync_preview_board(cx);
                    }
                    Err(err) => {
                        view.load_error = Some(err.into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn batch_remove(&mut self, ids: Vec<Uuid>, cx: &mut Context<Self>) {
        if ids.is_empty() || self.removing || self.restoring {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            // Offline/test local removal support
            let remove_set: std::collections::HashSet<Uuid> = ids.iter().copied().collect();
            self.items.retain(|h| !remove_set.contains(&h.position.id));
            self.selected_ids.retain(|id| !remove_set.contains(id));
            self.last_removed_ids = ids;
            self.sync_preview_board(cx);
            cx.notify();
            return;
        };
        self.removing = true;
        self.remove_error = None;
        let ids_req = ids.clone();
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.batch_remove_bookmarks(ids_req).await
        }) else {
            self.removing = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.removing = false;
                let locale = current_locale(cx);
                match format_facade_task_result(locale, res) {
                    Ok(_) => {
                        let removed_set: std::collections::HashSet<Uuid> =
                            ids.iter().copied().collect();
                        view.selected_ids.retain(|id| !removed_set.contains(id));
                        view.selected_cache
                            .retain(|id, _| !removed_set.contains(id));
                        view.last_removed_ids = ids;
                        view.load_page(view.page, cx);
                    }
                    Err(err) => {
                        view.remove_error = Some(
                            format!(
                                "{} {}",
                                I18n::t(locale, "position-browser", "removalFailed"),
                                err
                            )
                            .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn undo_last_remove(&mut self, cx: &mut Context<Self>) {
        if self.last_removed_ids.is_empty() || self.restoring || self.removing {
            return;
        }
        let ids = std::mem::take(&mut self.last_removed_ids);
        let Some(facade) = self.facade.clone() else {
            cx.notify();
            return;
        };
        self.restoring = true;
        self.remove_error = None;
        let Some(task) = spawn_facade_write(cx, move || async move {
            let mut failed: Option<DomainError> = None;
            for id in ids {
                if let Err(err) = facade.bookmark_position(id).await
                    && failed.is_none()
                {
                    failed = Some(err);
                }
            }
            failed
        }) else {
            self.restoring = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.restoring = false;
                let locale = current_locale(cx);
                let failure = match res {
                    Ok(failure) => failure.map(|err| format_domain_error(locale, &err)),
                    Err(err) => Some(format_task_interruption(locale, &err)),
                };
                if let Some(err) = failure {
                    view.remove_error = Some(
                        format!(
                            "{} {}",
                            I18n::t(locale, "position-browser", "restoreFailed"),
                            err
                        )
                        .into(),
                    );
                }
                view.load_page(view.page, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn delete_active_saved_search(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.saved_searches.active().map(clone_saved_filter) else {
            return;
        };
        let Some(facade) = self.facade.clone() else {
            self.saved_searches.apply_deleted(active);
            cx.notify();
            return;
        };
        self.saved_searches.busy = true;
        self.saved_searches.conflict_error = None;
        self.saved_searches.error = None;
        let id = active.id;
        let version = active.version;
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.delete_saved_search(id, version).await
        }) else {
            self.saved_searches.busy = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.saved_searches.busy = false;
                let locale = current_locale(cx);
                match res {
                    Ok(Ok(())) => {
                        view.saved_searches.apply_deleted(active);
                    }
                    Ok(Err(err)) => {
                        view.saved_searches.record_error(locale, &err);
                    }
                    Err(err) => {
                        view.saved_searches.record_interruption(locale, &err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn undo_delete_saved_search(&mut self, cx: &mut Context<Self>) {
        let Some(deleted) = self
            .saved_searches
            .deleted_undo
            .as_ref()
            .map(clone_saved_filter)
        else {
            return;
        };
        let Some(facade) = self.facade.clone() else {
            self.saved_searches.upsert_saved(deleted);
            cx.notify();
            return;
        };
        self.saved_searches.busy = true;
        let input = CreatePositionFilter {
            name: deleted.name,
            definition: deleted.definition,
        };
        let Some(task) = spawn_facade_write(cx, move || async move {
            facade.save_position_search(input).await
        }) else {
            self.saved_searches.busy = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let res = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.saved_searches.busy = false;
                let locale = current_locale(cx);
                match res {
                    Ok(Ok(restored)) => {
                        view.saved_searches.upsert_saved(restored);
                    }
                    Ok(Err(err)) => {
                        view.saved_searches.record_error(locale, &err);
                    }
                    Err(err) => {
                        view.saved_searches.record_interruption(locale, &err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_save_search_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(definition) = self.draft.to_definition() else {
            self.invalid_filter = true;
            cx.notify();
            return;
        };
        let locale = current_locale(cx);
        let active = self.saved_searches.active().map(clone_saved_filter);
        let facade = self.facade.clone();
        let busy = ModalBusyLock::new_entity(false, cx);
        let parent = cx.entity();

        let dialog_view = cx.new(|cx| {
            SaveSearchDialogView::new(facade, definition, active, busy.clone(), parent, window, cx)
        });

        let body_view = dialog_view.clone();
        open_library_dialog(
            window,
            cx,
            I18n::t(locale, "position-browser", "saveSearchTitle"),
            busy,
            move |_, _| body_view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    fn open_deck_transfer_dialog(
        &mut self,
        target_ids: Vec<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target_ids.is_empty() {
            return;
        }
        let locale = current_locale(cx);
        let mut names = HashMap::new();
        for hit in &self.items {
            names.entry(hit.position.id).or_insert_with(|| {
                format!(
                    "{} · {} · {} · {}",
                    hit.database_name,
                    hit.display_name,
                    I18n::format(
                        locale,
                        "position-browser",
                        "game",
                        &[("number", Param::from(i64::from(hit.position.game_no)))],
                    ),
                    I18n::format(
                        locale,
                        "position-browser",
                        "ply",
                        &[("number", Param::from(i64::from(hit.position.ply)))],
                    ),
                )
            });
        }
        for meta in self.selected_cache.values() {
            names.entry(meta.position_id).or_insert_with(|| {
                format!(
                    "{} · {} · {} · {}",
                    meta.database_name,
                    meta.display_name,
                    I18n::format(
                        locale,
                        "position-browser",
                        "game",
                        &[("number", Param::from(i64::from(meta.game_no)))],
                    ),
                    I18n::format(
                        locale,
                        "position-browser",
                        "ply",
                        &[("number", Param::from(i64::from(meta.ply)))],
                    ),
                )
            });
        }
        let busy = ModalBusyLock::new_entity(false, cx);
        let parent = cx.entity();
        let facade = self.facade.clone();
        let dialog_view = cx.new(|cx| {
            PositionDeckTransferDialog::new(
                facade,
                target_ids,
                names,
                busy.clone(),
                Some(parent),
                window,
                cx,
            )
        });
        let body_view = dialog_view.clone();
        open_library_dialog(
            window,
            cx,
            I18n::t(locale, "position-browser", "addToDeck"),
            busy,
            move |_, _| body_view.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    fn emit_open_position(
        &self,
        match_id: Uuid,
        game_no: i32,
        position_id: Uuid,
        cx: &mut Context<Self>,
    ) {
        cx.emit(SavedPositionsEvent::OpenInAnalysis {
            match_id,
            game_no,
            position_id,
        });
    }

    pub(super) fn open_position_by_id(&self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(hit) = self.items.iter().find(|h| h.position.id == id) {
            self.emit_open_position(
                hit.position.match_uuid,
                hit.position.game_no,
                hit.position.id,
                cx,
            );
        } else if let Some(meta) = self.selected_cache.get(&id) {
            self.emit_open_position(meta.match_id, meta.game_no, meta.position_id, cx);
        }
    }

    pub(super) fn open_position_editor(
        &mut self,
        source: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        let view_stay = view.clone();
        crate::workspaces::position_editor::open_with_stay(
            source,
            move |position, cx| {
                view.update(cx, |view, cx| {
                    view.load_page(1, cx);
                    view.emit_open_position(position.match_uuid, position.game_no, position.id, cx);
                });
            },
            move |_position, cx| {
                view_stay.update(cx, |view, cx| {
                    view.load_page(1, cx);
                    cx.emit(SavedPositionsEvent::ShowNotice(AppNotice {
                        id: SharedString::from("position-editor-saved"),
                        kind: BannerKind::Success,
                        title: None,
                        message: AppNoticeText::localized("position-editor", "savedNotice"),
                        dismissible: true,
                    }));
                });
            },
            window,
            cx,
        );
    }

    fn render_filter_controls(
        &self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ent = cx.entity();
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let applied_draft = SavedFilterDraft::from_definition(&self.definition);
        let chips = applied_draft.build_chips(locale, &self.databases);

        let db_missing = self
            .draft
            .database_id
            .is_some_and(|id| !self.databases.iter().any(|d| d.id == id));
        let mut db_bar =
            div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .child(database_scope_choices(
                    "saved-database-filter",
                    &self.databases,
                    self.draft.database_id,
                    |view, database, cx| {
                        view.draft.database_id = database;
                        cx.notify();
                    },
                    window,
                    cx,
                ));
        if db_missing && let Some(id) = self.draft.database_id {
            db_bar = db_bar.child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(p.warning_bg)
                    .text_label()
                    .text_color(p.warning_text)
                    .child(format!("{} ({id})", pb("missing"))),
            );
        }

        let has_saved_searches = !self.saved_searches.items.is_empty();
        let show_saved_bar = has_saved_searches || self.saved_searches_open;

        // Saved searches strip (only shown when saved searches exist or user opens it)
        let saved_bar = show_saved_bar.then(|| {
            let mut bar = div()
                .id("saved-searches-bar")
                .test_support()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(pb("savedSearches")),
                );

            for item in &self.saved_searches.items {
                let item_id = item.id;
                let ent_pick = ent.clone();
                let mut lbl = item.name.clone();
                if item.database_missing {
                    lbl.push_str(&format!(" · {}", pb("missing")));
                }
                bar = bar.child(
                    crate::ui::panel_toggle(
                        SharedString::from(format!("saved-search-{item_id}")),
                        lbl,
                        None,
                        self.saved_searches.active_id == Some(item_id),
                    )
                    .disabled(self.saved_searches.busy)
                    .on_click(move |&checked, window, cx| {
                        ent_pick.update(cx, |v, cx| {
                            let next = checked.then_some(item_id);
                            v.choose_saved_search(next, window, cx);
                        });
                    }),
                );
            }

            bar.child(
                ActionButton::new("saved-search-save-btn")
                    .icon(ActionIconName::Save)
                    .label(pb("saveCurrent"))
                    .disabled(self.saved_searches.busy)
                    .palette(p)
                    .on_click({
                        let ent_save = ent.clone();
                        move |_, window, cx| {
                            ent_save.update(cx, |v, cx| v.open_save_search_dialog(window, cx));
                        }
                    }),
            )
            .child(
                ActionButton::new("saved-search-delete-btn")
                    .icon(ActionIconName::Delete)
                    .label(pb("deleteSearch"))
                    .danger()
                    .disabled(self.saved_searches.active_id.is_none() || self.saved_searches.busy)
                    .palette(p)
                    .on_click({
                        let ent_del = ent.clone();
                        move |_, _, cx| {
                            ent_del.update(cx, |v, cx| v.delete_active_saved_search(cx));
                        }
                    }),
            )
            .child(
                ActionButton::new("saved-search-reload-btn")
                    .icon(ActionIconName::Refresh)
                    .tooltip(pb("reload"))
                    .compact()
                    .disabled(self.saved_searches.busy)
                    .palette(p)
                    .on_click({
                        let ent_rel = ent.clone();
                        move |_, _, cx| {
                            ent_rel.update(cx, |v, cx| v.load_metadata(cx));
                        }
                    }),
            )
        });

        let more_count = {
            let d = &self.draft;
            [
                !d.match_name.trim().is_empty(),
                !d.tournament.trim().is_empty(),
                !d.round.trim().is_empty(),
                !d.match_points_min.trim().is_empty(),
                !d.match_points_max.trim().is_empty(),
                d.game_plan.is_some(),
                !d.die1.trim().is_empty() || !d.die2.trim().is_empty(),
                !d.white_score.trim().is_empty(),
                !d.black_score.trim().is_empty(),
                !d.away.trim().is_empty(),
                !d.opponent_away.trim().is_empty(),
                d.crawford.is_some(),
                !d.cube_value.trim().is_empty(),
                !d.position_id.trim().is_empty(),
                d.analysis_state.is_some(),
                !d.min_loss.trim().is_empty(),
                !d.max_loss.trim().is_empty(),
                !d.tag.trim().is_empty(),
                !d.comment.trim().is_empty(),
            ]
            .into_iter()
            .filter(|&b| b)
            .count()
        };
        let more_label = if more_count > 0 {
            format!("{} ({more_count})", pb("filters"))
        } else {
            pb("filters").to_owned()
        };

        // Compact single primary search row: q + player + database + Search + More filters (n) + Save/Saved + Clear
        let search_row = div()
            .h_flex()
            .flex_wrap()
            .items_end()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(190.0))
                    .child(Input::new(&self.inputs.q).id("saved-filter-q")),
            )
            .child(
                div()
                    .w(px(150.0))
                    .child(Input::new(&self.inputs.player).id("saved-filter-player")),
            )
            .child(db_bar)
            .child(
                ActionButton::new("saved-filter-search-btn")
                    .icon(ActionIconName::Search)
                    .label(pb("search"))
                    .primary()
                    .disabled(self.loading)
                    .palette(p)
                    .on_click({
                        let ent_s = ent.clone();
                        move |_, _, cx| ent_s.update(cx, |v, cx| v.apply_draft(cx))
                    }),
            )
            .child(
                crate::ui::panel_toggle(
                    "saved-filter-toggle-more",
                    more_label,
                    Some(ActionIconName::Filter),
                    self.filters_expanded,
                )
                .on_click({
                    let ent_t = ent.clone();
                    move |_, _, cx| {
                        ent_t.update(cx, |v, cx| {
                            v.filters_expanded = !v.filters_expanded;
                            cx.notify();
                        });
                    }
                }),
            )
            .when(!has_saved_searches, |row| {
                let ent_save = ent.clone();
                row.child(
                    ActionButton::new("saved-search-save-btn")
                        .icon(ActionIconName::Save)
                        .tooltip(pb("saveCurrent"))
                        .compact()
                        .disabled(self.saved_searches.busy)
                        .palette(p)
                        .on_click(move |_, window, cx| {
                            ent_save.update(cx, |v, cx| v.open_save_search_dialog(window, cx));
                        }),
                )
            })
            .child(
                ActionButton::new("saved-filter-clear-btn")
                    .icon(ActionIconName::Clear)
                    .tooltip(pb("clear"))
                    .compact()
                    .palette(p)
                    .on_click({
                        let ent_c = ent.clone();
                        move |_, window, cx| {
                            ent_c.update(cx, |v, cx| v.clear_filters(window, cx));
                        }
                    }),
            );

        // Applied filter chips strip
        let chip_strip = AppliedFilterChips::new("saved-applied-filter-chips", chips)
            .clear_all_label(pb("clear"))
            .palette(p)
            .on_remove({
                let ent_r = ent.clone();
                move |key, window, cx| {
                    ent_r.update(cx, |v, cx| v.remove_filter_chip(key, window, cx));
                }
            })
            .on_clear_all({
                let ent_c = ent.clone();
                move |window, cx| ent_c.update(cx, |v, cx| v.clear_filters(window, cx))
            });

        // 4 Filter Groups when expanded
        let groups_panel = self.filters_expanded.then(|| {
            let group_card = |id: &'static str, title: &'static str| {
                div()
                    .id(id)
                    .test_support()
                    .v_flex()
                    .gap(px(8.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(
                        div()
                            .text_label()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(title),
                    )
            };

            let field_box = |label: &'static str, child: gpui_kit::AnyElement| {
                div()
                    .v_flex()
                    .gap(px(3.0))
                    .child(div().text_meta().text_color(p.muted).child(label))
                    .child(child)
            };

            // Group 1: Match
            let g_match = group_card("saved-filter-group-match", pb("groupMatch")).child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(field_box(
                        pb("matchName"),
                        div()
                            .w(px(150.0))
                            .child(Input::new(&self.inputs.match_name).id("sf-match-name"))
                            .into_any_element(),
                    ))
                    .child(field_box(
                        pb("tournament"),
                        div()
                            .w(px(140.0))
                            .child(Input::new(&self.inputs.tournament).id("sf-tournament"))
                            .into_any_element(),
                    ))
                    .child(field_box(
                        pb("round"),
                        div()
                            .w(px(90.0))
                            .child(Input::new(&self.inputs.round).id("sf-round"))
                            .into_any_element(),
                    ))
                    .child(field_box(
                        pb("minPoints"),
                        div()
                            .w(px(80.0))
                            .child(Input::new(&self.inputs.match_points_min).id("sf-pts-min"))
                            .into_any_element(),
                    ))
                    .child(field_box(
                        pb("maxPoints"),
                        div()
                            .w(px(80.0))
                            .child(Input::new(&self.inputs.match_points_max).id("sf-pts-max"))
                            .into_any_element(),
                    )),
            );

            // Group 2: Position (board/match context)
            let plan_row = filter_radios(
                "sf-plan-group",
                ALL_GAME_PLANS,
                self.draft.game_plan,
                pb("any"),
                |plan| game_plan_label(locale, plan).into(),
                cx.listener(|view, &plan, _, cx| {
                    view.draft.game_plan = plan;
                    cx.notify();
                }),
            );

            let crawford_choices = [(None, "any"), (Some(true), "yes"), (Some(false), "no")];
            let crawford_row = ChoiceGroup::new("sf-crawford-group")
                .flex_none()
                .selected_index(
                    crawford_choices
                        .iter()
                        .position(|&(value, _)| value == self.draft.crawford),
                )
                .children(crawford_choices.iter().map(|&(_, key)| pb(key)))
                .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                    view.draft.crawford = crawford_choices[index].0;
                    cx.notify();
                }));

            let g_position = group_card("saved-filter-group-position", pb("groupPosition"))
                .child(field_box(
                    I18n::t(locale, "game-plan", "title"),
                    plan_row.into_any_element(),
                ))
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(field_box(
                            pb("die1"),
                            div()
                                .w(px(64.0))
                                .child(Input::new(&self.inputs.die1).id("sf-die1"))
                                .into_any_element(),
                        ))
                        .child(field_box(
                            pb("die2"),
                            div()
                                .w(px(64.0))
                                .child(Input::new(&self.inputs.die2).id("sf-die2"))
                                .into_any_element(),
                        ))
                        .child(field_box(
                            pb("score"),
                            ChoiceGroup::new("sf-score-mode-group")
                                .flex_none()
                                .selected_index(Some(usize::from(self.score_mode_away)))
                                .child(pb("scoreModeRaw"))
                                .child(pb("scoreModeAway"))
                                .on_change(cx.listener(|view, &index: &usize, _, cx| {
                                    view.score_mode_away = index == 1;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ))
                        .when(!self.score_mode_away, |row| {
                            row.child(field_box(
                                pb("whiteScore"),
                                div()
                                    .w(px(84.0))
                                    .child(Input::new(&self.inputs.white_score).id("sf-w-score"))
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                pb("blackScore"),
                                div()
                                    .w(px(84.0))
                                    .child(Input::new(&self.inputs.black_score).id("sf-b-score"))
                                    .into_any_element(),
                            ))
                        })
                        .when(self.score_mode_away, |row| {
                            row.child(field_box(
                                pb("awayOwn"),
                                div()
                                    .w(px(76.0))
                                    .child(Input::new(&self.inputs.away).id("sf-away"))
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                pb("awayOpponent"),
                                div()
                                    .w(px(76.0))
                                    .child(Input::new(&self.inputs.opponent_away).id("sf-opp-away"))
                                    .into_any_element(),
                            ))
                        })
                        .child(field_box(pb("crawford"), crawford_row.into_any_element()))
                        .child(field_box(
                            pb("cube"),
                            div()
                                .w(px(80.0))
                                .child(Input::new(&self.inputs.cube_value).id("sf-cube"))
                                .into_any_element(),
                        ))
                        .child(field_box(
                            pb("checkerId"),
                            div()
                                .w(px(150.0))
                                .child(Input::new(&self.inputs.position_id).id("sf-pos-id"))
                                .into_any_element(),
                        )),
                );

            // Group 3: Analysis (severity/loss + local analysis readiness)
            let analysis_choices = [
                (None, "any"),
                (Some(PositionAnalysisState::Ready), "ready"),
                (Some(PositionAnalysisState::Missing), "missing"),
            ];
            let analysis_row = ChoiceGroup::new("sf-analysis-group")
                .flex_none()
                .selected_index(
                    analysis_choices
                        .iter()
                        .position(|&(state, _)| state == self.draft.analysis_state),
                )
                .children(analysis_choices.iter().map(|&(_, key)| pb(key)))
                .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                    view.draft.analysis_state = analysis_choices[index].0;
                    cx.notify();
                }));

            let g_analysis = group_card("saved-filter-group-analysis", pb("groupAnalysis")).child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(8.0))
                    .child(field_box(pb("analysis"), analysis_row.into_any_element()))
                    .child(field_box(
                        pb("minLoss"),
                        self.inputs.min_loss.clone().into_any_element(),
                    ))
                    .child(field_box(
                        pb("maxLoss"),
                        self.inputs.max_loss.clone().into_any_element(),
                    )),
            );

            // Group 4: Tags & Comments
            let g_notes = group_card("saved-filter-group-notes", pb("groupNotes")).child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(field_box(
                        pb("tag"),
                        div()
                            .w(px(150.0))
                            .child(Input::new(&self.inputs.tag).id("sf-tag"))
                            .into_any_element(),
                    ))
                    .child(field_box(
                        pb("comment"),
                        div()
                            .w(px(220.0))
                            .child(Input::new(&self.inputs.comment).id("sf-comment"))
                            .into_any_element(),
                    )),
            );

            div()
                .v_flex()
                .gap(px(8.0))
                .child(g_match)
                .child(g_position)
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w(px(280.0)).child(g_analysis))
                        .child(div().flex_1().min_w(px(280.0)).child(g_notes)),
                )
        });

        let mut container = div()
            .v_flex()
            .flex_shrink_0()
            .gap(px(6.0))
            .p(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(search_row)
            .when_some(saved_bar, |this, bar| this.child(bar))
            .child(chip_strip);

        if self.invalid_filter {
            container = container.child(
                StatusBanner::new(
                    "saved-invalid-filter-banner",
                    BannerKind::Error,
                    pb("invalidFilter"),
                )
                .palette(p),
            );
        }

        if let Some(active) = self.saved_searches.active()
            && active.database_missing
        {
            container = container.child(
                StatusBanner::new(
                    "saved-search-missing-db",
                    BannerKind::Warning,
                    pb("databaseMissing"),
                )
                .palette(p),
            );
        }

        if self.saved_searches.is_dirty(&self.draft) {
            container = container.child(
                div()
                    .text_meta()
                    .text_color(p.warning_text)
                    .child(pb("dirty")),
            );
        }

        // Explicit 409 Revision Conflict Banner with Reload trigger
        if let Some(conflict) = self.saved_searches.conflict_error.clone() {
            let ent_rel = ent.clone();
            container = container.child(
                StatusBanner::new("saved-search-conflict-banner", BannerKind::Error, conflict)
                    .palette(p)
                    .on_retry(pb("reload"), move |_, _, cx| {
                        ent_rel.update(cx, |v, cx| v.load_metadata(cx));
                    }),
            );
        } else if let Some(err) = self.saved_searches.error.clone() {
            container = container.child(
                StatusBanner::new("saved-search-error-banner", BannerKind::Error, err).palette(p),
            );
        }

        if let Some(key) = self.saved_searches.notice_key {
            let mut banner =
                StatusBanner::new("saved-search-notice-banner", BannerKind::Info, pb(key))
                    .palette(p);
            if self.saved_searches.deleted_undo.is_some() {
                let ent_u = ent.clone();
                banner = banner.on_retry(pb("undo"), move |_, _, cx| {
                    ent_u.update(cx, |v, cx| v.undo_delete_saved_search(cx));
                });
            }
            container = container.child(banner);
        }

        container.when_some(groups_panel, |this, panel| this.child(panel))
    }

    fn render_table_section(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ent = cx.entity();
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let lib = |k: &'static str| I18n::t(locale, "library", k);

        let sel_count = self.selected_ids.len();
        let off_page = sel_count.saturating_sub(
            self.items
                .iter()
                .filter(|h| self.selected_cache.contains_key(&h.position.id))
                .count(),
        );
        let sort_dir = effective_sort_direction(self.definition.sort, self.definition.direction);

        // Toolbar above table
        let loading = self.loading
            || (!self.loaded_once
                && cx
                    .try_global::<DesktopAppContext>()
                    .is_some_and(|app| app.connection.is_connecting()));
        let result_count = if loading {
            pb("loading").to_owned()
        } else {
            I18n::format(
                locale,
                "position-browser",
                "resultCount",
                &[("count", Param::from(self.total))],
            )
        };

        let toolbar = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child({
                let parent = ent.clone();
                ActionButton::new("positions-manage-tags")
                    .icon(ActionIconName::Tags)
                    .label(I18n::t(locale, "annotation", "manageTags"))
                    .palette(p)
                    .disabled(self.facade.is_none())
                    .on_click(move |_, window, cx| {
                        let Some(facade) = parent.read(cx).facade.clone() else {
                            return;
                        };
                        let parent = parent.clone();
                        crate::ui::tags::open_tag_manager(
                            facade,
                            move |cx| {
                                parent.update(cx, |view, cx| view.mark_dirty_or_refresh(cx));
                            },
                            window,
                            cx,
                        );
                    })
            })
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_label()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(result_count),
                    )
                    .when(sel_count > 0, |el| {
                        el.child(div().text_meta().text_color(p.muted).child(format!(
                            "{sel_count}/{POSITION_SELECTION_LIMIT} · {off_page} {}",
                            pb("offPage")
                        )))
                    })
                    .when(sel_count > 0, |this| {
                        let ent_add = ent.clone();
                        let ent_rm = ent.clone();
                        let ent_clr = ent.clone();
                        let sel_ids_add = self.selected_ids.clone();
                        let sel_ids_rm = self.selected_ids.clone();
                        this.child(
                            div()
                                .text_label()
                                .tabular_nums()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .child(I18n::format(
                                    locale,
                                    "position-browser",
                                    "selected",
                                    &[("count", Param::from(sel_count as i64))],
                                )),
                        )
                        .child(
                            ActionButton::new("saved-batch-add-deck")
                                .icon(ActionIconName::Deck)
                                .label(pb("addToDeck"))
                                .primary()
                                .disabled(self.removing || self.restoring)
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    ent_add.update(cx, |v, cx| {
                                        v.open_deck_transfer_dialog(
                                            sel_ids_add.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .child(
                            ActionButton::new("saved-batch-remove")
                                .icon(ActionIconName::Delete)
                                .label(if self.removing {
                                    pb("removing")
                                } else {
                                    pb("removeSaved")
                                })
                                .danger()
                                .disabled(self.removing || self.restoring)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_rm
                                        .update(cx, |v, cx| v.batch_remove(sel_ids_rm.clone(), cx));
                                }),
                        )
                        .child(
                            ActionButton::new("saved-clear-selection")
                                .icon(ActionIconName::Clear)
                                .label(pb("clearSelection"))
                                .variant(ActionButtonVariant::Ghost)
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_clr.update(cx, |v, cx| v.clear_selection(cx));
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Switch::new("saved-show-played-toggle")
                            .label(pb("showPlayed"))
                            .disabled(self.blind)
                            .checked(self.table_layout.show_played && !self.blind)
                            .on_change(
                                cx.listener(|view, &show, _, cx| view.set_show_played(show, cx)),
                            ),
                    )
                    .when(
                        !self.blind && !self.table_layout.is_sort_visible(self.definition.sort),
                        |this| {
                            let dir_label = lib(match sort_dir {
                                PositionBrowserDirection::Asc => "ascending",
                                PositionBrowserDirection::Desc => "descending",
                            });
                            this.child(div().text_meta().text_color(p.warning_text).child(
                                I18n::format(
                                    locale,
                                    "library",
                                    "sortedBy",
                                    &[
                                        (
                                            "column",
                                            Param::from(sort_field_label(
                                                locale,
                                                self.definition.sort,
                                            )),
                                        ),
                                        ("direction", Param::from(dir_label)),
                                    ],
                                ),
                            ))
                        },
                    )
                    .child({
                        let ent_cp = ent.clone();
                        crate::ui::panel_toggle(
                            "saved-column-picker-btn",
                            lib("columns"),
                            Some(ActionIconName::Settings),
                            self.column_picker_open,
                        )
                        .on_click(move |_, _, cx| {
                            ent_cp.update(cx, |v, cx| {
                                v.column_picker_open = !v.column_picker_open;
                                cx.notify();
                            });
                        })
                    })
                    .child({
                        let ent_rw = ent.clone();
                        ActionButton::new("saved-reset-widths-btn")
                            .icon(ActionIconName::Reset)
                            .tooltip(lib("resetColumnWidths"))
                            .compact()
                            .disabled(!self.table_layout.has_custom_widths())
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_rw.update(cx, |v, cx| v.reset_column_widths(cx));
                            })
                    }),
            );

        // Column picker drawer (all 12 data columns)
        let picker_drawer = self.column_picker_open.then(|| {
            let mut row = div()
                .id("saved-column-picker-panel")
                .test_support()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt);

            for &dc in SavedDataColumn::ALL {
                let checked = self.table_layout.visible_columns.contains(&dc);
                row = row.child(
                    Checkbox::new(SharedString::from(format!("saved-col-opt-{}", dc.id())))
                        .label(data_column_label(locale, dc))
                        .checked(checked)
                        .disabled(checked && self.table_layout.visible_columns.len() == 1)
                        .on_change(cx.listener(move |view, &visible, _, cx| {
                            view.toggle_column_visibility(dc, visible, cx);
                        })),
                );
            }
            row.child({
                let ent_all = ent.clone();
                ActionButton::new("saved-col-show-all")
                    .label(lib("showAllColumns"))
                    .variant(ActionButtonVariant::Ghost)
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        ent_all.update(cx, |v, cx| {
                            v.table_layout.show_all_columns();
                            v.persist_table_prefs(cx);
                            v.sync_table(cx);
                            cx.notify();
                        });
                    })
            })
            .child({
                let ent_def = ent.clone();
                ActionButton::new("saved-col-reset-defaults")
                    .label(lib("defaultColumns"))
                    .variant(ActionButtonVariant::Ghost)
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        ent_def.update(cx, |v, cx| {
                            v.table_layout.reset_visible_columns();
                            v.persist_table_prefs(cx);
                            v.sync_table(cx);
                            cx.notify();
                        });
                    })
            })
        });

        let last_page = (self.total.max(0) as usize).div_ceil(self.page_size).max(1);
        let ent_page = ent.clone();

        let mut wrapper = div()
            .v_flex()
            .gap(px(6.0))
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .h_full()
            .child(toolbar)
            .when_some(picker_drawer, |this, drawer| this.child(drawer));

        // Undo remove banner
        if !self.last_removed_ids.is_empty() {
            let count = self.last_removed_ids.len() as i64;
            let ent_undo = ent.clone();
            let ent_dis = ent.clone();
            wrapper = wrapper.child(
                StatusBanner::new(
                    "saved-undo-remove-banner",
                    BannerKind::Info,
                    I18n::format(
                        locale,
                        "position-browser",
                        "removedNotice",
                        &[("count", Param::from(count))],
                    ),
                )
                .palette(p)
                .on_retry(
                    if self.restoring {
                        pb("restoring")
                    } else {
                        pb("undo")
                    },
                    move |_, _, cx| ent_undo.update(cx, |v, cx| v.undo_last_remove(cx)),
                )
                .on_dismiss(move |_, _, cx| {
                    ent_dis.update(cx, |v, cx| {
                        v.last_removed_ids.clear();
                        cx.notify();
                    });
                }),
            );
        }

        if let Some(err) = self.remove_error.clone() {
            wrapper = wrapper.child(
                StatusBanner::new("saved-remove-error-banner", BannerKind::Error, err).palette(p),
            );
        }

        if let Some((result, names)) = &self.transfer_outcome {
            let mut outcome_box = div()
                .id("saved-transfer-outcomes")
                .test_support()
                .v_flex()
                .gap(px(4.0))
                .p(px(10.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_panel().text_color(p.text).child(pb("outcome")))
                        .child({
                            let ent_cls = ent.clone();
                            ActionButton::new("saved-outcome-dismiss")
                                .icon(ActionIconName::Close)
                                .dense_nav()
                                .ghost()
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_cls.update(cx, |v, cx| {
                                        v.transfer_outcome = None;
                                        cx.notify();
                                    });
                                })
                        }),
                );

            for (idx, item) in result.items.iter().enumerate() {
                let status_key = match item.status {
                    PositionAddStatus::Added => "added",
                    PositionAddStatus::Updated => "updated",
                    PositionAddStatus::Duplicate => "duplicate",
                    PositionAddStatus::AnalysisRequired => "analysis_required",
                    PositionAddStatus::NotFound => "not_found",
                };
                let label = names
                    .get(&item.position_id)
                    .cloned()
                    .unwrap_or_else(|| item.position_id.to_string());
                let pid = item.position_id;
                let ent_op = ent.clone();
                outcome_box = outcome_box.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .text_table()
                        .child(div().flex_1().truncate().text_color(p.text).child(label))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.muted)
                                .child(pb(status_key)),
                        )
                        .when(item.status == PositionAddStatus::AnalysisRequired, |this| {
                            this.child(
                                ActionButton::new(SharedString::from(format!(
                                    "saved-outcome-open-{idx}"
                                )))
                                .icon(ActionIconName::Analysis)
                                .label(pb("openAnalysis"))
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_op.update(cx, |v, cx| v.open_position_by_id(pid, cx));
                                }),
                            )
                        }),
                );
            }
            wrapper = wrapper.child(outcome_box);
        }

        if let Some(err) = self.load_error.clone() {
            let ent_retry = ent.clone();
            let cur_page = self.page;
            wrapper = wrapper.child(
                StatusBanner::new("saved-load-error", BannerKind::Error, err)
                    .palette(p)
                    .on_retry(pb("retrySimilar"), move |_, _, cx| {
                        ent_retry.update(cx, |v, cx| v.load_page(cur_page, cx));
                    }),
            );
        }

        if self.items.is_empty() {
            if loading || self.load_error.is_some() {
                return wrapper;
            }
            let has_filters = !SavedFilterDraft::from_definition(&self.definition)
                .build_chips(locale, &self.databases)
                .is_empty();
            wrapper = wrapper.child(
                EmptyState::new(
                    "saved-positions-empty",
                    pb("title"),
                    if has_filters {
                        pb("noFilterResults")
                    } else {
                        pb("empty")
                    },
                )
                .icon(ActionIconName::Bookmark)
                .palette(p),
            );
        } else {
            wrapper = wrapper
                .child(
                    div()
                        .id("saved-positions-table-focus")
                        .test_support()
                        .role(gpui_kit::accesskit::Role::Grid)
                        .aria_label(pb("title"))
                        .v_flex()
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .min_h(px(0.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
                        .track_focus(&self.table_focus.clone().tab_stop(true))
                        .tab_index(0)
                        .focus_visible(move |s| s.border_2().border_color(p.accent))
                        .on_key_down(cx.listener(Self::handle_table_key_down))
                        .child(self.table_host.clone()),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .flex_wrap()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_meta()
                                .text_color(p.muted)
                                .child(pb("selectionLimit")),
                        )
                        .child(rows_per_page(
                            "saved-positions-page-size",
                            self.page_size,
                            p,
                            cx,
                            cx.listener(|view, &size, _, cx| {
                                view.page_size = size;
                                save_page_size("saved-positions", size, cx);
                                view.table_state
                                    .update(cx, |table, cx| table.scroll_to_row(0, cx));
                                view.load_page(1, cx);
                                cx.notify();
                            }),
                        ))
                        .when(last_page > 1, |footer| {
                            footer.child(
                                NumberedSearchPagination::new(
                                    "saved-positions-pagination",
                                    self.page.max(1) as usize,
                                    last_page,
                                )
                                .disabled(self.loading)
                                .palette(p)
                                .on_select(move |target, _, cx| {
                                    ent_page.update(cx, |v, cx| v.load_page(target as i64, cx));
                                }),
                            )
                        }),
                );
        }

        wrapper
    }

    fn render_preview_pane(
        &self,
        window: &Window,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
        let ent = cx.entity();

        let preview_w = super::pane_width(self.splitter.width, window);
        let Some(hit) = self.active_preview() else {
            return div()
                .id("saved-preview-empty")
                .w(preview_w)
                .flex_shrink_0()
                .h_full()
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(
                    div()
                        .text_body()
                        .text_color(p.muted)
                        .child(pb("previewHint")),
                )
                .into_any_element();
        };

        let hit_match_id = hit.position.match_uuid;
        let hit_game_no = hit.position.game_no;
        let hit_id = hit.position.id;
        let hit_pos = hit.position.clone();
        let hit_match_name = hit.display_name.clone();
        let ent_open = ent.clone();
        let ent_sim = ent.clone();
        let ent_deck = ent.clone();
        let ent_rm = ent.clone();
        let ent_det = ent.clone();
        let ent_edit = ent.clone();

        let pane = div()
            .id("saved-positions-preview-pane")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .w(preview_w)
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_panel()
                                    .text_color(p.text)
                                    .truncate()
                                    .child(hit.display_name.clone()),
                            )
                            .child(div().text_meta().text_color(p.muted).child(format!(
                                "{} · {} · {}",
                                if hit.match_info.manual_position {
                                    I18n::t(locale, "position-editor", "title")
                                } else {
                                    &hit.database_name
                                },
                                I18n::format(
                                    locale,
                                    "position-browser",
                                    "game",
                                    &[("number", Param::from(i64::from(hit.position.game_no)))],
                                ),
                                I18n::format(
                                    locale,
                                    "position-browser",
                                    "ply",
                                    &[("number", Param::from(i64::from(hit.position.ply)))],
                                ),
                            ))),
                    )
                    .when(
                        !hit.source_available && !hit.match_info.manual_position,
                        |this| {
                            this.child(
                                div()
                                    .id("saved-retained-badge")
                                    .test_support()
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(p.warning_bg)
                                    .text_meta()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.warning_text)
                                    .child(pb("retained")),
                            )
                        },
                    ),
            )
            // Board preview
            .child(
                div()
                    .w_full()
                    .h(super::board_height(f32::from(preview_w), window))
                    .flex_shrink_0()
                    .child(self.preview_board.clone()),
            )
            // Primary actions (compact single-row bar matching Decision Search & Similar)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        ActionButton::new("saved-preview-open-analysis")
                            .icon(ActionIconName::Analysis)
                            .label(pb("openAnalysis"))
                            .primary()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_open.update(cx, |v, cx| {
                                    v.emit_open_position(hit_match_id, hit_game_no, hit_id, cx);
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("saved-preview-edit-position")
                            .icon(ActionIconName::Edit)
                            .tooltip(I18n::t(locale, "position-editor", "edit"))
                            .compact()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_edit.update(cx, |v, cx| {
                                    v.open_position_editor(Some(hit_id), window, cx)
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("saved-preview-find-similar")
                            .icon(ActionIconName::Similar)
                            .tooltip(pb("findSimilar"))
                            .compact()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                let pos = hit_pos.clone();
                                let name = hit_match_name.clone();
                                ent_sim.update(cx, |_, cx| {
                                    cx.emit(SavedPositionsEvent::FindSimilar {
                                        position: pos,
                                        match_name: name,
                                    });
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("saved-preview-add-deck")
                            .icon(ActionIconName::Deck)
                            .tooltip(pb("addToDeck"))
                            .compact()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_deck.update(cx, |v, cx| {
                                    v.open_deck_transfer_dialog(vec![hit_id], window, cx);
                                });
                            }),
                    )
                    .child(
                        ActionButton::new("saved-preview-remove")
                            .icon(ActionIconName::Unbookmark)
                            .tooltip(pb("removeSaved"))
                            .danger()
                            .compact()
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_rm.update(cx, |v, cx| v.batch_remove(vec![hit_id], cx));
                            }),
                    ),
            );

        if self.blind && !self.revealed {
            let owner = cx.entity();
            return pane
                .child(
                    ActionButton::new("saved-reveal")
                        .label(pb("revealOne"))
                        .palette(p)
                        .on_click(move |_, _, cx| {
                            owner.update(cx, |v, cx| {
                                v.revealed = true;
                                v.update_board(cx);
                                cx.notify();
                            })
                        }),
                )
                .into_any_element();
        }
        let header = pane;
        let mut pane = div()
            .id("saved-preview-details")
            .v_flex()
            .flex_1()
            .min_h(px(88.))
            .gap(px(6.))
            .overflow_y_scroll();
        // Played move (when enabled) + Native equity loss
        let mut stats = div().v_flex().gap(px(4.0));
        if (self.table_layout.show_played || self.revealed)
            && !hit.position.notation.trim().is_empty()
        {
            stats = stats.child(div().text_body().text_color(p.text).child(format!(
                "{}: {}",
                pb("playedMove"),
                localize_decision(locale, &hit.position.notation)
            )));
        }
        if let Some(ne) = &hit.native_error {
            let sev = SeverityStyle::resolve(ne.severity, &p);
            let engine = crate::review::clean_engine_label(&ne.engine);
            let prov = match ne.plies {
                Some(pl) => format!(
                    "{engine} · {}",
                    I18n::format(
                        locale,
                        "position-browser",
                        "depth",
                        &[("plies", Param::from(i64::from(pl)))],
                    )
                ),
                None => ne
                    .depth
                    .as_ref()
                    .map_or_else(|| engine.clone(), |depth| format!("{engine} · {depth}")),
            };
            stats = stats.child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(pb("nativeError")),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(sev.bg)
                            .text_label()
                            .tabular_nums()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(sev.fg)
                            .child(format!(
                                "{} · {}",
                                format_decimal(locale, ne.equity_loss, 3, 3),
                                sev.label(locale)
                            )),
                    )
                    .child(div().text_meta().text_color(p.muted).child(format!(
                        "{} · {prov}",
                        if ne.imported_analysis_id.is_some() {
                            pb("sourceImported")
                        } else {
                            pb("sourceLocal")
                        }
                    ))),
            );
        } else {
            stats = stats.child(div().text_meta().text_color(p.muted).child(pb("needed")));
        }
        pane = pane.child(stats);

        // Decks membership
        let decks_line = if hit.decks.is_empty() {
            pb("noDecks").to_string()
        } else {
            hit.decks
                .iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        pane = pane.child(
            div()
                .text_meta()
                .text_color(p.muted)
                .child(format!("{}: {decks_line}", pb("decks"))),
        );

        // Tags & notes
        {
            let mut notes_box = div()
                .v_flex()
                .gap(px(4.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div().h_flex().child(
                        ActionButton::new("saved-preview-edit-tags")
                            .icon(ActionIconName::Tags)
                            .label(I18n::t(locale, "annotation", "editPositionTags"))
                            .palette(p)
                            .disabled(self.facade.is_none())
                            .on_click(move |_, window, cx| {
                                let Some(facade) = ent.read(cx).facade.clone() else {
                                    return;
                                };
                                let parent = ent.clone();
                                crate::ui::tags::open_record_tags(
                                    AnnotationKind::Position,
                                    hit_id,
                                    I18n::t(current_locale(cx), "annotation", "editPositionTags"),
                                    facade,
                                    move |cx| {
                                        parent.update(cx, |view, cx| view.load_page(view.page, cx))
                                    },
                                    window,
                                    cx,
                                );
                            }),
                    ),
                );
            if !hit.tags.is_empty() {
                let mut tag_row = div().h_flex().flex_wrap().gap(px(4.0));
                for tag in &hit.tags {
                    tag_row = tag_row.child(crate::ui::tags::tag_badge(
                        tag,
                        crate::ui::tags::tag_color(&self.tag_styles, tag),
                        p,
                    ));
                }
                notes_box = notes_box.child(tag_row);
            }
            for note in hit
                .notes
                .iter()
                .filter(|n| !n.comment_excerpt.trim().is_empty())
            {
                let scope_label = localized_note_scope(locale, &note.scope);
                notes_box = notes_box.child(
                    div()
                        .text_meta()
                        .text_color(p.text)
                        .child(format!("{scope_label}: {}", note.comment_excerpt)),
                );
            }
            pane = pane.child(notes_box);
        }

        // Collapsible source & position metadata
        pane = pane
            .child(
                crate::ui::disclosure_toggle(
                    "saved-preview-details-toggle",
                    pb("previewDetails"),
                    self.preview_details_expanded,
                )
                .on_click(move |&next, _, cx| {
                    ent_det.update(cx, |v, cx| {
                        v.preview_details_expanded = next;
                        cx.notify();
                    });
                }),
            )
            .when(self.preview_details_expanded, |this| {
                this.child(
                    div()
                        .v_flex()
                        .gap(px(3.0))
                        .p(px(8.0))
                        .rounded(px(6.0))
                        .bg(p.surface_alt)
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(format!(
                            "{}: #{} · {}: {}",
                            pb("matchId"),
                            hit.match_no,
                            pb("checkerId"),
                            hit.position.position_id
                        ))
                        .when_some(hit.tournament.clone(), |el, t| {
                            el.child(format!("{}: {t}", pb("tournament")))
                        })
                        .when_some(hit.round.clone(), |el, r| {
                            el.child(format!("{}: {r}", pb("round")))
                        }),
                )
            });

        header.child(pane).into_any_element()
    }
}

impl Render for SavedPositionsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);

        div()
            .id("saved-positions-workspace")
            .test_support()
            .v_flex()
            .gap(px(8.0))
            .size_full()
            .min_h(px(0.0))
            .on_mouse_move(cx.listener(|v, ev: &MouseMoveEvent, _, cx| {
                if v.splitter.on_mouse_move(ev, cx) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _: &MouseUpEvent, _, cx| {
                    if v.splitter.on_mouse_up(cx) {
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .id("saved-positions-filters-scroll")
                    .test_support()
                    .flex_shrink_0()
                    .max_h(window.viewport_size().height * 0.5)
                    .overflow_y_scroll()
                    .child(self.render_filter_controls(p, locale, window, cx)),
            )
            .child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap(px(4.0))
                    .w_full()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(self.render_table_section(p, locale, cx))
                    .child(self.splitter.render_handle(
                        "saved-preview-splitter",
                        p,
                        locale,
                        |v| &mut v.splitter,
                        cx,
                    ))
                    .child(self.render_preview_pane(window, p, locale, cx)),
            )
    }
}

fn localized_note_scope(locale: Locale, scope: &str) -> &str {
    match scope.trim().to_ascii_lowercase().as_str() {
        "position" => I18n::t(locale, "position-browser", "noteScopePosition"),
        "game" => I18n::t(locale, "position-browser", "noteScopeGame"),
        "match" => I18n::t(locale, "position-browser", "noteScopeMatch"),
        _ => scope,
    }
}

fn data_column_label(locale: Locale, col: SavedDataColumn) -> String {
    let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
    let lib = |k: &'static str| I18n::t(locale, "library", k);
    match col {
        SavedDataColumn::Origin => lib("match").to_string(),
        SavedDataColumn::Database => pb("database").to_string(),
        SavedDataColumn::Game => pb("gameNumber").to_string(),
        SavedDataColumn::Ply => pb("moveNumber").to_string(),
        SavedDataColumn::Player => pb("player").to_string(),
        SavedDataColumn::Opponent => pb("opponent").to_string(),
        SavedDataColumn::Dice => pb("dice").to_string(),
        SavedDataColumn::Score => pb("score").to_string(),
        SavedDataColumn::Cube => pb("cubeShort").to_string(),
        SavedDataColumn::Loss => pb("nativeError").to_string(),
        SavedDataColumn::Decks => pb("decks").to_string(),
        SavedDataColumn::Notes => format!("{} / {}", lib("tags"), lib("comment")),
    }
}

pub(super) fn sort_field_label(locale: Locale, sort: PositionBrowserSort) -> &'static str {
    let pb = |k: &'static str| I18n::t(locale, "position-browser", k);
    let lib = |k: &'static str| I18n::t(locale, "library", k);
    match sort {
        PositionBrowserSort::MatchId => "ID",
        PositionBrowserSort::Match => lib("match"),
        PositionBrowserSort::Database => pb("database"),
        PositionBrowserSort::Game => pb("gameNumber"),
        PositionBrowserSort::Ply => pb("moveNumber"),
        PositionBrowserSort::Player => pb("player"),
        PositionBrowserSort::Opponent => pb("opponent"),
        PositionBrowserSort::Dice => pb("dice"),
        PositionBrowserSort::Score => pb("score"),
        PositionBrowserSort::Cube => pb("cubeShort"),
        PositionBrowserSort::PlayedMove => pb("playedMove"),
        PositionBrowserSort::Loss => pb("nativeError"),
        PositionBrowserSort::Decks => pb("decks"),
        PositionBrowserSort::Tags => lib("tags"),
        PositionBrowserSort::Comment => lib("comment"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::scope_picker::test_database;
    use gpui_kit::{Role, TestAppContext, WindowOptions, test::TestWindowExt};

    #[gpui_kit::test]
    async fn interrupted_tasks_release_the_saved_positions_controls(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            let facade = crate::app_context::connect_interrupted_test_backend(cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let mut view = SavedPositionsView::new(None, window, cx);
                    view.facade = Some(facade);
                    view
                })
            })
            .unwrap()
        });
        let message = I18n::t(Locale::En, "app", "error.taskInterrupted");
        let id = Uuid::new_v4();
        let saved = SavedPositionFilter {
            id,
            name: "Blunders".into(),
            definition: PositionFilterDefinition::default(),
            version: 1,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            database_missing: false,
        };

        view.update(cx, |view, cx| {
            view.batch_remove(vec![id], cx);
            assert!(view.removing);
            view.saved_searches.items = vec![saved];
            view.saved_searches.active_id = Some(id);
            view.delete_active_saved_search(cx);
            assert!(view.saved_searches.busy);
        });
        cx.run_until_parked();
        view.update(cx, |view, cx| {
            assert!(!view.removing && !view.saved_searches.busy);
            assert!(view.remove_error.as_ref().unwrap().ends_with(message));
            assert_eq!(view.saved_searches.error.as_deref(), Some(message));
            assert_eq!(view.saved_searches.items.len(), 1, "nothing was deleted");

            view.last_removed_ids = vec![id];
            view.undo_last_remove(cx);
            assert!(view.restoring);
            view.saved_searches.deleted_undo = view.saved_searches.active().map(clone_saved_filter);
            view.saved_searches.conflict_error = Some("stale".into());
            view.undo_delete_saved_search(cx);
            assert!(view.saved_searches.busy);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert!(!view.restoring && !view.saved_searches.busy);
            assert!(view.remove_error.as_ref().unwrap().ends_with(message));
            assert_eq!(view.saved_searches.error.as_deref(), Some(message));
            assert!(view.saved_searches.conflict_error.is_none());
        });
    }

    #[gpui_kit::test]
    async fn position_editor_saves_a_clicked_board_and_drags_a_checker_in_a_variant(
        cx: &mut TestAppContext,
    ) {
        use crate::tokio_bridge::TokioBridge;
        use gpui_kit::{
            BorrowAppContext, Bounds, WindowBounds, base::Root, component::WindowExt, point, size,
        };
        use neondojo::runtime::{CoreConfig, CoreRuntime};
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };

        let directory = tempfile::tempdir().unwrap();
        let handle = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            cx.background_executor().allow_parking();
            TokioBridge::handle(cx)
        });
        let config = CoreConfig::on_library(directory.path().join("editor.sqlite3"));
        let runtime = Arc::new(handle.block_on(CoreRuntime::start(config)).unwrap());
        let facade = runtime.facade();
        let view = std::cell::OnceCell::new();
        let window = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|context, _| {
                context.set_connected(runtime, facade.clone());
            });
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.0), px(0.0)),
                        size(px(1440.0), px(900.0)),
                    ))),
                    ..WindowOptions::default()
                },
                cx,
                |window, cx| {
                    let ws = cx.new(|cx| {
                        crate::workspaces::positions::PositionsWorkspace::new_with_persist_path(
                            None, window, cx,
                        )
                    });
                    let saved = ws.read(cx).saved_view().clone();
                    view.set(saved).ok().unwrap();
                    cx.new(|cx| Root::new(ws, window, cx))
                },
            )
            .unwrap()
            .0
        });
        let view = view.into_inner().unwrap();
        let board_id = "position-editor-board-target";
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("saved-new-position", cx);
            window.render_frame(cx);
            let bounds = window.find(board_id).bounds();
            let at = |height| point(bounds.size.width * 0.35, bounds.size.height * height);
            window.click_at(board_id, at(0.70), cx);
            window.within("position-editor-tool").click(1usize, cx);
            window.click_at(board_id, at(0.30), cx);
            window.click("position-editor-dice", cx);
            window.input("3 1", cx);
            window.click("position-editor-save", cx);
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(8);
        // The SQLite commit can precede the editor's close callback. Wait for
        // the refreshed preview so the next click reaches the saved row.
        let original_position = loop {
            cx.run_until_parked();
            let editing = cx
                .update_window(window, |_, window, cx| window.has_active_dialog(cx))
                .unwrap();
            if !editing
                && let Some(position) = cx.update(|cx| {
                    view.read(cx)
                        .active_preview()
                        .map(|hit| hit.position.clone())
                })
            {
                break position;
            }
            assert!(
                Instant::now() < deadline,
                "the saved position did not reach the preview"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(original_position.dice, [3, 1]);
        assert_eq!(
            original_position
                .board
                .iter()
                .filter(|&&c| c > 0)
                .copied()
                .sum::<i32>(),
            1
        );
        assert_eq!(
            original_position
                .board
                .iter()
                .filter(|&&c| c < 0)
                .copied()
                .sum::<i32>(),
            -1
        );

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("saved-preview-edit-position", cx);
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            cx.run_until_parked();
            let ready = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(board_id).is_some()
                })
                .unwrap();
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the editor did not load the saved position"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update_window(window, |_, window, cx| {
            assert_eq!(window.find("position-editor-dice").value(), Some("3 1"));
            let bounds = window.find(board_id).bounds();
            let at = |x| bounds.origin + point(bounds.size.width * x, bounds.size.height * 0.70);
            window.drag(at(0.35), at(0.20), cx);
            window.click("position-editor-save", cx);
        })
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            cx.run_until_parked();
            if cx.update(|cx| view.read(cx).items.len() == 2) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the editor did not refresh the variant"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let saved = handle
            .block_on(facade.search_saved_positions(Default::default(), None, None, None))
            .unwrap()
            .items;
        assert_eq!(saved.len(), 2);
        let variant = saved
            .iter()
            .find(|hit| hit.position.id != original_position.id)
            .unwrap();
        let source = original_position
            .board
            .iter()
            .position(|&count| count > 0)
            .unwrap();
        assert_eq!(variant.position.board[source], 0);
        assert_eq!(
            variant
                .position
                .board
                .iter()
                .filter(|&&c| c > 0)
                .sum::<i32>(),
            1
        );
        assert!(
            saved
                .iter()
                .any(|hit| hit.position.id == original_position.id
                    && hit.position.board == original_position.board)
        );
    }

    #[gpui_kit::test]
    async fn database_filter_edits_the_draft_until_search(cx: &mut TestAppContext) {
        let picker = "saved-database-filter";
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| SavedPositionsView::new(None, window, cx))
            })
            .unwrap()
        });
        let league = cx
            .update_window(window, |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.databases = ["League", "Training", "Club", "Finals"]
                        .map(test_database)
                        .into();
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(
                    window
                        .within(picker)
                        .find_all_by_role(Role::RadioButton)
                        .len(),
                    5
                );
                window.within(picker).click(1usize, cx);
                let league = view.read(cx).databases[0].id;
                assert_eq!(view.read(cx).draft.database_id, Some(league));
                assert_eq!(view.read(cx).definition.database_id, None);
                window.click("saved-filter-search-btn", cx);
                assert_eq!(view.read(cx).definition.database_id, Some(league));
                view.update(cx, |view, cx| {
                    view.databases.push(test_database("Archive"));
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(window.find(picker).value(), Some("League"));
                // A saved search may reference a database removed from the library.
                view.update(cx, |view, cx| {
                    view.databases[0] = test_database("Replacement");
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(view.read(cx).draft.database_id, Some(league));
                window.click(picker, cx);
                window.input("arch", cx);
                league
            })
            .unwrap();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let archive = view.read(cx).databases[4].id;
            assert_eq!(window.find(picker).value(), Some("Archive"));
            assert_eq!(view.read(cx).draft.database_id, Some(archive));
            assert_eq!(view.read(cx).definition.database_id, Some(league));
            window.click("saved-filter-search-btn", cx);
            assert_eq!(view.read(cx).definition.database_id, Some(archive));
        })
        .unwrap();
    }
}
