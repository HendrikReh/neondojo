//! Native GPUI **Positions** workspace (`Saved Positions`, `All Analyzed Decisions`,
//! and `Similar Positions & Practice`).
//!
//! Architecture:
//! - [`PositionsWorkspace`] hosts the three sibling sub-views behind a zero-pill
//!   [`crate::ui::text_nav::TextNavBar`] (`TextNavDensity::Inline`) and preserves
//!   sub-view state across switches.
//! - [`columns`]: 13 Saved Positions column definitions, width clamping,
//!   `LocalUiState::positions` persistence, and 200-item selection cap.
//! - [`saved_positions`]: 4 filter groups, `AppliedFilterChips`, Named Saved
//!   Searches (409 conflict banner + Undo delete), 13-column resizable/sortable
//!   table, batch remove + Undo, right-hand `BoardView` preview, and readiness
//!   pre-check + Deck Transfer dialog.
//! - [`decision_search`]: First-visit auto-search for `My player profile`, filter
//!   bar, resizable dense results table, `BoardView` + `crate::review::*` preview,
//!   checker & cube `OpenMatchInAnalysis` emission, Add-to-Deck dialog, and
//!   up-to-20-errors Practice modal.
//! - [`similar_positions`]: Pip-distance search (up to 50 hits, 25/page, 4 toggles),
//!   click-to-move practice board (`neondojo_rules`), Your Move vs Best Play arrow
//!   overlay, Retry Missed Moves pass, practice history, and persisted failed-save
//!   retry queue (`LocalUiState::study.pending_similar_practice`).
//! - [`practice_chart`]: Custom GPUI `canvas()` `SimilarPracticeChart` with hover
//!   and keyboard (`Left`/`Right`/`Home`/`End`) point selection.

mod batch;
pub mod columns;
mod comparison;
mod review_tools;

pub(crate) mod decision_dialogs;
mod decision_grid;
pub mod decision_search;
pub mod practice_board;
pub mod practice_chart;
mod saved_dialogs;
mod saved_grid;
pub mod saved_positions;
pub mod similar_positions;

use crate::events::WorkspaceEvent;
use crate::i18n::current_locale;
use crate::keybindings::{
    SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset, SplitterShrink,
    SplitterShrinkFast,
};
use crate::local_state::LocalUiState;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TaskInterrupted;
use crate::tokio_bridge::{ReadTask, TokioBridge};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::ActionIconName;
use crate::ui::splitter::vertical_splitter;
use crate::ui::text_nav::{TextNavBar, TextNavDensity, TextNavItem};
use decision_search::{DecisionSearchEvent, DecisionSearchView};
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Render, Styled,
    Subscription, Task, TestSupportExt, Window, base::StyledExt, div, px,
};
use neondojo::checker_themes::{CheckerTheme, CoachNote};
use neondojo::game_plan::GamePlan;
use neondojo::model::Position;
use neondojo::player_insights::ScoreSituation;
use neondojo::recurring_mistakes::{CubeStage, MistakeKind};
use neondojo_i18n::{I18n, Locale};
use saved_positions::{SavedPositionsEvent, SavedPositionsView};
use similar_positions::{SimilarPositionsEvent, SimilarPositionsView};
use std::future::Future;
use std::path::{Path, PathBuf};

fn pane_width(preferred: f32, window: &Window) -> gpui_kit::Pixels {
    // Respect the saved splitter width again after a narrow window is enlarged.
    px(preferred.min((f32::from(window.viewport_size().width) * 0.55).max(MIN_PREVIEW_WIDTH)))
}

fn board_height(width: f32, window: &Window) -> gpui_kit::Pixels {
    px(
        (super::study::common::study_board_height_px(width - 26.) + 44.)
            .min((f32::from(window.viewport_size().height) * 0.46).max(204.)),
    )
}

/// The fixed scale keeps bar lengths comparable across pages. Always pair with the exact value.
fn loss_bar(loss: f64, style: &crate::review::severity::SeverityStyle) -> impl IntoElement {
    div().w(px(20.)).child(
        div()
            .bg(style.fg)
            .h(px(4.))
            .w(px((loss * 100.).clamp(0., 20.) as f32)),
    )
}

fn dice_label(dice: &[i32]) -> String {
    match dice {
        [a @ 1..=6, b @ 1..=6, ..] => format!("{a}-{b}"),
        _ => "—".to_owned(),
    }
}

/// All six NeonGammon game-plan categories in canonical UI order.
pub(crate) const ALL_GAME_PLANS: &[GamePlan] = &[
    GamePlan::Opening,
    GamePlan::PureRace,
    GamePlan::Racing,
    GamePlan::Attacking,
    GamePlan::Priming,
    GamePlan::Anchoring,
];

/// All six mistake categories in canonical UI order.
pub(crate) const ALL_MISTAKE_KINDS: &[MistakeKind] = &[
    MistakeKind::Checker,
    MistakeKind::MissedDouble,
    MistakeKind::PrematureDouble,
    MistakeKind::WrongTake,
    MistakeKind::WrongPass,
    MistakeKind::UnclassifiedCube,
];

/// Localized label for a [`GamePlan`].
pub(crate) fn game_plan_label(locale: Locale, plan: GamePlan) -> &'static str {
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

/// Localized label for a [`MistakeKind`].
pub(crate) fn mistake_kind_label(locale: Locale, kind: MistakeKind) -> &'static str {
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

/// Localized label for a [`CheckerTheme`].
pub(crate) fn checker_theme_label(locale: Locale, theme: CheckerTheme) -> &'static str {
    let key = match theme {
        CheckerTheme::Hitting => "themeHitting",
        CheckerTheme::MakingPoints => "themeMakingPoints",
        CheckerTheme::BackCheckers => "themeBackCheckers",
        CheckerTheme::Safety => "themeSafety",
        CheckerTheme::Flexibility => "themeFlexibility",
        CheckerTheme::Race => "themeRace",
        CheckerTheme::Bearoff => "bearoffTheme",
        CheckerTheme::Other => "themeOther",
    };
    I18n::t(locale, "player-insights", key)
}

/// Localized label for a [`CoachNote`].
pub(crate) fn coach_note_label(locale: Locale, note: CoachNote) -> &'static str {
    let key = match note {
        CoachNote::MissedHit => "noteMissedHit",
        CoachNote::MissedLooseHit => "noteMissedLooseHit",
        CoachNote::NeedlessHit => "noteNeedlessHit",
        CoachNote::MissedPoint => "noteMissedPoint",
        CoachNote::TooBold => "noteTooBold",
        CoachNote::TooSafe => "noteTooSafe",
        CoachNote::RanTooSoon => "noteRanTooSoon",
        CoachNote::StayedBack => "noteStayedBack",
        CoachNote::BrokeAnchor => "noteBrokeAnchor",
        CoachNote::Stacking => "noteStacking",
        CoachNote::MissedPrime => "noteMissedPrime",
    };
    I18n::t(locale, "player-insights", key)
}

/// Localized label for a [`ScoreSituation`].
pub(crate) fn score_situation_label(locale: Locale, situation: ScoreSituation) -> &'static str {
    let key = match situation {
        ScoreSituation::Money => "scoreMoney",
        ScoreSituation::Dmp => "scoreDmp",
        ScoreSituation::GammonGo => "scoreGammonGo",
        ScoreSituation::GammonSave => "scoreGammonSave",
        ScoreSituation::Leading => "scoreLeading",
        ScoreSituation::Even => "scoreEven",
        ScoreSituation::Trailing => "scoreTrailing",
    };
    I18n::t(locale, "player-insights", key)
}

/// Localized label for a [`CubeStage`].
pub(crate) fn cube_stage_label(locale: Locale, stage: CubeStage) -> &'static str {
    let key = match stage {
        CubeStage::InitialDouble => "cubeInitialDouble",
        CubeStage::Redouble => "cubeRedouble",
        CubeStage::InitialTake => "cubeInitialTake",
        CubeStage::RecubeTake => "cubeRecubeTake",
    };
    I18n::t(locale, "player-insights", key)
}

/// Localized label for a relative period preset (`"all"`, `"month"`, `"quarter"`, `"year"`).
pub(crate) fn period_label(locale: Locale, period: &str) -> &'static str {
    let key = match period {
        "month" => "periodMonth",
        "quarter" => "periodQuarter",
        "year" => "periodYear",
        _ => "periodAll",
    };
    I18n::t(locale, "player-insights", key)
}

/// Shared right-hand preview pane width constraints for Saved, Decisions, and Similar.
pub(crate) const DEFAULT_PREVIEW_WIDTH: f32 = 440.0;
pub(crate) const MIN_PREVIEW_WIDTH: f32 = 300.0;
pub(crate) const MAX_PREVIEW_WIDTH: f32 = 960.0;
pub(crate) const PREVIEW_SPLITTER_WIDTH: f32 = 10.0;
const SPLITTER_STEP: f32 = 24.0;
const SPLITTER_STEP_FAST: f32 = 80.0;

/// Shared draggable vertical splitter state for the right-hand preview pane across
/// Saved Positions, All Analyzed Decisions, and Similar Positions.
pub(crate) struct PreviewSplitterState {
    pub width: f32,
    pub focus: FocusHandle,
    pub dragging: bool,
    pub drag_start_x: f32,
    pub drag_start_width: f32,
    pub drag_saved_width: f32,
    persist_path: Option<PathBuf>,
}

impl PreviewSplitterState {
    pub fn new(persist_path: Option<PathBuf>, cx: &mut App) -> Self {
        let width = Self::read_width(cx);
        Self {
            width,
            focus: cx.focus_handle(),
            dragging: false,
            drag_start_x: 0.0,
            drag_start_width: width,
            drag_saved_width: width,
            persist_path,
        }
    }

    pub fn read_width(cx: &App) -> f32 {
        cx.try_global::<LocalUiState>()
            .and_then(|s| s.positions.preview_width)
            .map(|w| (w as f32).clamp(MIN_PREVIEW_WIDTH, MAX_PREVIEW_WIDTH))
            .unwrap_or(DEFAULT_PREVIEW_WIDTH)
    }

    pub fn reload(&mut self, cx: &App) {
        self.width = Self::read_width(cx);
    }

    pub fn set_width(&mut self, width: f32, persist: bool, cx: &mut App) {
        let clamped = width.clamp(MIN_PREVIEW_WIDTH, MAX_PREVIEW_WIDTH);
        self.width = clamped;
        if persist {
            let rounded = clamped.round() as u32;
            save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
                prefs.preview_width = Some(rounded);
            });
        }
    }

    pub fn reset(&mut self, cx: &mut App) {
        self.width = DEFAULT_PREVIEW_WIDTH;
        save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
            prefs.preview_width = None;
        });
    }

    pub fn begin_drag(&mut self, start_x: f32) {
        self.drag_saved_width = self.width;
        self.drag_start_width = self.width;
        self.drag_start_x = start_x;
        self.dragging = true;
    }

    pub fn cancel_drag(&mut self, cx: &mut App) {
        if self.dragging {
            self.dragging = false;
            self.set_width(self.drag_saved_width, true, cx);
        }
    }

    /// Updates width while dragging a splitter to the LEFT of the preview pane
    /// (moving left increases preview width; moving right decreases it).
    pub fn on_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut App) -> bool {
        if !self.dragging {
            return false;
        }
        let delta = self.drag_start_x - f32::from(ev.position.x);
        self.set_width(self.drag_start_width + delta, false, cx);
        true
    }

    pub fn on_mouse_up(&mut self, cx: &mut App) -> bool {
        if !self.dragging {
            return false;
        }
        self.dragging = false;
        self.set_width(self.width, true, cx);
        true
    }

    /// Renders the accessible vertical splitter bound to `view`'s `PreviewSplitterState`.
    pub fn render_handle<V: 'static>(
        &self,
        id: &'static str,
        p: NeonPalette,
        locale: Locale,
        get: fn(&mut V) -> &mut Self,
        cx: &mut Context<V>,
    ) -> impl IntoElement {
        div()
            .w(px(PREVIEW_SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .h_flex()
            .items_center()
            .justify_center()
            .child(
                vertical_splitter(
                    id,
                    &self.focus,
                    I18n::t(locale, "position-browser", "resizePreview"),
                    PREVIEW_SPLITTER_WIDTH,
                    self.dragging,
                    p,
                )
                .on_action(cx.listener(move |v, _: &SplitterShrink, _, cx| {
                    let s = get(v);
                    let next = s.width + SPLITTER_STEP;
                    s.set_width(next, true, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(move |v, _: &SplitterGrow, _, cx| {
                    let s = get(v);
                    let next = s.width - SPLITTER_STEP;
                    s.set_width(next, true, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(move |v, _: &SplitterShrinkFast, _, cx| {
                    let s = get(v);
                    let next = s.width + SPLITTER_STEP_FAST;
                    s.set_width(next, true, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(move |v, _: &SplitterGrowFast, _, cx| {
                    let s = get(v);
                    let next = s.width - SPLITTER_STEP_FAST;
                    s.set_width(next, true, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(move |v, _: &SplitterMin, _, cx| {
                    get(v).set_width(MAX_PREVIEW_WIDTH, true, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(move |v, _: &SplitterMax, _, cx| {
                    get(v).set_width(MIN_PREVIEW_WIDTH, true, cx);
                    cx.notify();
                }))
                .on_action(cx.listener(move |v, _: &SplitterReset, _, cx| {
                    get(v).reset(cx);
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |v, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" && get(v).dragging {
                        get(v).cancel_drag(cx);
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, ev: &MouseDownEvent, window, cx| {
                        let s = get(v);
                        s.focus.focus(window, cx);
                        if ev.click_count >= 2 {
                            s.reset(cx);
                            cx.notify();
                            return;
                        }
                        s.begin_drag(f32::from(ev.position.x));
                        cx.notify();
                    }),
                ),
            )
    }
}

pub(crate) fn save_positions_pref(
    persist_path: Option<&Path>,
    cx: &mut App,
    mutate: impl FnOnce(&mut crate::local_state::PositionsUiPrefs),
) {
    if cx.has_global::<LocalUiState>() {
        let state = cx.global_mut::<LocalUiState>();
        mutate(&mut state.positions);
        if let Some(path) = persist_path {
            state.save_debounced(path);
        }
    }
}

pub(crate) fn spawn_facade_read<F, Fut, R>(cx: &App, f: F) -> Option<ReadTask<R>>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    cx.try_global::<TokioBridge>()?;
    Some(TokioBridge::read(cx, f))
}

pub(crate) fn spawn_facade_write<F, Fut, R>(
    cx: &App,
    f: F,
) -> Option<Task<Result<R, TaskInterrupted>>>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Send + 'static,
{
    cx.try_global::<TokioBridge>()?;
    Some(TokioBridge::write(cx, f))
}

/// The three sibling sub-views inside the Positions workspace.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionsSubView {
    #[default]
    SavedPositions,
    DecisionSearch,
    SimilarPositions,
}

impl PositionsSubView {
    pub const fn id(self) -> &'static str {
        match self {
            Self::SavedPositions => "saved",
            Self::DecisionSearch => "decisions",
            Self::SimilarPositions => "similar",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "saved" => Some(Self::SavedPositions),
            "decisions" => Some(Self::DecisionSearch),
            "similar" => Some(Self::SimilarPositions),
            _ => None,
        }
    }
}

/// Native GPUI **Positions** workspace hosting Saved Positions, All Analyzed
/// Decisions, and Similar Positions & Practice as three sibling sub-views.
pub struct PositionsWorkspace {
    visible: bool,
    active_sub_view: PositionsSubView,
    return_view: PositionsSubView,
    blind: bool,
    pinned: Option<Position>,
    controls: review_tools::Availability,
    persist_path: Option<PathBuf>,
    saved_view: Entity<SavedPositionsView>,
    decisions_view: Entity<DecisionSearchView>,
    similar_view: Entity<SimilarPositionsView>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for PositionsWorkspace {}

impl PositionsWorkspace {
    /// Creates a new [`PositionsWorkspace`] using NeonDojo's default local UI
    /// state persistence path (`~/Library/Application Support/NeonDojo/ui-state.json`).
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_persist_path(Some(LocalUiState::default_path()), window, cx)
    }

    /// Creates a [`PositionsWorkspace`] with a custom atomic persistence path
    /// (passing `Some(tempdir_path)` or `None` in headless tests avoids writing
    /// to the user's real application-support state file).
    pub fn new_with_persist_path(
        persist_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_sub_view = cx
            .try_global::<LocalUiState>()
            .and_then(|s| s.positions.active_sub_view.as_deref())
            .and_then(PositionsSubView::from_id)
            .unwrap_or(PositionsSubView::SavedPositions);

        let saved_view = cx.new(|cx| SavedPositionsView::new(persist_path.clone(), window, cx));
        let decisions_view = cx
            .new(|cx| DecisionSearchView::new_with_persist_path(persist_path.clone(), window, cx));
        let similar_view = cx.new(|cx| SimilarPositionsView::new(persist_path.clone(), window, cx));

        let mut subscriptions = vec![
            cx.observe(&saved_view, |ws, _, cx| ws.update_actions(cx)),
            cx.observe(&decisions_view, |ws, _, cx| ws.update_actions(cx)),
            cx.observe(&similar_view, |ws, _, cx| ws.update_actions(cx)),
        ];

        subscriptions.push(cx.subscribe(
            &saved_view,
            |this, _, event: &SavedPositionsEvent, cx| match event {
                SavedPositionsEvent::OpenInAnalysis {
                    match_id,
                    game_no,
                    position_id,
                } => {
                    cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                        match_id: *match_id,
                        game_no: Some(*game_no),
                        position_id: Some(*position_id),
                        decision_no: None,
                    });
                }
                SavedPositionsEvent::FindSimilar {
                    position,
                    match_name,
                } => {
                    this.open_similar_for_position(position.clone(), match_name.clone(), cx);
                }
                SavedPositionsEvent::ShowNotice(notice) => {
                    cx.emit(WorkspaceEvent::ShowNotice(notice.clone()));
                }
            },
        ));

        subscriptions.push(cx.subscribe(
            &decisions_view,
            |_this, _, event: &WorkspaceEvent, cx| {
                cx.emit(event.clone());
            },
        ));

        subscriptions.push(cx.subscribe(
            &decisions_view,
            |this, _, event: &DecisionSearchEvent, cx| match event {
                DecisionSearchEvent::FindSimilar {
                    position,
                    match_name,
                } => {
                    this.open_similar_for_position(position.clone(), match_name.clone(), cx);
                }
            },
        ));

        subscriptions.push(cx.subscribe(
            &similar_view,
            |this, _, event: &SimilarPositionsEvent, cx| match event {
                SimilarPositionsEvent::BackToOrigin => {
                    this.select_sub_view(this.return_view, cx);
                }
                SimilarPositionsEvent::Workspace(ev) => {
                    cx.emit((**ev).clone());
                }
            },
        ));

        Self {
            visible: false,
            active_sub_view: initial_sub_view,
            return_view: PositionsSubView::SavedPositions,
            blind: false,
            pinned: None,
            controls: Default::default(),
            persist_path,
            saved_view,
            decisions_view,
            similar_view,
            _subscriptions: subscriptions,
        }
    }

    /// Notifies the workspace and its currently active sub-view of visibility changes.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        self.sync_sub_view_visibility(cx);
        cx.notify();
    }

    pub fn active_sub_view(&self) -> PositionsSubView {
        self.active_sub_view
    }

    pub fn select_sub_view(&mut self, view: PositionsSubView, cx: &mut Context<Self>) {
        if self.active_sub_view == view {
            return;
        }
        if view == PositionsSubView::SimilarPositions {
            self.return_view = self.active_sub_view;
        }
        self.active_sub_view = view;
        save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
            prefs.active_sub_view = Some(view.id().to_owned());
        });
        self.sync_preview_width_from_state(cx);
        self.sync_sub_view_visibility(cx);
        cx.notify();
    }

    /// Switches directly to Similar Positions & Practice targeting `position`.
    pub fn open_similar_for_position(
        &mut self,
        position: Position,
        match_name: String,
        cx: &mut Context<Self>,
    ) {
        if self.active_sub_view != PositionsSubView::SimilarPositions {
            self.return_view = self.active_sub_view;
        }
        self.active_sub_view = PositionsSubView::SimilarPositions;
        save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
            prefs.active_sub_view = Some(PositionsSubView::SimilarPositions.id().to_owned());
        });
        self.similar_view.update(cx, |sim, cx| {
            sim.set_source(position, match_name, cx);
        });
        self.sync_preview_width_from_state(cx);
        self.sync_sub_view_visibility(cx);
        cx.notify();
    }

    /// Switches to All Analyzed Decisions and applies a cross-workspace search preset.
    pub fn search_decisions(
        &mut self,
        preset: crate::events::DecisionSearchPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_sub_view = PositionsSubView::DecisionSearch;
        save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
            prefs.active_sub_view = Some(PositionsSubView::DecisionSearch.id().to_owned());
        });
        self.sync_preview_width_from_state(cx);
        self.sync_sub_view_visibility(cx);
        self.decisions_view.update(cx, |view, cx| {
            view.apply_preset(preset, window, cx);
        });
        cx.notify();
    }

    /// Marks sub-views stale after library, analysis, or annotation changes and
    /// immediately refreshes the visible active sub-view.
    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        self.saved_view
            .update(cx, |v, cx| v.mark_dirty_or_refresh(cx));
        self.decisions_view
            .update(cx, |v, cx| v.mark_dirty_or_refresh(cx));
        self.similar_view
            .update(cx, |v, cx| v.mark_dirty_or_refresh(cx));
    }

    /// Opens the Position Editor dialog for creating a new manual position.
    pub fn open_new_position_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saved_view
            .update(cx, |v, cx| v.open_position_editor(None, window, cx));
    }

    /// Toggles bookmark state for the currently previewed item in the active sub-view.
    pub fn toggle_selected_bookmark(&mut self, cx: &mut Context<Self>) {
        match self.active_sub_view {
            PositionsSubView::SavedPositions => {
                self.saved_view
                    .update(cx, |v, cx| v.toggle_preview_bookmark_shortcut(cx));
            }
            PositionsSubView::DecisionSearch => {
                self.decisions_view
                    .update(cx, |v, cx| v.toggle_preview_bookmark_shortcut(cx));
            }
            PositionsSubView::SimilarPositions => {
                self.similar_view
                    .update(cx, |v, cx| v.toggle_preview_bookmark_shortcut(cx));
            }
        }
    }

    /// Resets the shared right-hand preview pane width back to its default.
    pub fn reset_preview_width(&mut self, cx: &mut Context<Self>) {
        save_positions_pref(self.persist_path.as_deref(), cx, |prefs| {
            prefs.preview_width = None;
        });
        self.sync_preview_width_from_state(cx);
        cx.notify();
    }

    fn sync_preview_width_from_state(&mut self, cx: &mut Context<Self>) {
        self.saved_view
            .update(cx, |v, cx| v.reload_preview_width(cx));
        self.decisions_view
            .update(cx, |v, cx| v.reload_preview_width(cx));
        self.similar_view
            .update(cx, |v, cx| v.reload_preview_width(cx));
    }

    pub fn saved_view(&self) -> &Entity<SavedPositionsView> {
        &self.saved_view
    }

    pub fn decisions_view(&self) -> &Entity<DecisionSearchView> {
        &self.decisions_view
    }

    pub fn similar_view(&self) -> &Entity<SimilarPositionsView> {
        &self.similar_view
    }

    /// Focuses the primary search/filter input of the active Positions sub-view (`⌘F`).
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_sub_view {
            PositionsSubView::SavedPositions => {
                self.saved_view
                    .update(cx, |view, cx| view.focus_search(window, cx));
            }
            PositionsSubView::DecisionSearch => {
                self.decisions_view
                    .update(cx, |view, cx| view.focus_search(window, cx));
            }
            PositionsSubView::SimilarPositions => {
                self.similar_view
                    .update(cx, |view, cx| view.focus_search(window, cx));
            }
        }
    }

    fn sync_sub_view_visibility(&mut self, cx: &mut Context<Self>) {
        let vis = self.visible;
        let active = self.active_sub_view;
        self.saved_view.update(cx, |v, cx| {
            v.set_visible(vis && active == PositionsSubView::SavedPositions, cx);
        });
        self.decisions_view.update(cx, |v, cx| {
            v.set_visible(vis && active == PositionsSubView::DecisionSearch, cx);
        });
        self.similar_view.update(cx, |v, cx| {
            v.set_visible(vis && active == PositionsSubView::SimilarPositions, cx);
        });
    }
}

impl Render for PositionsWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let ent = cx.entity();

        let nav_items = vec![
            TextNavItem::new(
                PositionsSubView::SavedPositions.id(),
                I18n::t(locale, "workspace", "saved"),
            )
            .element_id("positions-tab-saved"),
            TextNavItem::new(
                PositionsSubView::DecisionSearch.id(),
                I18n::t(locale, "workspace", "all"),
            )
            .element_id("positions-tab-decisions"),
            TextNavItem::new(
                PositionsSubView::SimilarPositions.id(),
                I18n::t(locale, "position-browser", "similar"),
            )
            .element_id("positions-tab-similar"),
        ];

        let nav = TextNavBar::new("positions-sub-nav", nav_items)
            .active(Some(self.active_sub_view.id()))
            .density(TextNavDensity::Inline)
            .palette(p)
            .on_select(move |id, _, cx| {
                if let Some(next) = PositionsSubView::from_id(id) {
                    ent.update(cx, |ws, cx| ws.select_sub_view(next, cx));
                }
            });

        let active_body = match self.active_sub_view {
            PositionsSubView::SavedPositions => self.saved_view.clone().into_any_element(),
            PositionsSubView::DecisionSearch => self.decisions_view.clone().into_any_element(),
            PositionsSubView::SimilarPositions => self.similar_view.clone().into_any_element(),
        };

        let ent_new = cx.entity();
        div()
            .id("positions-workspace-root")
            .test_support()
            .v_flex()
            .gap(px(10.0))
            .size_full()
            .p(px(14.0))
            .bg(p.bg)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(8.0))
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(20.0))
                            .child(div().text_page().text_color(p.text).child(I18n::t(
                                locale,
                                "position-browser",
                                "title",
                            )))
                            .child(nav),
                    )
                    .child(self.study_actions(locale, p, cx))
                    .child(
                        ActionButton::new("saved-new-position")
                            .icon(ActionIconName::Add)
                            .label(I18n::t(locale, "position-editor", "new"))
                            .primary()
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                ent_new.update(cx, |ws, cx| {
                                    ws.open_new_position_editor(window, cx);
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .id("positions-workspace-body")
                    .test_support()
                    .v_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(active_body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::columns::{
        DEFAULT_SAVED_VISIBLE_COLUMNS, DecisionTableColumn, POSITION_SELECTION_LIMIT,
        SavedDataColumn, SavedPositionColumn, SavedTableLayout, effective_sort_direction,
        toggle_position_selection, toggled_sort_direction,
    };
    use super::decision_search::{DecisionFilterDraft, DecisionHitRow};
    use super::practice_board::CheckerPracticeDraft;
    use super::practice_chart::{
        ChartLayout, POINT_HIT_RADIUS_PX, ROLLING_WINDOWS, inner_plot_bounds, map_norm_point,
        step_selected_index,
    };
    use super::saved_positions::{SavedFilterDraft, SavedSearchesState, clone_saved_filter};
    use super::similar_positions::{
        PendingPracticeSummaryPayload, PendingSimilarPracticeQueue, clone_practice_summary,
    };
    use super::*;
    use crate::configure_app;
    use chrono::{Duration, TimeZone, Utc};
    use gpui_kit::{Bounds, SharedString, WindowBounds, WindowOptions, point, size};
    use gpui_kit::{component::WindowExt, test::TestWindowExt};

    fn desktop_window_options() -> WindowOptions {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(1600.0), px(1000.0)),
            ))),
            ..WindowOptions::default()
        }
    }
    use neondojo::domain_error::{DomainError, ErrorKind};
    use neondojo::model::{MatchSummary, MoveSeverity};
    use neondojo::position_browser::{
        PositionAnalysisState, PositionBrowserDirection, PositionBrowserHit, PositionBrowserSort,
        PositionFilterDefinition, PositionNativeError, SavedPositionFilter,
    };
    use neondojo::recurring_mistakes::{LossDirection, MistakeReference};
    use neondojo::similar_positions::{SimilarHit, SimilarPracticeSummary};
    use neondojo_rules::backgammon::initial_board;
    use std::sync::{Arc, Mutex};
    use tempfile::tempdir;
    use uuid::Uuid;

    pub(super) fn sample_position(id: Uuid, match_uuid: Uuid, game_no: i32, ply: i32) -> Position {
        Position {
            cube_enabled: Some(true),
            id,
            match_uuid,
            ordinal: ply,
            game_no,
            ply,
            player: 0,
            dice: vec![3, 1],
            board: initial_board().to_vec(),
            position_id: "4HPwATDgc/ABMA".into(),
            gnubg_match_id: "cAkAAAAAAAAA".into(),
            notation: "8/5 6/5".into(),
        }
    }

    fn sample_saved_hit(
        pos_id: Uuid,
        match_id: Uuid,
        source_available: bool,
    ) -> PositionBrowserHit {
        PositionBrowserHit {
            position: sample_position(pos_id, match_id, 2, 7),
            match_info: MatchSummary {
                id: match_id,
                source_available,
                manual_position: false,
                filename: "club.xg".into(),
                format: "xg".into(),
                white: "Alice".into(),
                black: "Bob".into(),
                match_length: 7,
                position_count: 100,
                created_at: Utc::now(),
            },
            source_available,
            match_no: 42,
            database_id: Uuid::new_v4(),
            database_name: "Main".into(),
            display_name: "Alice vs Bob".into(),
            tournament: Some("Spring Open".into()),
            round: Some("R3".into()),
            white_score: Some(3),
            black_score: Some(2),
            crawford: Some(false),
            cube_value: Some(2),
            cube_owner: Some(0),
            tags: vec!["opening".into()],
            notes: vec![],
            card_ready: true,
            decks: vec![],
            native_error: Some(PositionNativeError {
                job_id: Some(Uuid::new_v4()),
                analysis_id: "job:test".into(),
                imported_analysis_id: None,
                engine: "gnubg".into(),
                plies: Some(3),
                depth: Some("3-ply".into()),
                equity_loss: 0.085,
                severity: MoveSeverity::Blunder,
            }),
        }
    }

    fn sample_decision_hit(checker: bool) -> DecisionHitRow {
        let match_id = Uuid::new_v4();
        let pos_id = if checker { Uuid::new_v4() } else { Uuid::nil() };
        DecisionHitRow {
            reference: MistakeReference {
                job_id: Some(Uuid::new_v4()),
                imported_analysis_id: None,
                game_no: 3,
                decision_no: 14,
            },
            kind: if checker {
                "checker".into()
            } else {
                "cube_offer".into()
            },
            position: sample_position(pos_id, match_id, 3, 14),
            players: ["Alice".into(), "Bob".into()],
            engine: "gnubg".into(),
            plies: Some(3),
            depth: Some("3-ply".into()),
            method: None,
            source: Some("native".into()),
            game_plan: GamePlan::Opening,
            mistake_kind: Some(if checker {
                MistakeKind::Checker
            } else {
                MistakeKind::MissedDouble
            }),
            played: if checker {
                "13/10 24/23".into()
            } else {
                "no double".into()
            },
            best: if checker {
                "8/5 6/5".into()
            } else {
                "double".into()
            },
            equity_loss: 0.092,
            match_length: 7,
            away: Some([4, 5]),
            crawford: false,
            cube_value: 1,
            cube_owner: None,
            practicable: true,
            theme: None,
            theme_notes: Vec::new(),
            played_on: None,
        }
    }

    fn sample_practice_summary(
        id: Uuid,
        minutes_offset: i64,
        avg_loss: f64,
        is_retry: bool,
    ) -> SimilarPracticeSummary {
        let base = Utc.with_ymd_and_hms(2026, 5, 1, 10, 0, 0).unwrap();
        SimilarPracticeSummary {
            id,
            completed_at: base + Duration::minutes(minutes_offset),
            total_positions: 10,
            scored_moves: 10,
            missed_moves: if avg_loss > 0.0 { 3 } else { 0 },
            total_equity_loss: avg_loss * 10.0,
            average_equity_loss: avg_loss,
            is_retry,
        }
    }

    #[test]
    fn selection_cap_enforces_200_limit_across_pages() {
        let page1: Vec<Uuid> = (0..120).map(|_| Uuid::new_v4()).collect();
        let page2: Vec<Uuid> = (0..120).map(|_| Uuid::new_v4()).collect();

        let sel = toggle_position_selection(&[], &page1, true, POSITION_SELECTION_LIMIT);
        assert_eq!(sel.len(), 120);

        let sel = toggle_position_selection(&sel, &page2, true, POSITION_SELECTION_LIMIT);
        assert_eq!(sel.len(), POSITION_SELECTION_LIMIT);
        assert_eq!(sel[0], page1[0]);
        assert_eq!(sel[119], page1[119]);
        assert_eq!(sel[120], page2[0]);
        assert_eq!(sel[199], page2[79]);

        // Unchecking a subset removes only those items while keeping order.
        let sel = toggle_position_selection(&sel, &page1[0..20], false, POSITION_SELECTION_LIMIT);
        assert_eq!(sel.len(), 180);
        assert_eq!(sel[0], page1[20]);
    }

    #[test]
    fn default_saved_columns_match_shared_options() {
        let ids: Vec<&str> = DEFAULT_SAVED_VISIBLE_COLUMNS
            .iter()
            .map(|column| column.id())
            .collect();
        assert_eq!(ids, neondojo_rules::options::default_position_columns());
    }

    #[test]
    fn saved_columns_13_prefs_persist_and_guard_last_column() {
        assert_eq!(SavedPositionColumn::CONTENT_COLUMNS.len(), 13);
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("ui-state.json");

        let mut layout = SavedTableLayout::default();
        assert_eq!(layout.visible_columns, DEFAULT_SAVED_VISIBLE_COLUMNS);
        assert!(!layout.show_played);
        assert!(
            !layout
                .active_columns()
                .contains(&SavedPositionColumn::PlayedMove)
        );

        // Enable played move, add Decks column, resize Origin, clamp under min
        layout.show_played = true;
        assert!(layout.toggle_column(SavedDataColumn::Decks, true));
        assert!(
            layout
                .active_columns()
                .contains(&SavedPositionColumn::PlayedMove)
        );
        assert!(
            layout
                .active_columns()
                .contains(&SavedPositionColumn::Decks)
        );
        layout.set_width(SavedPositionColumn::Origin, 40); // below min 112
        assert_eq!(layout.width_for(SavedPositionColumn::Origin), 112);
        layout.set_width(SavedPositionColumn::Origin, 310);
        assert_eq!(layout.width_for(SavedPositionColumn::Origin), 310);

        // Save to LocalUiState::positions and reload from disk
        let mut local = LocalUiState::default();
        layout
            .save_to_local_state(&mut local, Some(&path))
            .expect("debounced save");
        LocalUiState::flush_pending_saves();
        let reloaded_local = LocalUiState::load_or_default(&path);
        let restored = SavedTableLayout::from_prefs(&reloaded_local.positions);
        assert_eq!(restored, layout);
        assert!(restored.show_played);
        assert_eq!(restored.width_for(SavedPositionColumn::Origin), 310);

        // Never allow hiding the final visible column
        let mut single = SavedTableLayout::default();
        for &col in DEFAULT_SAVED_VISIBLE_COLUMNS.iter().skip(1) {
            assert!(single.toggle_column(col, false));
        }
        assert_eq!(single.visible_columns.len(), 1);
        assert!(!single.toggle_column(single.visible_columns[0], false));
        assert_eq!(single.visible_columns.len(), 1);

        // Sort direction defaults (Loss -> Desc, others -> Asc) and toggles
        assert_eq!(
            effective_sort_direction(PositionBrowserSort::Loss, None),
            PositionBrowserDirection::Desc
        );
        assert_eq!(
            effective_sort_direction(PositionBrowserSort::Match, None),
            PositionBrowserDirection::Asc
        );
        assert_eq!(
            toggled_sort_direction(PositionBrowserSort::Match, None, PositionBrowserSort::Match),
            PositionBrowserDirection::Desc
        );
    }

    #[test]
    fn saved_filter_draft_validates_all_4_groups_and_builds_chips() {
        let mut draft = SavedFilterDraft {
            match_name: "Open Final".into(),
            game_plan: Some(GamePlan::Priming),
            die1: "6".into(),
            die2: "1".into(),
            cube_value: "4".into(),
            analysis_state: Some(PositionAnalysisState::Ready),
            min_loss: "0,020".into(),
            tag: "blitz".into(),
            ..SavedFilterDraft::default()
        };

        let def = draft.to_definition().expect("valid 4-group filter");
        assert_eq!(def.die1, Some(1)); // normalized ascending
        assert_eq!(def.die2, Some(6));
        assert_eq!(def.cube_value, Some(4));
        assert_eq!(def.min_loss, Some(0.02));
        assert_eq!(def.game_plan, Some(GamePlan::Priming));

        let chips = draft.build_chips(Locale::En, &[]);
        assert!(chips.iter().any(|c| c.id.as_ref() == "match_name"));
        assert!(chips.iter().any(|c| c.id.as_ref() == "game_plan"));
        assert!(chips.iter().any(|c| c.id.as_ref() == "dice"));
        assert!(chips.iter().any(|c| c.id.as_ref() == "analysis_state"));
        assert!(chips.iter().any(|c| c.id.as_ref() == "tag"));

        // Removing dice chip clears both die1 and die2
        draft.remove_key("dice");
        assert!(draft.die1.is_empty() && draft.die2.is_empty());

        // Non-power-of-two cube is rejected
        draft.cube_value = "3".into();
        assert!(draft.to_definition().is_none());
    }

    #[test]
    fn saved_search_409_conflict_and_undo_delete_state() {
        let mut state = SavedSearchesState::default();
        let saved = SavedPositionFilter {
            id: Uuid::new_v4(),
            name: "Blunders".into(),
            definition: PositionFilterDefinition::default(),
            version: 3,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            database_missing: false,
        };
        let saved_id = saved.id;
        state.upsert_saved(clone_saved_filter(&saved));
        assert_eq!(state.active_id, Some(saved_id));

        // Simulate a revision conflict
        let conflict = DomainError::new(
            ErrorKind::Conflict,
            "Position filter was changed; reload before saving",
        );
        state.record_error(Locale::En, &conflict);
        assert!(state.conflict_error.is_some());
        assert!(state.error.is_none());

        // Delete captures item for Undo
        state.apply_deleted(saved);
        assert!(state.items.is_empty());
        assert!(state.active_id.is_none());
        assert_eq!(state.deleted_undo.as_ref().map(|d| d.id), Some(saved_id));
    }

    #[gpui_kit::test]
    fn shell_activates_positions_on_first_visit(cx: &mut gpui_kit::TestAppContext) {
        use crate::app_context::DesktopAppContext;
        use crate::shell::{AppShell, WorkspaceId};
        use gpui_kit::SharedString;
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            cx.global_mut::<DesktopAppContext>().set_connecting();
            let (window, shell) =
                gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                    cx.new(|cx| AppShell::new(None, window, cx))
                })
                .unwrap();
            cx.update_window(window, |_, window, cx| {
                shell.update(cx, |s, cx| {
                    s.select_workspace(WorkspaceId::Positions, window, cx)
                });
                window.render_frame(cx);
                assert!(window.try_find("saved-positions-empty").is_none());
                let positions = shell.read(cx).positions_workspace().unwrap().clone();
                let saved = positions.read(cx).saved_view().clone();
                // Complete the first read with an empty collection, then reload
                // two bookmarks and verify the preview persists through navigation.
                cx.global_mut::<DesktopAppContext>().connection =
                    crate::app_context::BackendConnectionState::Idle;
                saved.update(cx, |saved, cx| saved.set_items_for_test(vec![], cx));
                window.render_frame(cx);
                assert!(window.find("saved-positions-empty").visible());
                let first = Uuid::new_v4();
                let second = Uuid::new_v4();
                let match_id = Uuid::new_v4();
                saved.update(cx, |saved, cx| {
                    saved.set_items_for_test(
                        vec![
                            sample_saved_hit(first, match_id, false),
                            sample_saved_hit(second, match_id, false),
                        ],
                        cx,
                    )
                });
                window.render_frame(cx);
                assert!(window.find("saved-positions-preview-pane").visible());
                assert_eq!(
                    saved.read(cx).active_preview().map(|h| h.position.id),
                    Some(first)
                );
                window.click(SharedString::from(format!("saved-row-{second}")), cx);
                shell.update(cx, |s, cx| {
                    s.select_workspace(WorkspaceId::Analysis, window, cx);
                    s.select_workspace(WorkspaceId::Positions, window, cx);
                });
                window.render_frame(cx);
                assert_eq!(
                    saved.read(cx).active_preview().map(|h| h.position.id),
                    Some(second)
                );
                assert!(
                    shell
                        .read(cx)
                        .positions_workspace()
                        .unwrap()
                        .read(cx)
                        .visible
                );
            })
            .unwrap();
            assert_eq!(
                WorkspaceId::Positions.localized_label(Locale::En),
                "Positions"
            );
            assert_eq!(
                WorkspaceId::Positions.localized_label(Locale::De),
                "Positionen"
            );
            assert_eq!(I18n::t(Locale::En, "workspace", "saved"), "Saved positions");
        });
    }

    #[test]
    fn decision_search_open_analysis_event_covers_both_checker_and_cube() {
        let checker = sample_decision_hit(true);
        let cube = sample_decision_hit(false);

        match checker.to_open_analysis_event() {
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                match_id,
                game_no,
                position_id,
                decision_no,
            }) => {
                assert_eq!(match_id, checker.position.match_uuid);
                assert_eq!(game_no, Some(3));
                assert_eq!(position_id, Some(checker.position.id));
                assert_eq!(decision_no, None);
            }
            other => panic!("unexpected event for checker hit: {other:?}"),
        }

        match cube.to_open_analysis_event() {
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                match_id,
                game_no,
                position_id,
                decision_no,
            }) => {
                assert_eq!(match_id, cube.position.match_uuid);
                assert_eq!(game_no, Some(3));
                assert_eq!(position_id, None);
                assert_eq!(decision_no, Some(14));
            }
            other => panic!("unexpected event for cube hit: {other:?}"),
        }

        // Imported missed doubles may carry the following checker position's UUID.
        let mut missed_double = cube;
        missed_double.position.id = Uuid::new_v4();
        assert!(matches!(
            missed_double.to_open_analysis_event(),
            Some(WorkspaceEvent::OpenMatchInAnalysis {
                position_id: None,
                decision_no: Some(14),
                ..
            })
        ));

        // Draft filter inherits profile error loss when min_loss is None
        let draft = DecisionFilterDraft {
            player: "Alice".into(),
            ..DecisionFilterDraft::default()
        };
        let q = draft
            .to_query(0.025, LossDirection::Desc, 1, 50)
            .expect("valid decision query");
        assert_eq!(q.min_loss, Some(0.025));
    }

    #[test]
    fn checker_practice_draft_computes_legal_turns_steps_swap_and_arrows() {
        let pos = sample_position(Uuid::new_v4(), Uuid::new_v4(), 1, 1);
        let mut draft = CheckerPracticeDraft::from_position(&pos);
        assert!(draft.turn_error.is_none());
        assert!(!draft.is_forced_pass());
        assert!(!draft.can_submit());
        assert!(draft.can_swap_dice(false));

        let initial_dice = draft.displayed_dice();
        assert!(draft.swap_dice(false));
        assert_eq!(draft.displayed_dice(), [initial_dice[1], initial_dice[0]]);

        // Complete a legal 2-step turn by clicking valid sources
        let src1 = draft.next_points(None)[0];
        assert!(draft.click_point(src1, false));
        assert!(draft.can_undo());
        let src2 = draft.next_points(None)[0];
        assert!(draft.click_point(src2, false));
        assert!(draft.can_submit());

        // Project both Your Move and Best Play arrows
        let played_preview = draft.project_draft_preview();
        assert!(played_preview.is_ok());
        assert_eq!(played_preview.steps().map(|s| s.len()), Some(2));

        let best_preview = draft.project_notation_preview("8/5 6/5");
        assert!(best_preview.is_ok());
        assert_eq!(best_preview.steps().map(|s| s.len()), Some(2));

        assert!(draft.undo_step());
        assert!(!draft.can_submit());
    }

    #[test]
    fn similar_practice_retry_queue_persists_in_local_ui_state() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("ui-state.json");

        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        let p1 = PendingPracticeSummaryPayload {
            id: id1,
            completed_at: Utc.with_ymd_and_hms(2026, 5, 1, 12, 0, 0).unwrap(),
            total_positions: 5,
            losses: vec![0.0, 0.04, 0.0, 0.12, 0.0],
            is_retry: false,
        };
        let p2 = PendingPracticeSummaryPayload {
            id: id2,
            completed_at: Utc.with_ymd_and_hms(2026, 5, 1, 12, 5, 0).unwrap(),
            total_positions: 2,
            losses: vec![0.0, 0.02],
            is_retry: true,
        };

        let mut local = LocalUiState::default();
        let origin = Some(crate::local_state::PracticeStore::Library(
            dir.path().join("A"),
        ));
        let mut queue = PendingSimilarPracticeQueue::load_from_local_state(&local, origin.clone());
        queue
            .enqueue(p1.clone(), &mut local, Some(&path))
            .expect("enqueue p1");
        queue
            .enqueue(p2.clone(), &mut local, Some(&path))
            .expect("enqueue p2");
        // Re-enqueue same ID deduplicates
        queue
            .enqueue(p1.clone(), &mut local, Some(&path))
            .expect("dedup p1");
        assert_eq!(queue.entries.len(), 2);
        assert_eq!(
            local
                .study
                .pending_similar_practice
                .iter()
                .map(|e| e.id)
                .collect::<Vec<_>>(),
            vec![id2, id1]
        );

        // Reload from disk and verify intact recovery
        LocalUiState::flush_pending_saves();
        let reloaded_local = LocalUiState::load_or_default(&path);
        // Open B and complete a retry there. A's pending rounds must survive the switch.
        let mut reloaded_local = reloaded_local;
        let mut other = PendingSimilarPracticeQueue::load_from_local_state(
            &reloaded_local,
            Some(crate::local_state::PracticeStore::Library(
                dir.path().join("B"),
            )),
        );
        assert!(other.entries.is_empty());
        other
            .enqueue(p1.clone(), &mut reloaded_local, None)
            .unwrap();
        other.remove(id1, &mut reloaded_local, None).unwrap();
        let mut recovered =
            PendingSimilarPracticeQueue::load_from_local_state(&reloaded_local, origin.clone());
        assert_eq!(recovered.entries.len(), 2);
        assert_eq!(recovered.entries[0].id, id2);
        assert_eq!(recovered.entries[1].id, id1);

        // Remove on successful backend save
        let mut local2 = reloaded_local;
        recovered
            .remove(id1, &mut local2, Some(&path))
            .expect("remove id1");
        LocalUiState::flush_pending_saves();
        let final_local = LocalUiState::load_or_default(&path);
        let final_queue = PendingSimilarPracticeQueue::load_from_local_state(&final_local, origin);
        assert_eq!(final_queue.entries.len(), 1);
        assert_eq!(final_queue.entries[0].id, id2);
    }

    #[test]
    fn practice_chart_single_round_tick_shows_local_time_with_seconds() {
        let round = sample_practice_summary(Uuid::new_v4(), 0, 0.018, false);
        let completed = round.completed_at.with_timezone(&chrono::Local);
        let chart = ChartLayout::compute(&[round], 5).unwrap();
        for locale in [Locale::En, Locale::De] {
            assert_eq!(
                chart.date_ticks(locale),
                vec![(
                    0.5,
                    neondojo_i18n::format_datetime_medium_with_seconds(locale, completed)
                )]
            );
        }
    }

    #[test]
    fn similar_practice_chart_geometry_rolling_windows_and_hit_test() {
        // Input arrives newest first; layout reverses chronologically.
        let r3 = sample_practice_summary(Uuid::new_v4(), 60, 0.030, false);
        let r2_retry = sample_practice_summary(Uuid::new_v4(), 30, 0.010, true);
        let r1 = sample_practice_summary(Uuid::new_v4(), 0, 0.090, false);

        let r3_id = r3.id;
        let r2_id = r2_retry.id;
        let r1_id = r1.id;
        let layout = ChartLayout::compute(&[r3, r2_retry, r1], ROLLING_WINDOWS[0])
            .expect("non-empty chart layout");
        assert_eq!(layout.points.len(), 3);
        assert_eq!(layout.points[0].id, r1_id);
        assert_eq!(layout.points[1].id, r2_id);
        assert_eq!(layout.points[2].id, r3_id);
        assert!((layout.points[0].norm_x - 0.0).abs() < 1e-5);
        assert!((layout.points[1].norm_x - 0.5).abs() < 1e-5);
        assert!((layout.points[2].norm_x - 1.0).abs() < 1e-5);

        // Rolling average excludes retry rounds: mean([0.090, 0.030]) = 0.060
        assert!(layout.show_trend);
        assert_eq!(layout.initial_indices, vec![0, 2]);
        assert!(layout.points[1].rolling_average.is_none());
        let avg_last = layout.points[2]
            .rolling_average
            .expect("initial rolling mean");
        assert!((avg_last - 0.060).abs() < 1e-6);

        // Nice Y axis ceiling for 0.090 -> 0.090 (unit 0.01)
        assert!((layout.axis_max - 0.090).abs() < 1e-6);

        // Screen-space hit-test selects the exact point
        let plot = inner_plot_bounds(Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(500.0), px(200.0)),
        });
        let p1_screen = map_norm_point(plot, layout.points[1].norm_x, layout.points[1].norm_y);
        assert_eq!(
            layout.hit_test_point(plot, p1_screen, POINT_HIT_RADIUS_PX),
            Some(1)
        );
        assert_eq!(
            layout.hit_test_point(plot, point(px(0.0), px(0.0)), 4.0),
            None
        );

        // Keyboard index stepping
        assert_eq!(step_selected_index(3, 2, "left"), Some(1));
        assert_eq!(step_selected_index(3, 1, "right"), Some(2));
        assert_eq!(step_selected_index(3, 2, "home"), Some(0));
        assert_eq!(step_selected_index(3, 0, "end"), Some(2));
    }

    fn assert_result_table(
        window: &mut Window,
        id: &'static str,
        head_id: &'static str,
        row_id: String,
    ) {
        use gpui_kit::Role;
        assert_eq!(window.find(id).role(), Some(Role::Table));
        let mut table = window.within(id);
        assert_eq!(table.find(head_id).role(), Some(Role::Row));
        assert_eq!(
            table.within(head_id).find(("heading", 1_usize)).role(),
            Some(Role::ColumnHeader)
        );
        let row_id = SharedString::from(row_id);
        assert_eq!(table.find(row_id.clone()).role(), Some(Role::Row));
        assert_eq!(
            table.within(row_id).find(("cell", 1_usize)).role(),
            Some(Role::Cell)
        );
    }

    #[gpui_kit::test]
    fn inspectors_fit_short_and_wide_windows_in_both_languages(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });
        for (width, height, locale) in [
            (1100., 760., Locale::De),
            (1710., 1112., Locale::En),
            (2560., 1440., Locale::De),
        ] {
            let (window, ws) = cx.update(|cx| {
                crate::i18n::set_locale(locale, cx);
                // Each new window inherits the tab last visited in this app.
                cx.global_mut::<LocalUiState>().positions.active_sub_view = None;
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(width), px(height)),
                    ))),
                    ..WindowOptions::default()
                };
                gpui_kit::open_window(options, cx, |window, cx| {
                    cx.new(|cx| PositionsWorkspace::new_with_persist_path(None, window, cx))
                })
                .unwrap()
            });
            cx.update_window(window, |_, window, cx| {
                ws.update(cx, |ws, cx| {
                    ws.set_visible(true, cx);
                    ws.saved_view.update(cx, |v, cx| {
                        v.set_items_for_test(
                            vec![sample_saved_hit(Uuid::new_v4(), Uuid::new_v4(), true)],
                            cx,
                        )
                    });
                    ws.decisions_view.update(cx, |v, cx| {
                        v.set_items_for_test(vec![sample_decision_hit(true)], cx)
                    });
                });
                window.render_frame(cx);
                assert!(window.find("saved-positions-preview-pane").visible());
                assert!(window.find("saved-positions-table-scroll").visible());
                ws.update(cx, |ws, cx| {
                    ws.select_sub_view(PositionsSubView::DecisionSearch, cx)
                });
                window.render_frame(cx);
                assert!(window.find("decision-search-preview-pane").visible());
                assert!(window.find("decision-search-table-scroll").visible());
                assert!(
                    board_height(MAX_PREVIEW_WIDTH, window) <= window.viewport_size().height * 0.46
                );
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    fn selecting_a_checker_emits_one_selection_and_updates_the_preview(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::table::TableEvent;
        let (window, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                cx.new(|cx| DecisionSearchView::new_with_persist_path(None, window, cx))
            })
            .unwrap()
        });
        let checker = sample_decision_hit(true);
        let expected = checker.ref_key();
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        cx.update_window(window, |_, _, cx| {
            view.update(cx, |v, cx| {
                v.set_items_for_test(vec![sample_decision_hit(false), checker], cx)
            });
            let table = view.read(cx).table_state.clone();
            let count = calls.clone();
            cx.subscribe(&table, move |_, event: &TableEvent, _| {
                if let TableEvent::SelectRow(row) = event {
                    assert_eq!(*row, 1);
                    assert_eq!(
                        count.replace(count.get() + 1),
                        0,
                        "selection was echoed back to the table"
                    );
                }
            })
            .detach();
            table.update(cx, |t, cx| t.set_selected_row(1, cx));
        })
        .unwrap();
        cx.update(|cx| {
            assert_eq!(calls.get(), 1);
            assert_eq!(view.read(cx).active_preview_ref_key(), Some(expected));
        });
    }

    #[gpui_kit::test]
    fn practice_visibility_selection_and_return_navigation(cx: &mut gpui_kit::TestAppContext) {
        let (window, ws) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                cx.new(|cx| PositionsWorkspace::new_with_persist_path(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_visible(true, cx);
                ws.select_sub_view(PositionsSubView::DecisionSearch, cx);
                ws.decisions_view.update(cx, |v, cx| {
                    let rows = (0..23)
                        .map(|_| sample_decision_hit(true))
                        .collect::<Vec<_>>();
                    let keys = rows.iter().map(DecisionHitRow::ref_key).collect::<Vec<_>>();
                    v.set_items_for_test(rows, cx);
                    v.toggle_selection(&keys, true, cx);
                    assert_eq!(v.practicable_page_items().len(), 20);
                    assert_eq!(v.batch_ids().len(), 23);
                });
                ws.review_shortcut("blind", window, cx);
                ws.review_shortcut("c", window, cx);
                assert!(ws.pinned.is_some());
            });
            window.render_frame(cx);
            assert!(window.find("decision-reveal").visible());
            assert!(window.try_find("ds-highlight-changes").is_none());
            assert!(window.try_find("ds-preview-theme-pills").is_none());
            window.click("decision-reveal", cx);
            window.render_frame(cx);
            assert!(window.try_find("decision-reveal").is_none());
            window.click("ds-highlight-changes", cx);
            window.render_frame(cx);
            assert_eq!(window.find("ds-highlight-changes").checked(), Some(true));
            ws.update(cx, |ws, cx| {
                ws.review_shortcut("s", window, cx);
                assert_eq!(ws.active_sub_view(), PositionsSubView::SimilarPositions);
                ws.review_shortcut("cmd-[", window, cx);
                assert_eq!(ws.active_sub_view(), PositionsSubView::DecisionSearch);
                ws.decisions_view.update(cx, |v, cx| {
                    assert_eq!(v.selected_keys().len(), 23);
                    v.apply_pattern(
                        decision_search::DecisionFilterDraft {
                            player: "Other".into(),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    assert!(v.selected_keys().is_empty());
                });
            });
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn headless_positions_workspace_switches_all_three_subviews_and_emits_events(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempdir().expect("tempdir");
        let persist_path = dir.path().join("ui-state.json");

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let emitted: Arc<Mutex<Vec<WorkspaceEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emitted_clone = Arc::clone(&emitted);

        let (window, ws) = cx
            .update(|cx| {
                gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                    let entity = cx.new(|cx| {
                        PositionsWorkspace::new_with_persist_path(Some(persist_path), window, cx)
                    });
                    cx.subscribe(&entity, move |_, ev: &WorkspaceEvent, _| {
                        emitted_clone.lock().unwrap().push(ev.clone());
                    })
                    .detach();
                    entity
                })
            })
            .expect("open test window");

        // Populate all 3 sub-views with realistic data and render each headlessly
        let pos_id = Uuid::new_v4();
        let match_id = Uuid::new_v4();
        let saved_hit = sample_saved_hit(pos_id, match_id, false);
        let checker_decision = sample_decision_hit(true);
        let cube_decision = sample_decision_hit(false);
        let similar_hit = SimilarHit {
            position: sample_position(Uuid::new_v4(), Uuid::new_v4(), 1, 5),
            match_name: "Club Final".into(),
            white: "Alice".into(),
            black: "Bob".into(),
            distance: 4,
            equity_loss: Some(0.032),
        };
        let similar_id = similar_hit.position.id;
        let hist_r1 = sample_practice_summary(Uuid::new_v4(), 0, 0.080, false);
        let hist_r2 = sample_practice_summary(Uuid::new_v4(), 15, 0.020, true);
        let hist_r3 = sample_practice_summary(Uuid::new_v4(), 45, 0.040, false);

        let saved_pos = saved_hit.position.clone();
        let hist_r1_id = hist_r1.id;
        let hist_r2_id = hist_r2.id;
        let hist_r3_id = hist_r3.id;

        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_visible(true, cx);
                ws.saved_view().update(cx, |sv, cx| {
                    sv.set_items_for_test(vec![saved_hit], cx);
                    sv.set_filters_expanded(true, cx);
                });
                ws.decisions_view().update(cx, |dv, cx| {
                    dv.set_items_for_test(
                        vec![checker_decision.clone(), cube_decision.clone()],
                        cx,
                    );
                });
                ws.similar_view().update(cx, |sim, cx| {
                    sim.set_source(saved_pos, "Alice vs Bob".into(), cx);
                    sim.set_hits_for_test(vec![similar_hit], cx);
                    sim.set_history_for_test(
                        vec![
                            clone_practice_summary(&hist_r3),
                            clone_practice_summary(&hist_r2),
                            clone_practice_summary(&hist_r1),
                        ],
                        cx,
                    );
                });
            });

            // 1. Saved Positions renders with 4 filter groups & retained badge
            window.render_frame(cx);
            assert!(window.find("saved-positions-workspace").visible());
            assert!(window.find("saved-filter-group-match").visible());
            assert!(window.find("saved-filter-group-position").visible());
            assert!(window.find("saved-filter-group-analysis").visible());
            assert!(window.find("saved-filter-group-notes").visible());
            assert!(window.find("saved-retained-badge").visible());

            assert!(window.find("saved-positions-table-scroll").visible());
            assert!(
                window
                    .find(SharedString::from(format!("saved-row-{pos_id}")))
                    .visible()
            );

            // 2. Switch to All Analyzed Decisions via TextNavBar click
            window.click("positions-tab-decisions", cx);
            window.render_frame(cx);
            assert_eq!(
                ws.read(cx).active_sub_view(),
                PositionsSubView::DecisionSearch
            );
            assert!(window.find("decision-search-workspace").visible());

            let checker_row = format!("ds-row-{}", checker_decision.ref_key());
            let cube_row = SharedString::from(format!("ds-row-{}", cube_decision.ref_key()));
            assert!(window.find("decision-search-table-scroll").visible());
            assert!(
                window
                    .find(SharedString::from(checker_row.clone()))
                    .visible()
            );
            window.click_at(SharedString::from(checker_row), point(px(60.), px(12.)), cx);
            window.render_frame(cx);
            window.press("enter", cx);
            window.press("down", cx);
            window.render_frame(cx);
            assert_eq!(window.find(cube_row).selected(), Some(true));
            window.press("enter", cx);

            window.click("ds-column-picker-btn", cx);
            window.render_frame(cx);
            for &col in super::columns::DEFAULT_DECISION_VISIBLE_COLUMNS {
                if col != DecisionTableColumn::Loss {
                    let id = SharedString::from(format!("ds-col-opt-{}", col.id()));
                    assert_eq!(window.find(id.clone()).checked(), Some(true));
                    window.click(id.clone(), cx);
                    window.render_frame(cx);
                    assert_eq!(window.find(id).checked(), Some(false));
                }
            }
            assert_eq!(window.find("ds-col-opt-loss").disabled(), Some(true));
            window.click("ds-col-opt-loss", cx);
            window.render_frame(cx);
            assert!(window.find("ds-sort-loss").visible());
            window.click("ds-col-show-all", cx);
            window.render_frame(cx);
            assert_eq!(window.find("ds-col-opt-match").checked(), Some(true));
            window.click("ds-col-opt-loss", cx);
            window.render_frame(cx);
            assert_eq!(window.find("ds-col-opt-loss").checked(), Some(false));

            let decisions_ent = ws.read(cx).decisions_view().clone();
            // A rejected page must also retire the previous player's preview and bulk references.
            for failed_page in [
                Err("Search failed".into()),
                Ok(neondojo::recurring_mistakes::DecisionSearchPage {
                    items: vec![serde_json::json!({"kind":"checker"})],
                    total: 1,
                    page: 1,
                    limit: 50,
                }),
            ] {
                decisions_ent.update(cx, |view, cx| {
                    view.set_items_for_test(vec![checker_decision.clone()], cx);
                    let previous = view.begin_search();
                    let current = view.begin_search();
                    view.apply_search_page(current, failed_page, cx);
                    // The earlier page completes after the current failure. It must
                    // preserve the current error and its empty results.
                    view.apply_search_page(
                        previous,
                        Ok(neondojo::recurring_mistakes::DecisionSearchPage {
                            items: vec![],
                            total: 0,
                            page: 1,
                            limit: 50,
                        }),
                        cx,
                    );
                    assert!(view.items().is_empty());
                    assert!(view.practicable_page_items().is_empty());
                });
                window.render_frame(cx);
                assert!(window.find("ds-load-error").visible());
                assert!(window.try_find("ds-preview-open-analysis").is_none());
                window.click("ds-add-page-deck-btn", cx);
                assert!(!window.has_active_dialog(cx));
            }

            // 3. Switch to Similar Positions & Practice via TextNavBar click
            window.click("positions-tab-similar", cx);
            window.render_frame(cx);
            assert_eq!(
                ws.read(cx).active_sub_view(),
                PositionsSubView::SimilarPositions
            );
            assert!(window.find("similar-positions-workspace").visible());
            assert!(window.find("similar-preview-pane").visible());
            assert_result_table(
                window,
                "similar-results-table",
                "similar-results-head",
                format!("similar-row-{similar_id}"),
            );
            // The enlarged board can push the practice history below the fold.
            window.scroll(
                "similar-positions-workspace",
                gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
                cx,
            );
            assert!(window.find("similar-practice-chart").visible());
            assert!(window.find("similar-practice-chart-callout").visible());
            assert_result_table(
                window,
                "similar-history-table",
                "similar-history-head",
                format!("similar-history-row-{hist_r3_id}"),
            );

            // Exercise chart keyboard navigation (Left / Right / Home / End) and window toggle
            let chart = ws.read(cx).similar_view().read(cx).chart().clone();
            chart.update(cx, |c, cx| {
                assert_eq!(c.selected_round_id(), Some(hist_r3_id));
                assert!(c.select_by_key("left", cx));
                assert_eq!(c.selected_round_id(), Some(hist_r2_id));
                assert!(c.select_by_key("home", cx));
                assert_eq!(c.selected_round_id(), Some(hist_r1_id));
                assert!(c.select_by_key("end", cx));
                assert_eq!(c.selected_round_id(), Some(hist_r3_id));
                c.set_rolling_window(10, cx);
                assert_eq!(c.rolling_window(), 10);
            });
            window.render_frame(cx);
        })
        .expect("update window");

        let events = emitted.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[0],
            WorkspaceEvent::OpenMatchInAnalysis {
                position_id: Some(_),
                decision_no: None,
                ..
            }
        ));
        assert!(matches!(
            events[1],
            WorkspaceEvent::OpenMatchInAnalysis {
                position_id: None,
                decision_no: Some(14),
                ..
            }
        ));
    }

    #[gpui_kit::test]
    fn saved_position_filter_radios_apply_on_search(cx: &mut gpui_kit::TestAppContext) {
        let (window, _) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                cx.new(|cx| PositionsWorkspace::new_with_persist_path(None, window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("saved-filter-toggle-more", cx);
            window.render_frame(cx);
            let choices = [
                (
                    "sf-plan-group",
                    6usize,
                    "Anchoring",
                    "filter-chip-remove-game_plan",
                ),
                ("sf-crawford-group", 2, "No", "filter-chip-remove-crawford"),
                (
                    "sf-analysis-group",
                    2,
                    "Missing",
                    "filter-chip-remove-analysis_state",
                ),
            ];
            for (group, index, label, _) in choices {
                assert_eq!(window.within(group).find(0usize).checked(), Some(true));
                if !window.within(group).find(index).visible() {
                    window.scroll(
                        "saved-positions-filters-scroll",
                        gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-500.))),
                        cx,
                    );
                }
                window.within(group).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
            }
            for (_, _, _, chip) in choices {
                assert!(window.try_find(chip).is_none());
            }
            window.scroll(
                "saved-positions-filters-scroll",
                gpui_kit::ScrollDelta::Pixels(point(px(0.), px(500.))),
                cx,
            );
            window.click("saved-filter-search-btn", cx);
            window.render_frame(cx);
            for (_, _, _, chip) in choices {
                assert!(window.find(chip).visible());
            }
            window.click("filter-chip-remove-crawford", cx);
            window.render_frame(cx);
            assert_eq!(
                window.within("sf-crawford-group").find(0usize).checked(),
                Some(true)
            );
            assert_eq!(
                window
                    .within("sf-plan-group")
                    .find_by_label("Anchoring")
                    .checked(),
                Some(true)
            );
            window.click("saved-filter-clear-btn", cx);
            window.render_frame(cx);
            for (group, _, _, chip) in choices {
                assert_eq!(window.within(group).find(0usize).checked(), Some(true));
                assert!(window.try_find(chip).is_none());
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn saved_position_checkboxes_respect_page_selection_limit_and_preview(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                cx.new(|cx| PositionsWorkspace::new_with_persist_path(None, window, cx))
            })
            .unwrap()
        });
        let match_id = Uuid::new_v4();
        let [first, second, third] = std::array::from_fn(|_| Uuid::new_v4());
        let header = "saved-select-page-checkbox";
        let row = |id| SharedString::from(format!("saved-chk-{id}"));
        cx.update_window(window, |_, window, cx| {
            let saved = workspace.read(cx).saved_view().clone();
            saved.update(cx, |view, cx| {
                view.set_items_for_test(
                    vec![
                        sample_saved_hit(first, match_id, false),
                        sample_saved_hit(second, match_id, true),
                        sample_saved_hit(third, match_id, true),
                    ],
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.find("saved-retained-badge").visible());
            window.click(row(second), cx);
            window.render_frame(cx);
            assert!(window.find("saved-retained-badge").visible());
            assert_eq!(saved.read(cx).selected_ids(), &[second]);
            assert_eq!(window.find(header).indeterminate(), Some(true));
            window.click(header, cx);
            window.render_frame(cx);
            assert_eq!(window.find(header).checked(), Some(true));
            window.click(header, cx);
            window.render_frame(cx);
            assert!(saved.read(cx).selected_ids().is_empty());

            let other_page: Vec<_> = (0..POSITION_SELECTION_LIMIT - 1)
                .map(|_| Uuid::new_v4())
                .collect();
            saved.update(cx, |view, cx| view.toggle_selection(&other_page, true, cx));
            window.render_frame(cx);
            window.click(header, cx);
            window.render_frame(cx);
            assert_eq!(
                saved.read(cx).selected_ids().len(),
                POSITION_SELECTION_LIMIT
            );
            assert_eq!(window.find(row(first)).checked(), Some(true));
            assert_eq!(window.find(row(second)).disabled(), Some(true));
            assert_eq!(window.find(header).indeterminate(), Some(true));
            assert_eq!(window.find(header).disabled(), Some(true));
            window.click(row(second), cx);
            window.render_frame(cx);
            assert!(window.find("saved-retained-badge").visible());
            assert!(!saved.read(cx).selected_ids().contains(&second));
            window.click(row(first), cx);
            window.render_frame(cx);
            window.click(row(third), cx);
            assert!(saved.read(cx).selected_ids().contains(&third));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn headless_saved_positions_column_prefs_409_conflict_undo_and_find_similar_routing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempdir().expect("tempdir");
        let persist_path = dir.path().join("ui-state.json");

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let persist_clone = persist_path.clone();
        let (window, ws) = cx
            .update(|cx| {
                gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                    cx.new(|cx| {
                        PositionsWorkspace::new_with_persist_path(Some(persist_clone), window, cx)
                    })
                })
            })
            .expect("open test window");

        let pos_id = Uuid::new_v4();
        let match_id = Uuid::new_v4();
        let hit = sample_saved_hit(pos_id, match_id, true);

        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_visible(true, cx);
                ws.saved_view().update(cx, |sv, cx| {
                    sv.set_items_for_test(vec![hit], cx);
                });
            });
            window.render_frame(cx);

            let checkbox_id = SharedString::from(format!("saved-chk-{pos_id}"));
            window.click(checkbox_id.clone(), cx);
            assert_eq!(window.find(checkbox_id.clone()).checked(), Some(true));
            assert_eq!(ws.read(cx).saved_view().read(cx).selected_ids(), &[pos_id]);
            window.click("saved-select-page-checkbox", cx);
            assert_eq!(window.find(checkbox_id).checked(), Some(false));

            // Toggle "Show played moves" via click & verify persistence on disk
            assert_eq!(
                window.find("saved-show-played-toggle").checked(),
                Some(false)
            );
            window.click("saved-show-played-toggle", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("saved-show-played-toggle").checked(),
                Some(true)
            );
            assert!(ws.read(cx).saved_view().read(cx).table_layout().show_played);

            // Open column picker and toggle "Decks" column
            window.click("saved-column-picker-btn", cx);
            window.render_frame(cx);
            assert!(window.find("saved-column-picker-panel").visible());
            assert_eq!(window.find("saved-col-opt-decks").checked(), Some(false));
            window.click("saved-col-opt-decks", cx);
            window.render_frame(cx);
            assert_eq!(window.find("saved-col-opt-decks").checked(), Some(true));
            assert!(
                ws.read(cx)
                    .saved_view()
                    .read(cx)
                    .table_layout()
                    .visible_columns
                    .contains(&SavedDataColumn::Decks)
            );

            // Resize Origin column via DataTable's native column resize handle.
            window.click("saved-column-picker-btn", cx);
            window.render_frame(cx);
            let header = window.find(("col-header", 1usize)).bounds();
            let handle = point(header.right() - px(1.), header.center().y);
            window.drag(handle, point(handle.x + px(180.), handle.y), cx);
            window.render_frame(cx);
            let width = SavedPositionColumn::Origin.spec().default_width + 180;
            assert_eq!(
                ws.read(cx)
                    .saved_view()
                    .read(cx)
                    .table_state
                    .read(cx)
                    .col_width(1),
                Some(px(width as f32))
            );
        })
        .expect("drag saved column resize");
        cx.update_window(window, |_, window, cx| {
            let width = SavedPositionColumn::Origin.spec().default_width + 180;
            assert_eq!(
                ws.read(cx)
                    .saved_view()
                    .read(cx)
                    .table_layout()
                    .width_for(SavedPositionColumn::Origin),
                width
            );
            let action = SharedString::from(format!("saved-open-{pos_id}"));
            window.scroll(
                "saved-positions-table-scroll",
                gpui_kit::ScrollDelta::Pixels(point(px(-2000.), px(0.))),
                cx,
            );
            window.render_frame(cx);
            assert!(window.find(action).visible());

            // Surface a 409 conflict banner on Saved Searches
            let sv = ws.read(cx).saved_view().clone();
            sv.update(cx, |sv, cx| {
                let conflict = DomainError::new(
                    ErrorKind::Conflict,
                    "Position filter was changed; reload before saving",
                );
                sv.saved_searches_mut().record_error(Locale::En, &conflict);
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.find("saved-search-conflict-banner").visible());

            sv.update(cx, |view, cx| {
                let saved = SavedPositionFilter {
                    id: Uuid::new_v4(),
                    name: "Blunders".into(),
                    definition: PositionFilterDefinition::default(),
                    version: 1,
                    created_at: Utc::now(),
                    updated_at: Utc::now(),
                    database_missing: false,
                };
                view.saved_searches_mut().upsert_saved(saved);
                view.delete_active_saved_search(cx);
            });
            for (locale, message, undo) in [
                (Locale::En, "Search deleted.", "Undo"),
                (Locale::De, "Suche gelöscht.", "Rückgängig"),
                (Locale::En, "Search deleted.", "Undo"),
            ] {
                crate::i18n::set_locale(locale, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.find("saved-search-notice-banner").label(),
                    Some(message)
                );
                assert_eq!(
                    window
                        .within("saved-search-notice-banner")
                        .find(gpui_kit::ElementId::NamedChild(
                            std::sync::Arc::new("saved-search-notice-banner".into()),
                            "banner-retry".into(),
                        ))
                        .label(),
                    Some(undo)
                );
            }

            // Click "Find similar positions" in preview pane -> emits SavedPositionsEvent::FindSimilar
            window.click("saved-preview-find-similar", cx);
        })
        .expect("update window before emit flush");

        // GPUI flushes cx.emit() subscriptions at the outer update boundary.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                ws.read(cx).active_sub_view(),
                PositionsSubView::SimilarPositions
            );
            assert!(window.find("similar-positions-workspace").visible());

            // Switch back to Saved, batch-remove offline, verify Undo banner renders
            window.click("positions-tab-saved", cx);
            window.render_frame(cx);
            let sv = ws.read(cx).saved_view().clone();
            sv.update(cx, |sv, cx| {
                sv.batch_remove(vec![pos_id], cx);
            });
            window.render_frame(cx);
            assert!(window.find("saved-undo-remove-banner").visible());
        })
        .expect("update window after emit flush");

        // Confirm column preferences persisted atomically to tempdir ui-state.json
        LocalUiState::flush_pending_saves();
        let reloaded = LocalUiState::load_or_default(&persist_path);
        assert!(reloaded.positions.show_played);
        assert!(
            reloaded
                .positions
                .visible_columns
                .iter()
                .any(|c| c == "decks")
        );
    }

    #[gpui_kit::test]
    async fn headless_similar_positions_filter_toggles_pending_retry_and_chart_window(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempdir().expect("tempdir");
        let persist_path = dir.path().join("ui-state.json");

        // Seed a persisted pending failed-save round in LocalUiState before mounting
        let pending_id = Uuid::new_v4();
        let pending_payload = PendingPracticeSummaryPayload {
            id: pending_id,
            completed_at: Utc.with_ymd_and_hms(2026, 5, 2, 14, 0, 0).unwrap(),
            total_positions: 4,
            losses: vec![0.0, 0.05, 0.0, 0.03],
            is_retry: false,
        };
        let mut initial_state = LocalUiState::default();
        let bootstrap = crate::app_context::resolve_bootstrap_from_path(
            &dir.path().join("bootstrap.json"),
            &[],
        );
        let store = crate::local_state::PracticeStore::configured(&bootstrap);
        assert!(store.is_some());
        let mut q = PendingSimilarPracticeQueue::load_from_local_state(&initial_state, store);
        q.enqueue(pending_payload, &mut initial_state, Some(&persist_path))
            .expect("seed pending retry queue");
        LocalUiState::flush_pending_saves();

        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(initial_state, false, cx);
            cx.global_mut::<crate::app_context::DesktopAppContext>()
                .bootstrap = bootstrap;
        });

        let (window, ws) = cx
            .update(|cx| {
                gpui_kit::open_window(desktop_window_options(), cx, |window, cx| {
                    cx.new(|cx| {
                        PositionsWorkspace::new_with_persist_path(Some(persist_path), window, cx)
                    })
                })
            })
            .expect("open test window");

        let source_pos = sample_position(Uuid::new_v4(), Uuid::new_v4(), 1, 3);
        let h1 = sample_practice_summary(Uuid::new_v4(), 0, 0.050, false);
        let h2 = sample_practice_summary(Uuid::new_v4(), 20, 0.025, false);

        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.set_visible(true, cx);
                ws.open_similar_for_position(source_pos, "Practice Match".into(), cx);
                ws.similar_view().update(cx, |sim, cx| {
                    sim.set_history_for_test(vec![h2, h1], cx);
                });
            });
            window.render_frame(cx);

            // Pending retry queue recovered from LocalUiState::study.pending_similar_practice
            assert_eq!(
                ws.read(cx)
                    .similar_view()
                    .read(cx)
                    .pending_queue()
                    .entries
                    .len(),
                1
            );
            assert!(window.find("similar-pending-retry-btn").visible());

            let filter_ids = [
                "similar-toggle-same-dice",
                "similar-toggle-same-score",
                "similar-toggle-same-cube",
                "similar-toggle-current-match",
            ];
            let mut expected = [false; 4];
            for id in filter_ids {
                assert_eq!(window.find(id).checked(), Some(false));
            }
            for checked in [true, false] {
                for (i, id) in filter_ids.iter().enumerate() {
                    window.click(*id, cx);
                    window.render_frame(cx);
                    expected[i] = checked;
                    let query = ws.read(cx).similar_view().read(cx).filters().to_query();
                    assert_eq!(
                        [
                            query.same_dice,
                            query.same_score,
                            query.same_cube,
                            query.include_current_match
                        ],
                        expected
                    );
                    for (id, state) in filter_ids.iter().zip(expected) {
                        assert_eq!(window.find(*id).checked(), Some(state));
                    }
                }
            }

            let windows = "similar-chart-window";
            let chart = ws.read(cx).similar_view().read(cx).chart().clone();
            let selected_round = chart.read(cx).selected_round_id();
            assert_eq!(
                window.within(windows).find_by_label("5 rounds").checked(),
                Some(true)
            );
            for (index, size) in [(1usize, 10), (2, 20), (0, 5)] {
                window.within(windows).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window
                        .within(windows)
                        .find_by_label(&format!("{size} rounds"))
                        .checked(),
                    Some(true)
                );
                assert_eq!(chart.read(cx).rolling_window(), size);
                assert_eq!(chart.read(cx).selected_round_id(), selected_round);
            }
            chart.update(cx, |view, cx| {
                view.set_items(
                    vec![
                        sample_practice_summary(Uuid::new_v4(), 20, 0.025, true),
                        sample_practice_summary(Uuid::new_v4(), 0, 0.050, false),
                    ],
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find(windows).is_none());
            window.click("similar-empty-next", cx);
            window.render_frame(cx);
            let filters = ws.read(cx).similar_view().read(cx).filters();
            assert!(filters.include_current_match);
            assert!(!filters.same_cube && !filters.same_dice && !filters.same_score);
            window.click("similar-empty-next", cx);
        })
        .expect("update window");
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(
                ws.read(cx).active_sub_view(),
                PositionsSubView::SavedPositions
            )
        });
    }

    #[gpui_kit::test]
    async fn positions_sort_headers_are_visible_and_clickable(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};

        let (window, ws) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(LocalUiState::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PositionsWorkspace::new(window, cx))
                })
            })
            .expect("open positions window");

        let pos_id = Uuid::new_v4();
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.saved_view().update(cx, |saved, cx| {
                    saved.set_items_for_test(
                        vec![sample_saved_hit(pos_id, Uuid::new_v4(), true)],
                        cx,
                    );
                });
            });
            window.render_frame(cx);
            assert!(window.find("saved-sort-Game").visible());
            window.click("saved-sort-Game", cx);
            window.render_frame(cx);
            assert_eq!(
                ws.read(cx).saved_view().read(cx).definition.sort,
                neondojo::position_browser::PositionBrowserSort::Game
            );
        })
        .expect("positions sort header test");
    }

    #[gpui_kit::test]
    async fn saved_positions_keyboard_nav_syncs_table_row_and_space_toggles_selection(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{WindowOptions, test::TestWindowExt};

        let (window, ws) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(LocalUiState::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PositionsWorkspace::new_with_persist_path(None, window, cx))
                })
            })
            .expect("open positions window");

        let id1 = Uuid::new_v4();
        let id2 = Uuid::new_v4();
        let m_id = Uuid::new_v4();
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.saved_view().update(cx, |saved, cx| {
                    saved.set_items_for_test(
                        vec![
                            sample_saved_hit(id1, m_id, true),
                            sample_saved_hit(id2, m_id, true),
                        ],
                        cx,
                    );
                });
            });
            window.render_frame(cx);
            window.click_at(
                SharedString::from(format!("saved-row-{id1}")),
                point(px(60.), px(12.)),
                cx,
            );
            window.render_frame(cx);
            window.press("down", cx);
            window.render_frame(cx);

            let saved = ws.read(cx).saved_view().read(cx);
            assert_eq!(saved.active_preview_id(), Some(id2));
            assert_eq!(saved.table_state.read(cx).selected_row(), Some(1));

            window.press("space", cx);
            window.render_frame(cx);
            assert_eq!(ws.read(cx).saved_view().read(cx).selected_ids(), &[id2]);

            window.press("k", cx);
            window.render_frame(cx);
            let saved = ws.read(cx).saved_view().read(cx);
            assert_eq!(saved.active_preview_id(), Some(id1));
            assert_eq!(saved.table_state.read(cx).selected_row(), Some(0));
        })
        .expect("saved keyboard nav test");
    }

    #[gpui_kit::test]
    async fn positions_prefs_persist_sub_view_decision_columns_and_focus_keeps_similar(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::WindowOptions;

        let dir = tempdir().unwrap();
        let state_path = dir.path().join("ui-state.json");
        let (window, ws) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(LocalUiState::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| {
                        PositionsWorkspace::new_with_persist_path(
                            Some(state_path.clone()),
                            window,
                            cx,
                        )
                    })
                })
            })
            .expect("open positions window");

        cx.update_window(window, |_, window, cx| {
            // Switch to Similar and verify focus_search stays on Similar (no snap-back to Saved)
            ws.update(cx, |ws, cx| {
                ws.select_sub_view(PositionsSubView::SimilarPositions, cx);
                ws.focus_search(window, cx);
            });
            assert_eq!(
                ws.read(cx).active_sub_view(),
                PositionsSubView::SimilarPositions
            );
            assert_eq!(
                cx.global::<LocalUiState>()
                    .positions
                    .active_sub_view
                    .as_deref(),
                Some("similar")
            );

            // Toggle a Decision Search column and verify persistence in LocalUiState::positions
            ws.update(cx, |ws, cx| {
                ws.select_sub_view(PositionsSubView::DecisionSearch, cx);
                ws.decisions_view().update(cx, |ds, cx| {
                    assert!(
                        ds.table_layout
                            .toggle_column(DecisionTableColumn::Theme, true)
                    );
                    ds.persist_table_preferences(cx);
                });
            });
            let prefs = &cx.global::<LocalUiState>().positions;
            assert_eq!(prefs.active_sub_view.as_deref(), Some("decisions"));
            assert!(prefs.decision_visible_columns.iter().any(|c| c == "theme"));
        })
        .expect("positions persistence test");
    }
}
