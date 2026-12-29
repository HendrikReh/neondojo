//! Complete native GPUI Analysis workspace (`AnalysisWorkspace`).
//!
//! Owns the 3-pane resizable desktop layout (`MoveHistoryView` +
//! `AnalysisBoardPane` + 5-tab Inspector), persistent `MatchAnalysisJobEntity`
//! surviving tab/workspace switches, 5 independent per-tab board widths stored
//! in `LocalUiState::analysis_board_widths`, keyboard-adjustable splitter,
//! `DiceTabState` state machine, persistent `NotesDraftCache`, and epoch-guarded
//! async `BackendFacade` loading.

pub mod board_pane;
mod callbacks;
mod candidate_data;
pub mod candidates;
mod comparison_load;
mod comparison_picker;
pub mod cube_stats;
pub mod header;
pub mod jobs;
mod mistakes;
pub mod move_history;
pub mod notes_cards;
mod opening;
mod render;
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
    CubeCallbacks, CubeViewProps, StatsCallbacks, StatsViewProps, render_cube_inspector,
    render_statistics_inspector,
};
use self::header::{HeaderCallbacks, HeaderProps, render_analysis_header};
use self::jobs::{AnalysisJobEvent, MatchAnalysisJobEntity};
use self::move_history::{AnalysisMoveHistoryView, MoveHistoryInputs};
use self::notes_cards::{
    CardsCallbacks, CardsViewProps, NoteEditorBinding, NotesCallbacks, NotesViewProps,
    cube_caption, cube_note_key, note_comment_input, open_move_notes_dialog, position_caption,
    render_cards_inspector, render_notes_inspector, suggestion_board,
};
use self::state::{
    ActiveBoardTarget, AnalysisDetailTab, BOARD_SPLITTER_WIDTH, BoardWidthController,
    CheckerSubTab, CompareEngineSlot, CubeAutoSelectState, CubeFilterState, DiceTabState,
    DiceTransitionAction, EquityDisplayMode, InterleavedMoveRow, MOVE_LIST_PANE_WIDTH,
    MoveAssessmentSnapshot, NoteDraft, NoteTargetKey, NotesDraftCache, Tracked,
    build_interleaved_move_rows,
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
use crate::ui::drop_zone::{MatchDropZone, collect_match_files_in_background};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisTarget {
    Checker(Uuid),
    ReviewDecision(i32),
    RecordedMove { id: Uuid, show_note: bool },
}

/// The cube decision the board left for its play. The Cube tab opens it again while that
/// play is still selected.
struct CubeReturn {
    position_id: Uuid,
    review: ReviewDecision,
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
    pub(crate) positions: Tracked<Vec<Position>>,
    pub(crate) source_moves: Tracked<Vec<StoredMove>>,
    pub(crate) assessments: Tracked<HashMap<Uuid, MoveAssessmentSnapshot>>,
    pub(crate) import_warnings: Vec<ImportWarning>,

    // Active selection & board preview
    pub(crate) active_target: Option<ActiveBoardTarget>,
    pub(crate) preview: BoardPreviewState,
    pub(crate) bookmarked: bool,
    pub(crate) bookmark_busy: bool,
    pub(crate) copied_feedback: bool,
    copied_feedback_task: Option<gpui_kit::Task<()>>,

    // The left pane & navigation
    pub(crate) move_player_filter: Option<i32>,
    mistakes: mistakes::Mistakes,
    mistakes_task: Option<gpui_kit::Task<()>>,
    cube_return: Option<CubeReturn>,
    pub(crate) loading_game: bool,
    game_navigation: Option<opening::GameNavigation>,
    /// The mistake to open after the one that is being read.
    queued_navigation: Option<opening::GameNavigation>,
    ready_details: Option<opening::LoadedDetails>,
    /// What the shown position result was read for.
    position_request: Option<opening::DetailsRequest>,
    /// The match was opened without a decision and waits for its mistakes.
    start_pending: bool,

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
    catalog_task: Option<gpui_kit::Task<()>>,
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
    pub(crate) cube_decisions: Tracked<Vec<ReviewDecision>>,
    pub(crate) cube_page: i64,
    pub(crate) cube_next_cursor: Option<String>,
    pub(crate) cube_total: Option<i64>,
    pub(crate) cube_loading_more: bool,
    pub(crate) cube_rollout_count: usize,
    cube_rollout_task: Option<gpui_kit::Task<()>>,
    // History can select a saved review outside the Cube inspector’s list filters.
    history_cube_review: Tracked<Option<ReviewDecision>>,
    pub(crate) cube_loading: bool,
    pub(crate) cube_auto_select: CubeAutoSelectState,
    pub(crate) calculating_chances_for: Option<String>,
    pub(crate) calculated_chances: HashMap<String, ([f64; 6], String, i32)>,

    // Statistics tab
    pub(crate) statistics: Option<MatchAnalysisStatistics>,
    pub(crate) statistics_loading: bool,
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

/// The filters and the [`Tracked`] revisions of the data the cached rows were built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InterleavedRowsKey {
    current_game_no: Option<i32>,
    move_player_filter: Option<i32>,
    positions: u64,
    source_moves: u64,
    assessments: u64,
    cube_decisions: u64,
    history_cube_review: u64,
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
                    ws.load_mistakes(mid, window, cx);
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
            positions: Tracked::default(),
            recorded_reply: None,
            game_error: None,
            dice_delay: None,
            position_error: None,
            source_moves: Tracked::default(),
            assessments: Tracked::default(),
            import_warnings: Vec::new(),
            active_target: None,
            preview: BoardPreviewState::default(),
            bookmarked: false,
            bookmark_busy: false,
            copied_feedback: false,
            copied_feedback_task: None,
            move_player_filter: None,
            mistakes: Default::default(),
            mistakes_task: None,
            cube_return: None,
            loading_game: false,
            game_navigation: None,
            queued_navigation: None,
            ready_details: None,
            position_request: None,
            start_pending: false,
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
            catalog_task: None,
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
            cube_decisions: Tracked::default(),
            cube_page: 1,
            cube_next_cursor: None,
            cube_total: None,
            cube_loading_more: false,
            cube_rollout_count: 0,
            cube_rollout_task: None,
            history_cube_review: Tracked::default(),
            cube_loading: false,
            cube_auto_select: CubeAutoSelectState::default(),
            calculating_chances_for: None,
            calculated_chances: HashMap::new(),
            statistics: None,
            statistics_loading: false,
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
            // Study and Positions save cards, notes and bookmarks as well.
            self.load_marks(cx);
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
            self.cancel_navigation();
            self.assessment_load_task = None;
            self.position_load_task = None;
            self.comparison = Default::default();
            self.stats_load_task = None;
            self.compare_stats = Default::default();
            self.cube_load_task = None;
            self.history_cube_load_task = None;
            self.rolls_load_task = None;

            if matches!(target, Some(AnalysisTarget::Checker(_)))
                && self.active_tab == AnalysisDetailTab::Cube
            {
                self.active_tab = AnalysisDetailTab::Overview;
            }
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
            self.catalog_task = None;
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
            self.history_cube_review.clear();
            self.calculated_chances.clear();
            self.statistics = None;
            self.match_luck = None;
            self.match_luck_loading = false;
            self.match_luck_calculating = false;
            self.match_luck_error = None;
            self.match_luck_task = None;
            self.session = Default::default();
            self.variations = Default::default();
            self.mistakes.clear_match();
            self.mistakes_task = None;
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
        } else if let Some(gno) = game_no.or_else(|| target.and(self.current_game_no))
            && (self.current_game_no != Some(gno)
                || self.game_navigation.is_some()
                || matches!(target, Some(AnalysisTarget::ReviewDecision(_)))
                || (self.current_game_id.is_none()
                    && matches!(target, Some(AnalysisTarget::RecordedMove { .. }))))
        {
            self.select_game(gno, target, window, cx);
        } else {
            match target {
                Some(AnalysisTarget::Checker(id)) => {
                    if self.active_tab == AnalysisDetailTab::Cube {
                        self.enter_tab(AnalysisDetailTab::Overview);
                    }
                    self.select_checker_position(id, window, cx);
                }
                Some(AnalysisTarget::RecordedMove { id, show_note }) => {
                    self.select_recorded_move(id, show_note, window, cx)
                }
                Some(AnalysisTarget::ReviewDecision(_)) | None => {}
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
        self.cancel_navigation();
        self.assessment_load_task = None;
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
        self.catalog_task = None;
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
        self.history_cube_review.clear();
        self.statistics = None;
        self.match_luck = None;
        self.match_luck_loading = false;
        self.match_luck_calculating = false;
        self.match_luck_error = None;
        self.match_luck_task = None;
        self.session = Default::default();
        self.variations = Default::default();
        self.mistakes.clear_match();
        self.mistakes_task = None;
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
                        active_jobs: self.active_job_count(cx),
                    });
                }
                if self.match_id == Some(*match_id)
                    && matches!(job.status.as_str(), "completed" | "failed")
                {
                    self.refresh_catalog(*match_id, None, window, cx);
                    self.load_mistakes(*match_id, window, cx);
                    self.reload_decision(window, cx);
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

    /// The loaded result, unless it still belongs to the position shown before.
    fn active_position_result(&self) -> Option<&SelectedPositionAnalysis> {
        let position_id = self.active_checker_position_id()?;
        self.position_result
            .as_ref()
            .filter(|result| result.position_id == position_id)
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
                .chain(self.cube_decisions.iter())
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
            AnnotationKind::Position | AnnotationKind::Move => self.decision_note_key(),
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
            move_player_filter: self.move_player_filter,
            positions: self.positions.revision(),
            source_moves: self.source_moves.revision(),
            assessments: self.assessments.revision(),
            cube_decisions: self.cube_decisions.revision(),
            history_cube_review: self.history_cube_review.revision(),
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
        if let Some(row) = self.history_cube_review.as_ref()
            && !current_game_cubes.iter().any(|d| d.id == row.id)
        {
            current_game_cubes.push(row);
        }
        let rows: std::rc::Rc<[InterleavedMoveRow]> = build_interleaved_move_rows(
            &self.positions,
            &self.source_moves,
            &self.assessments,
            &current_game_cubes,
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
        if self.game_navigation.is_some() || self.start_pending {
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

        if requested_game.is_none() && target.is_none() && !retained && target_game.is_some() {
            // The costliest mistake is only known once the displayed analysis is.
            self.start_pending = true;
            self.refresh_catalog(match_id, None, window, cx);
        } else if let Some(gno) = target_game {
            self.select_game(gno, target, window, cx);
        } else {
            self.refresh_catalog(match_id, None, window, cx);
            if let Some(AnalysisTarget::Checker(pid)) = target {
                self.load_single_retained_position(pid, window, cx);
            }
        }
        self.load_cube_decisions(match_id, window, cx);
        self.load_mistakes(match_id, window, cx);
        self.load_marks(cx);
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
                *ws.positions = vec![pos];
                ws.select_checker_position(position_id, window, cx);
            });
        })
        .detach();
    }

    /// The catalog controls the assessments. Navigation and assessment reads can finish independently.
    fn load_game_assessments(&mut self, match_id: Uuid, game_no: i32, cx: &mut Context<Self>) {
        self.assessment_load_task = None;
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            self.assessments.clear();
            return;
        };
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
        self.show_assessments(assessments);
        true
    }

    fn show_assessments(
        &mut self,
        assessments: Option<neondojo::move_assessments::GameMoveAssessments>,
    ) {
        *self.assessments = assessments
            .iter()
            .flat_map(|game| &game.items)
            .map(|item| (item.position_id, MoveAssessmentSnapshot::from(item)))
            .collect();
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
        let return_position_id = return_position_id
            .or_else(|| self.active_checker_position_id())
            .or_else(|| self.linked_checker_position(&review_id));
        let target = ActiveBoardTarget::Cube {
            review_id,
            decision_no,
            return_position_id,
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

    /// The play a cube decision belongs to in the loaded game: the one before a double,
    /// take or pass. A skipped double is recorded on its own play.
    fn linked_checker_position(&self, review_id: &str) -> Option<Uuid> {
        let move_id = self
            .history_cube_review
            .iter()
            .chain(self.cube_decisions.iter())
            .find(|row| row.id == review_id)?
            .move_id?;
        opening::linked_play(&self.source_moves, move_id)
    }

    /// Brings the selected row into view in the move list. A skipped double has no row
    /// of its own, so the list shows the play it belongs to.
    fn scroll_to_selected_move(&self) {
        let rows = self.interleaved_rows();
        let row_of = |target: Option<&ActiveBoardTarget>| {
            rows.iter().position(|row| row.is_selected(target))
        };
        let row = row_of(self.active_target.as_ref()).or_else(|| match &self.active_target {
            Some(ActiveBoardTarget::Cube { review_id, .. }) => {
                let position_id = self.linked_checker_position(review_id)?;
                row_of(Some(&ActiveBoardTarget::Checker { position_id }))
            }
            _ => None,
        });
        if let Some(row) = row {
            self.move_scroll
                .scroll_to_item(row, gpui_kit::ScrollStrategy::Nearest);
        }
    }

    fn set_board_target(
        &mut self,
        target: Option<ActiveBoardTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The decision chosen last wins over one that is still being read.
        self.cancel_navigation();
        let previous_position = self.active_checker_position_id();
        if !matches!(&target, Some(ActiveBoardTarget::Cube { review_id, .. }) if self.history_cube_review.as_ref().is_some_and(|d| &d.id == review_id))
        {
            self.history_cube_review.clear();
        }
        self.active_target = target;
        self.scroll_to_selected_move();
        if previous_position != self.active_checker_position_id() {
            // The selection belongs to the match. Only entries and the cursor are position-scoped.
            self.catalog_items.clear();
            self.catalog_next_cursor = None;
            if let Some(match_id) = self.match_id {
                self.refresh_catalog(match_id, None, window, cx);
            }
            // Selecting a play loads its details itself. A cube decision shows the play it
            // returns to, so the details have to follow here.
            if self.selected_checker_decision().is_none()
                && let Some(position_id) = self.active_checker_position_id()
            {
                self.selected_dice_cell = None;
                let engine = self.calculation_engine(cx);
                self.dice_state.reset_for_position(position_id, engine);
                self.load_position_details(position_id, window, cx);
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
        self.compare_slots = Default::default();
        self.comparison = Default::default();
        // Reading the same evaluation again leaves it on screen until the new one arrives.
        let request = self.details_request(position_id, cx);
        let same = self
            .position_request
            .replace(request.clone())
            .is_some_and(|shown| {
                (shown.position_id, shown.analysis_id) == (position_id, request.analysis_id.clone())
            });
        if !same {
            self.opening_book = None;
            self.bookmarked = false;
            self.checker_rollouts = Default::default();
            self.position_result = None;
        }

        if let Some(ready) = self.ready_details.take()
            && ready.request == request
        {
            // Read before the decision was opened, so nothing on screen fills in later.
            self.show_position_result(Ok(ready.result), window, cx);
            self.show_position_details(&request, ready.details, cx);
            return;
        }
        let primary_facade = facade.clone();
        let analysis_id = request.analysis_id.clone();
        let primary = TokioBridge::read(cx, move || async move {
            primary_facade
                .get_position_analysis_result(position_id, analysis_id.as_deref())
                .await
        });
        let engine = request.engine;
        let details = TokioBridge::read(cx, move || async move {
            opening::read_details(&facade, position_id, engine).await
        });
        self.position_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = primary.await;
            let analysis_id = request.analysis_id.as_deref();
            let published = this.update_in(cx, |ws, window, cx| {
                let current = ws.accepts_position_result(epoch, position_id, analysis_id);
                if current {
                    ws.show_position_result(result, window, cx);
                    cx.notify();
                }
                current
            });
            if !matches!(published, Ok(true)) {
                return;
            }
            let details = details.await;
            let _ = this.update(cx, |ws, cx| {
                if !ws.accepts_position_result(epoch, position_id, analysis_id) {
                    return;
                }
                if let Ok(details) = details {
                    ws.show_position_details(&request, details, cx);
                } else {
                    ws.opening_book_loading = false;
                }
                cx.notify();
            });
        }));
    }

    fn show_position_result(
        &mut self,
        result: Result<
            Result<Option<SelectedPositionAnalysis>, neondojo::domain_error::DomainError>,
            crate::tokio_bridge::TaskInterrupted,
        >,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match format_facade_task_result(current_locale(cx), result) {
            Ok(value) => self.position_result = value,
            Err(message) => self.position_error = Some(message),
        }
        self.position_result_loading = false;
        self.load_visible_comparison(window, cx);
    }

    fn show_position_details(
        &mut self,
        request: &opening::DetailsRequest,
        details: opening::PositionDetails,
        cx: &mut Context<Self>,
    ) {
        let (position_id, engine) = (request.position_id, request.engine);
        self.bookmarked = details.bookmarked;
        self.checker_rollouts = details.rollouts;
        // Other book settings started their own lookup.
        if cx.try_global::<OpeningBookSettingsRevision>().copied() == request.book_revision {
            self.opening_book_loading = false;
            self.opening_book = details.book;
        }
        let jobs = match details.jobs {
            Ok(jobs) => jobs,
            Err(error) => {
                self.dice_state.on_failed(
                    position_id,
                    engine,
                    crate::i18n::format_domain_error(current_locale(cx), &error),
                );
                return;
            }
        };
        // Synchronize DiceTabState with any stored/running dice job for this engine
        if let Some(dice_job) = jobs.iter().find(|job| job.kind == "dice") {
            self.dice_state.on_job_update(position_id, engine, dice_job);
            if matches!(dice_job.status.as_str(), "queued" | "running") {
                let job = dice_job.clone();
                self.job_controller.update(cx, |jc, cx| {
                    jc.track_dice_job(position_id, engine, job, cx);
                });
            }
        } else if self.catalog_initialized
            && self.active_tab == AnalysisDetailTab::Overview
            && self.checker_subtab == CheckerSubTab::Dice
        {
            // Debounce only automatic work. Never claim a job in the state
            // machine until the selection has actually settled.
            let epoch = self.position_epoch;
            let analysis_id = request.analysis_id.clone();
            self.dice_delay = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
                let _ = this.update(cx, |ws, cx| {
                    if !ws.accepts_position_result(epoch, position_id, analysis_id.as_deref())
                        || ws.calculation_engine(cx) != engine
                        || ws.active_tab != AnalysisDetailTab::Overview
                        || ws.checker_subtab != CheckerSubTab::Dice
                    {
                        return;
                    }
                    if let DiceTransitionAction::StartCalculation {
                        position_id,
                        engine,
                    } = ws.dice_state.on_missing_result(position_id, engine)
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
                        cx.notify();
                    }
                });
            }));
        }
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

        self.catalog_task = Some(cx.spawn_in(window, async move |this, cx| {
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
                            ws.open_start(window, cx);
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
                    ws.load_mistakes(match_id, window, cx);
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
                // The open cube decision still shows its evaluation from before.
                if selection_changed
                    && matches!(ws.active_target, Some(ActiveBoardTarget::Cube { .. }))
                {
                    ws.reload_decision(window, cx);
                }
                ws.open_start(window, cx);
                cx.notify();
            });
        }));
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
        failure: Result<neondojo::domain_error::DomainError, crate::tokio_bridge::TaskInterrupted>,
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

    pub(crate) fn load_more_cube_decisions(
        &mut self,
        match_id: Uuid,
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
        let query = ReviewQuery {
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
        let read = TokioBridge::read(cx, move || async move {
            facade.list_review_decisions(match_id, query).await
        });
        self.cube_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, _, cx| {
                ws.cube_loading_more = false;
                if ws.match_id != Some(match_id)
                    || ws.cube_filter != filter_snapshot
                    || ws.catalog_selected_id != analysis_snapshot
                {
                    return;
                }
                let result = format_facade_task_result(current_locale(cx), result);
                if let Ok(page) = result {
                    ws.cube_page = next_page;
                    ws.cube_next_cursor = page.next_cursor;
                    if let Some(total) = page.total {
                        ws.cube_total = Some(total);
                    }
                    let mut seen: BTreeSet<_> =
                        ws.cube_decisions.iter().map(|d| d.id.clone()).collect();
                    ws.cube_decisions
                        .extend(page.items.into_iter().filter(|d| seen.insert(d.id.clone())));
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
                match format_facade_task_result(crate::i18n::current_locale(cx), res) {
                    Ok(luck) => {
                        ws.match_luck = Some(luck);
                        ws.match_luck_error = None;
                    }
                    Err(message) => {
                        ws.match_luck_error = Some(message);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Looks up the evaluation of the recorded cube action on the board.
    fn refresh_recorded_review(
        &mut self,
        activate_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (
            Some(match_id),
            Some(ActiveBoardTarget::RecordedCube {
                move_id,
                unavailable,
                ..
            }),
        ) = (self.match_id, self.active_target.as_mut())
        else {
            return;
        };
        *unavailable = false;
        let move_id = *move_id;
        self.history_cube_review.clear();
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let (game_no, analysis_id) = (self.current_game_no, self.catalog_selected_id.clone());
        let (starting_tab, epoch) = (self.active_tab, self.game_epoch);
        let read = TokioBridge::read(cx, move || async move {
            opening::find_cube(&facade, match_id, game_no, analysis_id, |row| {
                row.move_id == Some(move_id)
            })
            .await
        });
        self.history_cube_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.match_id != Some(match_id) || ws.game_epoch != epoch {
                    return;
                }
                let Some(ActiveBoardTarget::RecordedCube {
                    move_id: shown,
                    unavailable,
                    ..
                }) = ws.active_target.as_mut()
                else {
                    return;
                };
                if *shown != move_id {
                    return;
                }
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(Some(review)) => {
                        *ws.history_cube_review = Some(review);
                        if activate_tab
                            && ws.active_tab == starting_tab
                            && starting_tab != AnalysisDetailTab::Notes
                        {
                            ws.active_tab = AnalysisDetailTab::Cube;
                            ws.load_cube_decisions(match_id, window, cx);
                        }
                    }
                    Ok(None) => *unavailable = true,
                    Err(message) => cx.emit(WorkspaceEvent::ShowNotice(make_notice(
                        "cube-load",
                        BannerKind::Error,
                        message,
                    ))),
                }
                cx.notify();
            });
        }));
    }

    fn load_cube_decisions(&mut self, match_id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        self.cube_page = 1;
        self.cube_next_cursor = None;
        self.cube_total = None;
        self.cube_loading_more = false;
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        self.cube_loading = true;
        let query = ReviewQuery {
            analysis_id: self.catalog_selected_id.clone(),
            game_no: self.cube_filter.game_no,
            player: self.cube_filter.player,
            kind: Some("cube".to_string()),
            severity: self.cube_filter.severity,
            errors_only: self.cube_filter.errors_only,
            limit: Some(100),
            after: None,
            page: Some(1),
        };
        let read = TokioBridge::read(cx, move || async move {
            facade.list_review_decisions(match_id, query).await
        });
        self.cube_load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = read.await;
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.cube_loading = false;
                if ws.match_id != Some(match_id) {
                    return;
                }
                let page = match format_facade_task_result(current_locale(cx), result) {
                    Ok(page) => page,
                    Err(message) => {
                        if ws.active_tab == AnalysisDetailTab::Cube {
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
                *ws.cube_decisions = page.items;
                ws.cube_next_cursor = page.next_cursor;
                ws.cube_total = page.total;
                // Another analysis can drop the selected review, which moves the note target.
                if ws.active_tab == AnalysisDetailTab::Notes {
                    ws.load_current_note(window, cx);
                }
                ws.select_listed_cube(window, cx);
                cx.notify();
            });
        }));
    }

    /// Opens a decision of the loaded cube list when nothing else decides what to show.
    fn select_listed_cube(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.game_navigation.is_some() || self.start_pending {
            return;
        }
        if self.active_target.is_none()
            && self.positions.is_empty()
            && let Some(game) = self
                .current_game()
                .filter(|game| game.position_count == 0)
                .map(|game| game.game_no)
            && let Some((id, no)) = self
                .cube_decisions
                .iter()
                .find(|row| row.game_no == game)
                .map(|row| (row.id.clone(), row.decision.decision_no))
        {
            self.select_cube_decision(id, no, None, window, cx);
        }
        if self.history_cube_review.is_none()
            && !matches!(
                self.active_target,
                Some(ActiveBoardTarget::RecordedCube { .. })
            )
            && self.active_tab == AnalysisDetailTab::Cube
        {
            let current = match &self.active_target {
                Some(ActiveBoardTarget::Cube { review_id, .. }) => Some(review_id.as_str()),
                _ => None,
            };
            if let Some((id, no)) = self
                .cube_auto_select
                .next_auto_selection(current, &self.cube_decisions, self.current_game_no)
                .map(|row| (row.id.clone(), row.decision.decision_no))
            {
                self.select_cube_decision(id, no, None, window, cx);
            }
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
            let stats = format_facade_task_result(locale, read.await);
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
                match format_facade_task_result(current_locale(cx), res) {
                    Ok(stats) => {
                        ws.observed_rolls = Some(stats);
                        ws.observed_rolls_error = None;
                    }
                    Err(message) => ws.observed_rolls_error = Some(message),
                }
                cx.notify();
            });
        }));
    }

    // ── Notes Persistence & 409 Conflict Preservation ────────────────────────

    pub(crate) fn load_current_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.current_note_target_key();
        if self
            .comment_binding
            .sync(&self.notes_drafts, key, &self.comment_input, window, cx)
        {
            self.notes_validation_error = None;
            self.notes_saved_feedback = false;
        }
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
                        if match_id.is_some() {
                            cx.emit(WorkspaceEvent::AnnotationSaved);
                        }
                        ws.load_marks(cx);
                    }
                    Ok(Err(err)) => {
                        if err.kind == ErrorKind::Conflict {
                            ws.notes_drafts.as_mut(cx).mark_conflict(key, &err);
                        } else if ws.current_note_target_key() == Some(key) {
                            ws.notes_validation_error = Some(err.into());
                        }
                    }
                    Err(err) => {
                        tracing::warn!(?err, "Saving a note was interrupted");
                        if ws.current_note_target_key() == Some(key) {
                            ws.notes_validation_error = Some(
                                neondojo_i18n::AppError::new("annotation", "saveInterrupted")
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
                if saved_any && match_id.is_some() {
                    cx.emit(WorkspaceEvent::AnnotationSaved);
                    ws.load_marks(cx);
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
                    let bv = suggestion_board(ix, bp, &players, cx);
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
                .active_position_result()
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
                        ws.load_marks(cx);
                        if checker_id.is_some() {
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
                    Err(err) => UiText::from(format_task_interruption(current_locale(cx), &err)),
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
                        ws.load_marks(cx);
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
            self.mistakes.all_moves = true;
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
    }

    fn select_history_target(
        &mut self,
        target: ActiveBoardTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            ActiveBoardTarget::Checker { position_id } => {
                self.select_checker_position(position_id, window, cx);
                if self.active_tab == AnalysisDetailTab::Cube {
                    self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);
                }
            }
            ActiveBoardTarget::Cube {
                review_id,
                decision_no,
                return_position_id,
            } => {
                if let Some(review) = self.cube_decisions.iter().find(|row| row.id == review_id) {
                    *self.history_cube_review = Some(review.clone());
                }
                self.active_tab = AnalysisDetailTab::Cube;
                self.select_cube_decision(review_id, decision_no, return_position_id, window, cx);
            }
            ActiveBoardTarget::RecordedCube {
                move_id,
                return_position_id,
                ..
            } => {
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
                // The review below opens the Cube tab again unless the tab changes meanwhile.
                // Until then the board keeps the recorded action.
                if self.active_tab == AnalysisDetailTab::Cube {
                    self.show_detail_tab(AnalysisDetailTab::Overview, window, cx);
                }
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

    fn step_candidate_preview(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(res) = self.active_position_result() else {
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
        let (Some(pos), Some(res)) = (self.active_position(), self.active_position_result()) else {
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
                }
                ws.load_marks(cx);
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

    /// The note of the decision on the board, for the Notes tab and the Move
    /// notes dialog.
    fn decision_note_key(&self) -> Option<NoteTargetKey> {
        if let Some(ActiveBoardTarget::RecordedCube { move_id, .. }) = self.active_target {
            return Some(NoteTargetKey {
                kind: AnnotationKind::Move,
                target_id: move_id,
            });
        }
        self.active_cube_decision()
            .and_then(cube_note_key)
            .or_else(|| {
                self.active_checker_position_id()
                    .map(|target_id| NoteTargetKey {
                        kind: AnnotationKind::Position,
                        target_id,
                    })
            })
    }

    /// Opens the Move notes dialog at the selected decision.
    fn open_move_notes(&self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.decision_note_key();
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
                                selected,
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
            selected,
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

    /// Opens `tab` with a decision it can rate. The Checker tab returns the board from a
    /// cube decision to its play, and the Cube tab goes back to that decision. The other
    /// tabs keep the selected decision.
    pub(crate) fn select_detail_tab(
        &mut self,
        tab: AnalysisDetailTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The play first: showing the Checker tab starts the calculations it lacks.
        if tab == AnalysisDetailTab::Overview
            && self.selected_checker_decision().is_none()
            && let Some(position_id) = self.active_checker_position_id()
        {
            self.cube_return = self
                .active_cube_decision()
                .cloned()
                .map(|review| CubeReturn {
                    position_id,
                    review,
                });
            self.select_checker_position(position_id, window, cx);
        }
        self.show_detail_tab(tab, window, cx);
        if self.active_tab == AnalysisDetailTab::Cube
            && let Some(CubeReturn {
                position_id,
                review,
            }) = self.cube_return.take()
            && self.selected_checker_decision() == Some(position_id)
        {
            let (id, decision_no) = (review.id.clone(), review.decision.decision_no);
            *self.history_cube_review = Some(review);
            self.select_cube_decision(id, decision_no, Some(position_id), window, cx);
        }
    }

    /// Switches to `tab` and loads what it shows, without touching the selected decision.
    fn show_detail_tab(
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
            AnalysisDetailTab::Overview => {
                self.load_visible_comparison(window, cx);
                // Dice loaded behind another tab wait for the tab before they calculate.
                if self.checker_subtab == CheckerSubTab::Dice
                    && matches!(self.dice_state, DiceTabState::Idle)
                {
                    self.handle_dice_tab_selected(cx);
                }
            }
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
        self.step_mistake(true, window, cx);
    }

    pub(crate) fn on_prev_error(
        &mut self,
        _: &PrevError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_mistake(false, window, cx);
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
        self.checker_subtab = if self.checker_subtab == CheckerSubTab::Dice {
            CheckerSubTab::Candidates
        } else {
            CheckerSubTab::Dice
        };
        self.select_detail_tab(AnalysisDetailTab::Overview, window, cx);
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
        let entity = cx.entity();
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

fn make_notice(id: &'static str, kind: BannerKind, message: impl Into<String>) -> AppNotice {
    AppNotice {
        id: SharedString::from(id),
        kind,
        title: None,
        message: message.into().into(),
        dismissible: true,
    }
}
