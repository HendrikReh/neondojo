//! All Analyzed Decisions sub-view.
//!
//! Features:
//! - Auto-searches once on first visit for `My player profile` (via `list_recurring_mistakes`
//!   and `search_decisions`)
//! - Filter bar with `DecimalInput` min/max equity loss defaulting to profile Error threshold
//! - Resizable 9-column dense results table with Loss asc/desc sort & server pagination
//! - Right-hand preview pane reusing `BoardView`, `format_cube_context_line`,
//!   `MoveExplanationView`, `SeverityStyle`, and bookmark toggle for checker hits
//! - Emits `WorkspaceEvent::OpenMatchInAnalysis` for BOTH checker (`position_id`) and
//!   cube (`decision_no`) decisions
//! - Single or page-batch (up to 200) Add-to-Deck dialog (`add_decisions_to_deck`)
//! - Launch Practice modal for up to 20 practicable errors on the current page

use super::columns::{DecisionTableColumn, DecisionTableLayout, POSITION_SELECTION_LIMIT};
use super::decision_dialogs::{DecisionDeckDialogView, DecisionPracticeDialogView};
use super::decision_grid::{DecisionGrid, DecisionSearchTableHost};
use super::practice_board::position_to_board_position;
use super::{
    ALL_GAME_PLANS, ALL_MISTAKE_KINDS, game_plan_label, mistake_kind_label, spawn_facade_read,
    spawn_facade_write,
};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::events::{DecisionSearchPreset, WorkspaceEvent, open_player_by_name};
use crate::i18n::{current_locale, format_domain_error};
use crate::review::cube_details::format_cube_context_line;
use crate::review::move_explanation::{MoveExplanationView, explain_checker_plays};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::decimal_input::{DecimalInput, DecimalInputConfig};
use crate::ui::filter_radios;
use crate::ui::icons::ActionIconName;
use crate::ui::modal::{ModalBusyLock, open_library_dialog};
use crate::ui::pagination::{
    NumberedSearchPagination, rows_per_page, save_page_size, saved_page_size,
};
use crate::workspaces::scope_picker::{PlayerPicker, database_scope_picker};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::input::{Input, InputEvent, InputState},
    component::{Disableable, checkbox::Checkbox, radio::RadioGroup},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::configuration::ErrorThresholds;
use neondojo::databases::Database;
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::model::Position;
use neondojo::recurring_mistakes::{
    CubeOwnerFilter, DecisionKind, DecisionSearchPage, DecisionSearchQuery, LossDirection,
    MistakeKind, MistakeReference, MistakesQuery,
};
use neondojo_board::BoardView;
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_int, localize_decision};
use serde::Deserialize;
use std::rc::Rc;
use uuid::Uuid;

pub const MAX_PRACTICE_ERRORS: usize = 20;

/// Typed deserialization of `DecisionSearchPage::items` entries (`DecisionHit` with
/// flattened `MistakePracticeQuestion`).
#[derive(Debug, Clone, Deserialize)]
pub struct DecisionHitRow {
    pub reference: MistakeReference,
    /// `"checker"`, `"cube_offer"`, or `"cube_response"`.
    pub kind: String,
    pub position: Position,
    pub players: [String; 2],
    pub engine: String,
    pub plies: Option<i32>,
    #[serde(default)]
    pub depth: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    pub game_plan: GamePlan,
    pub mistake_kind: Option<MistakeKind>,
    pub played: String,
    pub best: String,
    pub equity_loss: f64,
    pub match_length: i32,
    pub away: Option<[i32; 2]>,
    pub crawford: bool,
    pub cube_value: i32,
    pub cube_owner: Option<i32>,
    pub practicable: bool,
}

impl DecisionHitRow {
    /// True when this decision has a stored checker `position.id` (non-nil UUID).
    pub fn has_position(&self) -> bool {
        self.position.id != Uuid::nil()
    }

    /// True when this decision can be opened in Analysis (either checker or cube).
    pub fn is_openable(&self) -> bool {
        self.has_position() || self.position.match_uuid != Uuid::nil()
    }

    /// Builds the exact [`WorkspaceEvent::OpenMatchInAnalysis`] for either a checker
    /// decision (`position_id: Some(...)`) or a cube decision (`decision_no: Some(...)`).
    pub fn to_open_analysis_event(&self) -> Option<WorkspaceEvent> {
        if !self.is_openable() {
            return None;
        }
        if self.kind == "checker" && self.has_position() {
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                match_id: self.position.match_uuid,
                game_no: Some(self.reference.game_no),
                position_id: Some(self.position.id),
                decision_no: None,
            })
        } else {
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                match_id: self.position.match_uuid,
                game_no: Some(self.reference.game_no),
                position_id: None,
                decision_no: Some(self.reference.decision_no),
            })
        }
    }

    /// Stable reference key uniquely identifying a hit within a result page.
    pub fn ref_key(&self) -> String {
        let src = self
            .reference
            .job_id
            .map(|id| format!("j:{id}"))
            .or_else(|| {
                self.reference
                    .imported_analysis_id
                    .map(|id| format!("i:{id}"))
            })
            .unwrap_or_else(|| "none".into());
        format!(
            "{}:{}:{}",
            src, self.reference.game_no, self.reference.decision_no
        )
    }
}

/// Filter draft for All Analyzed Decisions.
#[derive(Debug, Clone, Default)]
pub struct DecisionFilterDraft {
    pub player: String,
    pub database_id: Option<Uuid>,
    pub kind: Option<DecisionKind>,
    pub mistake_kind: Option<MistakeKind>,
    pub game_plan: Option<GamePlan>,
    /// `None` inherits the profile's Error threshold (`error_thresholds.error`).
    pub min_loss: Option<String>,
    pub max_loss: String,
    pub away: String,
    pub opponent_away: String,
    pub cube_value: Option<i32>,
    pub cube_owner: Option<CubeOwnerFilter>,
}

impl DecisionFilterDraft {
    pub fn to_query(
        &self,
        profile_error_loss: f64,
        direction: LossDirection,
        page: usize,
        page_size: usize,
    ) -> Option<DecisionSearchQuery> {
        if self.player.trim().is_empty() {
            return None;
        }
        let parse_opt_f64 = |raw: &str| -> Result<Option<f64>, ()> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let v = neondojo_i18n::canonical_decimal(trimmed)
                .parse::<f64>()
                .map_err(|_| ())?;
            if !v.is_finite() || !(0.0..=1000.0).contains(&v) {
                return Err(());
            }
            Ok(Some(v))
        };
        let parse_opt_away = |raw: &str| -> Result<Option<i32>, ()> {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let v = trimmed.parse::<i32>().map_err(|_| ())?;
            if !(1..=64).contains(&v) {
                return Err(());
            }
            Ok(Some(v))
        };

        let min_loss = match &self.min_loss {
            None => Some(profile_error_loss),
            Some(s) => parse_opt_f64(s).ok()?,
        };
        let max_loss = parse_opt_f64(&self.max_loss).ok()?;
        if let (Some(lo), Some(hi)) = (min_loss, max_loss)
            && hi < lo
        {
            return None;
        }
        let away = parse_opt_away(&self.away).ok()?;
        let opponent_away = parse_opt_away(&self.opponent_away).ok()?;

        Some(DecisionSearchQuery {
            player: self.player.trim().to_string(),
            database_id: self.database_id,
            kind: self.kind,
            mistake_kind: self.mistake_kind,
            game_plan: self.game_plan,
            min_loss,
            max_loss,
            away,
            opponent_away,
            cube_value: self.cube_value,
            cube_owner: self.cube_owner,
            direction: Some(direction),
            page: Some(page.max(1)),
            limit: Some(page_size),
            theme: None,
            score_situation: None,
        })
    }
}

/// Complete GPUI All Analyzed Decisions sub-view.
pub struct DecisionSearchView {
    facade: Option<BackendFacade>,
    visible: bool,
    initialized: bool,
    player_manually_chosen: bool,
    auto_search_done: bool,

    // Reference data
    databases: Vec<Database>,
    player_picker: PlayerPicker,
    error_thresholds: ErrorThresholds,
    metadata_task: Option<gpui_kit::Task<()>>,
    search_task: Option<gpui_kit::Task<()>>,
    search_generation: u64,

    // Filters
    draft: DecisionFilterDraft,
    min_loss_input: Entity<DecimalInput>,
    max_loss_input: Entity<DecimalInput>,
    away_input: Entity<InputState>,
    opponent_away_input: Entity<InputState>,
    more_filters_open: bool,

    // Applied query & results
    applied_query: Option<DecisionFilterDraft>,
    pub(super) direction: LossDirection,
    pub(super) sort_column: DecisionTableColumn,
    page: usize,
    page_size: usize,
    total: usize,
    items: Vec<DecisionHitRow>,
    loading: bool,
    error: Option<SharedString>,
    selected_key: Option<String>,
    preview_board: Entity<BoardView>,
    preview_bookmarked: Option<bool>,
    bookmark_busy: bool,
    bookmark_read: Option<gpui_kit::Task<()>>,

    // Table layout & DataTable host
    pub(super) table_layout: DecisionTableLayout,
    pub(super) table_state: Entity<gpui_kit::component::table::TableState<DecisionGrid>>,
    pub(super) table_host: Entity<DecisionSearchTableHost>,
    column_picker_open: bool,

    // Last add-to-deck outcome banner
    pub(super) deck_outcome_banner: Option<SharedString>,

    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for DecisionSearchView {}

impl DecisionSearchView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = current_locale(cx);
        let sep = locale.decimal_separator();
        let app_ctx = cx.try_global::<DesktopAppContext>().cloned();
        let facade = app_ctx.as_ref().and_then(|c| c.facade());
        let thresholds = ErrorThresholds::default();

        let preview_board = cx.new(|cx| themed_board("decision-search-preview-board", cx));

        let weak = cx.weak_entity();
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);

        let min_loss_input = cx.new(|cx| {
            let w = weak.clone();
            DecimalInput::new(
                DecimalInputConfig::new("decision-min-loss", 0.005)
                    .min(0.0)
                    .max(1000.0)
                    .separator(sep)
                    .placeholder(ds("minLoss"))
                    .width(96.0),
                thresholds.error.to_string(),
                Some(Rc::new(move |val, _, cx| {
                    let s = val.to_string();
                    let _ = w.update(cx, |this, cx| {
                        this.draft.min_loss = Some(s);
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });

        let max_loss_input = cx.new(|cx| {
            let w = weak.clone();
            DecimalInput::new(
                DecimalInputConfig::new("decision-max-loss", 0.005)
                    .min(0.0)
                    .max(1000.0)
                    .separator(sep)
                    .placeholder(ds("maxLoss"))
                    .width(96.0),
                "",
                Some(Rc::new(move |val, _, cx| {
                    let s = val.to_string();
                    let _ = w.update(cx, |this, cx| {
                        this.draft.max_loss = s;
                        cx.notify();
                    });
                })),
                window,
                cx,
            )
        });

        let away_input = cx.new(|cx| InputState::new(window, cx).placeholder("1–64"));
        let opponent_away_input = cx.new(|cx| InputState::new(window, cx).placeholder("1–64"));

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &away_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.away = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &opponent_away_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.draft.opponent_away = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        ));

        let table_state = cx.new(|cx| {
            gpui_kit::component::table::TableState::new(
                DecisionGrid::new(weak.clone(), locale),
                window,
                cx,
            )
            .col_resizable(true)
            .col_movable(false)
            .sortable(false)
        });
        let table_host = cx.new(|cx| DecisionSearchTableHost::new(table_state.clone(), cx));
        subscriptions.push(cx.subscribe(&table_state, Self::on_table_event));
        subscriptions.push(cx.observe_global::<crate::i18n::LocaleGlobal>(|this, cx| {
            this.sync_table(cx);
        }));

        let saved = cx
            .try_global::<crate::local_state::LocalUiState>()
            .and_then(|state| state.tables.get("decision-search"));
        let mut table_layout = DecisionTableLayout::default();
        if let Some(saved) = saved {
            table_layout.column_widths.clone_from(&saved.widths);
        }
        let sort = saved.and_then(|prefs| prefs.sort.as_ref());
        let sort_column = sort
            .and_then(|sort| DecisionTableColumn::from_id(&sort.column))
            .unwrap_or(DecisionTableColumn::Loss);
        let direction = if sort.is_some_and(|sort| !sort.descending) {
            LossDirection::Asc
        } else {
            LossDirection::Desc
        };

        let view = Self {
            facade,
            visible: false,
            initialized: false,
            player_manually_chosen: false,
            auto_search_done: false,
            databases: Vec::new(),
            player_picker: PlayerPicker::new(window, cx, |v, player, cx| {
                v.player_manually_chosen = true;
                v.draft.player = player;
                cx.notify();
            }),
            error_thresholds: thresholds,
            metadata_task: None,
            search_task: None,
            search_generation: 0,
            draft: DecisionFilterDraft::default(),
            min_loss_input,
            max_loss_input,
            away_input,
            opponent_away_input,
            more_filters_open: false,
            applied_query: None,
            direction,
            sort_column,
            page: 1,
            page_size: saved_page_size("decision-search", cx),
            total: 0,
            items: Vec::new(),
            loading: false,
            error: None,
            selected_key: None,
            preview_board,
            preview_bookmarked: None,
            bookmark_busy: false,
            bookmark_read: None,
            table_layout,
            table_state,
            table_host,
            column_picker_open: false,
            deck_outcome_banner: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        view.sync_table(cx);
        view
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            if self.facade.is_none() {
                self.facade = cx
                    .try_global::<DesktopAppContext>()
                    .and_then(|c| c.facade());
            }
            if !self.initialized && self.metadata_task.is_none() && self.facade.is_some() {
                self.bootstrap_and_autosearch(cx);
            }
        }
        cx.notify();
    }

    /// Test & inspection helpers.
    pub fn set_items_for_test(&mut self, items: Vec<DecisionHitRow>, cx: &mut Context<Self>) {
        self.total = items.len();
        self.selected_key = items.first().map(DecisionHitRow::ref_key);
        self.items = items;
        self.sync_table(cx);
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub(super) fn error_thresholds(&self) -> ErrorThresholds {
        self.error_thresholds
    }

    pub(super) fn active_preview_ref_key(&self) -> Option<String> {
        self.active_preview().map(DecisionHitRow::ref_key)
    }

    pub(super) fn select_row_by_key(
        &mut self,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.select_row_key_only(key, cx);
    }

    pub(super) fn select_row_key_only(&mut self, key: String, cx: &mut Context<Self>) {
        self.selected_key = Some(key);
        self.table_host.update(cx, |_, cx| cx.notify());
        self.sync_preview_board(cx);
        cx.notify();
    }

    pub fn open_hit_in_analysis(&self, hit: &DecisionHitRow, cx: &mut Context<Self>) {
        if let Some(ev) = hit.to_open_analysis_event() {
            cx.emit(ev);
        }
    }

    pub fn items(&self) -> &[DecisionHitRow] {
        &self.items
    }

    /// Focuses the primary decision-search filter input (`⌘F`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.away_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn practicable_page_items(&self) -> Vec<DecisionHitRow> {
        self.items
            .iter()
            .filter(|h| h.practicable)
            .take(MAX_PRACTICE_ERRORS)
            .cloned()
            .collect()
    }

    fn active_preview(&self) -> Option<&DecisionHitRow> {
        self.selected_key
            .as_deref()
            .and_then(|k| self.items.iter().find(|h| h.ref_key() == k))
            .or_else(|| self.items.first())
    }

    fn sync_preview_board(&mut self, cx: &mut Context<Self>) {
        self.bookmark_read = None;
        self.preview_bookmarked = None;
        let Some(hit) = self.active_preview().cloned() else {
            return;
        };
        let bp = position_to_board_position(&hit.position, true);
        let white = hit.players[0].clone();
        let black = hit.players[1].clone();
        let pending_cube = hit.kind == "cube_response";
        self.preview_board.update(cx, |bv, cx| {
            bv.set_position(bp, cx);
            bv.set_players(white, black, cx);
            bv.set_cube_offer_pending(pending_cube, cx);
        });
        self.load_preview_bookmark_state(&hit, cx);
    }

    fn load_preview_bookmark_state(&mut self, hit: &DecisionHitRow, cx: &mut Context<Self>) {
        if !hit.has_position() {
            self.preview_bookmarked = None;
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let pos_id = hit.position.id;
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.get_position_bookmark(pos_id).await
        }) else {
            return;
        };
        self.bookmark_read = Some(cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.bookmark_read = None;
                if view
                    .active_preview()
                    .is_some_and(|hit| hit.position.id == pos_id)
                {
                    view.preview_bookmarked = result
                        .ok()
                        .and_then(Result::ok)
                        .map(|bookmark| bookmark.saved);
                }
                cx.notify();
            });
        }));
    }

    fn toggle_preview_bookmark(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.active_preview().cloned() else {
            return;
        };
        if !hit.has_position() || self.bookmark_busy {
            return;
        }
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(currently_saved) = self.preview_bookmarked else {
            self.load_preview_bookmark_state(&hit, cx);
            cx.notify();
            return;
        };
        let pos_id = hit.position.id;
        self.bookmark_busy = true;
        let Some(task) = spawn_facade_write(cx, move || async move {
            if currently_saved {
                facade.unbookmark_position(pos_id).await.map(|()| false)
            } else {
                facade.bookmark_position(pos_id).await.map(|_| true)
            }
        }) else {
            self.bookmark_busy = false;
            return;
        };
        let weak = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = task.await;
            let _ = weak.update(cx, |view, cx| {
                view.bookmark_busy = false;
                if view
                    .active_preview()
                    .is_some_and(|hit| hit.position.id == pos_id)
                {
                    view.bookmark_read = None;
                    view.preview_bookmarked = result.ok().and_then(Result::ok);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The same scoped player list and resolved virtual profile used by the browser.
    fn bootstrap_and_autosearch(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let database_id = self.draft.database_id;
        let Some(task) = spawn_facade_read(cx, move || async move {
            let players = facade
                .list_recurring_mistakes(MistakesQuery {
                    database_id,
                    ..MistakesQuery::default()
                })
                .await?;
            let databases = facade.list_databases().await?;
            let thresholds = facade
                .get_configuration()
                .await?
                .current_configuration
                .analysis
                .error_thresholds;
            Ok((players, databases, thresholds))
        }) else {
            return;
        };
        self.error = None;
        self.metadata_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                view.metadata_task = None;
                let locale = current_locale(cx);
                match result {
                    Ok(Ok((players, databases, thresholds))) => {
                        view.initialized = true;
                        view.databases = databases;
                        view.error_thresholds = thresholds;
                        if !players.players.contains(&view.draft.player)
                            && view.applied_query.is_none()
                        {
                            view.draft.player = if view.player_manually_chosen {
                                String::new()
                            } else {
                                players.resolved_player.unwrap_or_default()
                            };
                        }
                        view.player_picker.set_players(players.players);
                        if !view.auto_search_done
                            && !view.player_manually_chosen
                            && !view.draft.player.is_empty()
                        {
                            view.auto_search_done = true;
                            view.submit_search(cx);
                        }
                    }
                    Ok(Err(err)) => {
                        view.initialized = false;
                        view.error = Some(format_domain_error(locale, &err).into());
                    }
                    Err(_) => {
                        view.initialized = false;
                        view.error = Some(I18n::t(locale, "app", "error.invalidResponse").into());
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Applies a cross-workspace search preset (e.g. from Players → Insights),
    /// updates filter controls, and executes the search.
    pub fn apply_preset(
        &mut self,
        preset: DecisionSearchPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.facade.is_none() {
            self.facade = cx
                .try_global::<DesktopAppContext>()
                .and_then(|c| c.facade());
        }

        let effective_mistake = preset.mistake_kind.or(preset.cube_error);
        let effective_kind = preset
            .kind
            .or(match effective_mistake {
                Some(MistakeKind::Checker) => Some(DecisionKind::Checker),
                Some(MistakeKind::MissedDouble | MistakeKind::PrematureDouble) => {
                    Some(DecisionKind::CubeOffer)
                }
                Some(MistakeKind::WrongTake | MistakeKind::WrongPass) => {
                    Some(DecisionKind::CubeResponse)
                }
                Some(MistakeKind::UnclassifiedCube) | None => None,
            })
            .or_else(|| {
                (preset.checker_theme.is_some() || preset.coach_note.is_some())
                    .then_some(DecisionKind::Checker)
            });

        let database_changed = self.draft.database_id != preset.database_id;
        let next_player = preset
            .player_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(player) = next_player {
            self.draft.player = player;
            self.player_manually_chosen = true;
            self.auto_search_done = true;
        }

        self.draft.database_id = preset.database_id;
        self.draft.kind = effective_kind;
        self.draft.mistake_kind = effective_mistake;
        self.draft.game_plan = preset.game_plan;
        self.draft.min_loss = preset.min_loss.map(|v| v.to_string());
        self.draft.max_loss.clear();
        self.draft.away.clear();
        self.draft.opponent_away.clear();
        self.draft.cube_value = None;
        self.draft.cube_owner = None;

        let min_loss_display = self
            .draft
            .min_loss
            .clone()
            .unwrap_or_else(|| self.error_thresholds.error.to_string());
        self.min_loss_input.update(cx, |i, cx| {
            i.set_canonical_value(&min_loss_display, window, cx)
        });
        self.max_loss_input
            .update(cx, |i, cx| i.set_canonical_value("", window, cx));
        self.away_input
            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
        self.opponent_away_input
            .update(cx, |i, cx| i.set_value(String::new(), window, cx));

        if !self.draft.player.is_empty() {
            self.submit_search(cx);
        }
        if (!self.initialized || database_changed)
            && self.metadata_task.is_none()
            && self.facade.is_some()
        {
            self.bootstrap_and_autosearch(cx);
        }
        cx.notify();
    }

    pub fn submit_search(&mut self, cx: &mut Context<Self>) {
        if self
            .draft
            .to_query(
                self.error_thresholds.error,
                self.direction,
                1,
                self.page_size,
            )
            .is_none()
        {
            return;
        }
        self.applied_query = Some(self.draft.clone());
        self.page = 1;
        self.execute_search(cx);
    }

    pub fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let database_changed = self.draft.database_id.is_some();
        let keep_player = self.draft.player.clone();
        self.draft = DecisionFilterDraft {
            player: keep_player,
            ..DecisionFilterDraft::default()
        };
        if database_changed {
            self.bootstrap_and_autosearch(cx);
        }
        let default_loss = self.error_thresholds.error.to_string();
        self.min_loss_input
            .update(cx, |i, cx| i.set_canonical_value(&default_loss, window, cx));
        self.max_loss_input
            .update(cx, |i, cx| i.set_canonical_value("", window, cx));
        self.away_input
            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
        self.opponent_away_input
            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
        if self.applied_query.is_some() {
            self.submit_search(cx);
        }
        cx.notify();
    }

    pub fn toggle_sort(&mut self, column: DecisionTableColumn, cx: &mut Context<Self>) {
        self.direction = if column == self.sort_column {
            match self.direction {
                LossDirection::Desc => LossDirection::Asc,
                LossDirection::Asc => LossDirection::Desc,
            }
        } else if column == DecisionTableColumn::Loss {
            LossDirection::Desc
        } else {
            LossDirection::Asc
        };
        self.sort_column = column;
        self.persist_table_preferences(cx);
        self.page = 1;
        self.sync_table(cx);
        if self.applied_query.is_some() {
            self.execute_search(cx);
        }
        cx.notify();
    }

    pub(super) fn persist_table_preferences(&self, cx: &mut App) {
        crate::ui::table::update_preferences("decision-search", cx, |prefs| {
            prefs.sort = Some(crate::local_state::TableSort::new(
                self.sort_column.id(),
                self.direction == LossDirection::Desc,
            ));
            prefs.widths.clone_from(&self.table_layout.column_widths);
        });
    }

    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.page = page.max(1);
        if self.applied_query.is_some() {
            self.execute_search(cx);
        }
        cx.notify();
    }

    fn execute_search(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = self.facade.clone() else {
            return;
        };
        let Some(applied) = &self.applied_query else {
            return;
        };
        let Some(query) = applied.to_query(
            self.error_thresholds.error,
            self.direction,
            self.page,
            self.page_size,
        ) else {
            return;
        };
        let sort = self.sort_column.sort();
        let generation = self.begin_search();
        let Some(task) = spawn_facade_read(cx, move || async move {
            facade.search_decisions_sorted(query, sort).await
        }) else {
            self.loading = false;
            return;
        };
        self.search_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |view, cx| {
                let locale = current_locale(cx);
                let page = match result {
                    Ok(result) => result.map_err(|e| format_domain_error(locale, &e).into()),
                    Err(_) => Err(I18n::t(locale, "app", "error.invalidResponse").into()),
                };
                view.apply_search_page(generation, page, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn begin_search(&mut self) -> u64 {
        self.loading = true;
        self.error = None;
        self.search_generation += 1;
        self.search_generation
    }

    pub(super) fn apply_search_page(
        &mut self,
        generation: u64,
        page: Result<DecisionSearchPage, SharedString>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.search_generation {
            return;
        }
        self.loading = false;
        let result = page.and_then(|page| {
            let items = page
                .items
                .into_iter()
                .map(serde_json::from_value)
                .collect::<Result<Vec<DecisionHitRow>, _>>()
                .map_err(|err| {
                    tracing::warn!(%err, "Could not read analyzed decision");
                    SharedString::from(I18n::t(current_locale(cx), "app", "error.invalidResponse"))
                })?;
            Ok((items, page.total, page.page))
        });
        match result {
            Ok((items, total, page)) => {
                self.items = items;
                self.total = total;
                self.page = page;
                self.error = None;
                if !self
                    .items
                    .iter()
                    .any(|item| Some(item.ref_key()) == self.selected_key)
                {
                    self.selected_key = self.items.first().map(DecisionHitRow::ref_key);
                }
            }
            Err(error) => {
                self.items.clear();
                self.selected_key = None;
                self.total = 0;
                self.error = Some(error);
            }
        }
        self.sync_table(cx);
        self.sync_preview_board(cx);
    }

    fn open_add_to_deck_dialog(
        &mut self,
        references: Vec<MistakeReference>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if references.is_empty() {
            return;
        }
        let capped: Vec<MistakeReference> = references
            .into_iter()
            .take(POSITION_SELECTION_LIMIT)
            .collect();
        let locale = current_locale(cx);
        let busy = ModalBusyLock::new_entity(false, cx);
        let parent = cx.entity();
        let facade = self.facade.clone();
        let dialog = cx.new(|cx| {
            DecisionDeckDialogView::new(facade, capped, busy.clone(), parent, window, cx)
        });
        let body = dialog.clone();
        open_library_dialog(
            window,
            cx,
            I18n::t(locale, "position-browser", "addToDeck"),
            busy,
            move |_, _| body.clone().into_any_element(),
            None::<fn(&mut Window, &mut App) -> gpui_kit::AnyElement>,
        );
    }

    fn open_practice_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let questions = self.practicable_page_items();
        if questions.is_empty() {
            return;
        }
        let busy = ModalBusyLock::new_entity(false, cx);
        let facade = self.facade.clone();
        let dialog = cx
            .new(|cx| DecisionPracticeDialogView::new(facade, questions, busy.clone(), window, cx));
        DecisionPracticeDialogView::open_modal(dialog, busy, window, cx);
    }

    fn handle_table_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.items.is_empty() {
            return;
        }
        let current = self
            .selected_key
            .as_deref()
            .and_then(|k| self.items.iter().position(|h| h.ref_key() == k))
            .unwrap_or(0);
        match event.keystroke.key.as_str() {
            "up" => {
                let next = current.saturating_sub(1);
                self.selected_key = Some(self.items[next].ref_key());
                self.table_state
                    .update(cx, |t, cx| t.set_selected_row(next, cx));
                self.table_host.update(cx, |_, cx| cx.notify());
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "down" => {
                let next = (current + 1).min(self.items.len() - 1);
                self.selected_key = Some(self.items[next].ref_key());
                self.table_state
                    .update(cx, |t, cx| t.set_selected_row(next, cx));
                self.table_host.update(cx, |_, cx| cx.notify());
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "home" => {
                self.selected_key = Some(self.items[0].ref_key());
                self.table_state
                    .update(cx, |t, cx| t.set_selected_row(0, cx));
                self.table_host.update(cx, |_, cx| cx.notify());
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "end" => {
                let last = self.items.len() - 1;
                self.selected_key = Some(self.items[last].ref_key());
                self.table_state
                    .update(cx, |t, cx| t.set_selected_row(last, cx));
                self.table_host.update(cx, |_, cx| cx.notify());
                self.sync_preview_board(cx);
                cx.stop_propagation();
                cx.notify();
            }
            "enter" => {
                if let Some(hit) = self.items.get(current).cloned() {
                    self.open_hit_in_analysis(&hit, cx);
                    cx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn render_filter_bar(
        &mut self,
        p: NeonPalette,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ent = cx.entity();
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let rm = |k: &'static str| I18n::t(locale, "recurring-mistakes", k);
        let pb = |k: &'static str| I18n::t(locale, "position-browser", k);

        let player_row =
            self.player_picker
                .render("ds-player", &self.draft.player, locale, p, window, cx);

        let kinds = [
            (None, ds("any")),
            (Some(DecisionKind::Checker), rm("checker")),
            (Some(DecisionKind::CubeOffer), rm("cube_offer")),
            (Some(DecisionKind::CubeResponse), rm("cube_response")),
        ];
        let kind_row = div()
            .h_flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_none()
                    .text_label()
                    .text_color(p.muted)
                    .child(ds("kind")),
            )
            .child(
                RadioGroup::horizontal("ds-kind-group")
                    .min_w(px(0.0))
                    .selected_index(kinds.iter().position(|&(kind, _)| kind == self.draft.kind))
                    .children(kinds.iter().map(|&(_, label)| label))
                    .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                        view.draft.kind = kinds[index].0;
                        cx.notify();
                    })),
            );

        let mistakes: Vec<_> = std::iter::once(None)
            .chain(ALL_MISTAKE_KINDS.iter().copied().map(Some))
            .collect();
        let mistake_row = div()
            .h_flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_none()
                    .text_label()
                    .text_color(p.muted)
                    .child(ds("mistake")),
            )
            .child(
                RadioGroup::horizontal("ds-mistake-group")
                    .min_w(px(0.0))
                    .selected_index(
                        mistakes
                            .iter()
                            .position(|&kind| kind == self.draft.mistake_kind),
                    )
                    .children(mistakes.iter().map(|kind| {
                        kind.map_or_else(|| ds("any"), |kind| mistake_kind_label(locale, kind))
                    }))
                    .on_change(cx.listener(move |view, &index: &usize, _, cx| {
                        view.draft.mistake_kind = mistakes[index];
                        cx.notify();
                    })),
            );

        let can_search = self
            .draft
            .to_query(
                self.error_thresholds.error,
                self.direction,
                1,
                self.page_size,
            )
            .is_some();

        let action_row = div()
            .h_flex()
            .flex_wrap()
            .items_end()
            .gap(px(8.0))
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(div().text_meta().text_color(p.muted).child(ds("minLoss")))
                    .child(self.min_loss_input.clone()),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(div().text_meta().text_color(p.muted).child(ds("maxLoss")))
                    .child(self.max_loss_input.clone()),
            )
            .child({
                let ent_s = ent.clone();
                ActionButton::new("ds-search-submit")
                    .icon(ActionIconName::Search)
                    .label(ds("search"))
                    .primary()
                    .disabled(!can_search || self.loading)
                    .palette(p)
                    .on_click(move |_, _, cx| ent_s.update(cx, |v, cx| v.submit_search(cx)))
            })
            .child({
                let ent_m = ent.clone();
                crate::ui::panel_toggle(
                    "ds-more-filters-btn",
                    pb("filters"),
                    Some(ActionIconName::Filter),
                    self.more_filters_open,
                )
                .on_click(move |_, _, cx| {
                    ent_m.update(cx, |v, cx| {
                        v.more_filters_open = !v.more_filters_open;
                        cx.notify();
                    });
                })
            })
            .child({
                let ent_c = ent.clone();
                ActionButton::new("ds-clear-btn")
                    .icon(ActionIconName::Clear)
                    .tooltip(pb("clear"))
                    .compact()
                    .palette(p)
                    .on_click(move |_, window, cx| {
                        ent_c.update(cx, |v, cx| v.clear_filters(window, cx));
                    })
            })
            .when(self.draft.player.is_empty(), |this| {
                this.child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .child(ds("choosePlayer")),
                )
            });

        // Expandable More Filters (Database, Game Plan, Away, Opp Away, Cube Value, Cube Owner)
        let more_panel = self.more_filters_open.then(|| {
            let db_row = database_scope_picker(
                "ds-database",
                &self.databases,
                self.draft.database_id,
                |v, db, cx| {
                    v.draft.database_id = db;
                    v.bootstrap_and_autosearch(cx);
                    cx.notify();
                },
                window,
                cx,
            );

            let labeled = |label: &'static str, group: RadioGroup| {
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().text_meta().text_color(p.muted).child(label))
                    .child(group)
            };
            let plan_row = labeled(
                ds("plan"),
                filter_radios(
                    "ds-plan-group",
                    ALL_GAME_PLANS,
                    self.draft.game_plan,
                    ds("any"),
                    |plan| game_plan_label(locale, plan).into(),
                    cx.listener(|view, &plan, _, cx| {
                        view.draft.game_plan = plan;
                        cx.notify();
                    }),
                ),
            );
            let cube_val_row = labeled(
                ds("cubeValue"),
                filter_radios(
                    "ds-cube-value-group",
                    &[1, 2, 4, 8, 16, 32, 64],
                    self.draft.cube_value,
                    ds("any"),
                    |value| format_int(locale, i64::from(value)).into(),
                    cx.listener(|view, &value, _, cx| {
                        view.draft.cube_value = value;
                        cx.notify();
                    }),
                ),
            );
            let owner_row = labeled(
                ds("cubeOwner"),
                filter_radios(
                    "ds-cube-owner-group",
                    &[
                        CubeOwnerFilter::Own,
                        CubeOwnerFilter::Opponent,
                        CubeOwnerFilter::Centered,
                    ],
                    self.draft.cube_owner,
                    ds("any"),
                    |owner| {
                        ds(match owner {
                            CubeOwnerFilter::Own => "ownerSelf",
                            CubeOwnerFilter::Opponent => "ownerOpponent",
                            CubeOwnerFilter::Centered => "ownerCentered",
                        })
                        .into()
                    },
                    cx.listener(|view, &owner, _, cx| {
                        view.draft.cube_owner = owner;
                        cx.notify();
                    }),
                ),
            );

            div()
                .id("decision-more-filters")
                .test_support()
                .v_flex()
                .gap(px(8.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(p.border)
                .child(db_row)
                .child(plan_row)
                .child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .items_end()
                        .gap(px(10.0))
                        .child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .child(div().text_meta().text_color(p.muted).child(ds("away")))
                                .child(
                                    div()
                                        .w(px(76.0))
                                        .child(Input::new(&self.away_input).id("ds-away-input")),
                                ),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_meta()
                                        .text_color(p.muted)
                                        .child(ds("opponentAway")),
                                )
                                .child(div().w(px(76.0)).child(
                                    Input::new(&self.opponent_away_input).id("ds-opp-away-input"),
                                )),
                        )
                        .child(cube_val_row)
                        .child(owner_row),
                )
        });

        div()
            .v_flex()
            .gap(px(8.0))
            .p(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(player_row)
            .child(kind_row)
            .child(mistake_row)
            .child(action_row)
            .when_some(more_panel, |this, panel| this.child(panel))
    }

    fn render_table(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ent = cx.entity();
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let lib = |k: &'static str| I18n::t(locale, "library", k);

        let practicable_count = self.practicable_page_items().len();
        let page_refs: Vec<MistakeReference> = self
            .items
            .iter()
            .take(POSITION_SELECTION_LIMIT)
            .map(|h| h.reference.clone())
            .collect();

        let toolbar = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .when(
                        self.applied_query.is_some() && !self.loading && self.error.is_none(),
                        |el| {
                            el.child(div().text_label().tabular_nums().text_color(p.muted).child(
                                I18n::format(
                                    locale,
                                    "decision-search",
                                    "found",
                                    &[("count", Param::from(self.total as i64))],
                                ),
                            ))
                        },
                    )
                    .child({
                        let ent_pr = ent.clone();
                        ActionButton::new("ds-practice-page-btn")
                            .icon(ActionIconName::Cards)
                            .label(ds("practice"))
                            .tooltip(ds("practiceHint"))
                            .disabled(practicable_count == 0)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_pr.update(cx, |v, cx| v.open_practice_modal(window, cx));
                            })
                    })
                    .child({
                        let ent_ad = ent.clone();
                        let refs = page_refs;
                        ActionButton::new("ds-add-page-deck-btn")
                            .icon(ActionIconName::Deck)
                            .label(ds("addPage"))
                            .tooltip(ds("addPageHint"))
                            .disabled(refs.is_empty())
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_ad.update(cx, |v, cx| {
                                    v.open_add_to_deck_dialog(refs.clone(), window, cx);
                                });
                            })
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child({
                        let ent_cp = ent.clone();
                        crate::ui::panel_toggle(
                            "ds-column-picker-btn",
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
                        ActionButton::new("ds-reset-widths-btn")
                            .icon(ActionIconName::Reset)
                            .tooltip(lib("resetColumnWidths"))
                            .compact()
                            .disabled(!self.table_layout.has_custom_widths())
                            .palette(p)
                            .on_click(move |_, _, cx| {
                                ent_rw.update(cx, |v, cx| {
                                    v.table_layout.reset_widths();
                                    v.persist_table_preferences(cx);
                                    v.sync_table(cx);
                                    cx.notify();
                                });
                            })
                    }),
            );

        let col_picker = self.column_picker_open.then(|| {
            let mut row = div()
                .h_flex()
                .flex_wrap()
                .gap(px(6.0))
                .p(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface_alt);
            for &col in DecisionTableColumn::ALL {
                let shown = self.table_layout.visible_columns.contains(&col);
                row = row.child(
                    Checkbox::new(SharedString::from(format!("ds-col-opt-{}", col.id())))
                        .label(ds(col.id()))
                        .checked(shown)
                        .disabled(shown && self.table_layout.visible_columns.len() == 1)
                        .on_change(cx.listener(move |view, &visible, _, cx| {
                            if view.table_layout.toggle_column(col, visible) {
                                view.sync_table(cx);
                                cx.notify();
                            }
                        })),
                );
            }
            row.child({
                let ent_all = ent.clone();
                ActionButton::new("ds-col-show-all")
                    .label(lib("showAllColumns"))
                    .variant(ActionButtonVariant::Ghost)
                    .palette(p)
                    .on_click(move |_, _, cx| {
                        ent_all.update(cx, |v, cx| {
                            v.table_layout.show_all();
                            v.sync_table(cx);
                            cx.notify();
                        });
                    })
            })
        });

        let last_page = self.total.div_ceil(self.page_size).max(1);
        let ent_pg = ent.clone();

        let mut container = div()
            .id("decision-search-table-focus")
            .role(gpui_kit::accesskit::Role::Grid)
            .aria_label(ds("title"))
            .v_flex()
            .gap(px(8.0))
            .flex_1()
            .min_w(px(0.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(gpui_kit::hsla(0.0, 0.0, 0.0, 0.0))
            .track_focus(&self.focus_handle.clone().tab_stop(true))
            .tab_index(0)
            .focus_visible(move |s| s.border_2().border_color(p.accent))
            .on_key_down(cx.listener(Self::handle_table_key_down))
            .child(toolbar)
            .when_some(col_picker, |this, picker| this.child(picker));

        if let Some(msg) = self.deck_outcome_banner.clone() {
            let ent_d = ent.clone();
            container = container.child(
                StatusBanner::new("ds-deck-outcome-banner", BannerKind::Success, msg)
                    .palette(p)
                    .on_dismiss(move |_, _, cx| {
                        ent_d.update(cx, |v, cx| {
                            v.deck_outcome_banner = None;
                            cx.notify();
                        });
                    }),
            );
        }

        if let Some(err) = self.error.clone() {
            let ent_r = ent.clone();
            container = container.child(
                StatusBanner::new("ds-load-error", BannerKind::Error, err)
                    .palette(p)
                    .on_retry(
                        I18n::t(locale, "recurring-mistakes", "retry"),
                        move |_, _, cx| {
                            ent_r.update(cx, |v, cx| {
                                if v.initialized {
                                    v.execute_search(cx);
                                } else {
                                    v.bootstrap_and_autosearch(cx);
                                }
                            });
                        },
                    ),
            );
        }

        if self.error.is_some() {
            return container;
        }
        if self.loading || self.metadata_task.is_some() {
            container = container.child(div().text_meta().text_color(p.muted).child(ds("loading")));
            if self.items.is_empty() {
                return container;
            }
        }
        if self.items.is_empty() {
            let desc = if self.applied_query.is_none() {
                if self.draft.player.is_empty() {
                    ds("choosePlayer").to_string()
                } else {
                    I18n::format(
                        locale,
                        "decision-search",
                        "idle",
                        &[
                            ("action", Param::from(ds("search"))),
                            ("player", Param::from(self.draft.player.as_str())),
                        ],
                    )
                }
            } else {
                ds("empty").to_string()
            };
            container = container.child(
                EmptyState::new("decision-search-empty", ds("title"), desc)
                    .icon(ActionIconName::Search)
                    .palette(p),
            );
        } else {
            container = container.child(self.table_host.clone()).child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(rows_per_page(
                        "decision-search-page-size",
                        self.page_size,
                        p,
                        cx,
                        cx.listener(|view, &size, _, cx| {
                            view.page_size = size;
                            save_page_size("decision-search", size, cx);
                            view.table_state
                                .update(cx, |table, cx| table.scroll_to_row(0, cx));
                            view.go_to_page(1, cx);
                        }),
                    ))
                    .when(last_page > 1, |footer| {
                        footer.child(
                            NumberedSearchPagination::new(
                                "decision-search-pagination",
                                self.page,
                                last_page,
                            )
                            .disabled(self.loading)
                            .palette(p)
                            .on_select(move |target, _, cx| {
                                ent_pg.update(cx, |v, cx| v.go_to_page(target, cx));
                            }),
                        )
                    }),
            );
        }

        container
    }

    fn render_preview_pane(
        &self,
        p: NeonPalette,
        locale: Locale,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ds = |k: &'static str| I18n::t(locale, "decision-search", k);
        let ent = cx.entity();

        let Some(hit) = self.active_preview() else {
            return div()
                .id("decision-preview-empty")
                .w(gpui_kit::relative(0.34))
                .min_w(px(420.0))
                .max_w(px(920.0))
                .flex_shrink_0()
                .p(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(div().text_body().text_color(p.muted).child(ds("preview")))
                .into_any_element();
        };

        let hit_open = hit.clone();
        let hit_ref = hit.reference.clone();
        let white_name = hit.players[0].clone();
        let black_name = hit.players[1].clone();
        let ent_open = ent.clone();
        let ent_deck = ent.clone();
        let ent_bm = ent.clone();
        let ent_white = ent.clone();
        let ent_black = ent.clone();

        let offered_by = (hit.kind == "cube_response")
            .then(|| 1usize.saturating_sub(usize::try_from(hit.position.player).unwrap_or(0)));
        let cube_line = format_cube_context_line(
            locale,
            &hit.position.gnubg_match_id,
            [hit.players[0].as_str(), hit.players[1].as_str()],
            offered_by,
            true,
        );
        let sev = SeverityStyle::resolve(self.error_thresholds.classify(hit.equity_loss), &p);

        // Synchronous in-process MoveExplanation for checker mistakes (reusing crate::review)
        let explanation_view = if hit.kind == "checker" && hit.best != hit.played {
            let bp = position_to_board_position(&hit.position, true);
            if bp.dice.len() >= 2 {
                explain_checker_plays(
                    bp.board,
                    i32::from(bp.player),
                    [i32::from(bp.dice[0]), i32::from(bp.dice[1])],
                    &hit.best,
                    &hit.played,
                )
                .ok()
                .map(|expl| {
                    MoveExplanationView::from_explanation(
                        "ds-preview-explanation",
                        &hit.best,
                        &hit.played,
                        &expl,
                        None,
                        None,
                    )
                    .palette(p)
                })
            } else {
                None
            }
        } else {
            None
        };

        let kind_label = match hit.mistake_kind {
            Some(mk) => mistake_kind_label(locale, mk),
            None => decision_kind_label(locale, &hit.kind),
        };

        div()
            .id("decision-search-preview-pane")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .w(gpui_kit::relative(0.34))
            .min_w(px(420.0))
            .max_w(px(920.0))
            .flex_shrink_0()
            .p(px(12.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .v_flex()
                    .gap(px(2.0))
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_wrap()
                            .text_panel()
                            .text_color(p.text)
                            .child(
                                gpui_kit::base::Button::new("decision-preview-white-player")
                                    .p_0()
                                    .text_panel()
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(move |s| s.text_color(p.accent))
                                    .on_click(move |_, _, cx| {
                                        let name = white_name.clone();
                                        ent_white.update(cx, |_, cx| {
                                            open_player_by_name(name, None, false, cx);
                                        });
                                    })
                                    .child(hit.players[0].clone()),
                            )
                            .child(div().text_color(p.muted).child("–"))
                            .child(
                                gpui_kit::base::Button::new("decision-preview-black-player")
                                    .p_0()
                                    .text_panel()
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .hover(move |s| s.text_color(p.accent))
                                    .on_click(move |_, _, cx| {
                                        let name = black_name.clone();
                                        ent_black.update(cx, |_, cx| {
                                            open_player_by_name(name, None, false, cx);
                                        });
                                    })
                                    .child(hit.players[1].clone()),
                            ),
                    )
                    .child(div().text_meta().text_color(p.muted).child(format!(
                        "{} {}.{} · {kind_label}",
                        ds("move"),
                        hit.reference.game_no,
                        hit.reference.decision_no
                    ))),
            )
            .when(hit.is_openable(), |this| {
                this.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .when(hit.has_position(), |row| {
                            let owner = ent_bm.clone();
                            let activate = move |cx: &mut App| {
                                owner.update(cx, |v, cx| v.toggle_preview_bookmark(cx))
                            };
                            if let Some(saved) = self.preview_bookmarked {
                                let key = if saved { "remove" } else { "save" };
                                row.child(
                                    crate::ui::panel_toggle(
                                        "ds-preview-bookmark",
                                        I18n::t(locale, "position-bookmark", key),
                                        Some(if saved {
                                            ActionIconName::Unbookmark
                                        } else {
                                            ActionIconName::Bookmark
                                        }),
                                        saved,
                                    )
                                    .disabled(self.bookmark_busy || self.bookmark_read.is_some())
                                    .on_click(move |_, _, cx| activate(cx)),
                                )
                            } else {
                                let loading = self.bookmark_read.is_some();
                                row.child(
                                    ActionButton::new("ds-preview-bookmark")
                                        .icon(ActionIconName::Bookmark)
                                        .label(I18n::t(
                                            locale,
                                            "position-bookmark",
                                            if loading { "loading" } else { "retry" },
                                        ))
                                        .when(!loading, |b| {
                                            b.tooltip(I18n::t(
                                                locale,
                                                "position-bookmark",
                                                "loadError",
                                            ))
                                        })
                                        .disabled(loading || self.bookmark_busy)
                                        .palette(p)
                                        .on_click(move |_, _, cx| activate(cx)),
                                )
                            }
                        })
                        .child(
                            ActionButton::new("ds-preview-add-deck")
                                .icon(ActionIconName::Deck)
                                .label(I18n::t(locale, "position-browser", "addToDeck"))
                                .palette(p)
                                .on_click(move |_, window, cx| {
                                    ent_deck.update(cx, |v, cx| {
                                        v.open_add_to_deck_dialog(
                                            vec![hit_ref.clone()],
                                            window,
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .child(
                            ActionButton::new("ds-preview-open-analysis")
                                .icon(ActionIconName::Analysis)
                                .label(ds("openAnalysis"))
                                .primary()
                                .palette(p)
                                .on_click(move |_, _, cx| {
                                    ent_open
                                        .update(cx, |v, cx| v.open_hit_in_analysis(&hit_open, cx));
                                }),
                        ),
                )
            })
            .child(div().text_meta().text_color(p.muted).child(cube_line))
            .child(
                div()
                    .w_full()
                    .h(px(270.0))
                    .child(self.preview_board.clone()),
            )
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .text_body()
                    .text_color(p.text)
                    .child(format!(
                        "{}: {} · {}: {}",
                        ds("played"),
                        localize_decision(locale, &hit.played),
                        ds("best"),
                        localize_decision(locale, &hit.best)
                    ))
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
                                "{}: {}",
                                ds("loss"),
                                format_decimal(locale, hit.equity_loss, 3, 3)
                            )),
                    ),
            )
            .when_some(explanation_view, |this, expl| this.child(expl))
            .into_any_element()
    }
}

impl Focusable for DecisionSearchView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DecisionSearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.draft.min_loss.is_none() {
            let inherited = self.error_thresholds.error.to_string();
            if self.min_loss_input.read(cx).canonical_value() != inherited {
                self.min_loss_input.update(cx, |input, cx| {
                    input.set_canonical_value(&inherited, window, cx)
                });
            }
        }
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);

        div()
            .id("decision-search-workspace")
            .test_support()
            .v_flex()
            .gap(px(12.0))
            .w_full()
            .flex_1()
            .child(self.render_filter_bar(p, locale, window, cx))
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap(px(14.0))
                    .w_full()
                    .flex_1()
                    .child(self.render_table(p, locale, cx))
                    .child(self.render_preview_pane(p, locale, cx)),
            )
    }
}

pub(super) fn decision_kind_label(locale: Locale, kind: &str) -> &'static str {
    let key = match kind {
        "cube_offer" => "cube_offer",
        "cube_response" => "cube_response",
        _ => "checker",
    };
    I18n::t(locale, "recurring-mistakes", key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::TestWindowExt;

    #[gpui_kit::test]
    fn decision_filter_radios_apply_together_on_search(cx: &mut gpui_kit::TestAppContext) {
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(Default::default(), false, cx);
            gpui_kit::open_window(Default::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let mut view = DecisionSearchView::new(window, cx);
                    view.player_picker.set_players(vec!["Alice".into()]);
                    view
                })
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let kind = "ds-kind-group";
            let mistake = "ds-mistake-group";
            for group in [kind, mistake] {
                assert_eq!(
                    window.within(group).find_by_label("Any").checked(),
                    Some(true)
                );
            }
            window.click("ds-search-submit", cx);
            assert!(view.read(cx).applied_query.is_none());
            view.update(cx, |view, cx| {
                view.draft.player = "Alice".into();
                cx.notify();
            });
            window.within(kind).click(3usize, cx);
            window.within(mistake).click(4usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(kind).find_by_label("Cube response").checked(),
                Some(true)
            );
            assert_eq!(
                window.within(mistake).find_by_label("Wrong take").checked(),
                Some(true)
            );
            assert!(view.read(cx).applied_query.is_none());

            let plan = "ds-plan-group";
            let cube = "ds-cube-value-group";
            let owner = "ds-cube-owner-group";
            window.click("ds-more-filters-btn", cx);
            window.render_frame(cx);
            for (group, count) in [(plan, 7), (cube, 8), (owner, 4)] {
                assert_eq!(
                    window
                        .within(group)
                        .find_all_by_role(gpui_kit::Role::RadioButton)
                        .len(),
                    count
                );
                assert_eq!(
                    window.within(group).find_by_label("Any").checked(),
                    Some(true)
                );
            }
            window.within(plan).click(6usize, cx);
            window.within(cube).click(7usize, cx);
            window.within(owner).click(3usize, cx);
            window.click("ds-more-filters-btn", cx);
            window.render_frame(cx);
            assert!(window.try_find("decision-more-filters").is_none());
            assert!(view.read(cx).applied_query.is_none());
            window.click("ds-search-submit", cx);
            window.within(mistake).click(0usize, cx);
            let applied = view.read(cx).applied_query.as_ref().unwrap();
            assert_eq!(applied.kind, Some(DecisionKind::CubeResponse));
            assert_eq!(applied.mistake_kind, Some(MistakeKind::WrongTake));
            assert!(view.read(cx).draft.mistake_kind.is_none());
            assert_eq!(applied.game_plan, Some(GamePlan::Anchoring));
            assert_eq!(applied.cube_value, Some(64));
            assert_eq!(applied.cube_owner, Some(CubeOwnerFilter::Centered));
            window.click("ds-more-filters-btn", cx);
            window.render_frame(cx);
            for (group, label) in [(plan, "Anchoring"), (cube, "64"), (owner, "Centered")] {
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
            }
            window.within(owner).click(0usize, cx);
            assert!(view.read(cx).draft.cube_owner.is_none());
            assert_eq!(
                view.read(cx).applied_query.as_ref().unwrap().cube_owner,
                Some(CubeOwnerFilter::Centered)
            );

            window.click("ds-clear-btn", cx);
            window.render_frame(cx);
            for group in [kind, mistake, plan, cube, owner] {
                assert_eq!(
                    window.within(group).find_by_label("Any").checked(),
                    Some(true)
                );
            }
            let cleared = view.read(cx).applied_query.as_ref().unwrap();
            assert_eq!(cleared.player, "Alice");
            assert!(cleared.kind.is_none() && cleared.mistake_kind.is_none());
            assert!(
                cleared.game_plan.is_none()
                    && cleared.cube_value.is_none()
                    && cleared.cube_owner.is_none()
            );
        })
        .unwrap();
    }
}
