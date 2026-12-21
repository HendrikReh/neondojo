//! Complete native GPUI Analysis workspace (`AnalysisWorkspace`).
//!
//! Owns the 3-pane resizable desktop layout (`MoveHistoryView` +
//! `AnalysisBoardPane` + 5-tab Inspector), persistent `MatchAnalysisJobEntity`
//! surviving tab/workspace switches, 5 independent per-tab board widths stored
//! in `LocalUiState::analysis_board_widths`, keyboard-adjustable splitter,
//! `DiceTabState` state machine, persistent `NotesDraftCache`, and epoch-guarded
//! async `BackendFacade` loading.

pub mod board_pane;
mod candidate_data;
pub mod candidates;
mod comparison_load;
mod comparison_picker;
pub mod cube_stats;
pub mod header;
pub mod jobs;
pub mod move_history;
pub mod notes_cards;
mod rollouts;
mod session;
pub mod state;
mod variations;

#[cfg(test)]
mod tests;

use self::board_pane::{
    BoardPaneCallbacks, BoardPaneProps, BoardPreviewState, HypotheticalDicePreview,
    compute_game_plans, render_board_pane, sync_board_view, sync_recorded_move_board,
};
use self::candidate_data::{
    CandidatePreview, CheckerCandidate, comparison_options, extract_candidates,
};
use self::candidates::{CheckerCallbacks, CheckerViewProps, render_checker_inspector};
use self::cube_stats::{
    CubeCallbacks, CubeViewProps, StatsCallbacks, StatsDrilldownTarget, StatsViewProps,
    render_cube_inspector, render_statistics_inspector,
};
use self::header::{HeaderCallbacks, HeaderProps, render_analysis_header};
use self::jobs::{AnalysisJobEvent, MatchAnalysisJobEntity};
use self::move_history::{AnalysisMoveHistoryView, MoveHistoryInputs};
use self::notes_cards::{
    CardsCallbacks, CardsViewProps, NoteEditorBinding, NotesCallbacks, NotesViewProps,
    note_comment_input, open_move_notes_dialog, render_cards_inspector, render_notes_inspector,
};
use self::state::{
    ActiveBoardTarget, AnalysisDetailTab, BOARD_SPLITTER_WIDTH, BoardWidthController,
    CheckerSubTab, CompareEngineSlot, CubeAutoSelectState, CubeFilterState, DiceTabState,
    DiceTransitionAction, EquityDisplayMode, InterleavedMoveRow, MOVE_LIST_PANE_WIDTH,
    MatchErrorRef, MoveAssessmentSnapshot, MoveHistoryFilter, NoteDraft, NoteTargetKey,
    NotesDraftCache, build_interleaved_move_rows,
};
use crate::app_context::DesktopAppContext;
use crate::events::{ChangedMatches, WorkspaceEvent};
use crate::i18n::{
    UiText, current_locale, format_facade_task_result, format_task_interruption, localized_input,
};
use crate::keybindings::{
    AnalysisTabCards, AnalysisTabChecker, AnalysisTabCube, AnalysisTabNotes, AnalysisTabStatistics,
    AnalyzeGame, AnalyzeMatch, CTX_ANALYSIS, CopyPositionId, CycleBoardViewMode, NextError,
    NextPosition, PrevError, PrevPosition, ResetPaneWidths, SaveNote, ShowFinalBoard,
    ShowInitialBoard, SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset,
    SplitterShrink, SplitterShrinkFast, ToggleBookmark, ToggleDiceEquity,
};
use crate::local_state::{LocalUiState, WorkspaceSelection};
use crate::review::preview_controls::{cycle_preview_mode, step_preview_mode};
use crate::settings::analysis::OpeningBookSettingsRevision;
use crate::shell::AppNotice;
use crate::theme::NeonTheme;
use crate::tokio_bridge::TokioBridge;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::drop_zone::MatchDropZone;
use gpui_kit::{
    App, AppContext, BorrowAppContext, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyContext, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt,
    UniformListScrollHandle, Window,
    base::StyledExt,
    component::input::{InputEvent, InputState, TextareaState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::{
    analysis_catalog::{
        AnalysisCatalogEntry, AnalysisCatalogPage, AnalysisCatalogQuery, SelectedPositionAnalysis,
    },
    analysis_statistics::catalog::{CatalogStatisticsQuery, MatchAnalysisStatistics},
    annotations::{Annotation, AnnotationKind},
    api::{MatchAnalysisEngine, PositionJobKind, PositionQuery},
    databases::DatabaseMatch,
    domain_error::ErrorKind,
    learning::{
        AddCards, CardSuggestions, Deck, SaveSuggestions, SuggestionQuery, SuggestionReference,
    },
    model::{DiceStats, ImportWarning, MatchGame, MatchSummary, MoveSeverity, Position},
    move_assessments::MoveAssessmentQuery,
    move_catalog::StoredMove,
    opening_book::BookLookup,
    player_insights::luck::MatchLuckSummary,
    position_rollouts::{RolloutSubject, RolloutTargetQuery},
    review_decisions::{ReviewDecision, ReviewQuery},
};
use neondojo_board::{BoardPosition, BoardView, BoardViewMode};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use uuid::Uuid;

/// A game selection is committed only after its data arrives. Keep the requested
/// deep link available for retry while the previous confirmed selection stays on disk.
#[derive(Clone, Copy)]
struct GameNavigation {
    game_no: i32,
    target: Option<AnalysisTarget>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisTarget {
    Checker(Uuid),
    ReviewDecision(i32),
    RecordedMove { id: Uuid, show_note: bool },
}

#[derive(Clone, Copy)]
enum CubeLookup {
    Decision(i32),
    Move { id: Uuid, activate_tab: bool },
}

impl CubeLookup {
    fn matches(self, row: &ReviewDecision) -> bool {
        match self {
            Self::Decision(no) => row.decision.decision_no == no,
            Self::Move { id, .. } => row.move_id == Some(id) && row.review_position.is_some(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AssessmentStatus {
    Loading,
    Ready,
    Unavailable,
}

#[derive(Default)]
struct ComparisonStatistics {
    analysis_id: Option<String>,
    result: Option<Result<MatchAnalysisStatistics, String>>,
    task: Option<gpui_kit::Task<()>>,
}

/// A match whose first load failed for a reason other than its absence,
/// with the target the user asked for so **Try again** can repeat it.
#[derive(Debug, Clone, PartialEq)]
struct MatchLoadFailure {
    message: SharedString,
    game_no: Option<i32>,
    target: Option<AnalysisTarget>,
}

/// Top-level native GPUI Analysis workspace entity.
pub struct AnalysisWorkspace {
    recorded_reply: Option<(Uuid, &'static str)>,
    game_error: Option<String>,
    dice_delay: Option<gpui_kit::Task<()>>,
    position_error: Option<String>,
    visible: bool,
    pub(crate) welcome_mode: bool,
    focus_handle: FocusHandle,
    splitter_focus: FocusHandle,
    session: session::Session,
    variations: variations::Variations,
    candidate_panel: candidates::CandidatePanel,
    preferred_mode: BoardViewMode,
    move_scroll: UniformListScrollHandle,
    move_history_view: Option<Entity<AnalysisMoveHistoryView>>,

    // Persistent job controller (NEVER dropped when switching tabs/workspaces)
    pub(crate) job_controller: Entity<MatchAnalysisJobEntity>,
    _job_subscription: Subscription,

    // Board & input child entities
    board_view: Entity<BoardView>,
    tag_input: Entity<InputState>,
    _tag_input_sub: Subscription,
    note_tag_styles: Vec<neondojo::annotations::AnnotationTagStyle>,
    comment_input: Entity<TextareaState>,
    comment_binding: NoteEditorBinding,
    new_deck_input: Entity<InputState>,
    _comment_input_sub: Subscription,

    // Active match & navigation state
    pub(crate) match_id: Option<Uuid>,
    pub(crate) match_summary: Option<MatchSummary>,
    pub(crate) match_meta: Option<DatabaseMatch>,
    pub(crate) games: Vec<MatchGame>,
    pub(crate) current_game_no: Option<i32>,
    pub(crate) current_game_id: Option<Uuid>,
    pub(crate) positions: Vec<Position>,
    pub(crate) source_moves: Vec<StoredMove>,
    pub(crate) assessments: HashMap<Uuid, MoveAssessmentSnapshot>,
    pub(crate) import_warnings: Vec<ImportWarning>,

    // Active selection & board preview
    pub(crate) active_target: Option<ActiveBoardTarget>,
    pub(crate) preview: BoardPreviewState,
    pub(crate) bookmarked: bool,
    pub(crate) bookmark_busy: bool,
    pub(crate) copied_feedback: bool,
    copied_feedback_task: Option<gpui_kit::Task<()>>,

    // Move history filter & error navigation
    pub(crate) move_filter: MoveHistoryFilter,
    pub(crate) move_player_filter: Option<i32>,
    pub(crate) error_positions: Vec<Uuid>,
    pub(crate) match_errors: Vec<MatchErrorRef>,
    match_errors_task: Option<gpui_kit::Task<()>>,
    pub(crate) loading_game: bool,
    assessment_status: AssessmentStatus,
    game_navigation: Option<GameNavigation>,

    // Layout & 5-tab persisted board widths
    pub(crate) active_tab: AnalysisDetailTab,
    pub(crate) board_widths: BoardWidthController,
    pub(crate) dragging_splitter: bool,
    pub(crate) drag_start_x: f32,
    pub(crate) drag_start_width: f32,
    pub(crate) last_viewport_width: f32,

    // Header popovers & catalog
    pub(crate) catalog_menu_open: bool,
    pub(crate) options_popover_open: bool,
    pub(crate) catalog_items: Vec<AnalysisCatalogEntry>,
    pub(crate) catalog_selected: Option<AnalysisCatalogEntry>,
    pub(crate) catalog_selected_id: Option<String>,
    pub(crate) catalog_source_revision: i64,
    pub(crate) catalog_next_cursor: Option<String>,
    pub(crate) catalog_loading: bool,
    catalog_epoch: u64,
    catalog_initialized: bool,

    // Overview / Checker sub-tabs
    pub(crate) checker_subtab: CheckerSubTab,
    pub(crate) position_result: Option<SelectedPositionAnalysis>,
    pub(crate) position_result_loading: bool,
    pub(crate) opening_book: Option<BookLookup>,
    pub(crate) opening_book_expanded: bool,
    pub(crate) opening_book_loading: bool,
    pub(crate) compare_slots: [Vec<CheckerCandidate>; CompareEngineSlot::COUNT],
    pub(crate) compare_slot_ids: [Option<String>; CompareEngineSlot::COUNT],
    pub(crate) compare_sort_delta: Option<CompareEngineSlot>,
    pub(crate) compare_full_precision: bool,
    pub(crate) equity_display_mode: Option<EquityDisplayMode>,
    pub(crate) hover_preview_enabled: bool,
    checker_rollouts: neondojo::position_rollouts::RolloutSummary,
    pub(crate) dice_state: DiceTabState,
    pub(crate) selected_dice_cell: Option<[u8; 2]>,
    pub(crate) observed_rolls: Option<DiceStats>,
    pub(crate) observed_rolls_game_only: bool,
    pub(crate) observed_rolls_error: Option<String>,

    // Cube tab
    pub(crate) cube_filter: CubeFilterState,
    pub(crate) cube_decisions: Vec<ReviewDecision>,
    pub(crate) cube_page: i64,
    pub(crate) cube_next_cursor: Option<String>,
    pub(crate) cube_total: Option<i64>,
    pub(crate) cube_loading_more: bool,
    pub(crate) cube_rollout_count: usize,
    cube_rollout_task: Option<gpui_kit::Task<()>>,
    // History can select a saved review outside the Cube inspector’s list filters.
    history_cube_review: Option<ReviewDecision>,
    pub(crate) cube_loading: bool,
    pub(crate) cube_auto_select: CubeAutoSelectState,
    pub(crate) calculating_chances_for: Option<String>,
    pub(crate) calculated_chances: HashMap<String, ([f64; 6], String, i32)>,

    // Statistics tab
    pub(crate) statistics: Option<MatchAnalysisStatistics>,
    pub(crate) statistics_loading: bool,
    pub(crate) stats_drilldown: Option<StatsDrilldownTarget>,
    compare_stats: [ComparisonStatistics; 2],
    pub(crate) match_luck: Option<MatchLuckSummary>,
    pub(crate) match_luck_loading: bool,
    pub(crate) match_luck_calculating: bool,
    pub(crate) match_luck_error: Option<String>,
    match_luck_task: Option<gpui_kit::Task<()>>,

    // Notes tab (persistent drafts across navigation + 409 conflict preservation)
    pub(crate) notes_scope: AnnotationKind,
    pub(crate) notes_drafts: Entity<NotesDraftCache>,
    pub(crate) notes_saving: bool,
    pub(crate) notes_saved_feedback: bool,
    pub(crate) notes_validation_error: Option<UiText>,

    // Cards tab
    pub(crate) decks: Vec<Deck>,
    pub(crate) selected_deck_id: Option<Uuid>,
    pub(crate) cards_busy: bool,
    pub(crate) cards_status: Option<UiText>,
    checker_card_feedback: Option<(Uuid, UiText)>,
    pub(crate) card_suggestions: Option<CardSuggestions>,
    pub(crate) card_suggestions_loading: bool,
    card_suggestions_task: Option<gpui_kit::Task<()>>,
    pub(crate) selected_suggestions: BTreeSet<SuggestionReference>,
    pub(crate) suggestion_boards: HashMap<SuggestionReference, Entity<BoardView>>,
    pub(crate) hide_in_deck_suggestions: bool,

    // Epoch & abortable read task guards (protect against stale out-of-order responses)
    match_epoch: u64,
    game_epoch: u64,
    position_epoch: u64,
    match_load_task: Option<gpui_kit::Task<()>>,
    match_load_failure: Option<MatchLoadFailure>,
    game_load_task: Option<gpui_kit::Task<()>>,
    assessment_load_task: Option<gpui_kit::Task<()>>,
    position_load_task: Option<gpui_kit::Task<()>>,
    comparison: comparison_load::ComparisonLoad,
    stats_load_task: Option<gpui_kit::Task<()>>,
    cube_load_task: Option<gpui_kit::Task<()>>,
    history_cube_load_task: Option<gpui_kit::Task<()>>,
    rolls_load_task: Option<gpui_kit::Task<()>>,
    last_emitted_job_status: HashMap<Uuid, String>,
    interleaved_rows_cache:
        std::cell::RefCell<Option<(InterleavedRowsKey, std::rc::Rc<[InterleavedMoveRow]>)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InterleavedRowsKey {
    current_game_no: Option<i32>,
    move_filter: MoveHistoryFilter,
    move_player_filter: Option<i32>,
    positions_len: usize,
    positions_first: Option<Uuid>,
    positions_last: Option<Uuid>,
    source_moves_len: usize,
    assessments_len: usize,
    cube_decisions_len: usize,
    cube_first_id: Option<String>,
    history_cube_id: Option<String>,
}

/// Step relative to the current move even when it is outside the error filter.
/// The current game's positions and the match errors are in play order.
fn checker_step_index(
    positions: &[Position],
    game: Option<i32>,
    current: Option<Uuid>,
    errors: impl DoubleEndedIterator<Item = (i32, Uuid)> + ExactSizeIterator,
    forward: bool,
) -> usize {
    let len = errors.len();
    let current_index = current.and_then(|id| positions.iter().position(|p| p.id == id));
    let mut candidates = errors.enumerate().filter(|(_, (number, id))| {
        let Some(game) = game else {
            return true;
        };
        if *number != game {
            return (*number > game) == forward;
        }
        let Some(index) = current_index else {
            return true;
        };
        if forward {
            positions[index + 1..].iter().any(|p| p.id == *id)
        } else {
            positions[..index].iter().any(|p| p.id == *id)
        }
    });
    if forward {
        candidates.next().map_or(0, |(idx, _)| idx)
    } else {
        candidates.next_back().map_or(len - 1, |(idx, _)| idx)
    }
}

fn cube_step_index(current: Option<usize>, total: usize, forward: bool) -> usize {
    match (current, forward) {
        (Some(i), true) => (i + 1) % total,
        (Some(i), false) => (i + total - 1) % total,
        (None, true) => 0,
        (None, false) => total - 1,
    }
}

impl EventEmitter<WorkspaceEvent> for AnalysisWorkspace {}

impl Focusable for AnalysisWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AnalysisWorkspace {
    /// Creates a new `AnalysisWorkspace` with persistent `MatchAnalysisJobEntity`,
    /// `BoardView`, input entities, and persisted per-tab board widths from `LocalUiState`.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let atlas = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| ctx.board_atlas.clone())
            .unwrap_or_default();
        let persisted_widths = cx
            .try_global::<LocalUiState>()
            .map(|s| s.analysis_board_widths)
            .unwrap_or_default();
        let saved_selection = cx
            .try_global::<LocalUiState>()
            .and_then(|s| s.workspace_selection);

        let initial_board_cfg = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| ctx.board_config.clone())
            .unwrap_or_else(|| {
                let defaults = neondojo_board::BoardThemeConfig::default();
                cx.try_global::<LocalUiState>()
                    .map_or(defaults.clone(), |s| neondojo_board::BoardThemeConfig {
                        board_theme: s.board_theme.clone(),
                        move_preview_arrow_color: s.move_preview_arrow_color.clone(),
                        move_preview_arrow_opacity: s.move_preview_arrow_opacity,
                        ..defaults
                    })
            });
        let board_view = cx.new(|cx| {
            let mut bv = BoardView::new("analysis-main-board", atlas);
            bv.set_theme_config(initial_board_cfg, cx);
            bv.set_highlight_changes(true, cx);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv
        });
        let tag_input = localized_input("annotation", "tagPlaceholder", window, cx);
        let comment_input = note_comment_input(window, cx);
        let new_deck_input = localized_input("position-browser", "deckName", window, cx);

        let job_controller = cx.new(MatchAnalysisJobEntity::new);
        let job_subscription = cx.subscribe_in(&job_controller, window, Self::on_job_event);
        // Timing updates between job events also change the progress banner.
        cx.observe(&job_controller, |_, _, cx| cx.notify()).detach();
        cx.observe_global_in::<crate::app_context::AnalysisThresholds>(
            window,
            |ws: &mut Self, window, cx| {
                if let Some(mid) = ws.match_id {
                    if let Some(game) = ws.current_game_no {
                        ws.load_game_assessments(mid, game, cx);
                    }
                    ws.load_match_errors(mid, cx);
                    ws.load_statistics(mid, cx);
                    ws.load_cube_decisions(mid, window, cx);
                    cx.notify();
                }
            },
        )
        .detach();
        cx.observe_global::<crate::app_context::RatingPreference>(|ws: &mut Self, cx| {
            if let Some(mid) = ws.match_id {
                ws.statistics = None;
                ws.load_statistics(mid, cx);
                for i in 0..2 {
                    if let Some(id) = ws.compare_stats[i].analysis_id.clone() {
                        ws.load_compare_statistics(i == 0, id, cx);
                    }
                }
            }
        })
        .detach();
        cx.observe_global::<OpeningBookSettingsRevision>(Self::refresh_opening_book)
            .detach();

        let notes_drafts = cx.new(|_| NotesDraftCache::default());
        cx.observe_in(&notes_drafts, window, |ws, drafts, window, cx| {
            if ws.active_tab == AnalysisDetailTab::Notes {
                let key = ws.current_note_target_key();
                if ws
                    .comment_binding
                    .sync(&drafts, key, &ws.comment_input, window, cx)
                {
                    ws.notes_validation_error = None;
                    ws.notes_saved_feedback = false;
                }
                cx.notify();
            }
        })
        .detach();
        let tag_input_sub =
            cx.subscribe_in(
                &tag_input,
                window,
                |this, inp, event, window, cx| match event {
                    InputEvent::Change => {
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let raw = inp.read(cx).value().to_string();
                        if this.add_note_tag(&raw, cx) {
                            inp.update(cx, |field, cx| field.set_value("", window, cx));
                        }
                    }
                    _ => {}
                },
            );
        let comment_input_sub = cx.subscribe(&comment_input, |this, inp, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.notes_validation_error = this
                    .comment_binding
                    .record_input(&inp, &this.notes_drafts, cx)
                    .err();
                this.notes_saved_feedback = false;
                cx.notify();
            }
        });

        let compare_sort_delta = cx
            .try_global::<LocalUiState>()
            .and_then(|state| state.tables.get("analysis-compare-matrix"))
            .and_then(|prefs| prefs.sort.as_ref())
            .and_then(|sort| CompareEngineSlot::from_sort_column(sort.column.as_str()));

        let mut ws = Self {
            visible: true,
            welcome_mode: saved_selection.is_none(),
            focus_handle: cx.focus_handle(),
            splitter_focus: cx.focus_handle(),
            session: Default::default(),
            variations: Default::default(),
            candidate_panel: Default::default(),
            preferred_mode: BoardViewMode::Before,
            move_scroll: UniformListScrollHandle::new(),
            move_history_view: None,
            job_controller,
            _job_subscription: job_subscription,
            board_view,
            tag_input,
            _tag_input_sub: tag_input_sub,
            note_tag_styles: Vec::new(),
            comment_input,
            comment_binding: NoteEditorBinding::default(),
            new_deck_input,
            _comment_input_sub: comment_input_sub,
            match_id: None,
            match_summary: None,
            match_meta: None,
            games: Vec::new(),
            current_game_no: None,
            current_game_id: None,
            positions: Vec::new(),
            recorded_reply: None,
            game_error: None,
            dice_delay: None,
            position_error: None,
            source_moves: Vec::new(),
            assessments: HashMap::new(),
            import_warnings: Vec::new(),
            active_target: None,
            preview: BoardPreviewState::default(),
            bookmarked: false,
            bookmark_busy: false,
            copied_feedback: false,
            copied_feedback_task: None,
            move_filter: MoveHistoryFilter::All,
            move_player_filter: None,
            error_positions: Vec::new(),
            match_errors: Vec::new(),
            match_errors_task: None,
            loading_game: false,
            assessment_status: AssessmentStatus::Unavailable,
            game_navigation: None,
            active_tab: AnalysisDetailTab::Overview,
            board_widths: BoardWidthController::from_persisted(persisted_widths),
            dragging_splitter: false,
            drag_start_x: 0.0,
            drag_start_width: 560.0,
            last_viewport_width: 1440.0,
            catalog_menu_open: false,
            options_popover_open: false,
            catalog_items: Vec::new(),
            catalog_selected: None,
            catalog_selected_id: None,
            catalog_source_revision: 0,
            catalog_next_cursor: None,
            catalog_loading: false,
            catalog_epoch: 0,
            catalog_initialized: false,
            checker_subtab: CheckerSubTab::Candidates,
            position_result: None,
            position_result_loading: false,
            opening_book: None,
            opening_book_expanded: false,
            opening_book_loading: false,
            compare_slots: Default::default(),
            compare_slot_ids: Default::default(),
            compare_sort_delta,
            compare_full_precision: false,
            equity_display_mode: None,
            hover_preview_enabled: false,
            checker_rollouts: Default::default(),
            dice_state: DiceTabState::Idle,
            selected_dice_cell: None,
            observed_rolls: None,
            observed_rolls_game_only: true,
            observed_rolls_error: None,
            cube_filter: CubeFilterState::default(),
            cube_decisions: Vec::new(),
            cube_page: 1,
            cube_next_cursor: None,
            cube_total: None,
            cube_loading_more: false,
            cube_rollout_count: 0,
            cube_rollout_task: None,
            history_cube_review: None,
            cube_loading: false,
            cube_auto_select: CubeAutoSelectState::default(),
            calculating_chances_for: None,
            calculated_chances: HashMap::new(),
            statistics: None,
            statistics_loading: false,
            stats_drilldown: None,
            compare_stats: Default::default(),
            match_luck: None,
            match_luck_loading: false,
            match_luck_calculating: false,
            match_luck_error: None,
            match_luck_task: None,
            notes_scope: AnnotationKind::Position,
            notes_drafts,
            notes_saving: false,
            notes_saved_feedback: false,
            notes_validation_error: None,
            decks: Vec::new(),
            selected_deck_id: None,
            cards_busy: false,
            cards_status: None,
            checker_card_feedback: None,
            card_suggestions: None,
            card_suggestions_loading: false,
            card_suggestions_task: None,
            selected_suggestions: BTreeSet::new(),
            suggestion_boards: HashMap::new(),
            hide_in_deck_suggestions: false,
            match_epoch: 0,
            game_epoch: 0,
            position_epoch: 0,
            match_load_task: None,
            match_load_failure: None,
            game_load_task: None,
            assessment_load_task: None,
            position_load_task: None,
            comparison: Default::default(),
            stats_load_task: None,
            cube_load_task: None,
            history_cube_load_task: None,
            rolls_load_task: None,
            last_emitted_job_status: HashMap::new(),
            interleaved_rows_cache: std::cell::RefCell::new(None),
        };

        if let Some(sel) = saved_selection
            && !cx.try_global::<DesktopAppContext>().is_some_and(|ctx| {
                ctx.connection.is_connecting() || ctx.connection.failure().is_some()
            })
        {
            ws.open_match(
                sel.match_id,
                Some(sel.game_no),
                sel.position_id,
                sel.decision_no,
                window,
                cx,
            );
        }

        ws
    }

    /// Toggles visibility when switching workspaces. Preserves all state and
    /// NEVER cancels or drops `job_controller` background subscriptions!
    pub fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        let became_visible = visible && !self.visible;
        self.visible = visible;
        // Library and Players can start analyses while this match stays mounted.
        // Reopening the same decision does not trigger a position change.
        if became_visible
            && let Some(match_id) = self.match_id
            && self.match_summary.is_some()
        {
            self.job_controller.update(cx, |jobs, cx| {
                jobs.attach_existing_match_jobs(match_id, cx);
            });
            self.refresh_catalog(match_id, None, window, cx);
        }
        if became_visible
            && self.active_tab == AnalysisDetailTab::Notes
            && let Some(key) = self.current_note_target_key()
        {
            self.refresh_note(key, cx);
        }
        cx.notify();
    }

    pub fn active_job_count(&self, cx: &App) -> usize {
        self.job_controller.read(cx).active_job_count()
    }

    /// Updates the board/checker/cube/dice artwork configuration live.
    pub fn set_theme_config(
        &mut self,
        config: neondojo_board::BoardThemeConfig,
        cx: &mut Context<Self>,
    ) {
        self.board_view
            .update(cx, |bv, cx| bv.set_theme_config(config, cx));
        cx.notify();
    }

    pub(crate) fn exportable_match(&self) -> Option<&MatchSummary> {
        self.match_summary
            .as_ref()
            .filter(|m| !self.welcome_mode && m.source_available)
    }

    /// Whether a match is on screen rather than the welcome drop screen. The
    /// Analysis menu and its keyboard actions act only then.
    pub(crate) fn shows_match(&self) -> bool {
        !self.welcome_mode && self.match_id.is_some()
    }

    /// Opens a match (and optional game, position, or cube decision) in Analysis.
    pub fn open_match(
        &mut self,
        match_id: Uuid,
        game_no: Option<i32>,
        position_id: Option<Uuid>,
        decision_no: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = position_id
            .map(AnalysisTarget::Checker)
            .or_else(|| decision_no.map(AnalysisTarget::ReviewDecision));
        self.open_match_target(match_id, game_no, target, window, cx);
    }

    pub(crate) fn open_recorded_move(
        &mut self,
        match_id: Uuid,
        game_no: i32,
        move_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_match_target(
            match_id,
            Some(game_no),
            Some(AnalysisTarget::RecordedMove {
                id: move_id,
                show_note: true,
            }),
            window,
            cx,
        );
    }

    fn open_match_target(
        &mut self,
        match_id: Uuid,
        game_no: Option<i32>,
        target: Option<AnalysisTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A match whose summary never arrived (a failed or pending load) is
        // opened afresh, so reopening it retries the load.
        let same_match = self.match_id == Some(match_id) && self.match_summary.is_some();
        if matches!(target, Some(AnalysisTarget::Checker(_)))
            && self.active_tab == AnalysisDetailTab::Cube
        {
            self.active_tab = AnalysisDetailTab::Overview;
        }
        let leaving_welcome = self.welcome_mode;
        self.welcome_mode = false;
        self.catalog_menu_open = false;
        self.options_popover_open = false;

        if !same_match {
            self.match_epoch = self.match_epoch.wrapping_add(1);
            self.game_epoch = self.game_epoch.wrapping_add(1);
            self.position_epoch = self.position_epoch.wrapping_add(1);
            self.match_load_task = None;
            self.match_load_failure = None;
            self.game_load_task = None;
            self.assessment_load_task = None;
            self.game_navigation = None;
            self.loading_game = false;
            self.position_load_task = None;
            self.comparison = Default::default();
            self.stats_load_task = None;
            self.compare_stats = Default::default();
            self.cube_load_task = None;
            self.history_cube_load_task = None;
            self.rolls_load_task = None;

            self.assessment_status = AssessmentStatus::Unavailable;
            self.error_positions.clear();
            self.match_id = Some(match_id);
            self.match_summary = None;
            self.match_meta = None;
            self.games.clear();
            self.cube_filter.game_no = None;
            self.current_game_no = game_no;
            self.current_game_id = None;
            self.positions.clear();
            self.source_moves.clear();
            self.assessments.clear();
            self.import_warnings.clear();
            self.active_target = match target {
                Some(AnalysisTarget::Checker(position_id)) => {
                    Some(ActiveBoardTarget::Checker { position_id })
                }
                _ => None,
            };
            self.preview.reset();
            self.catalog_items.clear();
            self.catalog_selected = None;
            self.catalog_initialized = false;
            self.catalog_selected_id = None;
            self.catalog_next_cursor = None;
            self.catalog_loading = false;
            self.position_result = None;
            self.opening_book = None;
            self.compare_slots = Default::default();
            self.compare_slot_ids = Default::default();
            self.checker_rollouts = Default::default();
            self.dice_state = DiceTabState::Idle;
            self.selected_dice_cell = None;
            self.observed_rolls = None;
            self.observed_rolls_error = None;
            self.cube_decisions.clear();
            self.cube_page = 1;
            self.cube_next_cursor = None;
            self.cube_total = None;
            self.cube_loading_more = false;
            self.cube_rollout_count = 0;
            self.cube_rollout_task = None;
            self.history_cube_review = None;
            self.calculated_chances.clear();
            self.statistics = None;
            self.stats_drilldown = None;
            self.match_luck = None;
            self.match_luck_loading = false;
            self.match_luck_calculating = false;
            self.match_luck_error = None;
            self.match_luck_task = None;
            self.match_errors.clear();
            self.session = Default::default();
            self.variations = Default::default();
            self.match_errors_task = None;
            self.move_player_filter = None;
            self.notes_drafts.as_mut(cx).retain_unsaved();
            self.notes_validation_error = None;
            self.notes_saved_feedback = false;
            self.invalidate_card_suggestions();

            self.job_controller.update(cx, |jobs, cx| {
                jobs.attach_existing_match_jobs(match_id, cx);
                jobs.refresh_estimate(match_id, None, cx);
            });
            self.load_match_initial(match_id, game_no, target, window, cx);
        } else if let Some(gno) = game_no
            && (self.current_game_no != Some(gno)
                || self.game_navigation.is_some()
                || (self.current_game_id.is_none()
                    && matches!(target, Some(AnalysisTarget::RecordedMove { .. }))))
        {
            self.select_game(gno, target, window, cx);
        } else {
            match target {
                Some(AnalysisTarget::Checker(id)) => self.select_checker_position(id, window, cx),
                Some(AnalysisTarget::ReviewDecision(no)) => {
                    self.select_cube_by_decision_no(no, window, cx)
                }
                Some(AnalysisTarget::RecordedMove { id, show_note }) => {
                    self.select_recorded_move(id, show_note, window, cx)
                }
                None => {}
            }
        }

        if !same_match || leaving_welcome {
            cx.emit(WorkspaceEvent::AnalysisMatchChanged);
        }
        // Persist after the requested target resolves. A pending open must not
        // replace the last confirmed move or cube decision on disk.
        cx.notify();
    }

    /// Invalidates cached match data when Play switches a live match to Competition mode
    /// (`WorkspaceEvent::PlaySwitchedToCompetition`).
    pub fn invalidate_match(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        if self.match_id != Some(match_id) {
            return;
        }
        self.match_epoch = self.match_epoch.wrapping_add(1);
        self.game_epoch = self.game_epoch.wrapping_add(1);
        self.position_epoch = self.position_epoch.wrapping_add(1);
        self.match_load_task = None;
        self.match_load_failure = None;
        self.game_load_task = None;
        self.assessment_load_task = None;
        self.game_navigation = None;
        self.loading_game = false;
        self.position_load_task = None;
        self.comparison = Default::default();
        self.stats_load_task = None;
        self.compare_stats = Default::default();
        self.cube_load_task = None;
        self.history_cube_load_task = None;
        self.rolls_load_task = None;

        self.match_id = None;
        self.match_summary = None;
        self.match_meta = None;
        self.games.clear();
        self.current_game_no = None;
        self.current_game_id = None;
        self.positions.clear();
        self.source_moves.clear();
        self.assessments.clear();
        self.import_warnings.clear();
        self.active_target = None;
        self.preview.reset();
        self.catalog_items.clear();
        self.catalog_selected = None;
        self.catalog_initialized = false;
        self.catalog_selected_id = None;
        self.position_result = None;
        self.opening_book = None;
        self.dice_state = DiceTabState::Idle;
        self.selected_dice_cell = None;
        self.observed_rolls = None;
        self.cube_decisions.clear();
        self.cube_page = 1;
        self.cube_next_cursor = None;
        self.cube_total = None;
        self.cube_loading_more = false;
        self.cube_rollout_count = 0;
        self.cube_rollout_task = None;
        self.history_cube_review = None;
        self.statistics = None;
        self.match_luck = None;
        self.match_luck_loading = false;
        self.match_luck_calculating = false;
        self.match_luck_error = None;
        self.match_luck_task = None;
        self.match_errors.clear();
        self.session = Default::default();
        self.variations = Default::default();
        self.match_errors_task = None;
        self.checker_rollouts = Default::default();
        self.move_player_filter = None;
        self.notes_drafts.as_mut(cx).retain_unsaved();
        self.welcome_mode = true;
        cx.emit(WorkspaceEvent::AnalysisMatchChanged);

        if cx.has_global::<LocalUiState>() {
            cx.update_global::<LocalUiState, _>(|state, _| {
                if state
                    .workspace_selection
                    .is_some_and(|s| s.match_id == match_id)
                {
                    state.workspace_selection = None;
                    #[cfg(not(test))]
                    {
                        state.save_debounced(LocalUiState::default_path());
                    }
                }
            });
        }
        cx.notify();
    }

    /// Reacts to a Library change that may have deleted or edited the open
    /// match: reads the match again, closes it when it no longer exists and
    /// otherwise refreshes its summary and metadata in place.
    pub fn on_library_changed(&mut self, changed: &ChangedMatches, cx: &mut Context<Self>) {
        let Some(match_id) = self.match_id.filter(|id| changed.includes(*id)) else {
            return;
        };
        if let Some(key) = self
            .current_note_target_key()
            .filter(|key| key.kind == AnnotationKind::Match)
        {
            self.refresh_note(key, cx);
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let read = TokioBridge::read(cx, move || async move {
            let (summary, meta) = tokio::join!(
                facade.get_match(match_id),
                facade.get_match_metadata(match_id)
            );
            summary.map(|summary| (summary, meta.ok()))
        });
        self.observe_library_change(match_id, read, cx).detach();
    }

    fn observe_library_change(
        &mut self,
        match_id: Uuid,
        read: crate::tokio_bridge::ReadTask<
            Result<(MatchSummary, Option<DatabaseMatch>), neondojo::domain_error::DomainError>,
        >,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let epoch = self.match_epoch;
        cx.spawn(async move |this, cx| {
            let Ok(result) = read.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                if ws.match_epoch != epoch || ws.match_id != Some(match_id) {
                    return;
                }
                match result {
                    Ok((summary, meta)) => {
                        ws.match_summary = Some(summary);
                        if meta.is_some() {
                            ws.match_meta = meta;
                        }
                        cx.emit(WorkspaceEvent::AnalysisMatchChanged);
                        cx.notify();
                    }
                    Err(err) if err.kind == ErrorKind::NotFound => {
                        ws.invalidate_match(match_id, cx);
                    }
                    Err(_) => {}
                }
            });
        })
    }

    /// Switches to the Welcome drop zone to import a match directly into Analysis.
    pub fn open_welcome_drop(&mut self, cx: &mut Context<Self>) {
        self.welcome_mode = true;
        cx.emit(WorkspaceEvent::AnalysisMatchChanged);
        self.catalog_menu_open = false;
        self.options_popover_open = false;
        cx.notify();
    }

    // ── Job Events Handler ───────────────────────────────────────────────────

    fn on_job_event(
        &mut self,
        _entity: &Entity<MatchAnalysisJobEntity>,
        event: &AnalysisJobEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AnalysisJobEvent::GnubgAvailability(available) => {
                cx.emit(WorkspaceEvent::GnubgAvailability(*available));
            }
            AnalysisJobEvent::CalculationEngineChanged => {
                if let Some(pid) = self.active_checker_position_id() {
                    self.dice_state
                        .reset_for_position(pid, self.calculation_engine(cx));
                    self.selected_dice_cell = None;
                    self.preview.hypothetical_dice = None;
                    self.load_position_details(pid, window, cx);
                }
            }
            AnalysisJobEvent::MatchJobUpdated { match_id, job } => {
                if self.record_job_status_transition(job) {
                    cx.emit(WorkspaceEvent::AnalysisJobChanged {
                        match_id: Some(*match_id),
                        active_jobs: self.active_job_count(cx),
                    });
                }
                if self.match_id == Some(*match_id)
                    && matches!(job.status.as_str(), "completed" | "failed")
                {
                    self.refresh_catalog(*match_id, None, window, cx);
                    if let Some(gno) = self.current_game_no {
                        let target = self
                            .active_recorded_move()
                            .map(|mv| AnalysisTarget::RecordedMove {
                                id: mv.id,
                                show_note: false,
                            })
                            .or_else(|| {
                                self.selected_checker_decision()
                                    .map(AnalysisTarget::Checker)
                            });
                        self.load_game_data(*match_id, gno, target, window, cx);
                    }
                    if self.active_tab == AnalysisDetailTab::Statistics {
                        self.load_statistics(*match_id, cx);
                    }
                    if self.active_tab == AnalysisDetailTab::Cube {
                        self.load_cube_decisions(*match_id, window, cx);
                    }
                }
            }
            AnalysisJobEvent::PositionAnalysisJobUpdated { position_id, job } => {
                if self.record_job_status_transition(job) {
                    cx.emit(WorkspaceEvent::AnalysisJobChanged {
                        match_id: self.match_id,
                        active_jobs: self.active_job_count(cx),
                    });
                }
                if self.active_checker_position_id() == Some(*position_id)
                    && job.status == "completed"
                {
                    if let Some(mid) = self.match_id {
                        self.refresh_catalog(mid, None, window, cx);
                    }
                    self.load_position_details(*position_id, window, cx);
                }
            }
            AnalysisJobEvent::DiceJobUpdated {
                position_id,
                engine,
                job,
            } => {
                if self.record_job_status_transition(job) {
                    cx.emit(WorkspaceEvent::AnalysisJobChanged {
                        match_id: self.match_id,
                        active_jobs: self.active_job_count(cx),
                    });
                }
                if self.active_checker_position_id() == Some(*position_id)
                    && self.calculation_engine(cx) == *engine
                {
                    self.dice_state.on_job_update(*position_id, *engine, job);
                }
            }
            AnalysisJobEvent::Error(msg)
            | AnalysisJobEvent::DiceSubmissionFailed { message: msg, .. } => {
                if let AnalysisJobEvent::DiceSubmissionFailed {
                    position_id,
                    engine,
                    ..
                } = event
                    && matches!(&self.dice_state, DiceTabState::Submitting { position_id: pending, engine: requested } if pending == position_id && requested == engine)
                {
                    self.dice_state
                        .on_failed(*position_id, *engine, msg.clone());
                }
                cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                    "analysis-job-err",
                    BannerKind::Error,
                    msg.clone(),
                )));
            }
        }
        cx.notify();
    }

    // ── Helper Accessors ─────────────────────────────────────────────────────

    pub(crate) fn calculation_engine(&self, cx: &App) -> MatchAnalysisEngine {
        self.job_controller.read(cx).options.engine
    }

    pub(crate) fn player_names(&self, cx: &App) -> [SharedString; 2] {
        match &self.match_summary {
            Some(m) => [
                SharedString::from(m.white.clone()),
                SharedString::from(m.black.clone()),
            ],
            None => {
                let locale = crate::i18n::current_locale(cx);
                [
                    SharedString::from(neondojo_i18n::I18n::t(locale, "app", "common.white")),
                    SharedString::from(neondojo_i18n::I18n::t(locale, "app", "common.black")),
                ]
            }
        }
    }

    pub(crate) fn active_checker_position_id(&self) -> Option<Uuid> {
        match &self.active_target {
            Some(ActiveBoardTarget::Checker { position_id }) => Some(*position_id),
            Some(
                ActiveBoardTarget::Cube {
                    return_position_id, ..
                }
                | ActiveBoardTarget::RecordedCube {
                    return_position_id, ..
                },
            ) => *return_position_id,
            None => None,
        }
    }

    pub(crate) fn active_position(&self) -> Option<&Position> {
        let pid = self.active_checker_position_id()?;
        self.positions.iter().find(|p| p.id == pid)
    }

    fn active_recorded_move(&self) -> Option<&StoredMove> {
        let Some(ActiveBoardTarget::RecordedCube { move_id, .. }) = &self.active_target else {
            return None;
        };
        self.source_moves.iter().find(|mv| mv.id == *move_id)
    }

    pub(crate) fn active_cube_decision(&self) -> Option<&ReviewDecision> {
        match self.active_target.as_ref()? {
            ActiveBoardTarget::Cube { review_id, .. } => self
                .history_cube_review
                .iter()
                .chain(&self.cube_decisions)
                .find(|d| &d.id == review_id),
            ActiveBoardTarget::RecordedCube { move_id, .. } => self
                .history_cube_review
                .as_ref()
                .filter(|review| review.move_id == Some(*move_id)),
            ActiveBoardTarget::Checker { .. } => None,
        }
    }

    pub(crate) fn current_game(&self) -> Option<&MatchGame> {
        let gno = self.current_game_no?;
        self.games.iter().find(|g| g.game_no == gno)
    }

    pub(crate) fn current_note_target_key(&self) -> Option<NoteTargetKey> {
        match self.notes_scope {
            AnnotationKind::Match => self.match_id.map(|id| NoteTargetKey {
                kind: AnnotationKind::Match,
                target_id: id,
            }),
            AnnotationKind::Game => self.current_game_id.map(|id| NoteTargetKey {
                kind: AnnotationKind::Game,
                target_id: id,
            }),
            AnnotationKind::Position | AnnotationKind::Move => self
                .active_recorded_move()
                .map(|mv| NoteTargetKey {
                    kind: AnnotationKind::Move,
                    target_id: mv.id,
                })
                .or_else(|| {
                    self.active_checker_position_id().map(|id| NoteTargetKey {
                        kind: AnnotationKind::Position,
                        target_id: id,
                    })
                }),
        }
    }

    fn record_job_status_transition(&mut self, job: &neondojo::model::Job) -> bool {
        let changed = self
            .last_emitted_job_status
            .get(&job.id)
            .is_none_or(|prev| prev != &job.status);
        if changed {
            if matches!(job.status.as_str(), "completed" | "failed") {
                self.last_emitted_job_status.remove(&job.id);
            } else {
                self.last_emitted_job_status
                    .insert(job.id, job.status.clone());
            }
        }
        changed
    }

    pub(crate) fn interleaved_rows(&self) -> std::rc::Rc<[InterleavedMoveRow]> {
        let key = InterleavedRowsKey {
            current_game_no: self.current_game_no,
            move_filter: self.move_filter,
            move_player_filter: self.move_player_filter,
            positions_len: self.positions.len(),
            positions_first: self.positions.first().map(|p| p.id),
            positions_last: self.positions.last().map(|p| p.id),
            source_moves_len: self.source_moves.len(),
            assessments_len: self.assessments.len(),
            cube_decisions_len: self.cube_decisions.len(),
            cube_first_id: self.cube_decisions.first().map(|c| c.id.clone()),
            history_cube_id: self.history_cube_review.as_ref().map(|r| r.id.clone()),
        };
        if let Some((cached_key, cached_rows)) = self.interleaved_rows_cache.borrow().as_ref()
            && *cached_key == key
        {
            return std::rc::Rc::clone(cached_rows);
        }
        let mut current_game_cubes: Vec<&ReviewDecision> = self
            .cube_decisions
            .iter()
            .filter(|c| self.current_game_no.is_none_or(|g| c.game_no == g))
            .collect();
        if let Some(row) = &self.history_cube_review
            && !current_game_cubes.iter().any(|d| d.id == row.id)
        {
            current_game_cubes.push(row);
        }
        let rows: std::rc::Rc<[InterleavedMoveRow]> = build_interleaved_move_rows(
            &self.positions,
            &self.source_moves,
            &self.assessments,
            &current_game_cubes,
            self.move_filter,
            self.move_player_filter,
        )
        .into();
        *self.interleaved_rows_cache.borrow_mut() = Some((key, std::rc::Rc::clone(&rows)));
        rows
    }

    fn sync_board(&self, cx: &mut App) {
        let players = self.player_names(cx);
        let players = [players[0].as_ref(), players[1].as_ref()];
        if let Some(recorded) = self.active_recorded_move() {
            sync_recorded_move_board(&self.board_view, recorded, players, cx);
        } else {
            sync_board_view(
                &self.board_view,
                self.active_position(),
                self.active_cube_decision(),
                &self.preview,
                players,
                cx,
            );
        }
    }

    fn persist_board_widths(&self, cx: &mut App) {
        if cx.has_global::<LocalUiState>() {
            let widths = self.board_widths.widths;
            cx.update_global::<LocalUiState, _>(|state, _| {
                state.analysis_board_widths = widths;
                #[cfg(not(test))]
                {
                    state.save_debounced(LocalUiState::default_path());
                }
            });
        }
    }

    fn persist_workspace_selection(&self, cx: &mut App) {
        if self.game_navigation.is_some() {
            return;
        }
        let Some(match_id) = self.match_id else {
            return;
        };
        let game_no = self.current_game_no.unwrap_or(1).max(1);
        let (position_id, decision_no, ply) = match self.active_target.as_ref() {
            Some(ActiveBoardTarget::Cube { decision_no, .. }) => (None, Some(*decision_no), None),
            _ => (
                self.active_checker_position_id(),
                None,
                self.active_position().map(|pos| pos.ply),
            ),
        };
        if cx.has_global::<LocalUiState>() {
            cx.update_global::<LocalUiState, _>(|state, _| {
                state.workspace_selection = Some(WorkspaceSelection {
                    match_id,
                    game_no,
                    position_id,
                    ply,
                    decision_no,
                });
                #[cfg(not(test))]
                {
                    state.save_debounced(LocalUiState::default_path());
                }
            });
        }
    }

    // ── Async Backend Loaders ────────────────────────────────────────────────

    fn load_match_initial(
        &mut self,
        match_id: Uuid,
        requested_game: Option<i32>,
        target: Option<AnalysisTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let epoch = self.match_epoch;
        let details_facade = facade.clone();
        let read = TokioBridge::read(cx, move || async move {
            let (summary, games) =
                tokio::join!(facade.get_match(match_id), facade.match_games(match_id));
            Ok::<_, neondojo::domain_error::DomainError>((summary?, games.unwrap_or_default()))
        });

        let details = TokioBridge::read(cx, move || async move {
            let (meta, warnings, decks) = tokio::join!(
                details_facade.get_match_metadata(match_id),
                details_facade.match_import_warnings(match_id),
                details_facade.list_decks(),
            );
            (
                meta.ok(),
                warnings.unwrap_or_default(),
                decks.unwrap_or_default(),
            )
        });
        self.match_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await.unwrap_or_else(|_| {
                Err(neondojo::domain_error::DomainError::unavailable(
                    "The match could not be read.",
                ))
            });
            let loaded = this
                .update_in(cx, |ws, window, cx| {
                    ws.apply_match_load(
                        match_id,
                        epoch,
                        result,
                        (requested_game, target),
                        window,
                        cx,
                    )
                })
                .unwrap_or(false);
            if !loaded {
                return;
            }
            if let Ok((meta, warnings, decks)) = details.await {
                let _ = this.update(cx, |ws, cx| {
                    if ws.match_epoch != epoch {
                        return;
                    }
                    ws.match_meta = meta;
                    ws.import_warnings = warnings;
                    ws.decks = decks;
                    if !ws
                        .decks
                        .iter()
                        .any(|deck| Some(deck.id) == ws.selected_deck_id)
                    {
                        ws.invalidate_card_suggestions();
                        ws.selected_deck_id = ws.decks.first().map(|deck| deck.id);
                        if ws.active_tab == AnalysisDetailTab::Cards {
                            ws.refresh_card_suggestions(cx);
                        }
                    }
                    cx.notify();
                });
            }
        }));
    }

    /// Applies the first read of a match. A missing match closes and clears
    /// the saved selection; any other failure keeps the match selected with a
    /// load error that **Try again** repeats. Returns whether the match loaded.
    fn apply_match_load(
        &mut self,
        match_id: Uuid,
        epoch: u64,
        result: Result<(MatchSummary, Vec<MatchGame>), neondojo::domain_error::DomainError>,
        requested: (Option<i32>, Option<AnalysisTarget>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.match_epoch != epoch || self.match_id != Some(match_id) {
            return false;
        }
        let (requested_game, target) = requested;
        let (summary, games) = match result {
            Ok(loaded) => loaded,
            Err(err) if err.kind == ErrorKind::NotFound => {
                self.invalidate_match(match_id, cx);
                cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                    id: SharedString::from("analysis-match-missing"),
                    kind: BannerKind::Warning,
                    title: None,
                    message: UiText::localized("workspace", "matchMissing"),
                    dismissible: true,
                }));
                return false;
            }
            Err(err) => {
                self.match_load_failure = Some(MatchLoadFailure {
                    message: err.to_string().into(),
                    game_no: requested_game,
                    target,
                });
                cx.notify();
                return false;
            }
        };
        self.match_load_failure = None;
        let retained = !summary.source_available;
        self.match_summary = Some(summary);
        cx.emit(WorkspaceEvent::AnalysisMatchChanged);
        if retained && !self.active_tab.available_when_retained() {
            self.active_tab = AnalysisDetailTab::Overview;
        }
        self.games = games;

        let target_game = requested_game
            .filter(|g| self.games.iter().any(|mg| mg.game_no == *g))
            .or_else(|| self.games.first().map(|g| g.game_no));

        if let Some(gno) = target_game {
            self.select_game(gno, target, window, cx);
        } else {
            self.refresh_catalog(match_id, None, window, cx);
            if let Some(AnalysisTarget::Checker(pid)) = target {
                self.load_single_retained_position(pid, window, cx);
            }
        }
        self.load_cube_decisions(match_id, window, cx);
        self.load_match_errors(match_id, cx);
        self.load_match_luck(match_id, cx);
        if self.active_tab == AnalysisDetailTab::Statistics {
            self.load_statistics(match_id, cx);
        }
        if self.active_tab == AnalysisDetailTab::Notes {
            self.load_current_note(window, cx);
        }
        cx.notify();
        true
    }

    /// Repeats a failed match load with the target the user asked for.
    fn retry_match_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(match_id), Some(failure)) = (self.match_id, self.match_load_failure.take())
        else {
            return;
        };
        self.open_match_target(match_id, failure.game_no, failure.target, window, cx);
    }

    /// Closes a match that could not be loaded and returns to the start view.
    fn close_failed_match(&mut self, cx: &mut Context<Self>) {
        if let Some(match_id) = self.match_id {
            self.invalidate_match(match_id, cx);
        }
    }

    fn load_single_retained_position(
        &mut self,
        position_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let epoch = self.game_epoch;
        let read = TokioBridge::read(
            cx,
            move || async move { facade.get_position(position_id).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.game_epoch != epoch {
                    return;
                }
                let pos = match format_facade_task_result(current_locale(cx), result) {
                    Ok(pos) => pos,
                    Err(err) => {
                        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                            "position-load",
                            BannerKind::Error,
                            err,
                        )));
                        return;
                    }
                };
                ws.positions = vec![pos];
                ws.select_checker_position(position_id, window, cx);
            });
        })
        .detach();
    }

    fn select_game(
        &mut self,
        game_no: i32,
        target: Option<AnalysisTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(match_id) = self.match_id else {
            return;
        };
        self.game_navigation = Some(GameNavigation { game_no, target });
        self.current_game_no = Some(game_no);
        self.position_epoch = self.position_epoch.wrapping_add(1);
        self.position_load_task = None;
        self.comparison = Default::default();
        self.current_game_id = None;
        self.positions.clear();
        self.source_moves.clear();
        self.assessments.clear();
        self.error_positions.clear();
        self.assessment_status = AssessmentStatus::Loading;
        self.active_target = None;
        self.position_result = None;
        self.position_result_loading = false;
        self.opening_book = None;
        self.opening_book_loading = false;
        self.compare_slots = Default::default();
        self.dice_state = DiceTabState::Idle;
        self.selected_dice_cell = None;
        self.observed_rolls = None;
        self.observed_rolls_error = None;
        self.bookmarked = false;
        self.catalog_epoch = self.catalog_epoch.wrapping_add(1);
        self.catalog_items.clear();
        self.catalog_next_cursor = None;
        self.catalog_loading = false;
        self.preview.reset();
        self.sync_board(cx);
        self.load_game_data(match_id, game_no, target, window, cx);
        if self.checker_subtab == CheckerSubTab::Observed {
            self.load_observed_rolls(match_id, cx);
        }
        cx.notify();
    }

    fn load_game_data(
        &mut self,
        match_id: Uuid,
        game_no: i32,
        target: Option<AnalysisTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.game_error = None;
        self.position_error = None;
        self.game_epoch = self.game_epoch.wrapping_add(1);
        self.history_cube_review = None;
        let epoch = self.game_epoch;
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            self.loading_game = false;
            return;
        };
        // A completed job can restart an in-flight navigation read.
        let target = self.game_navigation.map_or(target, |nav| nav.target);
        self.loading_game = true;
        self.load_game_assessments(match_id, game_no, cx);

        let read = TokioBridge::read(cx, move || async move {
            let positions = async {
                let mut all_positions = Vec::new();
                let mut cursor: Option<Uuid> = None;
                loop {
                    let page = facade
                        .list_positions(PositionQuery {
                            database_id: None,
                            match_id: Some(match_id),
                            game_no: Some(game_no),
                            position_id: None,
                            after: cursor,
                            limit: Some(100),
                        })
                        .await?;
                    all_positions.extend(page.items);
                    match page.next_cursor {
                        Some(next) => cursor = Some(next),
                        None => break,
                    }
                }
                Ok::<_, neondojo::domain_error::DomainError>(all_positions)
            };
            let (positions, moves) =
                tokio::join!(positions, facade.get_move_catalog(match_id, game_no));
            Ok::<_, neondojo::domain_error::DomainError>((positions?, moves?))
        });

        self.game_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let Ok(Ok((positions, catalog_moves))) = result else {
                let _ = this.update(cx, |ws, cx| {
                    if ws.game_epoch == epoch {
                        ws.loading_game = false;
                        let locale = crate::i18n::current_locale(cx);
                        ws.game_error = Some(match result {
                            Ok(Err(err)) => crate::i18n::format_domain_error(locale, &err),
                            _ => neondojo_i18n::I18n::t(locale, "candidate", "loadFailed").into(),
                        });
                        cx.notify();
                    }
                });
                return;
            };
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.game_epoch != epoch {
                    return;
                }
                ws.loading_game = false;
                ws.game_navigation = None;
                ws.positions = positions;
                ws.game_error = None;
                ws.current_game_id = Some(catalog_moves.game_id);
                ws.source_moves = catalog_moves.items;
                if ws.session.compact {
                    ws.load_history_marks(cx);
                }

                let checker = match target {
                    Some(AnalysisTarget::Checker(id))
                        if ws.positions.iter().any(|p| p.id == id) =>
                    {
                        Some(id)
                    }
                    _ => ws.positions.first().map(|p| p.id),
                };
                if let Some(AnalysisTarget::ReviewDecision(no)) = target {
                    ws.select_cube_by_decision_no(no, window, cx);
                } else if let Some(AnalysisTarget::RecordedMove { id, show_note }) = target {
                    ws.select_recorded_move(id, show_note, window, cx);
                } else if let Some(pid) = checker {
                    ws.select_checker_position(pid, window, cx);
                } else {
                    // Cube-only game (`position_count == 0`)
                    if let Some((cube_id, cube_dno)) = ws
                        .cube_decisions
                        .iter()
                        .find(|c| c.game_no == game_no)
                        .map(|c| (c.id.clone(), c.decision.decision_no))
                    {
                        ws.select_cube_decision(cube_id, cube_dno, None, window, cx);
                    } else {
                        ws.set_board_target(None, window, cx);
                        ws.sync_board(cx);
                    }
                }
                if ws.active_checker_position_id().is_none() {
                    ws.refresh_catalog(match_id, None, window, cx);
                    ws.persist_workspace_selection(cx);
                }
                if ws.active_tab == AnalysisDetailTab::Notes {
                    ws.load_current_note(window, cx);
                }
                cx.notify();
            });
        }));
    }

    /// The catalog controls the assessments. Navigation and assessment reads can finish independently.
    fn load_game_assessments(&mut self, match_id: Uuid, game_no: i32, cx: &mut Context<Self>) {
        self.assessment_load_task = None;
        self.assessments.clear();
        self.error_positions.clear();
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            self.assessment_status = AssessmentStatus::Unavailable;
            return;
        };
        self.assessment_status = AssessmentStatus::Loading;
        let epoch = self.game_epoch;
        let query = MoveAssessmentQuery {
            game_no,
            analysis_id: self.catalog_selected_id.clone(),
        };
        let assessments = TokioBridge::read(cx, move || async move {
            facade.get_move_assessments(match_id, query).await
        });
        self.assessment_load_task = Some(cx.spawn(async move |this, cx| {
            let result = assessments.await.ok().and_then(Result::ok);
            let _ = this.update(cx, |ws, cx| {
                if ws.apply_game_assessments(epoch, result) {
                    cx.notify();
                }
            });
        }));
    }

    fn apply_game_assessments(
        &mut self,
        epoch: u64,
        assessments: Option<neondojo::move_assessments::GameMoveAssessments>,
    ) -> bool {
        if self.game_epoch != epoch {
            return false;
        }
        if let Some(ga) = assessments {
            self.assessment_status = AssessmentStatus::Ready;
            for item in &ga.items {
                let snap = MoveAssessmentSnapshot::from(item);
                if matches!(
                    snap.severity,
                    MoveSeverity::Doubtful
                        | MoveSeverity::Bad
                        | MoveSeverity::Blunder
                        | MoveSeverity::VeryBad
                ) {
                    self.error_positions.push(item.position_id);
                }
                self.assessments.insert(item.position_id, snap);
            }
        } else {
            self.assessment_status = AssessmentStatus::Unavailable;
        }
        true
    }

    pub(crate) fn select_checker_position(
        &mut self,
        position_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_board_target(Some(ActiveBoardTarget::Checker { position_id }), window, cx);
        self.preview.reset();
        self.preview.mode = self.preferred_mode;
        self.selected_dice_cell = None;
        self.copied_feedback = false;
        self.copied_feedback_task = None;
        let engine = self.calculation_engine(cx);
        self.dice_state.reset_for_position(position_id, engine);

        self.sync_board(cx);
        self.persist_workspace_selection(cx);
        self.load_position_details(position_id, window, cx);

        if self.active_tab == AnalysisDetailTab::Notes {
            self.load_current_note(window, cx);
        }
        cx.notify();
    }

    fn select_cube_decision(
        &mut self,
        review_id: String,
        decision_no: i32,
        return_position_id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = ActiveBoardTarget::Cube {
            review_id,
            decision_no,
            return_position_id: return_position_id.or_else(|| self.active_checker_position_id()),
        };
        self.set_board_target(Some(target), window, cx);
        self.persist_workspace_selection(cx);
        self.preview.reset();
        self.copied_feedback = false;
        self.copied_feedback_task = None;
        self.cube_rollout_count = 0;
        self.cube_rollout_task = None;
        if let Some(move_id) = self.active_cube_decision().and_then(|c| c.move_id) {
            self.load_cube_rollout_count(move_id, cx);
        }
        self.sync_board(cx);
        if self.active_tab == AnalysisDetailTab::Notes {
            self.load_current_note(window, cx);
        }
        cx.notify();
    }

    fn select_cube_by_decision_no(
        &mut self,
        decision_no: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(match_id), Some(game_no)) = (self.match_id, self.current_game_no) else {
            return;
        };
        self.cube_filter.reset();
        self.cube_filter.game_no = Some(game_no);
        self.active_tab = AnalysisDetailTab::Cube;
        self.set_board_target(None, window, cx);
        self.preview.reset();
        self.load_cube_page(
            match_id,
            Some(CubeLookup::Decision(decision_no)),
            window,
            cx,
        );
    }

    fn set_board_target(
        &mut self,
        target: Option<ActiveBoardTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous_position = self.active_checker_position_id();
        if !matches!(&target, Some(ActiveBoardTarget::Cube { review_id, .. }) if self.history_cube_review.as_ref().is_some_and(|d| &d.id == review_id))
        {
            self.history_cube_review = None;
        }
        self.active_target = target;
        if previous_position != self.active_checker_position_id() {
            // The selection belongs to the match. Only entries and the cursor are position-scoped.
            self.catalog_items.clear();
            self.catalog_next_cursor = None;
            if let Some(match_id) = self.match_id {
                self.refresh_catalog(match_id, None, window, cx);
            }
        }
    }

    fn effective_compare_ids(&self, pos: &Position) -> [Option<String>; CompareEngineSlot::COUNT] {
        CompareEngineSlot::ALL.map(|slot| {
            let options = comparison_options(
                &self.catalog_items,
                self.catalog_selected.as_ref(),
                pos,
                slot,
            );
            let preferred = self.compare_slot_ids[slot as usize].as_deref();
            options
                .iter()
                .find(|e| Some(e.id.as_str()) == preferred)
                .or_else(|| options.first())
                .map(|e| e.id.clone())
        })
    }

    fn load_position_details(
        &mut self,
        position_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The displayed result must resolve before loading its checker candidates.
        if !self.catalog_initialized && self.catalog_loading {
            self.position_result_loading = true;
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        if self
            .active_position()
            .is_none_or(|pos| pos.id != position_id)
        {
            return;
        }
        self.position_epoch = self.position_epoch.wrapping_add(1);
        let epoch = self.position_epoch;
        if self
            .preview
            .candidate
            .as_ref()
            .is_some_and(|candidate| candidate.comparison.is_some())
        {
            self.preview.reset();
            self.sync_board(cx);
        }
        self.candidate_panel.reset();
        self.dice_delay = None;
        self.position_error = None;
        self.position_result_loading = true;
        self.opening_book_loading = true;
        self.opening_book = None;
        self.bookmarked = false;
        self.checker_rollouts = Default::default();

        let analysis_id = self.catalog_selected_id.clone();
        let active_engine = self.calculation_engine(cx);
        self.compare_slots = Default::default();
        self.position_result = None;

        self.comparison = Default::default();
        let primary_facade = facade.clone();
        let requested_analysis = analysis_id.clone();
        let primary = TokioBridge::read(cx, move || async move {
            primary_facade
                .get_position_analysis_result(position_id, requested_analysis.as_deref())
                .await
        });
        let book_revision = cx.try_global::<OpeningBookSettingsRevision>().copied();
        let details = TokioBridge::read(cx, move || async move {
            let (bookmark, book, jobs, rollouts) = tokio::join!(
                facade.get_position_bookmark(position_id),
                facade.lookup_opening_book_position(position_id),
                facade.list_position_jobs(position_id, Some(active_engine)),
                facade.rollout_summary(RolloutTargetQuery {
                    position_id: Some(position_id),
                    move_id: None,
                    subject: Some(RolloutSubject::Checker),
                }),
            );
            let saved_rollouts = rollouts.unwrap_or_default();
            (
                bookmark.is_ok_and(|b| b.saved),
                book.ok(),
                jobs,
                saved_rollouts,
            )
        });
        self.position_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = primary.await;
            let published = this.update_in(cx, |ws, window, cx| {
                if !ws.accepts_position_result(epoch, position_id, analysis_id.as_deref()) {
                    return false;
                }
                let locale = crate::i18n::current_locale(cx);
                match result {
                    Ok(Ok(value)) => ws.position_result = value,
                    Ok(Err(err)) => {
                        ws.position_error = Some(crate::i18n::format_domain_error(locale, &err))
                    }
                    Err(_) => {
                        ws.position_error =
                            Some(neondojo_i18n::I18n::t(locale, "candidate", "loadFailed").into())
                    }
                }
                ws.position_result_loading = false;
                ws.load_visible_comparison(window, cx);
                cx.notify();
                true
            });
            if !matches!(published, Ok(true)) {
                return;
            }
            let details = details.await;
            let _ = this.update(cx, |ws, cx| {
                if !ws.accepts_position_result(epoch, position_id, analysis_id.as_deref()) {
                    return;
                }
                let book_is_current =
                    cx.try_global::<OpeningBookSettingsRevision>().copied() == book_revision;
                if book_is_current {
                    ws.opening_book_loading = false;
                }
                let Ok((bookmarked, book, pos_jobs, saved_rollouts)) = details else {
                    cx.notify();
                    return;
                };
                ws.bookmarked = bookmarked;
                ws.checker_rollouts = saved_rollouts;
                if book_is_current {
                    ws.opening_book = book;
                }

                let pos_jobs = match pos_jobs {
                    Ok(jobs) => jobs,
                    Err(error) => {
                        ws.dice_state.on_failed(
                            position_id,
                            active_engine,
                            crate::i18n::format_domain_error(
                                crate::i18n::current_locale(cx),
                                &error,
                            ),
                        );
                        cx.notify();
                        return;
                    }
                };
                // Synchronize DiceTabState with any stored/running dice job for active_engine
                if let Some(dice_job) = pos_jobs.iter().find(|j| j.kind == "dice") {
                    ws.dice_state
                        .on_job_update(position_id, active_engine, dice_job);
                    if matches!(dice_job.status.as_str(), "queued" | "running") {
                        let job_clone = dice_job.clone();
                        ws.job_controller.update(cx, |jc, cx| {
                            jc.track_dice_job(position_id, active_engine, job_clone, cx);
                        });
                    }
                } else if ws.catalog_initialized
                    && ws.active_tab == AnalysisDetailTab::Overview
                    && ws.checker_subtab == CheckerSubTab::Dice
                {
                    // Debounce only automatic work. Never claim a job in the state
                    // machine until the selection has actually settled.
                    ws.dice_delay = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(180))
                            .await;
                        let _ = this.update(cx, |ws, cx| {
                            if !ws.accepts_position_result(
                                epoch,
                                position_id,
                                analysis_id.as_deref(),
                            ) || ws.calculation_engine(cx) != active_engine
                                || ws.active_tab != AnalysisDetailTab::Overview
                                || ws.checker_subtab != CheckerSubTab::Dice
                            {
                                return;
                            }
                            if let DiceTransitionAction::StartCalculation {
                                position_id: pid,
                                engine,
                            } = ws.dice_state.on_missing_result(position_id, active_engine)
                            {
                                ws.job_controller.update(cx, |jc, cx| {
                                    jc.start_position_job(
                                        pid,
                                        PositionJobKind::Dice,
                                        engine,
                                        None,
                                        cx,
                                    );
                                });
                                cx.notify();
                            }
                        });
                    }));
                }

                cx.notify();
            });
        }));
    }

    fn refresh_opening_book(&mut self, cx: &mut Context<Self>) {
        let Some(position_id) = self.active_position().map(|position| position.id) else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|app| app.facade())
        else {
            return;
        };
        let epoch = self.position_epoch;
        let book_revision = cx.try_global::<OpeningBookSettingsRevision>().copied();
        self.opening_book = None;
        self.opening_book_loading = true;
        cx.notify();

        let task = TokioBridge::read(cx, move || async move {
            facade.lookup_opening_book_position(position_id).await
        });
        cx.spawn(async move |entity, cx| {
            let book = task.await.ok().and_then(Result::ok);
            let _ = entity.update(cx, |ws, cx| {
                if ws.position_epoch == epoch
                    && ws.active_checker_position_id() == Some(position_id)
                    && cx.try_global::<OpeningBookSettingsRevision>().copied() == book_revision
                {
                    ws.opening_book = book;
                    ws.opening_book_loading = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn accepts_position_result(
        &self,
        epoch: u64,
        position_id: Uuid,
        analysis_id: Option<&str>,
    ) -> bool {
        self.position_epoch == epoch
            && self.active_checker_position_id() == Some(position_id)
            && self.catalog_selected_id.as_deref() == analysis_id
    }

    fn begin_catalog_read(&mut self, cursor: Option<String>) -> (u64, AnalysisCatalogQuery) {
        self.catalog_epoch = self.catalog_epoch.wrapping_add(1);
        (
            self.catalog_epoch,
            AnalysisCatalogQuery {
                limit: Some(50),
                cursor,
                position_id: self.active_checker_position_id(),
            },
        )
    }

    fn apply_catalog_page(&mut self, epoch: u64, page: AnalysisCatalogPage, append: bool) -> bool {
        if self.catalog_epoch != epoch || self.match_id != Some(page.match_id) {
            return false;
        }
        if !self.catalog_initialized
            || self.catalog_source_revision != page.source_revision
            || self.catalog_selected_id != page.selected_id
            || self.catalog_selected.as_ref().map(|e| &e.id)
                != page.selected.as_ref().map(|e| &e.id)
        {
            self.invalidate_card_suggestions();
        }
        if append {
            self.catalog_items.extend(page.items);
        } else {
            self.catalog_items = page.items;
        }
        self.catalog_initialized = true;
        self.catalog_selected = page.selected;
        self.catalog_selected_id = page.selected_id;
        self.catalog_source_revision = page.source_revision;
        self.catalog_next_cursor = page.next_cursor;
        self.catalog_loading = false;
        true
    }

    fn refresh_catalog(
        &mut self,
        match_id: Uuid,
        cursor: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let append = cursor.is_some();
        let (epoch, query) = self.begin_catalog_read(cursor);
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.catalog_loading = true;
        let read = TokioBridge::read(cx, move || async move {
            facade.list_analysis_catalog(match_id, query).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let page = match format_facade_task_result(current_locale(cx), result) {
                    Ok(page) => page,
                    Err(err) => {
                        if ws.match_id == Some(match_id) && ws.catalog_epoch == epoch {
                            cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                                "catalog-load",
                                BannerKind::Error,
                                err,
                            )));
                            ws.catalog_loading = false;
                            if !ws.catalog_initialized
                                && let Some(id) = ws.active_checker_position_id()
                            {
                                ws.load_position_details(id, window, cx);
                            } else {
                                ws.load_visible_comparison(window, cx);
                            }
                            cx.notify();
                        }
                        return;
                    }
                };
                let first_page = !ws.catalog_initialized;
                let previous_revision = ws.catalog_source_revision;
                let previous_requested_id = ws.catalog_selected_id.clone();
                let previous_selection = ws.catalog_selected.as_ref().map(|entry| entry.id.clone());
                if !ws.apply_catalog_page(epoch, page, append) {
                    return;
                }
                let selection_changed = previous_requested_id != ws.catalog_selected_id
                    || previous_selection.as_deref()
                        != ws.catalog_selected.as_ref().map(|entry| entry.id.as_str());
                if selection_changed {
                    if let Some(game) = ws.current_game_no {
                        ws.load_game_assessments(match_id, game, cx);
                    }
                    ws.load_cube_decisions(match_id, window, cx);
                    ws.load_match_errors(match_id, cx);
                    ws.refresh_recorded_review(false, window, cx);
                    if ws.active_tab == AnalysisDetailTab::Statistics {
                        ws.load_statistics(match_id, cx);
                    }
                }
                let analysis_changed = first_page
                    || previous_revision != ws.catalog_source_revision
                    || selection_changed;
                if analysis_changed && ws.active_tab == AnalysisDetailTab::Cards {
                    ws.refresh_card_suggestions(cx);
                }
                if analysis_changed && let Some(id) = ws.active_checker_position_id() {
                    ws.load_position_details(id, window, cx);
                } else {
                    ws.load_visible_comparison(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_displayed_analysis(
        &mut self,
        analysis_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(match_id) = self.match_id else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.catalog_menu_open = false;
        let write = TokioBridge::write(cx, move || async move {
            facade
                .select_displayed_analysis(match_id, analysis_id)
                .await
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = write.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.match_id != Some(match_id) {
                    return;
                }
                match res {
                    Ok(Ok(_)) => ws.refresh_catalog(match_id, None, window, cx),
                    Ok(Err(err)) => ws.catalog_write_failed(
                        match_id,
                        "select-analysis-err",
                        Ok(err),
                        window,
                        cx,
                    ),
                    Err(err) => ws.catalog_write_failed(
                        match_id,
                        "select-analysis-err",
                        Err(err),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reports a failed catalog write of the open match. A conflict or a missing
    /// entry means another change won, so the catalog is reloaded as well.
    fn catalog_write_failed(
        &mut self,
        match_id: Uuid,
        notice_id: &'static str,
        failure: Result<neondojo::domain_error::DomainError, tokio::task::JoinError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.match_id != Some(match_id) {
            return;
        }
        let (message, stale) = match failure {
            Ok(err) => (
                crate::i18n::format_domain_error(crate::i18n::current_locale(cx), &err),
                matches!(err.kind, ErrorKind::Conflict | ErrorKind::NotFound)
                    || (notice_id == "select-analysis-err"
                        && err.kind == ErrorKind::UnprocessableEntity),
            ),
            Err(err) => (format_task_interruption(current_locale(cx), &err), false),
        };
        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
            notice_id,
            BannerKind::Error,
            message,
        )));
        if stale {
            self.refresh_catalog(match_id, None, window, cx);
        }
    }

    fn delete_catalog_entry(
        &mut self,
        analysis_id: String,
        source_revision: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(match_id) = self.match_id else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let write = TokioBridge::write(cx, move || async move {
            facade
                .delete_analysis_entry(match_id, &analysis_id, source_revision)
                .await
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = write.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.match_id != Some(match_id) {
                    return;
                }
                match res {
                    Ok(Ok(())) => ws.refresh_catalog(match_id, None, window, cx),
                    Ok(Err(err)) => ws.catalog_write_failed(
                        match_id,
                        "delete-analysis-err",
                        Ok(err),
                        window,
                        cx,
                    ),
                    Err(err) => ws.catalog_write_failed(
                        match_id,
                        "delete-analysis-err",
                        Err(err),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_cube_decisions(&mut self, match_id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.cube_page = 1;
        self.cube_next_cursor = None;
        self.cube_total = None;
        self.cube_loading_more = false;
        self.load_cube_page(match_id, None, window, cx);
    }

    pub(crate) fn load_more_cube_decisions(
        &mut self,
        match_id: Uuid,
        select_index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cube_loading || self.cube_loading_more {
            return;
        }
        let has_more = self.cube_next_cursor.is_some()
            || self
                .cube_total
                .is_some_and(|total| (self.cube_decisions.len() as i64) < total);
        if !has_more {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.cube_loading_more = true;
        let next_page = self.cube_page + 1;
        let after = self.cube_next_cursor.clone();
        let mut query = ReviewQuery {
            analysis_id: self.catalog_selected_id.clone(),
            game_no: self.cube_filter.game_no,
            player: self.cube_filter.player,
            kind: Some("cube".to_string()),
            severity: self.cube_filter.severity,
            errors_only: self.cube_filter.errors_only,
            limit: Some(100),
            page: after.is_none().then_some(next_page),
            after,
        };
        let filter_snapshot = self.cube_filter.clone();
        let analysis_snapshot = self.catalog_selected_id.clone();
        cx.notify();
        let starting_target = self.active_target.clone();
        let loaded = self.cube_decisions.len();
        let read = TokioBridge::read(cx, move || async move {
            let mut last_page = next_page;
            let mut page = facade
                .list_review_decisions(match_id, query.clone())
                .await?;
            // Backwards wrap can target the last decision several pages ahead.
            while let Some(index) = select_index
                && index >= loaded + page.items.len()
                && page
                    .total
                    .is_some_and(|n| n > (loaded + page.items.len()) as i64)
                && !page.items.is_empty()
            {
                last_page += 1;
                query.page = Some(last_page);
                query.after = None;
                let next = facade
                    .list_review_decisions(match_id, query.clone())
                    .await?;
                if next.items.is_empty() {
                    break;
                }
                page.total = next.total;
                page.next_cursor = next.next_cursor;
                page.items.extend(next.items);
            }
            Ok((last_page, page))
        });
        self.cube_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.cube_loading_more = false;
                if ws.match_id != Some(match_id)
                    || ws.cube_filter != filter_snapshot
                    || ws.catalog_selected_id != analysis_snapshot
                {
                    return;
                }
                let result = format_facade_task_result(current_locale(cx), result);
                if let Ok((last_page, page)) = result {
                    ws.cube_page = last_page;
                    ws.cube_next_cursor = page.next_cursor;
                    if let Some(total) = page.total {
                        ws.cube_total = Some(total);
                    }
                    let mut seen: BTreeSet<_> =
                        ws.cube_decisions.iter().map(|d| d.id.clone()).collect();
                    ws.cube_decisions
                        .extend(page.items.into_iter().filter(|d| seen.insert(d.id.clone())));
                    if ws.active_tab == AnalysisDetailTab::Cube
                        && ws.active_target == starting_target
                        && let Some(index) = select_index
                    {
                        ws.select_cube_index(index, window, cx);
                    }
                } else if let Err(message) = result {
                    cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                        "cube-load",
                        BannerKind::Error,
                        message,
                    )));
                }
                cx.notify();
            });
        }));
    }

    fn load_cube_rollout_count(&mut self, move_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let remote_game = self
            .active_cube_decision()
            .filter(|dec| {
                dec.decision.played == "double" && self.current_game_no != Some(dec.game_no)
            })
            .and_then(|dec| Some((self.match_id?, dec.game_no)));
        let read = TokioBridge::read(cx, move || async move {
            let count = facade
                .rollout_summary(RolloutTargetQuery {
                    position_id: None,
                    move_id: Some(move_id),
                    subject: Some(RolloutSubject::Cube),
                })
                .await;
            let reply = if let Some((id, game)) = remote_game {
                facade
                    .get_move_catalog(id, game)
                    .await
                    .ok()
                    .and_then(|catalog| cube_stats::recorded_reply(&catalog.items, move_id))
            } else {
                None
            };
            (count, reply)
        });
        self.cube_rollout_task = Some(cx.spawn(async move |this, cx| {
            let Ok((count, reply)) = read.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                if ws.active_cube_decision().and_then(|c| c.move_id) != Some(move_id) {
                    return;
                }
                ws.cube_rollout_count = count.unwrap_or_default().count;
                ws.recorded_reply = reply.map(|action| (move_id, action));
                cx.notify();
            });
        }));
    }

    fn load_match_luck(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        // Both operations own the same task slot. Replacing it cancels its completion handler.
        if self.match_luck_loading || self.match_luck_calculating {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.match_luck_loading = true;
        self.match_luck_error = None;
        let read = TokioBridge::read(
            cx,
            move || async move { facade.get_match_luck(match_id).await },
        );
        self.match_luck_task = Some(cx.spawn(async move |this, cx| {
            let res = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.match_id != Some(match_id) {
                    return;
                }
                ws.match_luck_loading = false;
                if let Ok(Ok(luck)) = res {
                    ws.match_luck = luck;
                }
                cx.notify();
            });
        }));
    }

    pub(crate) fn calculate_match_luck(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        if self.match_luck_calculating || self.match_luck_loading {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.match_luck_calculating = true;
        self.match_luck_error = None;
        cx.notify();
        let write = TokioBridge::write(cx, move || async move {
            facade.calculate_match_luck(match_id).await
        });
        self.match_luck_task = Some(cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.match_id != Some(match_id) {
                    return;
                }
                ws.match_luck_calculating = false;
                match res {
                    Ok(Ok(luck)) => {
                        ws.match_luck = Some(luck);
                        ws.match_luck_error = None;
                    }
                    Ok(Err(err)) => {
                        ws.match_luck_error = Some(crate::i18n::format_domain_error(
                            crate::i18n::current_locale(cx),
                            &err,
                        ));
                    }
                    Err(err) => {
                        ws.match_luck_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    fn load_match_errors(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let analysis_id = self.catalog_selected_id.clone();
        let analysis_check = analysis_id.clone();
        self.session.failed = false;
        self.session.points.clear();
        self.match_errors.clear();
        let read = TokioBridge::read(cx, move || async move {
            let mut collected = Vec::new();
            let mut after = None;
            loop {
                let page = facade
                    .list_review_decisions(
                        match_id,
                        ReviewQuery {
                            analysis_id: analysis_id.clone(),
                            game_no: None,
                            player: None,
                            kind: None,
                            severity: None,
                            errors_only: true,
                            limit: Some(100),
                            after,
                            page: None,
                        },
                    )
                    .await?;
                collected.extend(
                    page.items
                        .into_iter()
                        .filter_map(session::ErrorPoint::from_review),
                );
                after = page.next_cursor;
                if after.is_none() {
                    break;
                }
            }
            Ok::<_, neondojo::domain_error::DomainError>(collected)
        });
        self.match_errors_task = Some(cx.spawn(async move |this, cx| {
            let res = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.match_id != Some(match_id) || ws.catalog_selected_id != analysis_check {
                    return;
                }
                if let Ok(Ok(errors)) = res {
                    ws.match_errors = errors
                        .iter()
                        .filter_map(session::ErrorPoint::checker)
                        .collect();
                    ws.session.points = errors.into_iter().map(Rc::new).collect();
                } else {
                    ws.session.failed = true;
                }
                cx.notify();
            });
        }));
    }

    fn refresh_recorded_review(
        &mut self,
        activate_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (
            Some(match_id),
            Some(ActiveBoardTarget::RecordedCube {
                move_id,
                unavailable,
                ..
            }),
        ) = (self.match_id, self.active_target.as_mut())
        {
            self.history_cube_review = None;
            *unavailable = false;
            let move_id = *move_id;
            self.load_cube_page(
                match_id,
                Some(CubeLookup::Move {
                    id: move_id,
                    activate_tab,
                }),
                window,
                cx,
            );
        }
    }

    fn load_cube_page(
        &mut self,
        match_id: Uuid,
        target: Option<CubeLookup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let history_lookup = matches!(target, Some(CubeLookup::Move { .. }));
        if !history_lookup {
            self.cube_loading = true;
        }
        let mut query = ReviewQuery {
            analysis_id: self.catalog_selected_id.clone(),
            game_no: self.cube_filter.game_no,
            player: self.cube_filter.player,
            kind: Some("cube".to_string()),
            severity: self.cube_filter.severity,
            errors_only: self.cube_filter.errors_only,
            limit: Some(100),
            after: None,
            page: (!history_lookup).then_some(1),
        };
        if history_lookup {
            query.game_no = self.current_game_no;
            query.player = None;
            query.severity = None;
            query.errors_only = false;
        }
        let starting_tab = self.active_tab;
        let epoch = self.game_epoch;
        let read = TokioBridge::read(cx, move || async move {
            let mut page = facade
                .list_review_decisions(match_id, query.clone())
                .await?;
            let mut page_no = 1;
            if let Some(lookup) = target {
                while !page.items.iter().any(|row| lookup.matches(row)) {
                    if history_lookup {
                        let Some(after) = page.next_cursor.take() else {
                            break;
                        };
                        query.after = Some(after);
                        page = facade
                            .list_review_decisions(match_id, query.clone())
                            .await?;
                    } else {
                        // Retain earlier pages for correct ordinals and backward navigation.
                        if page.total.is_none_or(|n| n <= page.items.len() as i64) {
                            break;
                        }
                        page_no += 1;
                        query.page = Some(page_no);
                        let next = facade
                            .list_review_decisions(match_id, query.clone())
                            .await?;
                        if next.items.is_empty() {
                            break;
                        }
                        page.total = next.total;
                        page.items.extend(next.items);
                    }
                }
            }
            Ok((page_no, page))
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if !history_lookup {
                    ws.cube_loading = false;
                }
                if ws.match_id != Some(match_id)
                    || (target.is_some() && ws.game_epoch != epoch)
                    || (!history_lookup && target.is_some() && ws.active_tab != starting_tab)
                {
                    return;
                }
                if let Some(CubeLookup::Move { id, .. }) = target
                    && !matches!(ws.active_target, Some(ActiveBoardTarget::RecordedCube { move_id, .. }) if id == move_id)
                {
                    return;
                }
                let result = format_facade_task_result(current_locale(cx), result);
                let (page_no, mut page) = match result {
                    Ok(page) => page,
                    Err(message) => {
                        if target.is_some() || ws.active_tab == AnalysisDetailTab::Cube {
                            cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                                "cube-load",
                                BannerKind::Error,
                                message,
                            )));
                        }
                        cx.notify();
                        return;
                    }
                };
                if let Some(lookup) = target {
                    if let Some(index) = page.items.iter().position(|row| lookup.matches(row)) {
                        if let CubeLookup::Move { activate_tab, .. } = lookup {
                            ws.history_cube_review = Some(page.items.swap_remove(index));
                            if activate_tab && ws.active_tab == starting_tab && starting_tab != AnalysisDetailTab::Notes {
                                ws.active_tab = AnalysisDetailTab::Cube;
                                ws.load_cube_decisions(match_id, window, cx);
                            }
                        } else {
                            let id = page.items[index].id.clone();
                            let dno = page.items[index].decision.decision_no;
                            ws.cube_decisions = page.items;
                ws.cube_page = page_no;
                ws.cube_next_cursor = page.next_cursor;
                ws.cube_total = page.total;
                ws.cube_loading_more = false;
                            ws.select_cube_decision(id, dno, None, window, cx);
                        }
                    } else if matches!(lookup, CubeLookup::Decision(_)) {
                        let message = neondojo_i18n::I18n::t(
                            crate::i18n::current_locale(cx),
                            "app",
                            "error.positionMissing",
                        );
                        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                            "cube-target-missing",
                            BannerKind::Error,
                            message,
                        )));
                    } else if let Some(ActiveBoardTarget::RecordedCube { unavailable, .. }) =
                        &mut ws.active_target
                    {
                        *unavailable = true;
                    }
                    cx.notify();
                    return;
                }
                ws.cube_decisions = page.items;
                ws.cube_page = page_no;
                ws.cube_next_cursor = page.next_cursor;
                ws.cube_total = page.total;
                ws.cube_loading_more = false;
                if ws.game_navigation.is_none()
                    && ws.active_target.is_none()
                    && ws.positions.is_empty()
                    && let Some(game) = ws.current_game().filter(|game| game.position_count == 0)
                    && let Some(cube) = ws
                        .cube_decisions
                        .iter()
                        .find(|row| row.game_no == game.game_no)
                {
                    ws.select_cube_decision(
                        cube.id.clone(),
                        cube.decision.decision_no,
                        None,
                        window,
                        cx,
                    );
                }
                if ws.game_navigation.is_none()
                    && ws.history_cube_review.is_none()
                    && !matches!(ws.active_target, Some(ActiveBoardTarget::RecordedCube { .. }))
                    && ws.active_tab == AnalysisDetailTab::Cube
                {
                    let current_sel = match &ws.active_target {
                        Some(ActiveBoardTarget::Cube { review_id, .. }) => Some(review_id.as_str()),
                        _ => None,
                    };
                    if let Some((pick_id, pick_dno)) = ws
                        .cube_auto_select
                        .next_auto_selection(current_sel, &ws.cube_decisions, ws.current_game_no)
                        .map(|p| (p.id.clone(), p.decision.decision_no))
                    {
                        ws.select_cube_decision(pick_id, pick_dno, None, window, cx);
                    }
                }
                cx.notify();
            });
        });
        if history_lookup {
            self.history_cube_load_task = Some(task);
        } else {
            self.cube_load_task = Some(task);
        }
    }

    fn load_statistics(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        self.stats_load_task = None;
        if self
            .statistics
            .as_ref()
            .is_some_and(|s| s.analysis_id != self.catalog_selected_id)
        {
            self.statistics = None;
        }
        self.statistics_loading = false;
        cx.notify();
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.statistics_loading = true;
        let analysis_id = self.catalog_selected_id.clone();
        let analysis_id_check = analysis_id.clone();
        let read = TokioBridge::read(cx, move || async move {
            facade
                .get_match_statistics(
                    match_id,
                    CatalogStatisticsQuery {
                        analysis_id,
                        game_no: None,
                    },
                )
                .await
        });

        self.stats_load_task = Some(cx.spawn(async move |this, cx| {
            let res = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.match_id != Some(match_id) || ws.catalog_selected_id != analysis_id_check {
                    return;
                }
                ws.statistics_loading = false;
                ws.statistics = res.ok().and_then(Result::ok);
                cx.notify();
            });
        }));
    }

    fn load_compare_statistics(
        &mut self,
        slot_a: bool,
        analysis_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(match_id) = self.match_id else {
            return;
        };
        let slot_idx = usize::from(!slot_a);
        self.compare_stats[slot_idx] = ComparisonStatistics {
            analysis_id: Some(analysis_id.clone()),
            ..Default::default()
        };
        let locale = crate::i18n::current_locale(cx);
        cx.notify();
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            self.compare_stats[slot_idx].result = Some(Err(neondojo_i18n::I18n::t(
                locale,
                "analysis-catalog",
                "unavailable",
            )
            .into()));
            return;
        };
        let analysis_id_check = analysis_id.clone();
        let read = TokioBridge::read(cx, move || async move {
            facade
                .get_match_statistics(
                    match_id,
                    CatalogStatisticsQuery {
                        analysis_id: Some(analysis_id),
                        game_no: None,
                    },
                )
                .await
        });
        self.compare_stats[slot_idx].task = Some(cx.spawn(async move |this, cx| {
            let stats = read
                .await
                .map_err(|err| err.to_string())
                .and_then(|res| res.map_err(|err| crate::i18n::format_domain_error(locale, &err)));
            let _ = this.update(cx, |ws, cx| {
                ws.apply_compare_statistics(match_id, slot_a, &analysis_id_check, stats);
                cx.notify();
            });
        }));
    }

    fn apply_compare_statistics(
        &mut self,
        match_id: Uuid,
        slot_a: bool,
        analysis_id: &str,
        stats: Result<MatchAnalysisStatistics, String>,
    ) {
        let slot = &mut self.compare_stats[usize::from(!slot_a)];
        if self.match_id == Some(match_id) && slot.analysis_id.as_deref() == Some(analysis_id) {
            slot.result = Some(stats);
        }
    }

    fn observed_rolls_game_no(&self) -> Option<i32> {
        self.current_game_no
            .filter(|_| self.observed_rolls_game_only)
    }

    fn load_observed_rolls(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.observed_rolls_error = None;
        let game_no = self.observed_rolls_game_no();
        let read = TokioBridge::read(cx, move || async move {
            facade.match_dice(match_id, game_no).await
        });

        self.rolls_load_task = Some(cx.spawn(async move |this, cx| {
            let res = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.match_id != Some(match_id) || ws.observed_rolls_game_no() != game_no {
                    return;
                }
                match res {
                    Ok(Ok(stats)) => {
                        ws.observed_rolls = Some(stats);
                        ws.observed_rolls_error = None;
                    }
                    Ok(Err(err)) => {
                        ws.observed_rolls_error = Some(err.to_string());
                    }
                    Err(err) => {
                        ws.observed_rolls_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        }));
    }

    // ── Notes Persistence & 409 Conflict Preservation ────────────────────────

    pub(crate) fn load_current_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.current_note_target_key();
        self.comment_binding
            .sync(&self.notes_drafts, key, &self.comment_input, window, cx);
        if let Some(key) = key {
            self.refresh_note(key, cx);
        }
    }

    fn refresh_note(&self, key: NoteTargetKey, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };

        let read = TokioBridge::read(cx, move || async move {
            tokio::join!(
                facade.get_annotations(key.kind, key.target_id),
                facade.annotation_tag_styles()
            )
        });

        cx.spawn(async move |this, cx| {
            let Ok((annotation, names)) = read.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                if let Ok(ann) = annotation {
                    ws.notes_drafts.as_mut(cx).merge_loaded(&ann);
                }
                if let Ok(names) = names {
                    ws.note_tag_styles = names;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn add_note_tag(&mut self, raw: &str, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.current_note_target_key() else {
            return false;
        };
        self.notes_validation_error = self
            .notes_drafts
            .as_mut(cx)
            .ensure_entry(key)
            .add_tag(raw)
            .err();
        cx.notify();
        self.notes_validation_error.is_none()
    }

    fn save_current_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.current_note_target_key() else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };

        let comment_val = self.comment_input.read(cx).value().to_string();
        let submitted = self
            .notes_drafts
            .as_mut(cx)
            .ensure_entry(key)
            .prepare_update(comment_val);
        let submitted = match submitted {
            Ok(update) => update,
            Err(err) => {
                self.notes_validation_error = Some(err);
                cx.notify();
                return;
            }
        };

        self.notes_saving = true;
        self.notes_saved_feedback = false;
        self.notes_validation_error = None;
        let match_id = self.match_id;
        cx.notify();

        let write = TokioBridge::write(cx, move || state::save_note(facade, key, submitted));

        cx.spawn_in(window, async move |this, cx| {
            let res = write.await;
            let _ = this.update_in(cx, |ws, _window, cx| {
                ws.notes_saving = false;
                match res {
                    Ok(Ok((saved, submitted))) => {
                        ws.notes_drafts.as_mut(cx).mark_saved(&saved, &submitted);
                        ws.notes_saved_feedback = ws.current_note_target_key() == Some(key)
                            && !ws.notes_drafts.read(cx).has_dirty(key);
                        if let Some(mid) = match_id {
                            cx.emit(WorkspaceEvent::AnnotationSaved { match_id: mid });
                        }
                    }
                    Ok(Err(err)) => {
                        if err.kind == ErrorKind::Conflict {
                            ws.notes_drafts.as_mut(cx).mark_conflict(key, &err);
                        } else if ws.current_note_target_key() == Some(key) {
                            ws.notes_validation_error = Some(err.into());
                        }
                    }
                    Err(err) => {
                        if ws.current_note_target_key() == Some(key) {
                            ws.notes_validation_error = Some(
                                neondojo_i18n::AppError::new("annotation", "saveInterrupted")
                                    .with_diagnostic(err.to_string())
                                    .into(),
                            );
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn unsaved_note_count(&self, cx: &App) -> usize {
        self.notes_drafts.read(cx).dirty_keys().len()
    }

    /// Saves every note with unsaved changes, including drafts kept from other
    /// matches. Resolves to the number of notes still unsaved afterwards, for
    /// example after an edit conflict or an invalid comment.
    pub(crate) fn save_unsaved_notes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Task<usize> {
        let keys = self.notes_drafts.read(cx).dirty_keys();
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return gpui_kit::Task::ready(keys.len());
        };
        let mut writes = Vec::with_capacity(keys.len());
        for key in keys {
            let Some(comment) = self
                .notes_drafts
                .read(cx)
                .get(key)
                .map(|draft| draft.comment.clone())
            else {
                continue;
            };
            // An over-long comment stays unsaved and is counted below.
            let Ok(submitted) = self
                .notes_drafts
                .as_mut(cx)
                .ensure_entry(key)
                .prepare_update(comment)
            else {
                continue;
            };
            let facade = facade.clone();
            writes.push((
                key,
                TokioBridge::write(cx, move || state::save_note(facade, key, submitted)),
            ));
        }
        let match_id = self.match_id;
        cx.spawn_in(window, async move |this, cx| {
            let mut results = Vec::with_capacity(writes.len());
            for (key, write) in writes {
                results.push((key, write.await));
            }
            this.update(cx, |ws, cx| {
                let mut saved_any = false;
                for (key, result) in results {
                    match result {
                        Ok(Ok((saved, submitted))) => {
                            ws.notes_drafts.as_mut(cx).mark_saved(&saved, &submitted);
                            saved_any = true;
                        }
                        Ok(Err(err)) => {
                            ws.notes_drafts.as_mut(cx).mark_conflict(key, &err);
                        }
                        Err(_) => {}
                    }
                }
                if saved_any && let Some(match_id) = match_id {
                    cx.emit(WorkspaceEvent::AnnotationSaved { match_id });
                }
                cx.notify();
                ws.unsaved_note_count(cx)
            })
            .unwrap_or(0)
        })
    }

    fn resolve_note_conflict(
        &mut self,
        keep_my_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_note_target_key() else {
            return;
        };
        let Some(requested_draft) = self.notes_drafts.read(cx).get(key).cloned() else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };

        let read = TokioBridge::read(cx, move || async move {
            facade.get_annotations(key.kind, key.target_id).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let latest = match format_facade_task_result(current_locale(cx), result) {
                    Ok(latest) => latest,
                    Err(err) => {
                        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                            "note-conflict-err",
                            BannerKind::Error,
                            err,
                        )));
                        return;
                    }
                };
                ws.apply_note_conflict_resolution(
                    key,
                    &requested_draft,
                    &latest,
                    keep_my_draft,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    fn apply_note_conflict_resolution(
        &mut self,
        key: NoteTargetKey,
        requested_draft: &NoteDraft,
        latest: &Annotation,
        keep_my_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current_note_target_key() != Some(key)
            || self.notes_drafts.read(cx).get(key) != Some(requested_draft)
        {
            return;
        }
        if keep_my_draft {
            self.notes_drafts
                .as_mut(cx)
                .rebase_draft_version(key, latest.version);
            self.save_current_note(window, cx);
        } else {
            self.notes_drafts
                .as_mut(cx)
                .accept_server_latest(key, latest);
        }
    }

    // ── Cards Operations ─────────────────────────────────────────────────────

    fn refresh_card_suggestions(&mut self, cx: &mut Context<Self>) {
        let (Some(match_id), Some(deck_id)) = (self.match_id, self.selected_deck_id) else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.card_suggestions_loading = true;
        cx.notify();

        let read = TokioBridge::read(cx, move || async move {
            facade
                .suggest_cards(
                    deck_id,
                    SuggestionQuery {
                        match_id,
                        player: None,
                        min_loss: 0.04,
                    },
                )
                .await
        });

        self.card_suggestions_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.match_id != Some(match_id) || ws.selected_deck_id != Some(deck_id) {
                    return;
                }
                ws.card_suggestions_loading = false;
                let suggestions = match format_facade_task_result(current_locale(cx), result) {
                    Ok(suggestions) => suggestions,
                    Err(err) => {
                        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                            "card-suggestions-load",
                            BannerKind::Error,
                            err,
                        )));
                        cx.notify();
                        return;
                    }
                };
                let atlas = cx
                    .try_global::<DesktopAppContext>()
                    .map(|ctx| ctx.board_atlas.clone())
                    .unwrap_or_default();
                let players = ws.player_names(cx);
                ws.suggestion_boards.clear();
                ws.selected_suggestions.clear();

                for (ix, item) in suggestions.items.iter().enumerate() {
                    if !item.in_deck {
                        ws.selected_suggestions.insert(item.reference);
                    }
                    let pos = &item.position;
                    let mut arr = [0i32; 26];
                    for (dst, &src) in arr.iter_mut().zip(pos.board.iter()) {
                        *dst = src;
                    }
                    let bp = BoardPosition {
                        board: arr,
                        player: u8::try_from(pos.player).unwrap_or(0).min(1),
                        dice: pos
                            .dice
                            .iter()
                            .filter_map(|&d| u8::try_from(d).ok())
                            .collect(),
                        gnubg_match_id: pos.gnubg_match_id.clone(),
                        notation: pos.notation.clone(),
                    };
                    let bv = cx.new(|cx| {
                        let mut view = BoardView::new(
                            SharedString::from(format!("suggestion-mini-board-{ix}")),
                            atlas.clone(),
                        );
                        crate::app_context::bind_localized_board_labels(&mut view, cx);
                        view.set_players(players[0].as_ref(), players[1].as_ref(), cx);
                        view.set_show_player_bars(false, cx);
                        view.set_show_pip_counts(false, cx);
                        view.set_position(bp, cx);
                        view
                    });
                    ws.suggestion_boards.insert(item.reference, bv);
                }
                ws.card_suggestions = Some(suggestions);
                cx.notify();
            });
        }));
    }

    fn create_new_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_deck_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.cards_busy = true;
        cx.notify();
        let write = TokioBridge::write(cx, move || async move { facade.create_deck(name).await });

        cx.spawn_in(window, async move |this, cx| {
            let res = write.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.cards_busy = false;
                match res {
                    Ok(Ok(deck)) => {
                        ws.select_card_deck(deck.id);
                        ws.decks.push(deck);
                        ws.refresh_card_suggestions(cx);
                        ws.new_deck_input
                            .update(cx, |inp, cx| inp.set_value("", window, cx));
                        ws.cards_status = Some(UiText::localized("card-suggestion", "deckCreated"));
                    }
                    Ok(Err(err)) => {
                        ws.cards_status = Some(err.into());
                    }
                    Err(err) => {
                        ws.cards_status =
                            Some(format_task_interruption(current_locale(cx), &err).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn selected_checker_decision(&self) -> Option<Uuid> {
        match self.active_target {
            Some(ActiveBoardTarget::Checker { position_id }) => Some(position_id),
            _ => None,
        }
    }

    fn checker_card_feedback(&self) -> Option<&UiText> {
        let (position_id, message) = self.checker_card_feedback.as_ref()?;
        (Some(*position_id) == self.selected_checker_decision()).then_some(message)
    }

    fn checker_card_request(&self) -> Option<AddCards> {
        let position_id = self.selected_checker_decision()?;
        Some(AddCards {
            analysis_id: self
                .position_result
                .as_ref()
                .filter(|result| result.position_id == position_id)
                .map(|result| result.analysis_id.clone())
                .or_else(|| self.catalog_selected_id.clone()),
            match_id: self.match_id,
            game_no: self.current_game_no,
            position_id: Some(position_id),
            min_loss: None,
            player: None,
            tags: Vec::new(),
        })
    }

    fn invalidate_card_suggestions(&mut self) {
        // A new displayed analysis can have the same match and deck IDs.
        self.card_suggestions_task = None;
        self.card_suggestions = None;
        self.card_suggestions_loading = false;
        self.selected_suggestions.clear();
        self.suggestion_boards.clear();
    }

    fn select_card_deck(&mut self, deck_id: Uuid) {
        if self.selected_deck_id != Some(deck_id) {
            self.selected_deck_id = Some(deck_id);
            self.invalidate_card_suggestions();
        }
    }

    fn add_cards_to_selected_deck(&mut self, current_position_only: bool, cx: &mut Context<Self>) {
        if self.cards_busy {
            return;
        }
        let Some(deck_id) = self.selected_deck_id else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        enum Request {
            Cards(AddCards),
            Cube(neondojo::recurring_mistakes::MistakeReference),
        }
        let req = if !current_position_only {
            Request::Cards(AddCards {
                analysis_id: self.catalog_selected_id.clone(),
                match_id: self.match_id,
                game_no: None,
                position_id: None,
                min_loss: Some(0.04),
                player: None,
                tags: Vec::new(),
            })
        } else if let Some(cube) = self
            .active_cube_decision()
            .and_then(ReviewDecision::cube_card_reference)
        {
            Request::Cube(cube)
        } else if let Some(request) = self.checker_card_request() {
            Request::Cards(request)
        } else {
            return;
        };
        let checker_id = match &req {
            Request::Cards(cards) => cards.position_id,
            Request::Cube(_) => None,
        };
        let deck_name = self
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.cards_status = None;
        self.checker_card_feedback = None;
        self.cards_busy = true;
        cx.notify();
        let write = TokioBridge::write(cx, move || async move {
            use neondojo::learning::{AddCardsResult, DecisionAddStatus};
            match req {
                Request::Cards(cards) => facade.add_cards(deck_id, cards).await,
                Request::Cube(reference) => {
                    let result = facade
                        .add_decisions_to_deck(deck_id, vec![reference])
                        .await?;
                    if let Some(item) = result.items.into_iter().next()
                        && matches!(
                            item.status,
                            DecisionAddStatus::Unavailable | DecisionAddStatus::NotFound
                        )
                    {
                        return Err(neondojo::domain_error::DomainError::invalid(
                            item.message
                                .unwrap_or_else(|| "Cube decision unavailable".into()),
                        ));
                    }
                    Ok(AddCardsResult {
                        added: result.added,
                        updated: result.updated,
                        total: result.total,
                    })
                }
            }
        });

        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |ws, cx| {
                ws.cards_busy = false;
                let message = match res {
                    Ok(Ok(r)) => {
                        if let Some(deck) = ws.decks.iter_mut().find(|d| d.id == deck_id) {
                            deck.card_count = r.total;
                        }
                        if ws.selected_deck_id == Some(deck_id)
                            && ws.active_tab == AnalysisDetailTab::Cards
                        {
                            ws.refresh_card_suggestions(cx);
                        }
                        if let Some(pid) = checker_id {
                            ws.record_saved(pid);
                            if ws.session.compact {
                                ws.load_history_marks(cx);
                            }
                            UiText::formatted(
                                "candidate",
                                if r.added > 0 {
                                    "addedToDeck"
                                } else {
                                    "alreadyInDeck"
                                },
                                [("name", deck_name.as_str().into())],
                            )
                        } else {
                            UiText::formatted(
                                "card-suggestion",
                                "cardsAdded",
                                [
                                    ("added", r.added.into()),
                                    ("updated", r.updated.into()),
                                    ("total", r.total.into()),
                                ],
                            )
                        }
                    }
                    Ok(Err(err)) => err.into(),
                    Err(err) => err.to_string().into(),
                };
                if let Some(position_id) = checker_id {
                    ws.checker_card_feedback = Some((position_id, message));
                } else {
                    ws.cards_status = Some(message);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_selected_card_suggestions(&mut self, cx: &mut Context<Self>) {
        let (Some(deck_id), Some(match_id)) = (self.selected_deck_id, self.match_id) else {
            return;
        };
        if self.selected_suggestions.is_empty() {
            return;
        }
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let decisions: Vec<SuggestionReference> =
            self.selected_suggestions.iter().copied().collect();
        let saved_references = decisions.clone();
        self.cards_busy = true;
        cx.notify();
        let write = TokioBridge::write(cx, move || async move {
            facade
                .save_suggested_cards(
                    deck_id,
                    SaveSuggestions {
                        match_id,
                        decisions,
                    },
                )
                .await
        });

        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |ws, cx| {
                ws.cards_busy = false;
                match res {
                    Ok(Ok(r)) => {
                        ws.mark_suggestions(&saved_references);
                        ws.cards_status = Some(UiText::formatted(
                            "card-suggestion",
                            "suggestionsSaved",
                            [("added", r.added.into()), ("updated", r.updated.into())],
                        ));
                        ws.refresh_card_suggestions(cx);
                    }
                    Ok(Err(err)) => {
                        ws.cards_status = Some(err.into());
                    }
                    Err(err) => {
                        ws.cards_status =
                            Some(format_task_interruption(current_locale(cx), &err).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── Stepping, Error Navigation, Bookmark, Dice, Welcome Import ───────────

    fn step_move(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.interleaved_rows();
        if rows.is_empty() {
            return;
        }
        let current_idx = rows
            .iter()
            .position(|row| row.is_selected(self.active_target.as_ref()));
        let next_idx = match current_idx {
            Some(idx) => {
                let target = idx as isize + delta;
                if target < 0 || target >= rows.len() as isize {
                    return;
                }
                target as usize
            }
            None => 0,
        };

        self.move_scroll
            .scroll_to_item(next_idx, gpui_kit::ScrollStrategy::Nearest);

        if let Some(target) = rows[next_idx].board_target() {
            self.select_history_target(target, window, cx);
        }
    }

    fn select_recorded_move(
        &mut self,
        move_id: Uuid,
        show_note: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.source_moves.iter().position(|mv| mv.id == move_id) else {
            let message = neondojo_i18n::I18n::t(
                crate::i18n::current_locale(cx),
                "app",
                "error.positionMissing",
            );
            cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                "recorded-move-missing",
                BannerKind::Error,
                message,
            )));
            return;
        };
        if show_note {
            self.select_detail_tab(AnalysisDetailTab::Notes, window, cx);
            self.notes_scope = AnnotationKind::Position;
            self.move_filter = MoveHistoryFilter::All;
        }
        let target = match self.source_moves[index].position_uuid {
            Some(position_id) => ActiveBoardTarget::Checker { position_id },
            None => ActiveBoardTarget::RecordedCube {
                move_id,
                unavailable: false,
                return_position_id: self.source_moves[..index]
                    .iter()
                    .rev()
                    .find_map(|mv| mv.position_uuid),
            },
        };
        self.select_history_target(target, window, cx);
        if let Some(row) = self
            .interleaved_rows()
            .iter()
            .position(|row| row.is_selected(self.active_target.as_ref()))
        {
            self.move_scroll
                .scroll_to_item(row, gpui_kit::ScrollStrategy::Nearest);
        }
    }

    fn select_history_target(
        &mut self,
        target: ActiveBoardTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            ActiveBoardTarget::Checker { position_id } => {
                if self.active_tab == AnalysisDetailTab::Cube {
                    self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);
                }
                self.select_checker_position(position_id, window, cx);
            }
            ActiveBoardTarget::Cube {
                review_id,
                decision_no,
                return_position_id,
            } => {
                if let Some(review) = self.cube_decisions.iter().find(|row| row.id == review_id) {
                    self.history_cube_review = Some(review.clone());
                }
                self.active_tab = AnalysisDetailTab::Cube;
                self.select_cube_decision(review_id, decision_no, return_position_id, window, cx);
            }
            ActiveBoardTarget::RecordedCube {
                move_id,
                return_position_id,
                ..
            } => {
                if self.active_tab == AnalysisDetailTab::Cube {
                    self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);
                }
                // Anchor navigation immediately, including while the saved review is loading.
                let return_position_id =
                    return_position_id.or_else(|| self.active_checker_position_id());
                self.preview.reset();
                self.set_board_target(
                    Some(ActiveBoardTarget::RecordedCube {
                        move_id,
                        unavailable: false,
                        return_position_id,
                    }),
                    window,
                    cx,
                );
                self.refresh_recorded_review(true, window, cx);
                self.sync_board(cx);
                if self.active_tab == AnalysisDetailTab::Notes {
                    self.load_current_note(window, cx);
                }
                self.persist_workspace_selection(cx);
                cx.notify();
            }
        }
    }

    fn effective_error_filter(&self) -> MoveHistoryFilter {
        if self.move_filter == MoveHistoryFilter::All {
            MoveHistoryFilter::Errors
        } else {
            self.move_filter
        }
    }

    fn filtered_match_errors(&self) -> Vec<MatchErrorRef> {
        let filter = self.effective_error_filter();
        self.match_errors
            .iter()
            .filter(|err| {
                filter.matches_severity(Some(err.severity))
                    && self
                        .move_player_filter
                        .is_none_or(|wanted| wanted == err.player)
            })
            .cloned()
            .collect()
    }

    fn filtered_game_error_positions(&self) -> Vec<Uuid> {
        let filter = self.effective_error_filter();
        if self.assessments.is_empty() && self.move_player_filter.is_none() {
            return self.error_positions.clone();
        }
        let mut out = Vec::new();
        for pos in &self.positions {
            if self
                .move_player_filter
                .is_some_and(|wanted| wanted != pos.player)
            {
                continue;
            }
            let sev = self.assessments.get(&pos.id).map(|a| a.severity);
            if filter.matches_severity(sev) {
                out.push(pos.id);
            }
        }
        out
    }

    fn cube_decision_count(&self) -> usize {
        self.cube_total
            .and_then(|total| usize::try_from(total).ok())
            .unwrap_or_default()
            .max(self.cube_decisions.len())
    }

    fn select_cube_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.cube_decisions.get(index) {
            self.select_cube_decision(row.id.clone(), row.decision.decision_no, None, window, cx);
        }
    }

    fn step_error(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.mixed {
            return self.step_mixed(forward, window, cx);
        }
        if self.active_tab == AnalysisDetailTab::Cube {
            if self.cube_loading || self.cube_decisions.is_empty() {
                return;
            }
            let current = match &self.active_target {
                Some(ActiveBoardTarget::Cube { review_id, .. }) => self
                    .cube_decisions
                    .iter()
                    .position(|row| row.id == *review_id),
                _ => None,
            };
            let index = cube_step_index(current, self.cube_decision_count(), forward);
            if index < self.cube_decisions.len() {
                self.select_cube_index(index, window, cx);
            } else if let Some(mid) = self.match_id {
                self.load_more_cube_decisions(mid, Some(index), window, cx);
            }
            return;
        }

        let match_errs = self.filtered_match_errors();
        if !match_errs.is_empty() {
            let index = checker_step_index(
                &self.positions,
                self.current_game_no,
                self.active_checker_position_id(),
                match_errs.iter().map(|e| (e.game_no, e.position_id)),
                forward,
            );
            let next_ref = &match_errs[index];
            if Some(next_ref.game_no) == self.current_game_no
                && self.positions.iter().any(|p| p.id == next_ref.position_id)
            {
                self.select_checker_position(next_ref.position_id, window, cx);
            } else {
                self.select_game(
                    next_ref.game_no,
                    Some(AnalysisTarget::Checker(next_ref.position_id)),
                    window,
                    cx,
                );
            }
            return;
        }

        let game_errs = self.filtered_game_error_positions();
        if game_errs.is_empty() {
            return;
        }
        let game = self.current_game_no.unwrap_or_default();
        let index = checker_step_index(
            &self.positions,
            Some(game),
            self.active_checker_position_id(),
            game_errs.iter().map(|id| (game, *id)),
            forward,
        );
        self.select_checker_position(game_errs[index], window, cx);
    }

    fn drill_checker_error(
        &mut self,
        player: i32,
        severity: MoveSeverity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stats_drilldown = None;
        self.move_player_filter = Some(player);
        self.move_filter = match severity {
            MoveSeverity::Doubtful => MoveHistoryFilter::Doubtful,
            MoveSeverity::Bad => MoveHistoryFilter::Bad,
            MoveSeverity::Blunder => MoveHistoryFilter::Blunder,
            MoveSeverity::VeryBad => MoveHistoryFilter::VeryBad,
            MoveSeverity::None => MoveHistoryFilter::All,
        };
        self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);

        if let Some(first) = self
            .match_errors
            .iter()
            .find(|e| e.player == player && e.severity == severity)
            .cloned()
        {
            if Some(first.game_no) == self.current_game_no
                && self.positions.iter().any(|p| p.id == first.position_id)
            {
                self.select_checker_position(first.position_id, window, cx);
            } else {
                self.select_game(
                    first.game_no,
                    Some(AnalysisTarget::Checker(first.position_id)),
                    window,
                    cx,
                );
            }
            return;
        }

        // If match_errors hasn't arrived yet, query the first matching checker error directly.
        let Some(match_id) = self.match_id else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let analysis_id = self.catalog_selected_id.clone();
        let read = TokioBridge::read(cx, move || async move {
            facade
                .list_review_decisions(
                    match_id,
                    ReviewQuery {
                        analysis_id,
                        game_no: None,
                        player: Some(player),
                        kind: Some("checker".to_string()),
                        severity: Some(severity),
                        errors_only: true,
                        limit: Some(1),
                        after: None,
                        page: Some(1),
                    },
                )
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(page)) = read.await
                && let Some(first) = page.items.first()
                && let Some(pid) = first.position_uuid
            {
                let game_no = first.game_no;
                let _ = this.update_in(cx, |ws, window, cx| {
                    if ws.match_id != Some(match_id) {
                        return;
                    }
                    if Some(game_no) == ws.current_game_no
                        && ws.positions.iter().any(|p| p.id == pid)
                    {
                        ws.select_checker_position(pid, window, cx);
                    } else {
                        ws.select_game(game_no, Some(AnalysisTarget::Checker(pid)), window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn step_candidate_preview(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(res) = self.position_result.as_ref() else {
            return;
        };
        let Some(pos) = self.active_position() else {
            return;
        };
        let mut routes = self.candidate_panel.routes();
        if routes.is_empty() {
            routes = extract_candidates(res, pos.player, None)
                .iter()
                .map(|c| c.preview().to_owned())
                .collect();
        }
        if routes.is_empty() {
            return;
        }
        let index = self
            .preview
            .candidate
            .as_ref()
            .and_then(|c| {
                routes
                    .iter()
                    .position(|route| route.eq_ignore_ascii_case(&c.route))
            })
            .map_or(0, |i| i.saturating_add_signed(delta).min(routes.len() - 1));
        self.preview_candidate(CandidatePreview::move_only(routes[index].clone()), cx);
    }

    fn toggle_played_best(&mut self, cx: &mut Context<Self>) {
        let (Some(pos), Some(res)) = (self.active_position(), self.position_result.as_ref()) else {
            return;
        };
        let candidates = extract_candidates(res, pos.player, None);
        let Some(best) = candidates.iter().find(|c| c.rank() == 1) else {
            return;
        };
        let route = if self
            .preview
            .candidate
            .as_ref()
            .is_some_and(|c| c.route == best.preview())
        {
            &pos.notation
        } else {
            best.preview()
        };
        self.preview_candidate(CandidatePreview::move_only(route.to_owned()), cx);
    }

    fn preview_candidate(&mut self, candidate: CandidatePreview, cx: &mut Context<Self>) {
        self.preview.hypothetical_dice = None;
        self.preview.hover_candidate = None;
        self.preview.candidate = Some(candidate);
        if self.preview.mode == BoardViewMode::Before {
            self.preview.mode = BoardViewMode::Arrows;
        }
        self.sync_board(cx);
        cx.notify();
    }

    fn set_bookmark(&mut self, saved: bool, cx: &mut Context<Self>) {
        let Some(pid) = self.active_checker_position_id() else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        if self.bookmark_busy || self.bookmarked == saved {
            return;
        }
        self.bookmark_busy = true;
        cx.notify();
        let write = TokioBridge::write(cx, move || async move {
            if !saved {
                facade.unbookmark_position(pid).await.map(|()| false)
            } else {
                facade.bookmark_position(pid).await.map(|b| b.saved)
            }
        });
        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |ws, cx| {
                ws.bookmark_busy = false;
                if let Ok(Ok(saved)) = res
                    && ws.active_checker_position_id() == Some(pid)
                {
                    ws.bookmarked = saved;
                    if ws.session.compact {
                        ws.load_history_marks(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_dice_tab_selected(&mut self, cx: &mut Context<Self>) {
        if self.position_result_loading
            || self.opening_book_loading
            || self.catalog_loading && !self.catalog_initialized
        {
            return;
        }
        let Some(pid) = self.active_checker_position_id() else {
            return;
        };
        let engine = self.calculation_engine(cx);
        if let DiceTransitionAction::StartCalculation {
            position_id,
            engine,
        } = self.dice_state.on_tab_clicked(pid, engine)
        {
            self.job_controller.update(cx, |jc, cx| {
                jc.start_position_job(position_id, PositionJobKind::Dice, engine, None, cx);
            });
        }
    }

    fn delete_dice_job(&mut self, position_id: Uuid, job_id: Uuid, cx: &mut Context<Self>) {
        let engine = self.calculation_engine(cx);
        // Immediately mark DeletedAwaitingExplicitRequest so no re-render can auto-restart it
        self.dice_state.on_deleted(position_id, engine);
        self.selected_dice_cell = None;
        self.preview.hypothetical_dice = None;
        self.sync_board(cx);
        cx.notify();

        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        TokioBridge::write(cx, move || async move {
            let _ = facade.delete_position_job(position_id, job_id).await;
        })
        .detach();
    }

    fn calculate_cube_chances(&mut self, review_id: String, cx: &mut Context<Self>) {
        let Some(dec) = self.active_cube_decision().filter(|d| d.id == review_id) else {
            return;
        };
        let Some(pos) = dec.review_position.clone() else {
            return;
        };
        let response = matches!(dec.decision.played.as_str(), "take" | "drop");
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.calculating_chances_for = Some(review_id.clone());
        cx.notify();

        let write = TokioBridge::write(cx, move || async move {
            facade.calculate_cube_chances(&pos, response).await
        });

        cx.spawn(async move |this, cx| {
            let res = write.await;
            let _ = this.update(cx, |ws, cx| {
                ws.calculating_chances_for = None;
                match res {
                    Ok(Ok(chances)) => {
                        ws.calculated_chances.insert(
                            review_id,
                            (chances.probabilities, chances.engine, chances.plies),
                        );
                    }
                    Ok(Err(err)) => {
                        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                            "cube-chances-err",
                            BannerKind::Error,
                            err.to_string(),
                        )));
                    }
                    Err(err) => {
                        let message = format_task_interruption(current_locale(cx), &err);
                        cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                            "cube-chances-err",
                            BannerKind::Error,
                            message,
                        )));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_move_notes_for(
        &self,
        initial_move_id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_cube = self.active_cube_decision();
        let target_game_no = active_cube.map(|c| c.game_no).or(self.current_game_no);
        let Some(game_no) = target_game_no else {
            return;
        };
        let players = self.player_names(cx);
        let player_pair = [players[0].to_string(), players[1].to_string()];

        // Cross-game cube decision: fetch that game's move catalog on demand so the dialog
        // opens the exact decision instead of falling back to the currently loaded game.
        if Some(game_no) != self.current_game_no
            && let Some(match_id) = self.match_id
            && let Some(facade) = cx
                .try_global::<DesktopAppContext>()
                .and_then(|ctx| ctx.facade())
        {
            let drafts = self.notes_drafts.clone();
            let resolved_move_id = initial_move_id.or_else(|| active_cube.and_then(|c| c.move_id));
            let read = TokioBridge::read(cx, move || async move {
                facade.get_move_catalog(match_id, game_no).await
            });
            window
                .spawn(cx, async move |cx| {
                    if let Ok(Ok(catalog)) = read.await {
                        let _ = cx.update(|window, cx| {
                            open_move_notes_dialog(
                                drafts,
                                game_no,
                                catalog.items,
                                resolved_move_id,
                                player_pair,
                                window,
                                cx,
                            );
                        });
                    }
                })
                .detach();
            return;
        }

        open_move_notes_dialog(
            self.notes_drafts.clone(),
            game_no,
            self.source_moves.clone(),
            initial_move_id,
            player_pair,
            window,
            cx,
        );
    }

    fn mark_copied_feedback(&mut self, cx: &mut Context<Self>) {
        self.copied_feedback = true;
        cx.notify();
        self.copied_feedback_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.copied_feedback = false;
                ws.copied_feedback_task = None;
                cx.notify();
            });
        }));
    }

    pub(crate) fn select_detail_tab(
        &mut self,
        tab: AnalysisDetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source_available = self
            .match_summary
            .as_ref()
            .is_none_or(|m| m.source_available);
        if !source_available && !tab.available_when_retained() {
            return;
        }
        let prev = self.active_tab;
        if prev == AnalysisDetailTab::Cube && tab != AnalysisDetailTab::Cube {
            self.cube_auto_select.on_leave_cube_tab();
        }
        if prev != AnalysisDetailTab::Cube && tab == AnalysisDetailTab::Cube {
            self.cube_auto_select.on_enter_cube_tab();
        }
        self.active_tab = tab;

        match tab {
            AnalysisDetailTab::Cube => {
                if let Some(mid) = self.match_id {
                    self.load_cube_decisions(mid, window, cx);
                }
            }
            AnalysisDetailTab::Statistics => {
                if let Some(mid) = self.match_id {
                    self.load_statistics(mid, cx);
                    if self.match_luck.is_none() {
                        self.load_match_luck(mid, cx);
                    }
                }
            }
            AnalysisDetailTab::Notes => {
                self.load_current_note(window, cx);
            }
            AnalysisDetailTab::Cards => {
                if self.card_suggestions.is_none() && self.selected_deck_id.is_some() {
                    self.refresh_card_suggestions(cx);
                }
            }
            AnalysisDetailTab::Overview => self.load_visible_comparison(window, cx),
        }
        cx.notify();
    }

    // ── Keyboard Action Handlers ─────────────────────────────────────────────

    pub(crate) fn on_prev_position(
        &mut self,
        _: &PrevPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_move(-1, window, cx);
    }

    pub(crate) fn on_next_position(
        &mut self,
        _: &NextPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_move(1, window, cx);
    }

    pub(crate) fn on_next_error(
        &mut self,
        _: &NextError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_error(true, window, cx);
    }

    pub(crate) fn on_prev_error(
        &mut self,
        _: &PrevError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_error(false, window, cx);
    }

    fn on_show_initial_board(
        &mut self,
        _: &ShowInitialBoard,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview.mode = step_preview_mode(false);
        self.preferred_mode = self.preview.mode;
        self.sync_board(cx);
        cx.notify();
    }

    fn on_show_final_board(
        &mut self,
        _: &ShowFinalBoard,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview.mode = step_preview_mode(true);
        self.preferred_mode = self.preview.mode;
        self.sync_board(cx);
        cx.notify();
    }

    fn on_cycle_board_view_mode(
        &mut self,
        _: &CycleBoardViewMode,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_cube_decision().is_some() {
            return;
        }
        self.preview.mode = cycle_preview_mode(self.preview.mode);
        self.preferred_mode = self.preview.mode;
        self.sync_board(cx);
        cx.notify();
    }

    fn on_toggle_bookmark(
        &mut self,
        _: &ToggleBookmark,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_bookmark(!self.bookmarked, cx);
    }

    fn on_save_note_shortcut(&mut self, _: &SaveNote, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == AnalysisDetailTab::Notes {
            self.save_current_note(window, cx);
        }
    }

    fn on_tab_checker(
        &mut self,
        _: &AnalysisTabChecker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);
    }

    fn on_tab_cube(&mut self, _: &AnalysisTabCube, window: &mut Window, cx: &mut Context<Self>) {
        self.select_detail_tab(AnalysisDetailTab::Cube, window, cx);
    }

    fn on_tab_statistics(
        &mut self,
        _: &AnalysisTabStatistics,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_detail_tab(AnalysisDetailTab::Statistics, window, cx);
    }

    fn on_tab_notes(&mut self, _: &AnalysisTabNotes, window: &mut Window, cx: &mut Context<Self>) {
        self.select_detail_tab(AnalysisDetailTab::Notes, window, cx);
    }

    fn on_tab_cards(&mut self, _: &AnalysisTabCards, window: &mut Window, cx: &mut Context<Self>) {
        self.select_detail_tab(AnalysisDetailTab::Cards, window, cx);
    }

    pub(crate) fn on_copy_position_id(
        &mut self,
        _: &CopyPositionId,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pid_str) = self
            .active_cube_decision()
            .and_then(|c| c.review_position.as_ref())
            .or_else(|| self.active_position())
            .map(|p| p.position_id.clone())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(pid_str));
            self.mark_copied_feedback(cx);
        }
    }

    pub(crate) fn on_toggle_dice_equity(
        &mut self,
        _: &ToggleDiceEquity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);
        self.checker_subtab = if self.checker_subtab == CheckerSubTab::Dice {
            CheckerSubTab::Candidates
        } else {
            CheckerSubTab::Dice
        };
        if self.checker_subtab == CheckerSubTab::Dice {
            self.handle_dice_tab_selected(cx);
        }
        cx.notify();
    }

    pub(crate) fn on_rollout_checker(
        &mut self,
        _: &crate::keybindings::RolloutChecker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.active_position().cloned() else {
            return;
        };
        let entity = cx.entity().clone();
        let preview: state::ActionCb<String> = Rc::new(move |notation, _, cx| {
            entity.update(cx, |ws, cx| {
                ws.preview_candidate(CandidatePreview::move_only(notation), cx);
            });
        });
        rollouts::open_checker(pos, Vec::new(), preview, window, cx);
    }

    pub(crate) fn can_rollout_cube(&self) -> bool {
        self.active_cube_decision()
            .is_some_and(rollouts::cube_available)
    }

    pub(crate) fn on_rollout_cube(
        &mut self,
        _: &crate::keybindings::RolloutCube,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dec) = self
            .active_cube_decision()
            .filter(|dec| rollouts::cube_available(dec))
        else {
            return;
        };
        let Some(move_id) = dec.move_id else {
            return;
        };
        let pos = dec.review_position.clone();
        rollouts::open_cube(move_id, pos, window, cx);
    }

    pub(crate) fn on_analyze_game(
        &mut self,
        _: &AnalyzeGame,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(mid), Some(gno)) = (self.match_id, self.current_game_no) {
            self.job_controller.update(cx, |jc, cx| {
                jc.start_match_analysis(mid, Some(gno), None, None, cx);
            });
        }
    }

    pub(crate) fn on_analyze_match(
        &mut self,
        _: &AnalyzeMatch,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(mid) = self.match_id {
            self.job_controller.update(cx, |jc, cx| {
                jc.start_match_analysis(mid, None, None, None, cx);
            });
        }
    }

    pub(crate) fn on_reset_pane_widths(
        &mut self,
        _: &ResetPaneWidths,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.board_widths.reset_all();
        self.persist_board_widths(cx);
        cx.notify();
    }

    fn finish_splitter_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging_splitter {
            self.dragging_splitter = false;
            self.board_widths.commit_edit();
            self.persist_board_widths(cx);
            cx.notify();
        }
    }

    fn adjust_splitter(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.board_widths
            .adjust(self.active_tab, delta, self.last_viewport_width);
        self.persist_board_widths(cx);
        cx.notify();
    }

    fn on_splitter_shrink(
        &mut self,
        _: &SplitterShrink,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adjust_splitter(-16, cx);
    }

    fn on_splitter_grow(&mut self, _: &SplitterGrow, _window: &mut Window, cx: &mut Context<Self>) {
        self.adjust_splitter(16, cx);
    }

    fn on_splitter_shrink_fast(
        &mut self,
        _: &SplitterShrinkFast,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adjust_splitter(-64, cx);
    }

    fn on_splitter_grow_fast(
        &mut self,
        _: &SplitterGrowFast,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adjust_splitter(64, cx);
    }

    fn on_splitter_min(&mut self, _: &SplitterMin, _window: &mut Window, cx: &mut Context<Self>) {
        self.board_widths
            .set_min(self.active_tab, self.last_viewport_width);
        self.persist_board_widths(cx);
        cx.notify();
    }

    fn on_splitter_max(&mut self, _: &SplitterMax, _window: &mut Window, cx: &mut Context<Self>) {
        self.board_widths
            .set_max(self.active_tab, self.last_viewport_width);
        self.persist_board_widths(cx);
        cx.notify();
    }

    fn on_splitter_reset(
        &mut self,
        _: &SplitterReset,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.board_widths.reset_tab(self.active_tab);
        self.persist_board_widths(cx);
        cx.notify();
    }
}

impl Render for AnalysisWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div()
                .id("analysis-workspace-hidden")
                .test_support()
                .into_any_element();
        }

        let p = NeonTheme::current_palette(cx);
        if self.variations.visible && self.shows_match() {
            return self.variation_view(p, cx);
        }
        if self.session.testing && self.shows_match() {
            return self.test_view(p, cx);
        }
        let viewport_w = f32::from(window.viewport_size().width);
        self.last_viewport_width = viewport_w;

        // Welcome drop screen when no match is open or user requested quick import.
        // Its absence of action handlers keeps the Analysis menu disabled there.
        if !self.shows_match() {
            let entity = cx.entity().clone();
            let entity_browse = entity.clone();
            return div()
                .id("analysis-welcome-drop-screen")
                .test_support()
                .track_focus(&self.focus_handle)
                .v_flex()
                .flex_1()
                .size_full()
                .items_center()
                .justify_center()
                .p(px(32.0))
                .bg(p.bg)
                .child(
                    div().w_full().max_w(px(640.0)).child(
                        MatchDropZone::new("analysis-welcome-dropzone")
                            .palette(p)
                            .on_browse(move |_, _, cx| {
                                let ent = entity_browse.clone();
                                let prompt = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: true,
                                    prompt: None,
                                });
                                cx.spawn(async move |cx| {
                                    if let Ok(Ok(Some(paths))) = prompt.await
                                        && !paths.is_empty()
                                    {
                                        let batch =
                                            crate::ui::drop_zone::collect_dropped_match_files(
                                                &paths,
                                            );
                                        ent.update(cx, |_, cx| {
                                            cx.emit(WorkspaceEvent::ImportMatchFiles(batch));
                                        });
                                    }
                                })
                                .detach();
                            })
                            .on_drop_batch(move |batch, _, cx| {
                                entity.update(cx, |_, cx| {
                                    cx.emit(WorkspaceEvent::ImportMatchFiles(batch))
                                });
                            }),
                    ),
                )
                .into_any_element();
        }

        // A match that could not be read stays selected with its error, so
        // the user can try again or close it.
        if let Some(failure) = self.match_load_failure.as_ref() {
            let locale = crate::i18n::current_locale(cx);
            let retry = cx.entity().downgrade();
            let close = retry.clone();
            return div()
                .id("analysis-match-load-failure")
                .test_support()
                .track_focus(&self.focus_handle)
                .v_flex()
                .flex_1()
                .size_full()
                .items_center()
                .justify_center()
                .p(px(32.0))
                .bg(p.bg)
                .child(
                    div().w_full().max_w(px(640.0)).child(
                        StatusBanner::new(
                            "analysis-match-load-error",
                            BannerKind::Error,
                            failure.message.clone(),
                        )
                        .title(neondojo_i18n::I18n::t(
                            locale,
                            "workspace",
                            "matchLoadFailed",
                        ))
                        .palette(p)
                        .on_retry(
                            neondojo_i18n::I18n::t(locale, "workspace", "retry"),
                            move |_, window, cx| {
                                let _ = retry.update(cx, |ws, cx| ws.retry_match_load(window, cx));
                            },
                        )
                        .on_dismiss(move |_, _, cx| {
                            let _ = close.update(cx, |ws, cx| ws.close_failed_match(cx));
                        }),
                    ),
                )
                .into_any_element();
        }

        let board_width = self
            .board_widths
            .effective_width(self.active_tab, viewport_w);
        let inspector_width =
            (viewport_w - MOVE_LIST_PANE_WIDTH - board_width - BOARD_SPLITTER_WIDTH).max(300.0);
        let players = self.player_names(cx);
        let source_available = self
            .match_summary
            .as_ref()
            .is_none_or(|m| m.source_available);
        let rows = self.interleaved_rows();

        // Analysis keeps Left/Right unconditionally for Prev/Next Decision;
        // board view mode uses V / Space and [ / ].
        let mut key_ctx = KeyContext::default();
        key_ctx.add(CTX_ANALYSIS);

        // 1. Header callbacks
        let ent = cx.entity().clone();
        let header_callbacks = HeaderCallbacks {
            on_select_tab: {
                let e = ent.clone();
                Rc::new(move |tab, w, cx| e.update(cx, |ws, cx| ws.select_detail_tab(tab, w, cx)))
            },
            on_toggle_catalog_menu: {
                let e = ent.clone();
                Rc::new(move |open, _, cx| {
                    e.update(cx, |ws, cx| {
                        ws.catalog_menu_open = open;
                        cx.notify();
                    })
                })
            },
            on_select_analysis: {
                let e = ent.clone();
                Rc::new(move |aid, w, cx| {
                    e.update(cx, |ws, cx| ws.select_displayed_analysis(aid, w, cx))
                })
            },
            on_load_more_catalog: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| {
                    e.update(cx, |ws, cx| {
                        if let (Some(mid), Some(cur)) =
                            (ws.match_id, ws.catalog_next_cursor.clone())
                        {
                            ws.refresh_catalog(mid, Some(cur), w, cx);
                        }
                    })
                })
            },
            on_delete_analysis: {
                let e = ent.clone();
                Rc::new(move |aid, rev, w, cx| {
                    e.update(cx, |ws, cx| ws.delete_catalog_entry(aid, rev, w, cx))
                })
            },
            on_toggle_options_popover: {
                let e = ent.clone();
                Rc::new(move |open, _, cx| {
                    e.update(cx, |ws, cx| {
                        ws.options_popover_open = open;
                        if ws.options_popover_open
                            && let Some(mid) = ws.match_id
                        {
                            let gno = ws.current_game_no;
                            ws.job_controller.update(cx, |jc, cx| {
                                let scope_g = if jc.options.scope_current_game {
                                    gno
                                } else {
                                    None
                                };
                                jc.refresh_estimate(mid, scope_g, cx);
                            });
                        }
                        cx.notify();
                    })
                })
            },
            on_start_analysis: {
                let e = ent.clone();
                Rc::new(move |scope_game, _, cx| {
                    e.update(cx, |ws, cx| {
                        if let Some(mid) = ws.match_id {
                            let gno = if scope_game { ws.current_game_no } else { None };
                            ws.options_popover_open = false;
                            ws.job_controller.update(cx, |jc, cx| {
                                jc.start_match_analysis(mid, gno, None, None, cx);
                            });
                            cx.notify();
                        }
                    })
                })
            },
            on_cancel_job: {
                let e = ent.clone();
                Rc::new(move |jid, _, cx| {
                    e.update(cx, |ws, cx| {
                        ws.job_controller
                            .update(cx, |jc, cx| jc.cancel_job(jid, cx));
                    })
                })
            },
            on_open_study_report: {
                let e = ent.clone();
                Rc::new(move |mid, _, cx| {
                    e.update(cx, |_ws, cx| {
                        cx.emit(WorkspaceEvent::OpenStudyReport { match_id: mid });
                    })
                })
            },
            on_open_player: {
                let e = ent.clone();
                Rc::new(move |name, _, cx| {
                    e.update(cx, |_ws, cx| {
                        crate::events::open_player_by_name(name, None, false, cx);
                    })
                })
            },
            on_open_welcome_drop: {
                let e = ent.clone();
                Rc::new(move |_, _, cx| e.update(cx, |ws, cx| ws.open_welcome_drop(cx)))
            },
        };

        let header_el = render_analysis_header(
            HeaderProps {
                match_summary: self.match_summary.as_ref(),
                match_meta: self.match_meta.as_ref(),
                game_selector: self.render_game_selector(window, cx).into_any_element(),
                current_game_no: self.current_game_no,
                active_tab: self.active_tab,
                catalog_items: &self.catalog_items,
                catalog_selected: self.catalog_selected.as_ref(),
                catalog_selected_id: self.catalog_selected_id.as_deref(),
                catalog_source_revision: self.catalog_source_revision,
                catalog_next_cursor: self.catalog_next_cursor.as_deref(),
                catalog_loading: self.catalog_loading,
                catalog_menu_open: self.catalog_menu_open,
                options_popover_open: self.options_popover_open,
                job_controller: &self.job_controller,
                callbacks: header_callbacks,
                palette: p,
            },
            cx,
        )
        .into_any_element();

        if let Some(nav) = self.game_navigation {
            let locale = crate::i18n::current_locale(cx);
            let content = if self.loading_game {
                div()
                    .id("analysis-game-loading")
                    .test_support()
                    .child(neondojo_i18n::I18n::t(
                        locale,
                        "analysis-match-header",
                        "loadingGame",
                    ))
                    .into_any_element()
            } else {
                StatusBanner::new(
                    "analysis-game-error",
                    BannerKind::Error,
                    neondojo_i18n::I18n::t(locale, "analysis-match-header", "gameLoadError"),
                )
                .palette(p)
                .on_retry(
                    neondojo_i18n::I18n::t(locale, "analysis-match-header", "retry"),
                    move |_, window, cx| {
                        ent.update(cx, |ws, cx| {
                            ws.select_game(nav.game_no, nav.target, window, cx)
                        });
                    },
                )
                .into_any_element()
            };
            return div()
                .v_flex()
                .size_full()
                .bg(p.bg)
                .child(header_el)
                .child(div().p(px(12.)).child(content))
                .into_any_element();
        }

        // 2. Left pane: MoveHistoryView
        let locale = crate::i18n::current_locale(cx);
        let filtered = self.move_filter != MoveHistoryFilter::All;
        let empty_status = if self.loading_game
            || (filtered && self.assessment_status == AssessmentStatus::Loading)
        {
            Some(neondojo_i18n::I18n::t(locale, "workspace", "loading"))
        } else if filtered && self.assessment_status == AssessmentStatus::Unavailable {
            Some(neondojo_i18n::I18n::t(
                locale,
                "analysis-catalog",
                "unavailable",
            ))
        } else {
            None
        };
        let inputs = MoveHistoryInputs {
            active_target: self.active_target.clone(),
            filter: self.move_filter,
            player_filter: self.move_player_filter,
            game: self.current_game().cloned(),
            players: players.clone(),
            empty_status,
        };
        if self.move_history_view.as_ref().is_none_or(|view| {
            let view = view.read(cx);
            !Rc::ptr_eq(&view.rows, &rows) || view.inputs != inputs
        }) {
            let workspace = cx.weak_entity();
            self.move_history_view = Some(cx.new(|_| {
                AnalysisMoveHistoryView::new(workspace, inputs, rows, self.move_scroll.clone())
            }));
        }
        let left_pane = self.move_history_view.as_ref().unwrap().clone().cached(
            gpui_kit::StyleRefinement::default()
                .w(px(MOVE_LIST_PANE_WIDTH))
                .h_full()
                .flex_shrink_0(),
        );

        // 3. Center pane: AnalysisBoardPane
        let recorded_move = self.active_recorded_move();
        let current_pos = self.active_position().filter(|_| recorded_move.is_none());
        let active_cube = self.active_cube_decision();
        let facade_opt = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade());
        let effective_candidate = self.preview.effective_candidate();
        let final_board = current_pos
            .filter(|_| active_cube.is_none())
            .and_then(|pos| self.preview.final_board(pos));
        let game_plans = final_board
            .as_ref()
            .map(|board| board.as_slice())
            .or_else(|| {
                recorded_move.map(|mv| mv.board.as_slice()).or_else(|| {
                    active_cube
                        .and_then(|c| c.review_position.as_ref())
                        .or(current_pos)
                        .map(|pos| pos.board.as_slice())
                })
            })
            .and_then(|board| compute_game_plans(board, facade_opt.as_ref()));

        let (error_index, error_total, error_caption) = if self.session.mixed {
            self.queue_caption()
        } else if self.active_tab == AnalysisDetailTab::Cube {
            let total = self.cube_decision_count();
            let idx = match &self.active_target {
                Some(ActiveBoardTarget::Cube { review_id, .. }) => {
                    self.cube_decisions.iter().position(|d| &d.id == review_id)
                }
                _ => None,
            };
            let caption = match (total, idx) {
                (0, _) => "—".to_string(),
                (tot, Some(i)) => neondojo_i18n::I18n::format(
                    locale,
                    "board-review",
                    "decisionOrdinal",
                    &[
                        ("index", neondojo_i18n::Param::from((i + 1) as i64)),
                        ("total", neondojo_i18n::Param::from(tot as i64)),
                    ],
                ),
                (tot, None) => neondojo_i18n::I18n::format(
                    locale,
                    "board-review",
                    "decisionTotal",
                    &[("total", neondojo_i18n::Param::from(tot as i64))],
                ),
            };
            (idx, Some(total), Some(caption))
        } else {
            let match_errs = self.filtered_match_errors();
            if !match_errs.is_empty() {
                let idx = self
                    .active_checker_position_id()
                    .and_then(|cid| match_errs.iter().position(|e| e.position_id == cid));
                let tot = match_errs.len();
                let caption = match idx {
                    Some(i) => neondojo_i18n::I18n::format(
                        locale,
                        "board-review",
                        "matchErrorOrdinal",
                        &[
                            ("index", neondojo_i18n::Param::from((i + 1) as i64)),
                            ("total", neondojo_i18n::Param::from(tot as i64)),
                        ],
                    ),
                    None => neondojo_i18n::I18n::format(
                        locale,
                        "board-review",
                        "matchErrorTotal",
                        &[("total", neondojo_i18n::Param::from(tot as i64))],
                    ),
                };
                (idx, Some(tot), Some(caption))
            } else {
                let game_errs = self.filtered_game_error_positions();
                let idx = self
                    .active_checker_position_id()
                    .and_then(|cid| game_errs.iter().position(|pid| *pid == cid));
                (
                    idx,
                    (self.assessment_status == AssessmentStatus::Ready).then_some(game_errs.len()),
                    None,
                )
            }
        };

        let board_callbacks = BoardPaneCallbacks {
            on_prev_move: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| e.update(cx, |ws, cx| ws.step_move(-1, w, cx)))
            },
            on_next_move: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| e.update(cx, |ws, cx| ws.step_move(1, w, cx)))
            },
            on_prev_error: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| e.update(cx, |ws, cx| ws.step_error(false, w, cx)))
            },
            on_next_error: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| e.update(cx, |ws, cx| ws.step_error(true, w, cx)))
            },
            on_view_mode: {
                let e = ent.clone();
                Rc::new(move |mode, _, cx| {
                    e.update(cx, |ws, cx| {
                        ws.preferred_mode = mode;
                        ws.preview.mode = mode;
                        ws.sync_board(cx);
                        cx.notify();
                    })
                })
            },
            on_reset_preview: {
                let e = ent.clone();
                Rc::new(move |_, _, cx| {
                    e.update(cx, |ws, cx| {
                        ws.preview.reset();
                        ws.preferred_mode = BoardViewMode::Before;
                        ws.selected_dice_cell = None;
                        ws.sync_board(cx);
                        cx.notify();
                    })
                })
            },
            on_toggle_bookmark: {
                let e = ent.clone();
                Rc::new(move |saved, _, cx| e.update(cx, |ws, cx| ws.set_bookmark(saved, cx)))
            },
            on_edit_position: {
                let position_id = current_pos.map(|position| position.id);
                let workspace = ent.clone();
                Rc::new(move |_, window, cx| {
                    let Some(id) = position_id else {
                        return;
                    };
                    let workspace = workspace.clone();
                    crate::workspaces::position_editor::open(
                        Some(id),
                        move |position, cx| {
                            workspace.update(cx, |_, cx| {
                                cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                    match_id: position.match_uuid,
                                    game_no: Some(position.game_no),
                                    position_id: Some(position.id),
                                    decision_no: None,
                                });
                            });
                        },
                        window,
                        cx,
                    );
                })
            },
            on_search_position: {
                let e = ent.clone();
                Rc::new(move |pid_str, _, cx| {
                    e.update(cx, |_ws, cx| {
                        cx.emit(WorkspaceEvent::SearchPositionInLibrary {
                            position_id: pid_str,
                        });
                    })
                })
            },
            on_copy_position_id: {
                let e = ent.clone();
                Rc::new(move |pid_str, _, cx| {
                    e.update(cx, |ws, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(pid_str));
                        ws.mark_copied_feedback(cx);
                    })
                })
            },
            on_return_to_checker: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| {
                    e.update(cx, |ws, cx| {
                        if let Some(pid) = ws.active_checker_position_id() {
                            ws.active_tab = AnalysisDetailTab::Overview;
                            ws.select_checker_position(pid, w, cx);
                        }
                    })
                })
            },
            on_open_move_notes: {
                let e = ent.clone();
                Rc::new(move |_, w, cx| {
                    e.update(cx, |ws, cx| {
                        let mid = match ws.active_target {
                            Some(ActiveBoardTarget::RecordedCube { move_id, .. }) => Some(move_id),
                            _ => ws.active_cube_decision().and_then(|c| c.move_id),
                        };
                        ws.open_move_notes_for(mid, w, cx);
                    })
                })
            },
        };

        let center_pane = render_board_pane(
            BoardPaneProps {
                width_px: board_width,
                board_view: self.board_view.clone(),
                active_target: self.active_target.as_ref(),
                position: current_pos,
                recorded_move,
                cube_decision: active_cube,
                preview: &self.preview,
                players: players.clone(),
                bookmarked: self.bookmarked,
                bookmark_busy: self.bookmark_busy || self.opening_book_loading,
                can_prev_move: !self.positions.is_empty() || !self.source_moves.is_empty(),
                can_next_move: !self.positions.is_empty() || !self.source_moves.is_empty(),
                error_index,
                error_total,
                error_caption,
                copied_feedback: self.copied_feedback,
                game_plans,
                callbacks: board_callbacks,
                palette: p,
            },
            cx,
        )
        .into_any_element();

        // 4. Focusable keyboard + pointer resizable splitter (`CTX_SPLITTER`, `gpui-kit` `resize_handle`)
        let splitter = div()
            .w(px(BOARD_SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .relative()
            .h_flex()
            .items_center()
            .justify_center()
            .child(
                crate::ui::splitter::vertical_splitter(
                    "analysis-board-splitter",
                    &self.splitter_focus,
                    neondojo_i18n::I18n::t(locale, "card-search", "resizePreview"),
                    BOARD_SPLITTER_WIDTH,
                    self.dragging_splitter,
                    p,
                )
                .on_action(cx.listener(Self::on_splitter_shrink))
                .on_action(cx.listener(Self::on_splitter_grow))
                .on_action(cx.listener(Self::on_splitter_shrink_fast))
                .on_action(cx.listener(Self::on_splitter_grow_fast))
                .on_action(cx.listener(Self::on_splitter_min))
                .on_action(cx.listener(Self::on_splitter_max))
                .on_action(cx.listener(Self::on_splitter_reset))
                .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, _w, cx| {
                    if ev.keystroke.key == "escape" && ws.board_widths.cancel_edit(ws.active_tab) {
                        ws.dragging_splitter = false;
                        ws.persist_board_widths(cx);
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, ev: &MouseDownEvent, window, cx| {
                        ws.splitter_focus.focus(window, cx);
                        if ev.click_count >= 2 {
                            ws.on_splitter_reset(&SplitterReset, window, cx);
                            return;
                        }
                        ws.board_widths.begin_edit(ws.active_tab);
                        ws.dragging_splitter = true;
                        ws.drag_start_x = f32::from(ev.position.x);
                        ws.drag_start_width = board_width;
                        cx.notify();
                    }),
                ),
            );

        // 5. Right pane: Active Inspector sub-view
        let inspector_body = match self.active_tab {
            AnalysisDetailTab::Overview => {
                let checker_callbacks = CheckerCallbacks {
                    on_select_subtab: {
                        let e = ent.clone();
                        Rc::new(move |st, window, cx| {
                            e.update(cx, |ws, cx| {
                                ws.checker_subtab = st;
                                match st {
                                    CheckerSubTab::Compare => {
                                        ws.load_visible_comparison(window, cx)
                                    }
                                    CheckerSubTab::Dice => ws.handle_dice_tab_selected(cx),
                                    CheckerSubTab::Observed => {
                                        if let Some(mid) = ws.match_id {
                                            ws.load_observed_rolls(mid, cx);
                                        }
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            })
                        })
                    },
                    on_preview_candidate: {
                        let e = ent.clone();
                        Rc::new(move |notation, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.preview_candidate(CandidatePreview::move_only(notation), cx)
                            })
                        })
                    },
                    on_compare_preview: {
                        let e = ent.clone();
                        Rc::new(move |preview, _, cx| {
                            e.update(cx, |ws, cx| ws.preview_candidate(preview, cx))
                        })
                    },
                    on_recalculate_position: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(pid) = ws.active_checker_position_id() {
                                    let eng = ws.calculation_engine(cx);
                                    ws.job_controller.update(cx, |jc, cx| {
                                        jc.open_recalculate_dialog(
                                            pid,
                                            PositionJobKind::Analysis,
                                            eng,
                                            w,
                                            cx,
                                        );
                                    });
                                }
                            })
                        })
                    },
                    on_toggle_opening_book: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.opening_book_expanded = !ws.opening_book_expanded;
                                cx.notify();
                            })
                        })
                    },
                    on_toggle_compare_sort_delta: {
                        let e = ent.clone();
                        Rc::new(move |slot, _, cx| {
                            e.update(cx, |ws, cx| {
                                let table_sort =
                                    crate::ui::table::Layout::new("analysis-compare-matrix", cx)
                                        .sort();
                                let already_active =
                                    ws.compare_sort_delta == Some(slot) && table_sort.is_none();
                                ws.compare_sort_delta = (!already_active).then_some(slot);
                                let key = ws.compare_sort_delta.map(CompareEngineSlot::sort_column);
                                crate::ui::table::update_preferences(
                                    "analysis-compare-matrix",
                                    cx,
                                    |prefs| {
                                        prefs.sort = key.map(|key| {
                                            crate::local_state::TableSort::new(key, true)
                                        });
                                    },
                                );
                                cx.notify();
                            })
                        })
                    },
                    on_toggle_compare_precision: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.compare_full_precision = !ws.compare_full_precision;
                                cx.notify();
                            })
                        })
                    },
                    on_select_equity_display: {
                        let e = ent.clone();
                        Rc::new(move |mode, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.equity_display_mode = Some(mode);
                                cx.notify();
                            })
                        })
                    },
                    on_toggle_hover_preview: {
                        let e = ent.clone();
                        Rc::new(move |enabled, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.hover_preview_enabled = enabled;
                                if !enabled && ws.preview.hover_candidate.take().is_some() {
                                    ws.sync_board(cx);
                                }
                                cx.notify();
                            })
                        })
                    },
                    on_hover_candidate: {
                        let e = ent.clone();
                        Rc::new(move |route, _, cx| {
                            e.update(cx, |ws, cx| {
                                if !ws.hover_preview_enabled && route.is_some() {
                                    return;
                                }
                                if ws.preview.hover_candidate != route {
                                    ws.preview.hover_candidate = route;
                                    ws.sync_board(cx);
                                    cx.notify();
                                }
                            })
                        })
                    },
                    on_retry_comparison: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| ws.load_visible_comparison(w, cx))
                        })
                    },
                    on_dice_cell_click: {
                        let e = ent.clone();
                        Rc::new(move |dice, best_notation, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.selected_dice_cell = Some(dice);
                                ws.preview.candidate = None;
                                if let Some(best_notation) = best_notation {
                                    ws.preview.hypothetical_dice = Some(HypotheticalDicePreview {
                                        dice,
                                        best_notation,
                                    });
                                    if ws.preview.mode == BoardViewMode::Before {
                                        ws.preview.mode = BoardViewMode::Arrows;
                                    }
                                } else {
                                    ws.preview.reset();
                                }
                                ws.sync_board(cx);
                                cx.notify();
                            })
                        })
                    },
                    on_dice_manual_retry: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(pid) = ws.active_checker_position_id() {
                                    let eng = ws.calculation_engine(cx);
                                    if let DiceTransitionAction::StartCalculation {
                                        position_id,
                                        engine,
                                    } = ws.dice_state.on_manual_retry(pid, eng)
                                    {
                                        ws.job_controller.update(cx, |jc, cx| {
                                            jc.start_position_job(
                                                position_id,
                                                PositionJobKind::Dice,
                                                engine,
                                                None,
                                                cx,
                                            );
                                        });
                                    }
                                    cx.notify();
                                }
                            })
                        })
                    },
                    on_dice_recalculate_dialog: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(pid) = ws.active_checker_position_id() {
                                    let eng = ws.calculation_engine(cx);
                                    ws.job_controller.update(cx, |jc, cx| {
                                        jc.open_recalculate_dialog(
                                            pid,
                                            PositionJobKind::Dice,
                                            eng,
                                            w,
                                            cx,
                                        );
                                    });
                                }
                            })
                        })
                    },
                    on_dice_delete: {
                        let e = ent.clone();
                        Rc::new(move |pid, jid, _, cx| {
                            e.update(cx, |ws, cx| ws.delete_dice_job(pid, jid, cx))
                        })
                    },
                    on_select_observed_scope: {
                        let e = ent.clone();
                        Rc::new(move |game_only, _, cx| {
                            e.update(cx, |ws, cx| {
                                let previous_game = ws.observed_rolls_game_no();
                                ws.observed_rolls_game_only = game_only;
                                if ws.observed_rolls_game_no() != previous_game {
                                    ws.observed_rolls = None;
                                    ws.observed_rolls_error = None;
                                    if let Some(mid) = ws.match_id {
                                        ws.load_observed_rolls(mid, cx);
                                    }
                                }
                                cx.notify();
                            })
                        })
                    },
                    on_retry_observed_rolls: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(mid) = ws.match_id {
                                    ws.load_observed_rolls(mid, cx);
                                }
                            })
                        })
                    },
                };

                render_checker_inspector(
                    CheckerViewProps {
                        panel: &self.candidate_panel,
                        revision: self.catalog_source_revision,
                        committed: self.preview.candidate.as_ref(),
                        active_subtab: self.checker_subtab,
                        card_action: self.candidate_card_action(cx),
                        card_feedback: self.checker_card_feedback(),
                        position: current_pos,
                        position_result: self.position_result.as_ref(),
                        position_result_loading: self.position_result_loading,
                        preview: effective_candidate.as_ref(),
                        active_engine: self.calculation_engine(cx),
                        opening_book: self.opening_book.as_ref(),
                        opening_book_expanded: self.opening_book_expanded,
                        opening_book_loading: self.opening_book_loading,
                        compare_slots: self.compare_slots.each_ref().map(Vec::as_slice),
                        compare_slot_ids: self.compare_slot_ids.each_ref(),
                        catalog_items: &self.catalog_items,
                        catalog_selected: self.catalog_selected.as_ref(),
                        compare_sort_delta: self.compare_sort_delta,
                        compare_full_precision: self.compare_full_precision,
                        equity_display_mode: self.equity_display_mode,
                        hover_preview_enabled: self.hover_preview_enabled,
                        checker_rollout_count: self.checker_rollouts.count,
                        latest_gap: self.checker_rollouts.latest.as_ref(),
                        comparison_loading: self.position_result_loading
                            || self.catalog_loading
                            || self.comparison.task.is_some(),
                        comparison_error: self.comparison.error.as_deref(),
                        dice_state: &self.dice_state,
                        selected_dice_cell: self.selected_dice_cell,
                        observed_rolls: self.observed_rolls.as_ref(),
                        observed_rolls_game_only: self.observed_rolls_game_no().is_some(),
                        has_current_game: self.current_game_no.is_some(),
                        observed_rolls_error: self.observed_rolls_error.as_deref(),
                        players: players.clone(),
                        callbacks: checker_callbacks,
                        palette: p,
                    },
                    window,
                    cx,
                )
                .into_any_element()
            }

            AnalysisDetailTab::Cube => {
                let selected_cube_id = active_cube.map(|review| review.id.as_str());
                let override_chances = selected_cube_id
                    .and_then(|sid| self.calculated_chances.get(sid))
                    .cloned();

                let cube_has_more = self.cube_next_cursor.is_some()
                    || self
                        .cube_total
                        .is_some_and(|total| (self.cube_decisions.len() as i64) < total);
                let cube_callbacks = CubeCallbacks {
                    on_select_decision: {
                        let e = ent.clone();
                        Rc::new(move |rid, dno, w, cx| {
                            e.update(cx, |ws, cx| ws.select_cube_decision(rid, dno, None, w, cx))
                        })
                    },
                    on_calculate_chances: {
                        let e = ent.clone();
                        Rc::new(move |rid, _, cx| {
                            e.update(cx, |ws, cx| ws.calculate_cube_chances(rid, cx))
                        })
                    },
                    on_load_more: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(mid) = ws.match_id {
                                    ws.load_more_cube_decisions(mid, None, w, cx);
                                }
                            })
                        })
                    },
                    on_select_equity_display: {
                        let e = ent.clone();
                        Rc::new(move |mode, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.equity_display_mode = Some(mode);
                                cx.notify();
                            })
                        })
                    },
                };

                render_cube_inspector(
                    CubeViewProps {
                        recorded_reply: self
                            .active_cube_decision()
                            .and_then(|d| d.move_id)
                            .and_then(|id| {
                                cube_stats::recorded_reply(&self.source_moves, id).or_else(|| {
                                    self.recorded_reply
                                        .filter(|(offer, _)| *offer == id)
                                        .map(|(_, action)| action)
                                })
                            }),
                        decisions: &self.cube_decisions,
                        total_count: self.cube_total,
                        has_more: cube_has_more,
                        loading_more: self.cube_loading_more,
                        selected: self.active_cube_decision(),
                        filter_bar: self
                            .render_cube_filters(&players, p, window, cx)
                            .into_any_element(),
                        players: players.clone(),
                        loading: self.cube_loading,
                        calculating_chances_for: self.calculating_chances_for.as_deref(),
                        override_chances,
                        equity_display_mode: self.equity_display_mode,
                        cube_rollout_count: self.cube_rollout_count,
                        callbacks: cube_callbacks,
                        palette: p,
                    },
                    cx,
                )
                .into_any_element()
            }

            AnalysisDetailTab::Statistics => {
                let stats_callbacks = StatsCallbacks {
                    on_open_game: {
                        let e = ent.clone();
                        Rc::new(move |gno, w, cx| {
                            e.update(cx, |ws, cx| {
                                ws.active_tab = AnalysisDetailTab::Overview;
                                ws.select_game(gno, None, w, cx);
                            })
                        })
                    },
                    on_open_drilldown: {
                        let e = ent.clone();
                        Rc::new(move |dd, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.stats_drilldown = dd;
                                cx.notify();
                            })
                        })
                    },
                    on_drill_checker: {
                        let e = ent.clone();
                        Rc::new(move |player, sev, w, cx| {
                            e.update(cx, |ws, cx| ws.drill_checker_error(player, sev, w, cx))
                        })
                    },
                    on_drill_cube: {
                        let e = ent.clone();
                        Rc::new(move |player, sev, w, cx| {
                            e.update(cx, |ws, cx| {
                                ws.stats_drilldown = None;
                                ws.cube_filter.errors_only = true;
                                ws.cube_filter.player = Some(player);
                                ws.cube_filter.severity = Some(sev);
                                ws.select_detail_tab(AnalysisDetailTab::Cube, w, cx);
                            })
                        })
                    },
                    on_calculate_luck: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(mid) = ws.match_id {
                                    ws.calculate_match_luck(mid, cx);
                                }
                            })
                        })
                    },
                };

                render_statistics_inspector(
                    StatsViewProps {
                        statistics: self.statistics.as_ref(),
                        games_meta: &self.games,
                        match_luck: self.match_luck.as_ref(),
                        match_luck_loading: self.match_luck_loading,
                        match_luck_calculating: self.match_luck_calculating,
                        match_luck_error: self.match_luck_error.as_deref(),
                        compare: &self.compare_stats,
                        catalog_items: &self.catalog_items,
                        players: players.clone(),
                        inspector_width_px: inspector_width,
                        loading: self.statistics_loading,
                        active_drilldown: self.stats_drilldown,
                        callbacks: stats_callbacks,
                        palette: p,
                    },
                    window,
                    cx,
                )
                .into_any_element()
            }

            AnalysisDetailTab::Notes => {
                let target_key = self.current_note_target_key();
                let notes_callbacks = NotesCallbacks {
                    on_select_scope: {
                        let e = ent.clone();
                        Rc::new(move |scope, w, cx| {
                            e.update(cx, |ws, cx| {
                                ws.notes_scope = scope;
                                ws.notes_validation_error = None;
                                ws.notes_saved_feedback = false;
                                ws.load_current_note(w, cx);
                                cx.notify();
                            })
                        })
                    },
                    on_add_tag: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| {
                                let raw = ws.tag_input.read(cx).value().to_string();
                                if ws.add_note_tag(&raw, cx) {
                                    ws.tag_input
                                        .update(cx, |input, cx| input.set_value("", w, cx));
                                }
                            })
                        })
                    },
                    on_remove_tag: {
                        let e = ent.clone();
                        Rc::new(move |tag, _, cx| {
                            e.update(cx, |ws, cx| {
                                if let Some(key) = ws.current_note_target_key() {
                                    ws.notes_drafts
                                        .as_mut(cx)
                                        .ensure_entry(key)
                                        .remove_tag(&tag);
                                }
                                cx.notify();
                            })
                        })
                    },
                    on_save_note: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| e.update(cx, |ws, cx| ws.save_current_note(w, cx)))
                    },
                    on_load_latest_conflict: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| ws.resolve_note_conflict(false, w, cx))
                        })
                    },
                    on_rebase_and_save_conflict: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| ws.resolve_note_conflict(true, w, cx))
                        })
                    },
                    on_open_move_notes_dialog: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| {
                            e.update(cx, |ws, cx| ws.open_move_notes_for(None, w, cx))
                        })
                    },
                };

                let selected = target_key
                    .and_then(|key| self.notes_drafts.read(cx).get(key))
                    .map(|draft| draft.tags.clone())
                    .unwrap_or_default();
                let tag_query = self.tag_input.read(cx).value().to_string();
                let tag_cloud = crate::ui::tags::edit_tag_cloud_with_filter(
                    "analysis-note-tag-cloud",
                    &self.note_tag_styles,
                    &selected,
                    target_key.is_none() || self.notes_saving,
                    Some(tag_query.as_str()),
                    |view, tag, _, cx| {
                        if let Some(key) = view.current_note_target_key() {
                            view.notes_validation_error = view
                                .notes_drafts
                                .as_mut(cx)
                                .ensure_entry(key)
                                .toggle_tag(tag)
                                .err();
                        }
                    },
                    window,
                    cx,
                )
                .into_any_element();
                let draft = target_key.and_then(|k| self.notes_drafts.read(cx).get(k));
                render_notes_inspector(
                    NotesViewProps {
                        tag_cloud,
                        tag_styles: &self.note_tag_styles,
                        scope: self.notes_scope,
                        target_key,
                        draft,
                        saving: self.notes_saving,
                        saved_feedback: self.notes_saved_feedback,
                        validation_error: self.notes_validation_error.as_ref(),
                        tag_input: &self.tag_input,
                        comment_input: &self.comment_input,
                        import_warnings: &self.import_warnings,
                        has_game_target: self.current_game_id.is_some(),
                        has_position_target: current_pos.is_some() || recorded_move.is_some(),
                        position: current_pos,
                        recorded_move,
                        source_available,
                        callbacks: notes_callbacks,
                        palette: p,
                    },
                    cx,
                )
                .into_any_element()
            }

            AnalysisDetailTab::Cards => {
                let picker = crate::ui::deck_picker::deck_picker(
                    "analysis-cards-deck-picker",
                    &self.decks,
                    self.selected_deck_id,
                    false,
                    |ws, id, _, cx| {
                        ws.select_card_deck(id);
                        ws.refresh_card_suggestions(cx);
                    },
                    window,
                    cx,
                );
                let cards_callbacks = CardsCallbacks {
                    on_create_deck: {
                        let e = ent.clone();
                        Rc::new(move |_, w, cx| e.update(cx, |ws, cx| ws.create_new_deck(w, cx)))
                    },
                    on_add_current_position: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| ws.add_cards_to_selected_deck(true, cx))
                        })
                    },
                    on_add_match_errors: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| ws.add_cards_to_selected_deck(false, cx))
                        })
                    },
                    on_refresh_suggestions: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| ws.refresh_card_suggestions(cx))
                        })
                    },
                    on_toggle_suggestion: {
                        let e = ent.clone();
                        Rc::new(move |r, _, cx| {
                            e.update(cx, |ws, cx| {
                                if !ws.selected_suggestions.remove(&r) {
                                    ws.selected_suggestions.insert(r);
                                }
                                cx.notify();
                            })
                        })
                    },
                    on_save_selected_suggestions: {
                        let e = ent.clone();
                        Rc::new(move |_, _, cx| {
                            e.update(cx, |ws, cx| ws.save_selected_card_suggestions(cx))
                        })
                    },
                    on_toggle_hide_in_deck: {
                        let e = ent.clone();
                        Rc::new(move |hide, _, cx| {
                            e.update(cx, |ws, cx| {
                                ws.hide_in_deck_suggestions = hide;
                                cx.notify();
                            })
                        })
                    },
                    on_open_suggestion: {
                        let e = ent.clone();
                        Rc::new(move |reference, window, cx| {
                            e.update(cx, |ws, cx| {
                                let Some(match_id) = ws.match_id else {
                                    return;
                                };
                                let target_info = ws
                                    .card_suggestions
                                    .as_ref()
                                    .and_then(|s| {
                                        s.items.iter().find(|it| it.reference == reference)
                                    })
                                    .map(|it| (it.mistake_kind, it.position.id));
                                let Some((mistake_kind, pid)) = target_info else {
                                    return;
                                };
                                if mistake_kind
                                    == neondojo::recurring_mistakes::MistakeKind::Checker
                                {
                                    ws.active_tab = AnalysisDetailTab::Overview;
                                    ws.open_match(
                                        match_id,
                                        Some(reference.game_no),
                                        Some(pid),
                                        None,
                                        window,
                                        cx,
                                    );
                                } else {
                                    ws.open_match(
                                        match_id,
                                        Some(reference.game_no),
                                        None,
                                        Some(reference.decision_no),
                                        window,
                                        cx,
                                    );
                                }
                            })
                        })
                    },
                };

                render_cards_inspector(
                    CardsViewProps {
                        deck_picker: picker.into_any_element(),
                        selected_deck_id: self.selected_deck_id,
                        new_deck_input: &self.new_deck_input,
                        can_add_cube: self
                            .active_cube_decision()
                            .and_then(ReviewDecision::cube_card_reference)
                            .is_some(),
                        position: self
                            .active_position()
                            .filter(|pos| Some(pos.id) == self.selected_checker_decision()),
                        source_available,
                        busy: self.cards_busy,
                        status_message: self
                            .cards_status
                            .as_ref()
                            .or_else(|| self.checker_card_feedback()),
                        suggestions: self.card_suggestions.as_ref(),
                        suggestions_loading: self.card_suggestions_loading,
                        selected_suggestions: &self.selected_suggestions,
                        suggestion_boards: &self.suggestion_boards,
                        hide_in_deck: self.hide_in_deck_suggestions,
                        callbacks: cards_callbacks,
                        palette: p,
                    },
                    cx,
                )
                .into_any_element()
            }
        };

        let right_pane = div()
            .id("analysis-inspector-pane")
            .v_flex()
            .flex_1()
            .min_w(px(300.0))
            .h_full()
            .p(px(10.0))
            .bg(p.bg)
            .overflow_y_scroll()
            .test_support()
            .child(inspector_body);

        // Assemble full Analysis workspace with keyboard & pointer drag listeners
        div()
            .id("analysis-workspace")
            .test_support()
            .key_context(key_ctx)
            .track_focus(&self.focus_handle)
            .v_flex()
            .flex_1()
            .size_full()
            .bg(p.bg)
            .on_action(cx.listener(Self::on_prev_position))
            .on_action(cx.listener(Self::on_next_position))
            .on_action(cx.listener(Self::on_next_error))
            .on_action(cx.listener(Self::on_prev_error))
            .on_action(cx.listener(Self::on_show_initial_board))
            .on_action(cx.listener(Self::on_show_final_board))
            .on_action(cx.listener(Self::on_cycle_board_view_mode))
            .on_action(cx.listener(Self::on_toggle_bookmark))
            .on_action(cx.listener(Self::on_save_note_shortcut))
            .on_action(cx.listener(Self::on_tab_checker))
            .on_action(cx.listener(Self::on_tab_cube))
            .on_action(cx.listener(Self::on_tab_statistics))
            .on_action(cx.listener(Self::on_tab_notes))
            .on_action(cx.listener(Self::on_tab_cards))
            .on_action(cx.listener(Self::on_copy_position_id))
            .on_action(cx.listener(Self::on_toggle_dice_equity))
            .on_action(cx.listener(Self::on_analyze_game))
            .on_action(cx.listener(Self::on_analyze_match))
            .on_action(cx.listener(Self::on_reset_pane_widths))
            .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, window, cx| {
                match ev.keystroke.key.as_str() {
                    "b" if ev.keystroke.modifiers.alt
                        && ws.active_tab == AnalysisDetailTab::Overview
                        && ws.checker_subtab == CheckerSubTab::Candidates =>
                    {
                        ws.toggle_played_best(cx)
                    }
                    "up" => {
                        if ws.active_tab == AnalysisDetailTab::Overview
                            && ws.checker_subtab == CheckerSubTab::Candidates
                            && ws.position_result.is_some()
                            && ev.keystroke.modifiers.alt
                        {
                            ws.step_candidate_preview(-1, cx);
                        } else {
                            ws.step_move(-1, window, cx);
                        }
                    }
                    "down" => {
                        if ws.active_tab == AnalysisDetailTab::Overview
                            && ws.checker_subtab == CheckerSubTab::Candidates
                            && ws.position_result.is_some()
                            && ev.keystroke.modifiers.alt
                        {
                            ws.step_candidate_preview(1, cx);
                        } else {
                            ws.step_move(1, window, cx);
                        }
                    }
                    _ => {}
                }
            }))
            .on_mouse_move(cx.listener(|ws, ev: &MouseMoveEvent, _window, cx| {
                if !ws.dragging_splitter {
                    return;
                }
                if !ev.dragging() {
                    // A release can be lost when the window loses focus.
                    ws.finish_splitter_drag(cx);
                    return;
                }
                let dx = f32::from(ev.position.x) - ws.drag_start_x;
                let target = (ws.drag_start_width + dx).round() as i32;
                ws.board_widths
                    .set_width(ws.active_tab, target, ws.last_viewport_width);
                cx.notify();
            }))
            // The resize handle occludes the workspace hitbox, so a release
            // right over the divider counts as outside the workspace.
            .capture_any_mouse_up(cx.listener(|ws, ev: &MouseUpEvent, _, cx| {
                if ev.button == MouseButton::Left {
                    ws.finish_splitter_drag(cx);
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|ws, _: &MouseUpEvent, _, cx| ws.finish_splitter_drag(cx)),
            )
            .child(header_el)
            .when(
                matches!(
                    self.active_tab,
                    AnalysisDetailTab::Overview | AnalysisDetailTab::Cube
                ),
                |el| el.child(self.session_bar(f32::from(window.viewport_size().height), p, cx)),
            )
            .when_some(
                self.game_error.as_ref().or_else(|| {
                    self.active_checker_position_id()
                        .and(self.position_error.as_ref())
                }),
                |el, reason| {
                    el.child(
                        div()
                            .id("analysis-read-error")
                            .test_support()
                            .h_flex()
                            .items_center()
                            .gap(px(8.))
                            .bg(p.danger_bg)
                            .text_color(p.danger_text)
                            .child(reason.clone())
                            .child(
                                crate::ui::action_button::ActionButton::new("analysis-retry-read")
                                    .label(neondojo_i18n::I18n::t(locale, "candidate", "retryRead"))
                                    .palette(p)
                                    .on_click(cx.listener(|ws, _, window, cx| {
                                        if ws.game_error.is_some() {
                                            if let (Some(mid), Some(game)) =
                                                (ws.match_id, ws.current_game_no)
                                            {
                                                ws.load_game_data(
                                                    mid,
                                                    game,
                                                    ws.game_navigation.and_then(|nav| nav.target),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        } else if let Some(pid) = ws.active_checker_position_id() {
                                            ws.load_position_details(pid, window, cx);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                },
            )
            .child(
                div()
                    .id("analysis-three-pane-body")
                    .test_support()
                    .h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .when(
                        !matches!(
                            self.active_tab,
                            AnalysisDetailTab::Overview | AnalysisDetailTab::Cube
                        ) || (!self.session.focus && !self.session.compact),
                        |el| el.child(left_pane),
                    )
                    .when(
                        matches!(
                            self.active_tab,
                            AnalysisDetailTab::Overview | AnalysisDetailTab::Cube
                        ) && !self.session.focus
                            && self.session.compact,
                        |el| el.child(self.compact_history(p, cx)),
                    )
                    .child(center_pane)
                    .child(splitter)
                    .child(right_pane),
            )
            .into_any_element()
    }
}

fn make_notice(id: &'static str, kind: BannerKind, message: impl Into<String>) -> AppNotice {
    AppNotice {
        id: SharedString::from(id),
        kind,
        title: None,
        message: message.into().into(),
        dismissible: true,
    }
}
