//! Complete native GPUI Study workspace:
//! - 5 roving sub-tabs via [`TextNavBar`]: `Overview`, `Flashcards`, `Reports`,
//!   `Recurring Mistakes`, and `Practice History`
//! - Scoped [`AnkiCardFaceView`] lifecycle strictly limited to `card.kind == "anki"`
//! - Native `.apkg` file pickers (`cx.prompt_for_new_path` / multi-file `cx.prompt_for_paths`)
//! - Live push subscriptions (`subscribe_assessment_updates`, `subscribe_anki_sync_updates`)
//! - Full FSRS review, Practice Rounds, Transfer Practice, 3 Special Practice modals,
//!   Structured JSON AI Match Assessments with clickable `game.decision` ref chips,
//!   Recurring Mistake Practice, and Practice History with `canvas()` trend chart.

pub mod common;
pub mod flashcards;
pub mod fsrs_review;
pub mod history;
pub mod mistakes;
pub mod overview;
pub mod reports;
mod review_session;
mod tab_view;
use tab_view::StudyTabView;

use self::common::{
    ALL_CARDS_DECK, DEFAULT_CARD_PREVIEW_WIDTH, DEFAULT_STUDY_BOARD_WIDTH, MAX_CARD_PREVIEW_WIDTH,
    MAX_STUDY_BOARD_WIDTH, MIN_CARD_PREVIEW_WIDTH, MIN_STUDY_BOARD_WIDTH, StudyTab,
    WITHOUT_DECK_ID, clamp_new_cards_per_day, clamp_preview_width,
    clamp_preview_width_for_viewport, clamp_study_board_width,
    clamp_study_board_width_for_viewport, game_plan_from_str, game_plan_label, game_plan_slug,
    mistake_kind_label, parse_and_clamp_new_cards_per_day, update_local_ui_state,
};
use self::flashcards::{
    AnkiSyncOverviewCallbacks, AnkiSyncOverviewModalState, BatchCardAction, BatchDeckPicker,
    DeckManageModalState, DuplicateCardsModalState, FlashcardsCallbacks, FlashcardsState,
    open_anki_sync_overview_modal, open_deck_management_dialog, open_duplicate_cards_dialog,
    render_flashcards_browser,
};
use self::fsrs_review::{
    FsrsReviewCallbacks, FsrsReviewState, PipPracticeModalState, PracticeRoundCallbacks,
    PracticeRoundState, ScoreVariantsModalState, StudyBoardResizeProps, TimedPreviewModalState,
    TransferPracticeCallbacks, open_pip_practice_modal, open_score_variants_modal,
    open_timed_preview_modal, render_fsrs_review, render_practice_round,
    render_transfer_practice_section,
};
use self::history::{
    HistoryCallbacks, PracticeHistoryState, SelectedHistoryEntry, render_practice_history,
};
use self::mistakes::{
    DEFAULT_MIN_LOSS, InspectorHit, MistakePracticeCallbacks, MistakePracticeModalState,
    MistakesCallbacks, RecurringMistakesState, open_mistake_practice_modal,
    render_recurring_mistakes,
};
use self::overview::{
    OverviewCallbacks, StudyOverviewState, default_study_player, render_study_overview,
};
use self::reports::{
    ReportDetailTab, ReportsCallbacks, StudyReportsState, build_learning_review_positions,
    render_study_reports,
};
use super::scope_picker::{PlayerPicker, database_scope_picker};
use crate::app_context::{DesktopAppContext, themed_board};
use crate::events::{DecisionSearchPreset, WorkspaceEvent};
use crate::i18n::{
    current_locale, format_domain_error, format_facade_task_result, format_task_interruption,
};
use crate::keybindings::{
    CTX_STUDY_EXERCISE, CTX_TEXT_NAV, CheckOrContinue, CubeDouble, CubeDrop, CubeNoDouble,
    CubeTake, NavFirst, NavLast, NavNext, NavPrev, RateAgain, RateEasy, RateGood, RateHard,
    ShowAnswer, SplitterGrow, SplitterGrowFast, SplitterMax, SplitterMin, SplitterReset,
    SplitterShrink, SplitterShrinkFast, UndoCheckerStep,
};
use crate::local_state::LocalUiState;
use crate::theme::{NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::TokioBridge;
use crate::ui::action_button::ActionButton;
use crate::ui::modal::{ModalConfig, ModalSize, open_modal_dialog};
use crate::ui::text_nav::{RovingStep, TextNavBar, TextNavDensity, TextNavItem, next_roving_index};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, Task, TestSupportExt, Window,
    base::StyledExt, component::WindowExt, component::input::InputState, div, px,
};
use neondojo::checker_themes::CheckerTheme;
use neondojo::configuration::ConfigurationLocale;
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::facade::BackendFacade;
use neondojo::game_plan::GamePlan;
use neondojo::learning::{
    AddDeckCards, CardQuestion, DeleteCard, DeleteCards, DuplicateQuery, EditCardTags,
    LearningPreferences, MoveCards, PipAnswer, Rating, RemoveCards, ResolveDuplicate, RoundAdvance,
    RoundAnswer, SaveCardTopic, ScoreAnswer, SyncAction, SyncActionRequest, TagCard,
    TransferRequest,
};
use neondojo::player_insights::ScoreSituation;
use neondojo::practice::evaluation::{CubeOfferAction, CubeResponseAction, PracticeAnswer};
use neondojo::recurring_mistakes::{
    DecisionSearchQuery, LossDirection, MistakeAttemptRequest, MistakeKind, MistakePracticeRequest,
    MistakeReference,
};
use neondojo::study::ReportQuery;
use neondojo_board::themes::ThemeAtlasCache;
use neondojo_board::{BoardEvent, BoardView};
use neondojo_i18n::{I18n, Locale, Param, format_int};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

fn locale_to_config_locale(locale: Locale) -> ConfigurationLocale {
    match locale {
        Locale::De => ConfigurationLocale::De,
        Locale::En => ConfigurationLocale::En,
    }
}

/// Explicit scope passed into `launch_mistake_practice_scoped` so Overview never
/// inherits hidden filters from the Recurring Mistakes tab.
#[derive(Debug, Clone)]
pub(super) struct MistakePracticeScope {
    pub player: String,
    pub database_id: Option<Uuid>,
    pub min_loss: Option<f64>,
    pub theme: Option<CheckerTheme>,
    pub score_situation: Option<ScoreSituation>,
}

impl MistakePracticeScope {
    pub fn overview_default(player: &str) -> Self {
        Self {
            player: player.to_string(),
            database_id: None,
            min_loss: Some(DEFAULT_MIN_LOSS),
            theme: None,
            score_situation: None,
        }
    }
}

/// Top-level native GPUI Study workspace.
pub struct StudyWorkspace {
    tab_views: [Option<Entity<StudyTabView>>; 5],
    visible: bool,
    active_tab: StudyTab,
    focus_handle: FocusHandle,
    configured_player: String,
    selected_player: String,
    player_chosen_manually: bool,
    overview_player_picker: Entity<PlayerPicker>,
    mistakes_player_picker: Entity<PlayerPicker>,
    independent_only: bool,
    resumable_round_id: Option<Uuid>,

    overview: Entity<StudyOverviewState>,
    flashcards: Entity<FlashcardsState>,
    fsrs: Entity<FsrsReviewState>,
    practice_round: Entity<PracticeRoundState>,
    reports: Entity<StudyReportsState>,
    report_find_input: Entity<gpui_kit::component::input::InputState>,
    report_find_open: bool,
    report_find_query: Option<regex::Regex>,
    report_find_current: usize,
    report_find_count: Rc<std::cell::Cell<usize>>,
    mistakes: Entity<RecurringMistakesState>,
    history: Entity<PracticeHistoryState>,

    // Active modal handle for live AnkiSyncOverview push updates
    anki_sync_modal: Option<Entity<AnkiSyncOverviewModalState>>,
    // Active mistake-practice modal handle (for ResetPaneWidths sync; cleared on close)
    mistake_practice_modal: Option<gpui_kit::WeakEntity<MistakePracticeModalState>>,
    // Live board subscription for the currently open mistake-practice modal (cleared on close)
    mistake_practice_board_sub: Option<Subscription>,

    // Resizable Flashcards preview pane drag state
    dragging_preview_splitter: bool,
    preview_drag_start_x: f32,
    preview_drag_start_width: u32,
    // Resizable FSRS Review & Practice Round board pane state
    study_board_width: u32,
    board_splitter_focus: FocusHandle,
    dragging_board_splitter: bool,
    board_drag_start_x: f32,
    board_drag_start_width: u32,
    last_viewport_width: f32,

    // Broadcast dirty flags set while workspace is hidden and flushed on set_visible(true)
    assessment_dirty_while_hidden: bool,
    anki_sync_dirty_while_hidden: bool,
    library_dirty_while_hidden: bool,

    // Abortable read/write task slots, monotonic generation counters & live push tasks
    _board_subs: Vec<Subscription>,
    _push_tasks: Vec<Task<()>>,
    overview_read: Option<Task<()>>,
    decks_load_task: Option<Task<()>>,
    cards_load_task: Option<Task<()>>,
    cards_load_gen: u64,
    auto_sync_task: Option<Task<()>>,
    auto_sync_gen: u64,
    reports_load_task: Option<Task<()>>,
    reports_load_gen: u64,
    open_report_task: Option<Task<()>>,
    assessment_task: Option<Task<()>>,
    assessment_gen: u64,
    mistakes_read: Option<Task<()>>,
    min_loss_debounce_task: Option<Task<()>>,
    inspector_load_task: Option<Task<()>>,
    inspector_load_gen: u64,
    unanalyzed_read: Option<Task<()>>,
    history_load_task: Option<Task<()>>,
    pub(super) fsrs_next_task: Option<Task<()>>,
    pub(super) fsrs_next_gen: u64,
    pub(super) fsrs_action_task: Option<Task<()>>,
    pub(super) fsrs_action_gen: u64,
    initialized_backend: bool,
}

impl EventEmitter<WorkspaceEvent> for StudyWorkspace {}

impl Focusable for StudyWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl StudyWorkspace {
    /// Creates a new [`StudyWorkspace`] initialized from persisted [`LocalUiState`].
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let local = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let atlas = cx
            .try_global::<DesktopAppContext>()
            .map(|c| Arc::clone(&c.board_atlas))
            .unwrap_or_else(|| Arc::new(Mutex::new(ThemeAtlasCache::default())));

        let initial_board_cfg = cx
            .try_global::<DesktopAppContext>()
            .map(|c| c.board_config.clone())
            .unwrap_or_else(|| neondojo_board::BoardThemeConfig {
                board_theme: local.board_theme.clone(),
                move_preview_arrow_color: local.move_preview_arrow_color.clone(),
                move_preview_arrow_opacity: local.move_preview_arrow_opacity,
                ..neondojo_board::BoardThemeConfig::default()
            });

        let preview_board = cx.new(|cx| {
            let mut bv = BoardView::new("study-card-preview-board", Arc::clone(&atlas));
            bv.set_theme_config(initial_board_cfg.clone(), cx);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv
        });
        let fsrs_board = cx.new(|cx| {
            let mut bv = BoardView::new("study-fsrs-board", Arc::clone(&atlas));
            bv.set_theme_config(initial_board_cfg.clone(), cx);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv
        });
        let round_board = cx.new(|cx| {
            let mut bv = BoardView::new("study-round-board", Arc::clone(&atlas));
            bv.set_theme_config(initial_board_cfg.clone(), cx);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv
        });
        let report_board = cx.new(|cx| {
            let mut bv = BoardView::new("study-report-board", Arc::clone(&atlas));
            bv.set_theme_config(initial_board_cfg.clone(), cx);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv
        });
        let inspector_board = cx.new(|cx| {
            let mut bv = BoardView::new("study-mistakes-inspector-board", Arc::clone(&atlas));
            bv.set_theme_config(initial_board_cfg, cx);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv
        });

        let fsrs_sub = cx.subscribe(&fsrs_board, |this, _, event: &BoardEvent, cx| match event {
            BoardEvent::PointClicked(pt) => this.handle_fsrs_board_click(*pt, cx),
            BoardEvent::DiceClicked => {
                if this.fsrs.read(cx).active
                    && this.fsrs.read(cx).effective_revealed().is_none()
                    && this
                        .fsrs
                        .as_mut(cx)
                        .checker
                        .as_mut()
                        .is_some_and(|ctrl| ctrl.swap_dice())
                {
                    this.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                    cx.notify();
                }
            }
            BoardEvent::SourceHovered(src) => {
                if this.fsrs.read(cx).active
                    && this.fsrs.read(cx).effective_revealed().is_none()
                    && this
                        .fsrs
                        .as_mut(cx)
                        .checker
                        .as_mut()
                        .is_some_and(|ctrl| ctrl.set_hover(*src))
                {
                    this.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                }
            }
            BoardEvent::CubeClicked => {}
            BoardEvent::RightClicked => {
                if this.fsrs.read(cx).active
                    && this.fsrs.read(cx).effective_revealed().is_none()
                    && this
                        .fsrs
                        .as_mut(cx)
                        .checker
                        .as_mut()
                        .is_some_and(|ctrl| ctrl.undo_step())
                {
                    this.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                    cx.notify();
                }
            }
        });
        let round_sub = cx.subscribe(
            &round_board,
            |this, _, event: &BoardEvent, cx| match event {
                BoardEvent::PointClicked(pt) => this.handle_round_board_click(*pt, cx),
                BoardEvent::DiceClicked => {
                    if this
                        .practice_round
                        .read(cx)
                        .round
                        .as_ref()
                        .is_some_and(|r| r.result.is_none())
                        && this
                            .practice_round
                            .as_mut(cx)
                            .checker
                            .as_mut()
                            .is_some_and(|ctrl| ctrl.swap_dice())
                    {
                        this.practice_round
                            .update(cx, |state, cx| state.sync_visuals(cx));
                        cx.notify();
                    }
                }
                BoardEvent::SourceHovered(src) => {
                    if this
                        .practice_round
                        .read(cx)
                        .round
                        .as_ref()
                        .is_some_and(|r| r.result.is_none())
                        && this
                            .practice_round
                            .as_mut(cx)
                            .checker
                            .as_mut()
                            .is_some_and(|ctrl| ctrl.set_hover(*src))
                    {
                        this.practice_round
                            .update(cx, |state, cx| state.sync_visuals(cx));
                    }
                }
                BoardEvent::CubeClicked => {}
                BoardEvent::RightClicked => {
                    if this
                        .practice_round
                        .read(cx)
                        .round
                        .as_ref()
                        .is_some_and(|r| r.result.is_none())
                        && this
                            .practice_round
                            .as_mut(cx)
                            .checker
                            .as_mut()
                            .is_some_and(|ctrl| ctrl.undo_step())
                    {
                        this.practice_round
                            .update(cx, |state, cx| state.sync_visuals(cx));
                        cx.notify();
                    }
                }
            },
        );

        let resumable_round_id = local
            .study
            .practice_round_id
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok());

        let overview = StudyOverviewState::new(window, cx);
        let flashcards = FlashcardsState::new(
            local.study.deck_id.clone(),
            local.card_preview_width,
            preview_board,
            window,
            cx,
        );
        let fsrs = FsrsReviewState::new(fsrs_board, cx);
        cx.subscribe(
            &fsrs.anki_face_view,
            |this, _, event: &crate::anki_webview::AnkiShowAnswer, cx| {
                let study = this.fsrs.read(cx);
                if this.visible
                    && this.active_tab == StudyTab::Flashcards
                    && study.show_original
                    && study.can_answer()
                    && study.current_card().is_some_and(|c| {
                        c.id == event.0 && c.source.as_ref().is_some_and(|s| s.xg2anki.is_some())
                    })
                {
                    this.reveal_fsrs_card(cx);
                }
            },
        )
        .detach();
        let practice_round = PracticeRoundState::new(round_board, window, cx);
        let reports = StudyReportsState::new(report_board);
        let ws_weak = cx.weak_entity();
        let on_min_loss_change: mistakes::MinLossChangeCallback =
            Rc::new(move |canonical: &str, _, cx| {
                let next_val = canonical.to_string();
                let _ = ws_weak.update(cx, |this, cx| {
                    this.on_mistake_min_loss_changed(next_val, cx);
                });
            });
        let mut mistakes = RecurringMistakesState::new(
            inspector_board,
            Some(on_min_loss_change),
            local.study.mistakes_min_loss.as_deref(),
            window,
            cx,
        );
        if let Some(db_str) = local.study.mistakes_database_id.as_deref()
            && let Ok(db_id) = Uuid::parse_str(db_str)
        {
            mistakes.database_id = Some(db_id);
        }
        if let Some(plan_str) = local.study.mistakes_game_plan.as_deref() {
            mistakes.game_plan = game_plan_from_str(plan_str);
        }
        let history = PracticeHistoryState::new(cx);

        use gpui_kit::component::input::{InputEvent, InputState};
        // PressEnter handlers across Overview and Flashcards inputs
        cx.subscribe_in(
            &overview.new_cards_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let raw = input.read(cx).value();
                    if let Some(val) = parse_and_clamp_new_cards_per_day(raw.as_ref()) {
                        this.save_new_cards_per_day(val, window, cx);
                    }
                }
            },
        )
        .detach();
        for filter_input in [
            &flashcards.q_input,
            &flashcards.player_input,
            &flashcards.tag_input,
            &flashcards.topics_input,
            &flashcards.comment_input,
            &flashcards.position_id_input,
        ] {
            cx.subscribe_in(
                filter_input,
                window,
                |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.flashcards
                            .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
                        this.flashcards.as_mut(cx).page = 1;
                        this.load_cards_only(cx);
                        cx.notify();
                    }
                },
            )
            .detach();
        }
        cx.subscribe_in(
            &flashcards.new_deck_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let name = input.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        this.create_deck_from_input(name, window, cx);
                    }
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &flashcards.topic_name_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let name = input.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        this.save_topic_from_input(name, window, cx);
                    }
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &flashcards.edit_tag_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let tag = input.read(cx).value().trim().to_string();
                    if !tag.is_empty() {
                        this.apply_tag_to_selection(true, tag, window, cx);
                    }
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &mistakes.min_loss_input,
            window,
            |this, _, event: &crate::ui::decimal_input::DecimalInputCommit, _, cx| {
                this.min_loss_debounce_task = None;
                let canonical = event.0.clone();
                this.mistakes.as_mut(cx).min_loss_canonical = canonical.clone();
                update_local_ui_state(cx, |s| s.study.mistakes_min_loss = Some(canonical));
                this.load_mistakes(cx);
                this.reload_mistake_inspector_if_open(cx);
                cx.notify();
            },
        )
        .detach();

        let report_find_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(
            &report_find_input,
            window,
            |this, input, event: &InputEvent, _, cx| {
                match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value();
                        this.report_find_query = if query.is_empty() {
                            None
                        } else {
                            regex::RegexBuilder::new(&regex::escape(&query))
                                .case_insensitive(true)
                                .build()
                                .ok()
                        };
                        this.report_find_current = 0;
                    }
                    InputEvent::PressEnter { shift, .. } => this.step_report_find(*shift),
                    _ => return,
                }
                cx.notify();
            },
        )
        .detach();

        let restored_tab = local
            .study
            .active_tab
            .as_deref()
            .and_then(StudyTab::from_id)
            .unwrap_or(StudyTab::Overview);
        let restored_player = local.study.selected_player.clone().unwrap_or_default();
        let player_chosen_manually = !restored_player.trim().is_empty();

        let mut ws = Self {
            visible: true,
            tab_views: Default::default(),
            active_tab: restored_tab,
            focus_handle: cx.focus_handle(),
            configured_player: String::new(),
            selected_player: restored_player,
            player_chosen_manually,
            overview_player_picker: {
                let picker = PlayerPicker::new(window, cx, Self::set_selected_player);
                cx.new(|_| picker)
            },
            mistakes_player_picker: {
                let picker = PlayerPicker::new(window, cx, Self::set_selected_player);
                cx.new(|_| picker)
            },
            independent_only: local.study.independent_only,
            resumable_round_id,
            overview: cx.new(|_| overview),
            flashcards: cx.new(|_| flashcards),
            fsrs: cx.new(|_| fsrs),
            practice_round: cx.new(|_| practice_round),
            reports: cx.new(|_| reports),
            report_find_input,
            report_find_open: false,
            report_find_query: None,
            report_find_current: 0,
            report_find_count: Rc::new(std::cell::Cell::new(0)),
            mistakes: cx.new(|_| mistakes),
            history: cx.new(|_| history),
            anki_sync_modal: None,
            mistake_practice_modal: None,
            mistake_practice_board_sub: None,
            dragging_preview_splitter: false,
            preview_drag_start_x: 0.0,
            preview_drag_start_width: DEFAULT_CARD_PREVIEW_WIDTH,
            study_board_width: clamp_study_board_width(
                local.study_board_width.unwrap_or(DEFAULT_STUDY_BOARD_WIDTH),
            ),
            board_splitter_focus: cx.focus_handle(),
            dragging_board_splitter: false,
            board_drag_start_x: 0.0,
            board_drag_start_width: DEFAULT_STUDY_BOARD_WIDTH,
            last_viewport_width: 0.0,
            assessment_dirty_while_hidden: false,
            anki_sync_dirty_while_hidden: false,
            library_dirty_while_hidden: false,
            _board_subs: vec![fsrs_sub, round_sub],
            _push_tasks: Vec::new(),
            overview_read: None,
            decks_load_task: None,
            cards_load_task: None,
            cards_load_gen: 0,
            auto_sync_task: None,
            auto_sync_gen: 0,
            reports_load_task: None,
            reports_load_gen: 0,
            open_report_task: None,
            assessment_task: None,
            assessment_gen: 0,
            mistakes_read: None,
            min_loss_debounce_task: None,
            inspector_load_task: None,
            inspector_load_gen: 0,
            unanalyzed_read: None,
            history_load_task: None,
            fsrs_next_task: None,
            fsrs_next_gen: 0,
            fsrs_action_task: None,
            fsrs_action_gen: 0,
            initialized_backend: false,
        };

        ws.try_init_backend(cx);
        ws
    }

    /// Shows or hides the Study workspace, keeping any native `WKWebView` hidden when inactive
    /// and flushing any broadcast updates received while hidden.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let became_visible = visible && !self.visible;
        self.visible = visible;
        self.sync_anki_webview_visibility(cx);
        if visible {
            if became_visible {
                if let Some(saved_width) = cx
                    .try_global::<LocalUiState>()
                    .and_then(|s| s.study_board_width)
                {
                    self.study_board_width = clamp_study_board_width(saved_width);
                }
                if self.initialized_backend {
                    self.library_dirty_while_hidden = false;
                    self.refresh_active_tab(cx);
                }
            } else if std::mem::take(&mut self.library_dirty_while_hidden)
                && self.initialized_backend
            {
                self.refresh_active_tab(cx);
            }
            if std::mem::take(&mut self.assessment_dirty_while_hidden)
                && self.reports.read(cx).open_report_id.is_some()
            {
                self.load_assessment_for_open_report(cx);
            }
            if std::mem::take(&mut self.anki_sync_dirty_while_hidden) {
                self.refresh_anki_sync_modal(cx);
                let deck_id = self.flashcards.read(cx).selected_deck_uuid();
                if let Some(deck_id) = deck_id {
                    self.load_deck_auto_sync(deck_id, cx);
                }
            }
        }
        cx.notify();
    }

    /// Marks the Study workspace dirty after library or analysis job mutations,
    /// refreshing immediately when visible or deferring until next `set_visible(true)`.
    pub fn mark_dirty_or_refresh(&mut self, cx: &mut Context<Self>) {
        if !self.initialized_backend {
            return;
        }
        if self.visible {
            self.refresh_active_tab(cx);
        } else {
            self.library_dirty_while_hidden = true;
        }
    }

    pub(super) fn refresh_active_tab(&mut self, cx: &mut Context<Self>) {
        match self.active_tab {
            StudyTab::Overview => self.load_overview(cx),
            StudyTab::Flashcards => self.load_decks_and_cards(cx),
            StudyTab::Reports => self.load_reports(false, cx),
            StudyTab::Mistakes => {
                self.load_mistakes(cx);
                self.reload_mistake_inspector_if_open(cx);
            }
            StudyTab::History => self.load_history(cx),
        }
    }

    /// Updates all Study workspace boards with a new board/checker/cube/dice theme.
    pub fn set_theme_config(
        &mut self,
        config: neondojo_board::BoardThemeConfig,
        cx: &mut Context<Self>,
    ) {
        self.flashcards
            .read(cx)
            .preview_board_view
            .clone()
            .update(cx, |bv, cx| bv.set_theme_config(config.clone(), cx));
        self.fsrs
            .read(cx)
            .board_view
            .clone()
            .update(cx, |bv, cx| bv.set_theme_config(config.clone(), cx));
        self.practice_round
            .read(cx)
            .board_view
            .clone()
            .update(cx, |bv, cx| bv.set_theme_config(config.clone(), cx));
        self.reports
            .read(cx)
            .preview_board_view
            .clone()
            .update(cx, |bv, cx| bv.set_theme_config(config.clone(), cx));
        self.mistakes
            .read(cx)
            .inspector_board_view
            .clone()
            .update(cx, |bv, cx| bv.set_theme_config(config, cx));
        cx.notify();
    }

    /// Switches directly to the Reports sub-tab and opens the saved report for `match_id`.
    pub fn open_report_for_match(&mut self, match_id: Uuid, cx: &mut Context<Self>) {
        self.active_tab = StudyTab::Reports;
        self.reports.as_mut(cx).pending_open_match_id = Some(match_id);
        self.sync_anki_webview_visibility(cx);

        if let Some(found) = self.find_report_id_for_match(match_id, cx) {
            self.reports.as_mut(cx).pending_open_match_id = None;
            self.open_report_by_id(found, cx);
        } else {
            self.load_reports(false, cx);
        }
        cx.notify();
    }

    pub fn active_tab(&self) -> StudyTab {
        self.active_tab
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    fn render_report_find(
        &self,
        palette: crate::theme::NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let mut bar = div()
            .h_flex()
            .items_center()
            .gap(px(8.))
            .child(I18n::t(locale, "study", "findInReport"))
            .child(div().w(px(240.)).child(
                gpui_kit::component::input::Input::new(&self.report_find_input).id("report-find"),
            ));
        if self.report_find_query.is_some() {
            bar = bar.child(format!(
                "{} / {}",
                if self.report_find_count.get() == 0 {
                    0
                } else {
                    self.report_find_current + 1
                },
                self.report_find_count.get()
            ));
        }
        for (id, previous) in [("previousMatch", true), ("nextMatch", false)] {
            bar = bar.child(
                ActionButton::new(id)
                    .label(I18n::t(locale, "study", id))
                    .disabled(self.report_find_count.get() == 0)
                    .palette(palette)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.step_report_find(previous);
                        cx.notify();
                    })),
            );
        }
        bar.child(
            ActionButton::new("close-report-find")
                .label(I18n::t(locale, "study", "closeFind"))
                .palette(palette)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.report_find_open = false;
                    this.focus_handle.focus(window, cx);
                    cx.notify();
                })),
        )
    }

    fn step_report_find(&mut self, backwards: bool) {
        let count = self.report_find_count.get();
        if count > 0 {
            let step = if backwards { count - 1 } else { 1 };
            self.report_find_current = (self.report_find_current + step) % count;
        }
    }

    /// Search the current report or focus the flashcard catalog search.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == StudyTab::Reports {
            self.report_find_open = true;
            self.report_find_input
                .update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        if self.active_tab != StudyTab::Flashcards && !self.fsrs.read(cx).active {
            self.select_tab(StudyTab::Flashcards, window, cx);
        }
        self.flashcards
            .read(cx)
            .q_input
            .clone()
            .update(cx, |input, cx| input.focus(window, cx));
    }

    fn facade(cx: &App) -> Option<BackendFacade> {
        #[cfg(test)]
        if let Some(backend) = cx.try_global::<tests::TestStudyBackend>() {
            return Some(backend.0.clone());
        }
        cx.try_global::<DesktopAppContext>()
            .and_then(|c| c.facade())
    }

    fn find_report_id_for_match(&self, match_id: Uuid, cx: &App) -> Option<Uuid> {
        self.reports
            .read(cx)
            .reports
            .iter()
            .find(|r| {
                r.library_match_id == Some(match_id) || r.id == match_id || r.session_id == match_id
            })
            .map(|r| r.id)
    }

    fn sync_anki_webview_visibility(&self, cx: &mut App) {
        let on_flashcards = self.visible && self.active_tab == StudyTab::Flashcards;
        let show_fsrs_anki =
            on_flashcards && self.fsrs.read(cx).active && self.fsrs.read(cx).is_anki_card();
        let show_round_anki = on_flashcards
            && self
                .practice_round
                .read(cx)
                .round
                .as_ref()
                .is_some_and(|r| r.card.as_ref().is_some_and(|c| c.kind == "anki"));
        let show_preview_anki = on_flashcards
            && !self.fsrs.read(cx).active
            && self.practice_round.read(cx).round.is_none()
            && self
                .flashcards
                .read(cx)
                .preview_item()
                .is_some_and(|i| i.card.kind == "anki");

        self.fsrs
            .read(cx)
            .anki_face_view
            .clone()
            .update(cx, |v, cx| v.set_visible(show_fsrs_anki, cx));
        self.practice_round
            .read(cx)
            .anki_face_view
            .clone()
            .update(cx, |v, cx| v.set_visible(show_round_anki, cx));
        self.flashcards
            .read(cx)
            .preview_anki_view
            .clone()
            .update(cx, |v, cx| v.set_visible(show_preview_anki, cx));
    }

    fn try_init_backend(&mut self, cx: &mut Context<Self>) {
        if self.initialized_backend {
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.initialized_backend = true;
        self.start_push_subscriptions(facade, cx);
        self.load_overview(cx);
        self.load_decks_and_cards(cx);
        self.load_databases(cx);
    }

    fn start_push_subscriptions(&mut self, facade: BackendFacade, cx: &mut Context<Self>) {
        // 1. Live AI Match Assessment updates
        let mut assess_rx = facade.subscribe_assessment_updates();
        let assess_task =
            cx.spawn(async move |this, cx| {
                loop {
                    let changed_report = match assess_rx.recv().await {
                        Ok(report) => report,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => None,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    };
                    if this
                        .update(cx, |ws, cx| {
                            if ws.reports.read(cx).open_report_id.is_some_and(|id| {
                                changed_report.is_none_or(|changed| id == changed)
                            }) {
                                if ws.visible {
                                    ws.load_assessment_for_open_report(cx);
                                } else {
                                    ws.assessment_dirty_while_hidden = true;
                                }
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });

        // 2. Live Anki Auto-Sync updates
        let mut anki_rx = facade.subscribe_anki_sync_updates();
        let anki_task = cx.spawn(async move |this, cx| {
            while matches!(
                anki_rx.recv().await,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_))
            ) {
                if this
                    .update(cx, |ws, cx| {
                        if ws.visible {
                            ws.refresh_anki_sync_modal(cx);
                            let deck_id = ws.flashcards.read(cx).selected_deck_uuid();
                            if let Some(deck_id) = deck_id {
                                ws.load_deck_auto_sync(deck_id, cx);
                            }
                        } else {
                            ws.anki_sync_dirty_while_hidden = true;
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        self._push_tasks = vec![assess_task, anki_task];
    }

    pub fn select_tab(&mut self, tab: StudyTab, _window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }
        self.active_tab = tab;
        update_local_ui_state(cx, |s| s.study.active_tab = Some(tab.id().to_string()));
        self.sync_anki_webview_visibility(cx);
        self.try_init_backend(cx);
        match tab {
            StudyTab::Overview => self.load_overview(cx),
            StudyTab::Flashcards => self.load_decks_and_cards(cx),
            StudyTab::Reports => self.load_reports(false, cx),
            StudyTab::Mistakes => self.load_mistakes(cx),
            StudyTab::History => self.load_history(cx),
        }
        cx.notify();
    }

    fn step_tab(&mut self, step: RovingStep, window: &mut Window, cx: &mut Context<Self>) {
        let disabled = [false; 5];
        if let Some(next_idx) = next_roving_index(&disabled, self.active_tab.index(), step) {
            self.select_tab(StudyTab::ALL[next_idx], window, cx);
        }
    }

    // ── Data Loaders ────────────────────────────────────────────────────────

    fn load_overview(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut overview = self.overview.as_mut(cx);
            overview.summary_loading = true;
            overview.mistakes_loading = true;
            overview.summary_error = None;
            overview.mistakes_error = None;
        }
        cx.notify();

        let player = self.selected_player.clone();
        let indep = self.independent_only;
        let configured = self.configured_player.clone();
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            let summary = facade.study_overview().await;
            let prefs = facade.get_learning_preferences().await;
            let cfg_player = if configured.is_empty() {
                facade
                    .get_settings()
                    .await
                    .ok()
                    .map(|s| s.player_name)
                    .unwrap_or_default()
            } else {
                configured
            };
            let query = neondojo::recurring_mistakes::MistakesQuery {
                player: (!player.is_empty()).then_some(player),
                database_id: None,
                game_plan: None,
                min_loss: Some(DEFAULT_MIN_LOSS),
                independent_only: Some(indep),
                resolve: (!cfg_player.is_empty()).then_some(cfg_player.clone()),
                theme: None,
                score_situation: None,
            };
            let mistakes = facade.list_recurring_mistakes(query).await;
            let recent_reports = facade
                .list_study_reports(ReportQuery {
                    limit: Some(3),
                    after: None,
                    group_by: None,
                })
                .await
                .ok()
                .map(|p| p.items)
                .unwrap_or_default();
            let recent_practice = facade
                .list_mistake_practice_history()
                .await
                .ok()
                .map(|h| h.items.into_iter().take(3).collect::<Vec<_>>())
                .unwrap_or_default();
            (
                summary,
                prefs,
                cfg_player,
                mistakes,
                recent_reports,
                recent_practice,
            )
        });

        self.overview_read = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                {
                    let mut overview = ws.overview.as_mut(cx);
                    overview.summary_loading = false;
                    overview.mistakes_loading = false;
                }
                let (summary, prefs, cfg_player, mistakes, recent_reports, recent_practice) =
                    match result {
                        Ok(data) => data,
                        Err(error) => {
                            let message = format_task_interruption(locale, &error);
                            let mut overview = ws.overview.as_mut(cx);
                            overview.summary_error = Some(message.clone());
                            overview.mistakes_error = Some(message);
                            drop(overview);
                            cx.notify();
                            return;
                        }
                    };
                if !cfg_player.is_empty() {
                    ws.configured_player = cfg_player.clone();
                }
                let mut synced_limit = None;
                match summary {
                    Ok(s) => {
                        let clamped = clamp_new_cards_per_day(s.new_cards_per_day);
                        synced_limit = Some(clamped);
                        ws.overview.as_mut(cx).new_cards_per_day = clamped;
                        ws.overview.as_mut(cx).summary = Some(s);
                    }
                    Err(err) => {
                        ws.overview.as_mut(cx).summary_error =
                            Some(format_domain_error(locale, &err));
                    }
                }
                if let Ok(p) = prefs {
                    let clamped = clamp_new_cards_per_day(p.new_cards_per_day);
                    synced_limit = Some(clamped);
                    ws.overview.as_mut(cx).new_cards_per_day = clamped;
                }
                if let Some(val) = synced_limit {
                    ws.overview.as_mut(cx).pending_input_sync = Some(val);
                }
                {
                    let mut ov = ws.overview.as_mut(cx);
                    ov.recent_reports = recent_reports;
                    ov.recent_practice_days = recent_practice;
                }
                match mistakes {
                    Ok(mut m) => {
                        let players = std::mem::take(&mut m.players);
                        let default_player = m.resolved_player.clone().unwrap_or_else(|| {
                            default_study_player(&ws.configured_player, &players)
                        });
                        ws.overview_player_picker.as_mut(cx).set_players(players);
                        if !ws.player_chosen_manually
                            && ws.selected_player.is_empty()
                            && !default_player.is_empty()
                        {
                            ws.selected_player = default_player;
                            ws.load_overview(cx);
                            if ws.active_tab == StudyTab::Mistakes {
                                ws.load_mistakes(cx);
                            }
                            return;
                        }
                        ws.overview.as_mut(cx).mistakes = Some(m);
                    }
                    Err(err) => {
                        ws.overview.as_mut(cx).mistakes_error =
                            Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        }));
    }

    fn save_new_cards_per_day(&mut self, value: i32, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = clamp_new_cards_per_day(value);
        self.overview.update(cx, |state, cx| {
            state.sync_new_cards_input(clamped, window, cx)
        });
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut overview = self.overview.as_mut(cx);
            overview.saving_preferences = true;
            overview.preferences_notice = None;
            overview.summary_error = None;
        }
        let locale = current_locale(cx);
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            let saved = facade
                .update_learning_preferences(LearningPreferences {
                    new_cards_per_day: clamped,
                })
                .await?;
            let summary = facade.study_overview().await.ok();
            Ok::<_, neondojo::domain_error::DomainError>((saved, summary))
        });

        cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                ws.overview.as_mut(cx).saving_preferences = false;
                match res {
                    Ok((prefs, summary)) => {
                        ws.overview.as_mut(cx).new_cards_per_day =
                            clamp_new_cards_per_day(prefs.new_cards_per_day);
                        if let Some(s) = summary {
                            ws.overview.as_mut(cx).summary = Some(s);
                        }
                        ws.overview.as_mut(cx).preferences_notice =
                            Some(I18n::t(locale, "play-mode", "thresholdSaved").to_string());
                    }
                    Err(err) => {
                        ws.overview.as_mut(cx).summary_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_selected_player(&mut self, player: String, cx: &mut Context<Self>) {
        if self.selected_player == player {
            return;
        }
        self.player_chosen_manually = true;
        self.selected_player = player.clone();
        update_local_ui_state(cx, |s| {
            s.study.selected_player = (!player.trim().is_empty()).then_some(player);
        });
        self.load_overview(cx);
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    fn set_independent_only(&mut self, checked: bool, cx: &mut Context<Self>) {
        self.independent_only = checked;
        update_local_ui_state(cx, |s| s.study.independent_only = checked);
        self.load_overview(cx);
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    fn load_databases(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let read = TokioBridge::read(cx, move || async move { facade.list_databases().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(dbs)) = read.await {
                let _ = this.update(cx, |ws, cx| {
                    ws.mistakes.as_mut(cx).databases = dbs.into();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_decks_and_cards(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.flashcards.as_mut(cx).decks_loading = true;
        self.load_cards_only(cx);
        let deck_id = self.flashcards.read(cx).selected_deck_uuid();
        if let Some(deck_id) = deck_id {
            self.load_deck_auto_sync(deck_id, cx);
        } else {
            self.auto_sync_task = None;
            self.flashcards.as_mut(cx).deck_auto_sync = None;
        }
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move {
            let decks = facade.list_decks().await;
            let topics = facade.list_card_topics().await;
            let tags = facade.suggest_card_tags().await;
            let transfer_hist = facade.transfer_practice_history().await;
            (decks, topics, tags, transfer_hist)
        });

        self.decks_load_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).decks_loading = false;
                let (decks, topics, tags, transfer_hist) = match result {
                    Ok(metadata) => metadata,
                    Err(err) => {
                        ws.flashcards.as_mut(cx).decks_error = Some(err.to_string());
                        cx.notify();
                        return;
                    }
                };
                // A failed list keeps what was loaded before and reports the first failure,
                // instead of showing an empty list as if nothing existed.
                let mut first_error = None;
                let mut keep = |err: DomainError| {
                    first_error.get_or_insert_with(|| format_domain_error(locale, &err));
                };
                {
                    let mut flashcards = ws.flashcards.as_mut(cx);
                    match decks {
                        Ok(list) => flashcards.decks = list,
                        Err(err) => keep(err),
                    }
                    match topics {
                        Ok(list) => flashcards.saved_topics = list,
                        Err(err) => keep(err),
                    }
                    match tags {
                        Ok(list) => flashcards.suggested_tags = list,
                        Err(err) => keep(err),
                    }
                }
                match transfer_hist {
                    Ok(list) => ws.practice_round.as_mut(cx).transfer_history = list,
                    Err(err) => keep(err),
                }
                ws.flashcards.as_mut(cx).decks_error = first_error;
                cx.notify();
            });
        }));
    }

    fn load_cards_only(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut flashcards = self.flashcards.as_mut(cx);
            flashcards.cards_loading = true;
            flashcards.cards_error = None;
        }
        self.cards_load_gen = self.cards_load_gen.wrapping_add(1);
        let seq = self.cards_load_gen;
        let locale = current_locale(cx);
        let cards = self.flashcards.read(cx);
        let query = cards.filters.to_query(
            &cards.selected_deck,
            cards.page,
            Some(cards.page_size as i64),
        );
        let deck_uuid = cards.selected_deck_uuid();

        let order = crate::ui::table::Layout::new("study-card-browser-table", cx).sort();
        let sort = order.and_then(|(column, descending)| {
            use neondojo::learning::CardTableSort;
            match column {
                1 => Some((CardTableSort::Question, descending)),
                2 => Some((CardTableSort::DueAt, descending)),
                3 => Some((CardTableSort::ReviewCount, descending)),
                4 => Some((CardTableSort::Tags, descending)),
                _ => None,
            }
        });
        let read = TokioBridge::read(cx, move || async move {
            facade.search_cards_sorted(deck_uuid, query, sort).await
        });
        self.cards_load_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.cards_load_gen != seq {
                    return;
                }
                ws.flashcards.as_mut(cx).cards_loading = false;
                match res {
                    Ok(page) => {
                        ws.flashcards
                            .as_mut(cx)
                            .selection
                            .refresh_from_page(&page.items);
                        ws.flashcards.as_mut(cx).card_page = Some(page);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).cards_error = Some(err);
                    }
                }
                ws.flashcards.update(cx, |state, cx| {
                    state.sync_preview_visuals(
                        ws.visible
                            && ws.active_tab == StudyTab::Flashcards
                            && !ws.fsrs.read(cx).active,
                        cx,
                    )
                });
                cx.notify();
            });
        }));
    }

    fn load_deck_auto_sync(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.auto_sync_gen = self.auto_sync_gen.wrapping_add(1);
        let seq = self.auto_sync_gen;
        let read = TokioBridge::read(cx, move || async move {
            facade.get_anki_auto_sync(deck_id).await.ok()
        });
        self.auto_sync_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(settings) = read.await {
                let _ = this.update(cx, |ws, cx| {
                    if ws.auto_sync_gen == seq
                        && ws.flashcards.read(cx).selected_deck_uuid() == Some(deck_id)
                    {
                        ws.flashcards.as_mut(cx).deck_auto_sync = settings;
                        cx.notify();
                    }
                });
            }
        }));
    }

    // ── Non-FSRS Practice Round & Transfer Practice ─────────────────────────

    fn start_practice_round(&mut self, limit: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.fsrs.update(cx, |state, cx| state.stop(cx));
        {
            let mut practice_round = self.practice_round.as_mut(cx);
            practice_round.round_size = limit;
            practice_round.loading = true;
        }
        let deck_sel = self.flashcards.read(cx).selected_deck.clone();
        let mut query = self.flashcards.read(cx).filters.to_query(
            &deck_sel,
            1,
            Some(if limit == 20 { 20 } else { 10 }),
        );
        query.page = None;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.start_practice_round(query).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(round) => {
                        let rid = round.id;
                        ws.resumable_round_id = Some(rid);
                        update_local_ui_state(cx, |s| {
                            s.study.practice_round_id = Some(rid.to_string())
                        });
                        ws.practice_round.update(cx, |state, cx| {
                            state.apply_round(round, Some(&facade_turns), window, cx)
                        });
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).loading = false;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resume_practice_round(
        &mut self,
        round_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.fsrs.update(cx, |state, cx| state.stop(cx));
        self.practice_round.as_mut(cx).loading = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();
        let read = TokioBridge::read(cx, move || async move {
            facade.get_practice_round(round_id).await
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = read.await;
            let _ = this.update_in(cx, |ws, window, cx| match res {
                Ok(Ok(round)) => {
                    ws.practice_round.update(cx, |state, cx| {
                        state.apply_round(round, Some(&facade_turns), window, cx)
                    });
                    ws.sync_anki_webview_visibility(cx);
                    cx.notify();
                }
                Ok(Err(err)) => ws.resume_failed(Ok(err), locale, cx),
                Err(err) => ws.resume_failed(Err(err), locale, cx),
            });
        })
        .detach();
    }

    /// Asks before a saved topic is deleted, because the deletion cannot be undone.
    fn confirm_delete_topic(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self
            .flashcards
            .read(cx)
            .saved_topics
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.name.clone())
        else {
            return;
        };
        let locale = current_locale(cx);
        let workspace = cx.entity();
        let busy = crate::ui::modal::ModalBusyLock::new_entity(false, cx);
        let details = I18n::format(
            locale,
            "card-practice",
            "deleteTopicDetails",
            &[("name", Param::from(name))],
        );
        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "card-practice", "deleteTopic"))
                .size(ModalSize::Compact)
                .busy_lock(busy),
            move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                crate::ui::modal::dialog_card(p)
                    .child(div().text_body().text_color(p.text).child(details.clone()))
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                use crate::ui::icons::ActionIconName;
                let palette = NeonTheme::current_palette(cx);
                let workspace = workspace.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("keep-topic")
                            .icon(ActionIconName::Cancel)
                            .label(I18n::t(locale, "card-practice", "keepTopic"))
                            .palette(palette)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("confirm-delete-topic")
                            .icon(ActionIconName::Delete)
                            .label(I18n::t(locale, "card-practice", "deleteTopic"))
                            .danger_solid()
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                workspace.update(cx, |ws, cx| ws.delete_topic(id, cx));
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    fn delete_topic(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        self.flashcards.as_mut(cx).transfer_error = None;
        let task = TokioBridge::write(
            cx,
            move || async move { facade.delete_card_topic(id).await },
        );
        cx.spawn(async move |this, cx| {
            let result = match task.await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                Err(err) => Err(err.to_string()),
            };
            let _ = this.update(cx, |ws, cx| ws.finish_delete_topic(id, result, cx));
        })
        .detach();
    }

    /// Removes the topic chip only after the backend deleted it; a failure keeps it and is shown.
    fn finish_delete_topic(
        &mut self,
        id: Uuid,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let mut flashcards = self.flashcards.as_mut(cx);
        match result {
            Ok(()) => flashcards.saved_topics.retain(|t| t.id != id),
            Err(message) => flashcards.transfer_error = Some(message),
        }
        drop(flashcards);
        cx.notify();
    }

    /// A failed resume keeps the saved round unless the backend says it no longer exists, so a
    /// temporary failure can be retried with **Resume**.
    fn resume_failed(
        &mut self,
        failure: Result<DomainError, tokio::task::JoinError>,
        locale: Locale,
        cx: &mut Context<Self>,
    ) {
        self.practice_round.as_mut(cx).loading = false;
        let message = match failure {
            Ok(err) => {
                if err.kind == ErrorKind::NotFound {
                    self.resumable_round_id = None;
                    update_local_ui_state(cx, |s| s.study.practice_round_id = None);
                }
                format_domain_error(locale, &err)
            }
            Err(err) => err.to_string(),
        };
        self.flashcards.as_mut(cx).transfer_error = Some(message);
        cx.notify();
    }

    fn handle_round_board_click(&mut self, point: i32, cx: &mut Context<Self>) {
        if self
            .practice_round
            .read(cx)
            .round
            .as_ref()
            .is_none_or(|r| r.result.is_some())
        {
            return;
        }
        if self
            .practice_round
            .as_mut(cx)
            .checker
            .as_mut()
            .is_some_and(|ctrl| ctrl.handle_point_click(point))
        {
            self.practice_round
                .update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }
    }

    fn submit_practice_round_item(
        &mut self,
        check_answer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let practice = self.practice_round.read(cx);
        let Some(round) = practice.round.as_ref() else {
            return;
        };
        let Some(card) = round.card.as_ref() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let answer = if check_answer {
            let Some(a) = self.practice_round.read(cx).build_pending_answer() else {
                return;
            };
            Some(a)
        } else {
            None
        };
        let payload = RoundAnswer {
            version: round.version,
            card_version: card.version,
            request_id: self.practice_round.read(cx).request_id,
            answer,
            confidence: self.practice_round.read(cx).confidence,
        };
        let rid = round.id;
        self.practice_round.as_mut(cx).busy = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.submit_practice_round_item(rid, payload).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(updated) => {
                        ws.practice_round.update(cx, |state, cx| {
                            state.apply_round(updated, Some(&facade_turns), window, cx)
                        });
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).busy = false;
                        ws.practice_round.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn advance_or_mark_round(
        &mut self,
        advance: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let practice = self.practice_round.read(cx);
        let Some(round) = practice.round.as_ref() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let lesson_raw = self.practice_round.read(cx).lesson_input.read(cx).value();
        let lesson = (!lesson_raw.trim().is_empty()).then(|| lesson_raw.trim().to_string());
        let body = RoundAdvance {
            version: round.version,
            marked: if advance { round.marked } else { !round.marked },
            diagnosis: self
                .practice_round
                .read(cx)
                .diagnosis
                .map(|d| d.as_str().to_string()),
            lesson,
        };
        let rid = round.id;
        self.practice_round.as_mut(cx).busy = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            if advance {
                facade.advance_practice_round(rid, body).await
            } else {
                facade.mark_practice_round(rid, body).await
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(updated) => {
                        ws.practice_round.update(cx, |state, cx| {
                            state.apply_round(updated, Some(&facade_turns), window, cx)
                        });
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).busy = false;
                        ws.practice_round.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn retry_practice_round(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let practice = self.practice_round.read(cx);
        let Some(round) = practice.round.as_ref() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let (rid, ver) = (round.id, round.version);
        self.practice_round.as_mut(cx).busy = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.retry_practice_round(rid, ver).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(updated) => {
                        ws.practice_round.update(cx, |state, cx| {
                            state.apply_round(updated, Some(&facade_turns), window, cx)
                        });
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).busy = false;
                        ws.practice_round.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_transfer_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_player.trim().is_empty() {
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let req = TransferRequest {
            player: self.selected_player.clone(),
            database_id: self.mistakes.read(cx).database_id,
            game_plan: self.practice_round.read(cx).transfer_game_plan,
            kind: self.practice_round.read(cx).transfer_kind,
            follow_up: self.practice_round.read(cx).transfer_follow_up,
        };
        self.fsrs.update(cx, |state, cx| state.stop(cx));
        self.practice_round.as_mut(cx).loading = true;
        let locale = current_locale(cx);
        let facade_turns = facade.clone();

        let task = TokioBridge::write(cx, move || async move {
            facade.start_transfer_practice(req).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update_in(cx, |ws, window, cx| {
                match res {
                    Ok(round) => {
                        ws.practice_round.update(cx, |state, cx| {
                            state.apply_round(round, Some(&facade_turns), window, cx)
                        });
                        ws.sync_anki_webview_visibility(cx);
                    }
                    Err(err) => {
                        ws.practice_round.as_mut(cx).loading = false;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── Native macOS .apkg File Pickers & AnkiConnect Actions ───────────────

    fn begin_deck_transfer(&mut self, cx: &mut Context<Self>) -> bool {
        if self.flashcards.read(cx).transfer_busy {
            return false;
        }
        {
            let mut flashcards = self.flashcards.as_mut(cx);
            flashcards.transfer_busy = true;
            flashcards.transfer_error = None;
        }
        cx.notify();
        true
    }

    fn finish_deck_transfer(&mut self, cx: &mut Context<Self>) {
        self.flashcards.as_mut(cx).transfer_busy = false;
        self.import_pending_documents(cx);
        cx.notify();
    }

    fn prompt_and_export_deck(
        &mut self,
        deck_id: Uuid,
        format: flashcards::DeckExport,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.replace("::", "-"))
            .unwrap_or_else(|| "neondojo-deck".into());
        let extension = match format {
            flashcards::DeckExport::AnkiCopy => "apkg",
            flashcards::DeckExport::Portable { .. } => "ndeck",
        };
        let suggested = format!("{deck_name}.{extension}");
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let locale = current_locale(cx);
        let cfg_locale = Some(locale_to_config_locale(locale));

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                let _ = this.update(cx, Self::finish_deck_transfer);
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).transfer_status =
                    Some(I18n::t(locale, "learning", "exporting").to_string());
                cx.notify();
            });

            let write_task = cx.update(|cx| {
                TokioBridge::write(cx, move || async move {
                    match format {
                        flashcards::DeckExport::AnkiCopy => {
                            facade
                                .export_anki_compatible_copy_to_path(deck_id, cfg_locale, &path)
                                .await
                        }
                        flashcards::DeckExport::Portable {
                            progress,
                            all_source_media: true,
                        } => {
                            facade
                                .export_deck_ndeck_with_source_media_to_path(
                                    deck_id, progress, &path,
                                )
                                .await
                        }
                        flashcards::DeckExport::Portable {
                            progress,
                            all_source_media: false,
                        } => {
                            facade
                                .export_deck_ndeck_to_path(deck_id, progress, &path)
                                .await
                        }
                    }
                })
            });
            let result = format_facade_task_result(locale, write_task.await);
            let _ = this.update(cx, |ws, cx| {
                {
                    let mut flashcards = ws.flashcards.as_mut(cx);
                    match result {
                        Ok(saved) => {
                            flashcards.transfer_status = Some(I18n::format(
                                locale,
                                "card-practice",
                                "deckExportSaved",
                                &[("path", Param::from(saved.to_string_lossy().as_ref()))],
                            ));
                        }
                        Err(err) => {
                            flashcards.transfer_status = None;
                            flashcards.transfer_error = Some(err);
                        }
                    }
                }
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    fn prompt_and_import_apkg(
        &mut self,
        deck_id: Option<Uuid>,
        with_progress: bool,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let prompt_label = if deck_id.is_some() {
            I18n::t(locale, "card-practice", "ankiImport")
        } else if with_progress {
            I18n::t(locale, "card-practice", "ankiImportWithProgress")
        } else {
            I18n::t(locale, "card-practice", "externalAnkiImport")
        };
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(prompt_label)),
        });

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                let _ = this.update(cx, Self::finish_deck_transfer);
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                ws.import_deck_files(paths, deck_id, with_progress, cx)
            });
        })
        .detach();
    }

    pub(crate) fn import_pending_documents(&mut self, cx: &mut Context<Self>) {
        if self.flashcards.read(cx).transfer_busy
            || Self::facade(cx).is_none()
            || !cx
                .try_global::<crate::deck_documents::DeckDocuments>()
                .is_some_and(|documents| !documents.paths.is_empty())
        {
            return;
        }
        self.begin_deck_transfer(cx);
        let paths = cx.update_global::<crate::deck_documents::DeckDocuments, _>(|d, _| {
            std::mem::take(&mut d.paths)
        });
        self.import_deck_files(paths, None, false, cx);
    }

    fn import_deck_files(
        &mut self,
        paths: Vec<PathBuf>,
        deck_id: Option<Uuid>,
        with_progress: bool,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            self.finish_deck_transfer(cx);
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            self.finish_deck_transfer(cx);
            return;
        };
        let policy = self.flashcards.read(cx).reimport_policy;
        let locale = current_locale(cx);
        cx.spawn(async move |this, cx| {
            let total = paths.len();
            let mut succeeded = 0usize;
            let mut errors = Vec::new();
            let mut reports = Vec::new();

            for (idx, path) in paths.into_iter().enumerate() {
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("package.apkg")
                    .to_string();
                let _ = this.update(cx, |ws, cx| {
                    ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                        locale,
                        "card-practice",
                        "ankiImporting",
                        &[
                            ("current", Param::from((idx + 1) as i64)),
                            ("total", Param::from(total as i64)),
                            ("file", Param::from(file_name.as_str())),
                        ],
                    ));
                    cx.notify();
                });

                let f = facade.clone();
                let p = path.clone();
                let step = cx.update(|cx| {
                    TokioBridge::write(cx, move || async move {
                        if let Some(did) = deck_id {
                            f.import_deck_apkg_from_path(did, &p).await.map(|_| None)
                        } else if p
                            .extension()
                            .and_then(|s| s.to_str())
                            .is_some_and(|s| s.eq_ignore_ascii_case("ndeck"))
                        {
                            f.import_ndeck_from_path(&p, with_progress)
                                .await
                                .map(|_| None)
                        } else {
                            f.import_anki_package_with_policy(&p, with_progress, policy)
                                .await
                                .map(|r| Some(r.counts))
                        }
                    })
                });
                match step.await {
                    Ok(Ok(counts)) => {
                        succeeded += 1;
                        if let Some(c) = counts {
                            reports.push(I18n::format(
                                locale,
                                "card-practice",
                                "ankiImportCounts",
                                &[
                                    ("file", Param::from(file_name.as_str())),
                                    ("notes", Param::from(c.notes as i64)),
                                    ("fields", Param::from(c.fields as i64)),
                                    ("field_values", Param::from(c.field_values as i64)),
                                    ("note_types", Param::from(c.note_types as i64)),
                                    ("templates", Param::from(c.templates as i64)),
                                    ("cards", Param::from(c.cards as i64)),
                                    ("decks", Param::from(c.decks as i64)),
                                    ("tags", Param::from(c.tags as i64)),
                                    ("media", Param::from(c.media as i64)),
                                ],
                            ));
                        }
                    }
                    Ok(Err(err)) => {
                        errors.push(I18n::format(
                            locale,
                            "card-practice",
                            "ankiImportFailed",
                            &[
                                ("file", Param::from(file_name.as_str())),
                                (
                                    "error",
                                    Param::from(format_domain_error(locale, &err).as_str()),
                                ),
                            ],
                        ));
                    }
                    Err(err) => errors.push(format!("{file_name}: {err}")),
                }
            }

            let _ = this.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                    locale,
                    "card-practice",
                    "ankiPackagesImported",
                    &[
                        ("count", Param::from(succeeded as i64)),
                        ("total", Param::from(total as i64)),
                    ],
                ));
                if !reports.is_empty()
                    && let Some(status) = &mut ws.flashcards.as_mut(cx).transfer_status
                {
                    status.push('\n');
                    status.push_str(&reports.join("\n"));
                }
                ws.flashcards.as_mut(cx).transfer_error =
                    (!errors.is_empty()).then(|| errors.join("\n"));
                ws.load_decks_and_cards(cx);
                ws.load_overview(cx);
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    fn send_deck_to_anki(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let cfg_locale = Some(locale_to_config_locale(locale));
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.flashcards.as_mut(cx).transfer_status =
            Some(I18n::t(locale, "card-practice", "sendingAnki").to_string());
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade.send_deck_to_anki(deck_id, cfg_locale).await
        });
        cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(()) => {
                        ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                            locale,
                            "card-practice",
                            "ankiSent",
                            &[("deck", Param::from(deck_name.as_str()))],
                        ));
                        ws.load_deck_auto_sync(deck_id, cx);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).transfer_status = None;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    fn sync_deck_with_anki(&mut self, deck_id: Uuid, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        if !self.begin_deck_transfer(cx) {
            return;
        }
        let deck_name = self
            .flashcards
            .read(cx)
            .decks
            .iter()
            .find(|d| d.id == deck_id)
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.flashcards.as_mut(cx).transfer_status =
            Some(I18n::t(locale, "card-practice", "syncingAnkiReviews").to_string());
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade.sync_deck_with_anki(deck_id).await
        });
        cx.spawn(async move |this, cx| {
            let result = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                match result {
                    Ok(sync) => {
                        ws.flashcards.as_mut(cx).transfer_status = Some(I18n::format(
                            locale,
                            "card-practice",
                            "ankiReviewsSynced",
                            &[
                                ("deck", Param::from(deck_name.as_str())),
                                ("profile", Param::from(sync.profile.as_str())),
                                ("received", Param::from(sync.received_reviews as i64)),
                                ("sent", Param::from(sync.sent_reviews as i64)),
                                ("matched", Param::from(sync.matched_cards as i64)),
                                ("unmatched", Param::from(sync.unmatched_cards as i64)),
                            ],
                        ));
                        ws.load_decks_and_cards(cx);
                        ws.load_overview(cx);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).transfer_status = None;
                        ws.flashcards.as_mut(cx).transfer_error = Some(err);
                    }
                }
                ws.finish_deck_transfer(cx);
            });
        })
        .detach();
    }

    fn toggle_deck_auto_sync(&mut self, deck_id: Uuid, enabled: bool, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.auto_sync_gen = self.auto_sync_gen.wrapping_add(1);
        let seq = self.auto_sync_gen;
        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move {
            facade.update_anki_auto_sync(deck_id, enabled).await
        });
        self.auto_sync_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.auto_sync_gen != seq
                    || ws.flashcards.read(cx).selected_deck_uuid() != Some(deck_id)
                {
                    return;
                }
                match res {
                    Ok(settings) => ws.flashcards.as_mut(cx).deck_auto_sync = Some(settings),
                    Err(err) => ws.flashcards.as_mut(cx).transfer_error = Some(err),
                }
                cx.notify();
            });
        }));
    }

    // ── Modals: AnkiSyncOverview, DeckManagement, Duplicates, Batch Actions, Special Practice

    fn open_anki_sync_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modal_state = cx.new(|_| AnkiSyncOverviewModalState {
            decks: Vec::new(),
            loading: true,
            busy: false,
            error: None,
            status_notice: None,
            only_open_errors: false,
            history_generation: 0,
            expanded_history_deck: None,
            history_rows: Vec::new(),
            history_loading: false,
            history_error: None,
            history_open_only: false,
            retry_progress: None,
        });
        self.anki_sync_modal = Some(modal_state.clone());
        self.refresh_anki_sync_modal(cx);

        let ws_entity = cx.entity();
        let cb = AnkiSyncOverviewCallbacks {
            on_sync_now: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |deck_id, _, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    ms.update(cx, |s, cx| {
                        s.busy = true;
                        s.error = None;
                        cx.notify();
                    });
                    let locale = current_locale(cx);
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .anki_auto_sync_action(
                                deck_id,
                                SyncActionRequest {
                                    action: SyncAction::SyncNow,
                                    retry_of: None,
                                    include_result: false,
                                },
                            )
                            .await
                    });
                    let ms2 = ms.clone();
                    let ws2 = ws.clone();
                    cx.spawn(async move |cx| {
                        let res = task.await;
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.busy = false;
                                if let Ok(Err(err)) = res {
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                cx.notify();
                            });
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_pause_resume: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |deck_id, pause, _, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let action = if pause {
                        SyncAction::Pause
                    } else {
                        SyncAction::Resume
                    };
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .anki_auto_sync_action(
                                deck_id,
                                SyncActionRequest {
                                    action,
                                    retry_of: None,
                                    include_result: false,
                                },
                            )
                            .await
                    });
                    let ws2 = ws.clone();
                    let ms2 = ms.clone();
                    let locale = current_locale(cx);
                    cx.spawn(async move |cx| {
                        let res = task.await;
                        cx.update(|cx| {
                            if let Ok(Err(err)) = res {
                                ms2.update(cx, |s, cx| {
                                    s.error = Some(format_domain_error(locale, &err));
                                    cx.notify();
                                });
                            }
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_toggle_history: Rc::new({
                let ms = modal_state.clone();
                move |deck_id, _, cx| {
                    let Some(generation) = ms.update(cx, |s, cx| {
                        let generation = s.toggle_history(deck_id);
                        cx.notify();
                        generation
                    }) else {
                        return;
                    };
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let locale = current_locale(cx);
                    let read = TokioBridge::read(cx, move || async move {
                        facade.anki_sync_history(deck_id).await
                    });
                    let ms2 = ms.clone();
                    cx.spawn(async move |cx| {
                        let result = match read.await {
                            Ok(Ok(rows)) => Ok(rows),
                            Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                            Err(err) => Err(err.to_string()),
                        };
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.finish_history_load(generation, result);
                                cx.notify();
                            });
                        });
                    })
                    .detach();
                }
            }),
            on_retry_entry: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |deck_id, entry_id, _, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let locale = current_locale(cx);
                    ms.update(cx, |s, cx| {
                        s.busy = true;
                        cx.notify();
                    });
                    let task = TokioBridge::write(cx, move || async move {
                        facade
                            .retry_anki_sync_error(deck_id, Some(entry_id), false)
                            .await
                    });
                    let ms2 = ms.clone();
                    let ws2 = ws.clone();
                    cx.spawn(async move |cx| {
                        let res = task.await;
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.busy = false;
                                match res {
                                    Ok(Ok(_)) => {
                                        s.status_notice = Some(
                                            I18n::t(
                                                locale,
                                                "card-practice",
                                                "ankiHistoryRetryCompleted",
                                            )
                                            .to_string(),
                                        );
                                    }
                                    Ok(Err(err)) => {
                                        s.error = Some(format_domain_error(locale, &err));
                                    }
                                    Err(_) => {}
                                }
                                cx.notify();
                            });
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_retry_all_open: Rc::new({
                let ws = ws_entity.clone();
                let ms = modal_state.clone();
                move |_, cx| {
                    let Some(facade) = Self::facade(cx) else {
                        return;
                    };
                    let targets: Vec<Uuid> = ms
                        .read(cx)
                        .decks
                        .iter()
                        .filter(|d| d.open_errors > 0)
                        .map(|d| d.deck_id)
                        .collect();
                    if targets.is_empty() {
                        return;
                    }
                    let total = targets.len();
                    let locale = current_locale(cx);
                    ms.update(cx, |s, cx| {
                        s.busy = true;
                        s.error = None;
                        s.retry_progress = Some((0, total));
                        cx.notify();
                    });
                    let ms2 = ms.clone();
                    let ws2 = ws.clone();
                    cx.spawn(async move |cx| {
                        let mut succeeded = 0i64;
                        let mut failed = 0i64;
                        for (idx, did) in targets.into_iter().enumerate() {
                            let f = facade.clone();
                            let step = cx.update(|cx| {
                                TokioBridge::write(cx, move || async move {
                                    f.retry_anki_sync_error(did, None, true).await
                                })
                            });
                            match step.await {
                                Ok(Ok(Some(res))) if res.open_errors == 0 => succeeded += 1,
                                Ok(Ok(None)) => succeeded += 1,
                                _ => failed += 1,
                            }
                            cx.update(|cx| {
                                ms2.update(cx, |s, cx| {
                                    s.retry_progress = Some((idx + 1, total));
                                    cx.notify();
                                });
                            });
                        }
                        cx.update(|cx| {
                            ms2.update(cx, |s, cx| {
                                s.busy = false;
                                s.retry_progress = None;
                                s.status_notice = Some(I18n::format(
                                    locale,
                                    "card-practice",
                                    "ankiOverviewRetryAllResult",
                                    &[
                                        ("succeeded", Param::from(succeeded)),
                                        ("failed", Param::from(failed)),
                                    ],
                                ));
                                cx.notify();
                            });
                            ws2.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                        });
                    })
                    .detach();
                }
            }),
            on_refresh: Rc::new({
                let ws = ws_entity.clone();
                move |_, cx| {
                    ws.update(cx, |w, cx| w.refresh_anki_sync_modal(cx));
                }
            }),
        };

        open_anki_sync_overview_modal(modal_state, cb, window, cx);
    }

    fn refresh_anki_sync_modal(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.anki_sync_modal.clone() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            modal.update(cx, |s, cx| {
                s.loading = false;
                cx.notify();
            });
            return;
        };
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move { facade.anki_sync_overview().await });
        cx.spawn(async move |_, cx| {
            let res = format_facade_task_result(locale, read.await);
            cx.update(|cx| {
                modal.update(cx, |s, cx| {
                    s.loading = false;
                    match res {
                        Ok(decks) => s.decks = decks,
                        Err(err) => s.error = Some(err),
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn open_deck_management(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_id = self
            .flashcards
            .read(cx)
            .selected_deck_uuid()
            .or_else(|| self.flashcards.read(cx).decks.first().map(|d| d.id));
        let initial_name = selected_id
            .and_then(|id| {
                self.flashcards
                    .read(cx)
                    .decks
                    .iter()
                    .find(|d| d.id == id)
                    .map(|d| d.name.clone())
            })
            .unwrap_or_default();
        let rename_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_name));
        let state = cx.new(|cx| DeckManageModalState {
            decks: self.flashcards.read(cx).decks.clone(),
            selected_id,
            rename_input,
            confirm_delete: false,
            busy: false,
            notice: None,
            error: None,
        });

        let ws_entity = cx.entity();
        let on_rename = Rc::new({
            let ws = ws_entity.clone();
            move |st: Entity<DeckManageModalState>,
                  id: Uuid,
                  name: String,
                  ver: i64,
                  _window: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade.update_deck(id, name, ver).await
                });
                let ws2 = ws.clone();
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(updated)) => {
                                    if let Some(slot) =
                                        s.decks.iter_mut().find(|d| d.id == updated.id)
                                    {
                                        *slot = updated;
                                    }
                                    s.notice = Some(
                                        I18n::t(locale, "play-mode", "thresholdSaved").to_string(),
                                    );
                                }
                                Ok(Err(err)) if err.kind == ErrorKind::Conflict => {
                                    s.error = Some(
                                        I18n::t(locale, "deck-management", "changed").to_string(),
                                    );
                                }
                                Ok(Err(err)) => {
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                        ws2.update(cx, |w, cx| w.load_decks_and_cards(cx));
                    });
                })
                .detach();
            }
        });

        let on_delete = Rc::new({
            let ws = ws_entity.clone();
            move |st: Entity<DeckManageModalState>,
                  id: Uuid,
                  ver: i64,
                  _window: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task =
                    TokioBridge::write(
                        cx,
                        move || async move { facade.delete_deck(id, ver).await },
                    );
                let ws2 = ws.clone();
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        let deleted = matches!(res, Ok(Ok(())));
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(())) => {
                                    s.decks.retain(|d| d.id != id);
                                    s.selected_id = s.decks.first().map(|d| d.id);
                                    s.confirm_delete = false;
                                }
                                Ok(Err(err)) if err.kind == ErrorKind::Conflict => {
                                    s.error = Some(
                                        I18n::t(locale, "deck-management", "changed").to_string(),
                                    );
                                }
                                Ok(Err(err)) => {
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                        ws2.update(cx, |w, cx| {
                            if deleted && w.flashcards.read(cx).selected_deck_uuid() == Some(id) {
                                w.flashcards.as_mut(cx).selected_deck = ALL_CARDS_DECK.to_string();
                                update_local_ui_state(cx, |u| {
                                    u.study.deck_id = ALL_CARDS_DECK.to_string()
                                });
                            }
                            if deleted {
                                w.load_overview(cx);
                            }
                            w.load_decks_and_cards(cx);
                        });
                    });
                })
                .detach();
            }
        });

        let on_refresh = Rc::new(
            move |st: Entity<DeckManageModalState>, _: &mut Window, cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                let read = TokioBridge::read(cx, move || async move { facade.list_decks().await });
                cx.spawn(async move |cx| {
                    let res = read.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            match res {
                                Ok(Ok(decks)) => {
                                    s.decks = decks;
                                    s.error = None;
                                    s.notice = Some(
                                        I18n::t(locale, "deck-management", "refreshed").to_string(),
                                    );
                                }
                                Ok(Err(err)) => {
                                    s.notice = None;
                                    s.error = Some(format_domain_error(locale, &err));
                                }
                                Err(err) => {
                                    s.notice = None;
                                    s.error = Some(err.to_string());
                                }
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        open_deck_management_dialog(state, on_rename, on_delete, on_refresh, window, cx);
    }

    fn open_duplicates_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.new(|_| DuplicateCardsModalState {
            page: 1,
            data: None,
            loading: true,
            busy: false,
            error: None,
            keep_choice: Default::default(),
            load_gen: 0,
            load_task: None,
        });

        let load_page = Rc::new(
            move |st: Entity<DuplicateCardsModalState>,
                  page: usize,
                  _: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    st.update(cx, |s, cx| {
                        s.loading = false;
                        cx.notify();
                    });
                    return;
                };
                let locale = current_locale(cx);
                let read = TokioBridge::read(cx, move || async move {
                    facade
                        .list_duplicate_cards(DuplicateQuery {
                            after: None,
                            page: Some(page as i64),
                        })
                        .await
                });
                st.update(cx, |s, cx| {
                    s.page = page;
                    s.loading = true;
                    s.error = None;
                    s.load_gen = s.load_gen.wrapping_add(1);
                    let seq = s.load_gen;
                    s.load_task = Some(cx.spawn(async move |this, cx| {
                        let res = read.await;
                        let _ = this.update(cx, |s, cx| {
                            if s.load_gen != seq {
                                return;
                            }
                            s.loading = false;
                            match res {
                                Ok(Ok(data)) => s.data = Some(data),
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    }));
                    cx.notify();
                });
            },
        );

        load_page(state.clone(), 1, window, cx);

        let ws_entity = cx.entity();
        let load_after_merge = load_page.clone();
        let on_merge = Rc::new(
            move |st: Entity<DuplicateCardsModalState>,
                  keep_id: Uuid,
                  keep_version: i64,
                  delete_id: Uuid,
                  delete_version: i64,
                  window: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade
                        .merge_duplicate_cards(ResolveDuplicate {
                            keep_id,
                            keep_version,
                            delete_id,
                            delete_version,
                        })
                        .await
                });
                let ws2 = ws_entity.clone();
                let load2 = load_after_merge.clone();
                let page = st.read(cx).page;
                ws2.update(cx, |_, cx| {
                    cx.spawn_in(window, async move |this, cx| {
                        let res = task.await;
                        let _ = this.update_in(cx, |w, window, cx| {
                            st.update(cx, |s, cx| {
                                s.busy = false;
                                if let Ok(Err(err)) = &res {
                                    s.error = Some(format_domain_error(locale, err));
                                }
                                cx.notify();
                            });
                            if matches!(res, Ok(Ok(()))) {
                                load2(st.clone(), page, window, cx);
                                w.load_decks_and_cards(cx);
                                w.load_overview(cx);
                            }
                        });
                    })
                    .detach();
                });
            },
        );

        open_duplicate_cards_dialog(state, on_merge, load_page, window, cx);
    }

    fn open_batch_card_dialog(
        &mut self,
        action: BatchCardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.flashcards.read(cx).selection.len();
        if count == 0 {
            return;
        }
        let locale = current_locale(cx);
        let title = match action {
            BatchCardAction::AddToDeck => I18n::t(locale, "deck-library", "addCards"),
            BatchCardAction::MoveToDeck => I18n::t(locale, "library", "move"),
            BatchCardAction::RemoveFromDeck => I18n::t(locale, "deck-library", "removeCards"),
            BatchCardAction::DeletePermanently => I18n::t(locale, "deck-library", "deleteCards"),
        };
        let modal_size = match action {
            BatchCardAction::RemoveFromDeck | BatchCardAction::DeletePermanently => {
                ModalSize::Compact
            }
            BatchCardAction::AddToDeck | BatchCardAction::MoveToDeck => ModalSize::Standard,
        };
        let source_deck = self.flashcards.read(cx).selected_deck_record().cloned();
        let target_picker = matches!(
            action,
            BatchCardAction::AddToDeck | BatchCardAction::MoveToDeck
        )
        .then(|| {
            let decks = self
                .flashcards
                .read(cx)
                .decks
                .iter()
                .filter(|deck| {
                    action != BatchCardAction::MoveToDeck
                        || Some(deck.id) != source_deck.as_ref().map(|source| source.id)
                })
                .cloned()
                .collect();
            cx.new(|_| BatchDeckPicker::new(decks))
        });
        let picker_body = target_picker.clone();
        let ws_entity = cx.entity();
        let source_name = source_deck
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_default();

        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(title)
                .subtitle(I18n::t(locale, "deck-library", "actions"))
                .size(modal_size),
            move |_, cx| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let help = match action {
                    BatchCardAction::AddToDeck => I18n::format(
                        locale,
                        "deck-library",
                        "addCardsHelp",
                        &[("count", Param::from(count as i64))],
                    ),
                    BatchCardAction::MoveToDeck => I18n::format(
                        locale,
                        "deck-library",
                        "moveHelp",
                        &[
                            ("count", Param::from(count as i64)),
                            ("name", Param::from(source_name.as_str())),
                        ],
                    ),
                    BatchCardAction::RemoveFromDeck => I18n::format(
                        locale,
                        "deck-library",
                        "removeCardsHelp",
                        &[
                            ("count", Param::from(count as i64)),
                            ("name", Param::from(source_name.as_str())),
                        ],
                    ),
                    BatchCardAction::DeletePermanently => I18n::format(
                        locale,
                        "deck-library",
                        "deleteCardsHelp",
                        &[("count", Param::from(count as i64))],
                    ),
                };

                let help_block = if action == BatchCardAction::DeletePermanently {
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.danger_border)
                        .bg(p.danger_bg)
                        .text_body()
                        .text_color(p.danger_text)
                        .child(help)
                } else {
                    crate::ui::modal::dialog_card(p)
                        .child(div().text_body().text_color(p.text).child(help))
                };

                div()
                    .id("batch-card-action-modal")
                    .test_support()
                    .v_flex()
                    .gap(px(12.0))
                    .child(help_block)
                    .children(picker_body.clone())
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let ws_run = ws_entity.clone();
                let picker = target_picker.clone();
                let src = source_deck.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("batch-cancel")
                            .label(I18n::t(locale, "deck-management", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("batch-confirm")
                            .disabled(
                                picker
                                    .as_ref()
                                    .is_some_and(|view| view.read(cx).selected_deck().is_none()),
                            )
                            .label(title)
                            .variant(if action == BatchCardAction::DeletePermanently {
                                crate::ui::action_button::ActionButtonVariant::DangerSolid
                            } else {
                                crate::ui::action_button::ActionButtonVariant::Primary
                            })
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let target_deck = picker
                                    .as_ref()
                                    .and_then(|view| view.read(cx).selected_deck().cloned());
                                window.close_dialog(cx);
                                ws_run.update(cx, |ws, cx| {
                                    ws.execute_batch_card_action(
                                        action,
                                        src.clone(),
                                        target_deck,
                                        cx,
                                    );
                                });
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    fn execute_batch_card_action(
        &mut self,
        action: BatchCardAction,
        source: Option<neondojo::learning::Deck>,
        target: Option<neondojo::learning::Deck>,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let ids = self.flashcards.read(cx).selection.ids();
        let metas = self.flashcards.read(cx).selection.metas();
        if ids.is_empty() {
            return;
        }
        let locale = current_locale(cx);

        let task = TokioBridge::write(cx, move || async move {
            match action {
                BatchCardAction::AddToDeck => {
                    let Some(tgt) = target else {
                        return Ok(String::new());
                    };
                    let res = facade
                        .add_deck_cards(
                            tgt.id,
                            AddDeckCards {
                                expected_version: tgt.version,
                                card_ids: ids,
                            },
                        )
                        .await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "addedCards",
                        &[
                            ("name", Param::from(tgt.name.as_str())),
                            ("count", Param::from(res.added as i64)),
                            ("existing", Param::from(res.already_in_target as i64)),
                        ],
                    ))
                }
                BatchCardAction::MoveToDeck => {
                    let (Some(src), Some(tgt)) = (source, target) else {
                        return Ok(String::new());
                    };
                    let res = facade
                        .move_cards(
                            src.id,
                            MoveCards {
                                source_version: src.version,
                                target_id: tgt.id,
                                target_version: tgt.version,
                                card_ids: ids,
                            },
                        )
                        .await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "moved",
                        &[
                            ("count", Param::from(res.moved as i64)),
                            ("name", Param::from(tgt.name.as_str())),
                        ],
                    ))
                }
                BatchCardAction::RemoveFromDeck => {
                    let Some(src) = source else {
                        return Ok(String::new());
                    };
                    let n = ids.len() as i64;
                    facade
                        .remove_deck_cards(
                            src.id,
                            RemoveCards {
                                expected_version: src.version,
                                card_ids: ids,
                            },
                        )
                        .await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "removedCards",
                        &[
                            ("name", Param::from(src.name.as_str())),
                            ("count", Param::from(n)),
                        ],
                    ))
                }
                BatchCardAction::DeletePermanently => {
                    let n = metas.len() as i64;
                    let cards = metas
                        .into_iter()
                        .map(|m| DeleteCard {
                            id: m.id,
                            version: m.version,
                            deck_ids: m.deck_ids,
                        })
                        .collect();
                    facade.delete_cards(DeleteCards { cards }).await?;
                    Ok(I18n::format(
                        locale,
                        "deck-library",
                        "deletedCards",
                        &[("count", Param::from(n))],
                    ))
                }
            }
        });

        cx.spawn(async move |this, cx| {
            let Ok(res) = task.await else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                match res {
                    Ok(msg) => {
                        ws.flashcards.as_mut(cx).selection.clear();
                        if !msg.is_empty() {
                            ws.flashcards.as_mut(cx).transfer_status = Some(msg);
                        }
                        ws.flashcards.as_mut(cx).transfer_error = None;
                        ws.load_decks_and_cards(cx);
                        ws.load_overview(cx);
                    }
                    Err(err) => {
                        ws.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_pips_modal(&mut self, card: CardQuestion, window: &mut Window, cx: &mut Context<Self>) {
        let board_view = cx.new(|cx| themed_board("study-pips-board", cx));
        let on_submit = Rc::new(
            move |card_id: Uuid,
                  counts: [i32; 2],
                  st: Entity<PipPracticeModalState>,
                  _: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade.check_card_pips(PipAnswer { card_id, counts }).await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(pip_res)) => s.result = Some(pip_res),
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );
        open_pip_practice_modal(card, board_view, on_submit, window, cx);
    }

    fn open_score_variants(&mut self, card_id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let board_view = cx.new(|cx| themed_board("study-score-variants-board", cx));
        let state = cx.new(|_| ScoreVariantsModalState {
            card_id,
            practice: None,
            index: 0,
            evaluation: None,
            loading: true,
            busy: false,
            error: None,
            board_view,
        });

        if let Some(facade) = Self::facade(cx) {
            let st_load = state.clone();
            let locale = current_locale(cx);
            let task = TokioBridge::write(cx, move || async move {
                facade.start_score_variants(card_id).await
            });
            cx.spawn(async move |_, cx| {
                let res = task.await;
                cx.update(|cx| {
                    st_load.update(cx, |s, cx| {
                        s.loading = false;
                        match res {
                            Ok(Ok(pr)) => {
                                s.practice = Some(pr);
                                s.sync_board(cx);
                            }
                            Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                            Err(_) => {}
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        } else {
            state.update(cx, |s, _| s.loading = false);
        }

        let on_answer = Rc::new(
            move |st: Entity<ScoreVariantsModalState>,
                  answer: PracticeAnswer,
                  _: &mut Window,
                  cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let (card_id, practice_id, index) = {
                    let s = st.read(cx);
                    let Some(pr) = &s.practice else {
                        return;
                    };
                    (s.card_id, pr.id, s.index)
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade
                        .score_practice_variants(
                            card_id,
                            ScoreAnswer {
                                index,
                                practice_id,
                                answer,
                            },
                        )
                        .await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(eval)) => s.evaluation = Some(eval),
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        open_score_variants_modal(state, on_answer, window, cx);
    }

    fn open_timed_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cards = self
            .flashcards
            .read(cx)
            .card_page
            .as_ref()
            .map(|p| {
                p.items
                    .iter()
                    .map(|i| neondojo::learning::CardBrowseItem {
                        card: i.card.clone(),
                        browse: neondojo::learning::CardBrowseContext {
                            decks: Vec::new(),
                            tags: i.browse.tags.clone(),
                            card_tags: i.browse.card_tags.clone(),
                            tags_version: i.browse.tags_version,
                            comment_excerpt: i.browse.comment_excerpt.clone(),
                        },
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let board_view = cx.new(|cx| themed_board("study-timed-preview-board", cx));
        let anki_face_view = cx.new(|cx| crate::anki_webview::AnkiCardFaceView::new(None, cx));
        let state = cx.new(|_| TimedPreviewModalState {
            cards,
            index: 0,
            showing_answer: false,
            running: false,
            viewed_count: 1,
            question_seconds: 8,
            answer_seconds: 4,
            current_answer: None,
            board_view,
            anki_face_view,
            timer_task: None,
            preview_task: None,
            preview_gen: 0,
        });
        state.update(cx, |s, cx| s.sync_visuals(cx));

        let step_next = Rc::new(
            move |st: Entity<TimedPreviewModalState>, _: &mut Window, cx: &mut App| {
                let facade = Self::facade(cx);
                st.update(cx, |s, cx| {
                    if s.cards.is_empty() {
                        return;
                    }
                    if !s.showing_answer {
                        s.showing_answer = true;
                        s.sync_visuals(cx);
                        if let (Some(card_id), Some(facade)) =
                            (s.cards.get(s.index).map(|c| c.card.id), facade)
                        {
                            s.preview_gen = s.preview_gen.wrapping_add(1);
                            let seq = s.preview_gen;
                            let read = TokioBridge::read(cx, move || async move {
                                facade.preview_card(card_id).await
                            });
                            s.preview_task = Some(cx.spawn(async move |this, cx| {
                                if let Ok(Ok(ans)) = read.await {
                                    let _ = this.update(cx, |s, cx| {
                                        if s.preview_gen != seq
                                            || !s.showing_answer
                                            || s.cards.get(s.index).map(|c| c.card.id)
                                                != Some(card_id)
                                        {
                                            return;
                                        }
                                        s.current_answer = Some(ans);
                                        s.sync_visuals(cx);
                                        cx.notify();
                                    });
                                }
                            }));
                        }
                        cx.notify();
                    } else {
                        s.index = (s.index + 1) % s.cards.len();
                        s.showing_answer = false;
                        s.current_answer = None;
                        s.preview_gen = s.preview_gen.wrapping_add(1);
                        s.preview_task = None;
                        s.viewed_count += 1;
                        s.sync_visuals(cx);
                        cx.notify();
                    }
                });
            },
        );

        let step_for_timer = step_next.clone();
        let on_toggle = Rc::new(
            move |st: Entity<TimedPreviewModalState>, window: &mut Window, cx: &mut App| {
                let st_loop = st.clone();
                let step_cb = step_for_timer.clone();
                st.update(cx, |s, cx| {
                    s.running = !s.running;
                    if s.running {
                        s.timer_task = Some(cx.spawn_in(window, async move |this, cx| {
                            loop {
                                let (running, delay_secs) = this
                                    .read_with(cx, |s, _| {
                                        (
                                            s.running,
                                            if s.showing_answer {
                                                s.answer_seconds
                                            } else {
                                                s.question_seconds
                                            },
                                        )
                                    })
                                    .unwrap_or((false, 4));
                                if !running {
                                    break;
                                }
                                cx.background_executor()
                                    .timer(Duration::from_secs(delay_secs.max(1)))
                                    .await;
                                let still_running = cx
                                    .update(|window, cx| {
                                        if !st_loop.read(cx).running {
                                            return false;
                                        }
                                        step_cb(st_loop.clone(), window, cx);
                                        true
                                    })
                                    .unwrap_or(false);
                                if !still_running {
                                    break;
                                }
                            }
                        }));
                    } else {
                        s.timer_task = None;
                    }
                    cx.notify();
                });
            },
        );

        open_timed_preview_modal(state, on_toggle, step_next, window, cx);
    }

    // ── Reports & AI Assessment Loaders ─────────────────────────────────────

    fn load_reports(&mut self, load_more: bool, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let after = if load_more {
            let Some(cursor) = self.reports.read(cx).next_cursor.clone() else {
                return;
            };
            self.reports.as_mut(cx).loading_more = true;
            Some(cursor)
        } else {
            self.reports.as_mut(cx).loading = true;
            None
        };
        self.reports.as_mut(cx).error = None;
        self.reports_load_gen = self.reports_load_gen.wrapping_add(1);
        let seq = self.reports_load_gen;
        let locale = current_locale(cx);
        cx.notify();

        let read = TokioBridge::read(cx, move || async move {
            facade
                .list_study_reports(ReportQuery {
                    limit: Some(25),
                    after,
                    group_by: Some("session".into()),
                })
                .await
        });

        self.reports_load_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.reports_load_gen != seq {
                    return;
                }
                {
                    let mut reports = ws.reports.as_mut(cx);
                    reports.loading = false;
                    reports.loading_more = false;
                }
                match res {
                    Ok(page) => {
                        if load_more {
                            ws.reports.as_mut(cx).reports.extend(page.items);
                        } else {
                            ws.reports.as_mut(cx).reports = page.items;
                        }
                        ws.reports.as_mut(cx).next_cursor = page.next_cursor;
                        let pending_mid = ws.reports.read(cx).pending_open_match_id;
                        if let Some(pending_mid) = pending_mid
                            && let Some(rid) = ws.find_report_id_for_match(pending_mid, cx)
                        {
                            ws.reports.as_mut(cx).pending_open_match_id = None;
                            ws.open_report_by_id(rid, cx);
                        }
                    }
                    Err(err) => {
                        ws.reports.as_mut(cx).error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn open_report_by_id(&mut self, report_id: Uuid, cx: &mut Context<Self>) {
        self.reports.as_mut(cx).close_open_report();
        {
            let mut reports = self.reports.as_mut(cx);
            reports.open_report_id = Some(report_id);
            reports.open_loading = true;
        }
        self.assessment_gen = self.assessment_gen.wrapping_add(1);
        self.assessment_task = None;
        let Some(facade) = Self::facade(cx) else {
            self.reports.as_mut(cx).open_loading = false;
            cx.notify();
            return;
        };
        let locale = current_locale(cx);
        let cfg_locale = locale_to_config_locale(locale);

        let read = TokioBridge::read(cx, move || async move {
            let session = facade.get_study_report(report_id).await?;
            let assessment = if session.match_length > 0 {
                facade
                    .get_match_assessment(report_id, cfg_locale)
                    .await
                    .ok()
            } else {
                None
            };
            Ok::<_, neondojo::domain_error::DomainError>((session, assessment))
        });

        self.open_report_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.reports.read(cx).open_report_id != Some(report_id) {
                    return;
                }
                ws.reports.as_mut(cx).open_loading = false;
                match res {
                    Ok((session, assessment)) => {
                        ws.reports.as_mut(cx).detail_tab = if session.match_length > 0 {
                            ReportDetailTab::Assessment
                        } else {
                            ReportDetailTab::Decisions
                        };
                        {
                            let mut reports = ws.reports.as_mut(cx);
                            reports.open_session = Some(session);
                            reports.assessment = assessment;
                        }
                    }
                    Err(err) => {
                        ws.reports.as_mut(cx).open_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn load_assessment_for_open_report(&mut self, cx: &mut Context<Self>) {
        let Some(report_id) = self.reports.read(cx).open_report_id else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut reports = self.reports.as_mut(cx);
            reports.assessment_loading = true;
            reports.assessment_error = None;
        }
        self.assessment_gen = self.assessment_gen.wrapping_add(1);
        let seq = self.assessment_gen;
        let locale = current_locale(cx);
        let cfg_locale = locale_to_config_locale(locale);

        let read = TokioBridge::read(cx, move || async move {
            facade.get_match_assessment(report_id, cfg_locale).await
        });
        self.assessment_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.assessment_gen != seq || ws.reports.read(cx).open_report_id != Some(report_id)
                {
                    return;
                }
                ws.reports.as_mut(cx).assessment_loading = false;
                match res {
                    Ok(state) => ws.reports.as_mut(cx).assessment = Some(state),
                    Err(err) => ws.reports.as_mut(cx).assessment_error = Some(err),
                }
                cx.notify();
            });
        }));
    }

    fn start_assessment_for_open_report(&mut self, cx: &mut Context<Self>) {
        let (Some(report_id), Some(version)) = (
            self.reports.read(cx).open_report_id,
            self.reports
                .read(cx)
                .open_session
                .as_ref()
                .map(|session| session.study_report_version.unwrap_or(session.version)),
        ) else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let cfg_locale = locale_to_config_locale(locale);
        self.reports.as_mut(cx).assessment_loading = true;
        self.reports.as_mut(cx).assessment_error = None;
        self.assessment_gen = self.assessment_gen.wrapping_add(1);
        let seq = self.assessment_gen;
        cx.notify();

        let task = TokioBridge::write(cx, move || async move {
            facade
                .start_match_assessment(report_id, cfg_locale, version)
                .await
        });
        self.assessment_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, task.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.assessment_gen != seq || ws.reports.read(cx).open_report_id != Some(report_id)
                {
                    return;
                }
                ws.reports.as_mut(cx).assessment_loading = false;
                match res {
                    Ok(state) => ws.reports.as_mut(cx).assessment = Some(state),
                    Err(err) => ws.reports.as_mut(cx).assessment_error = Some(err),
                }
                cx.notify();
            });
        }));
    }

    fn ensure_report_history_positions(&mut self, cx: &mut Context<Self>) {
        if !self.reports.read(cx).positions.is_empty() || self.reports.read(cx).positions_loading {
            return;
        }
        let (Some(report_id), Some(version)) = (
            self.reports.read(cx).open_report_id,
            self.reports
                .read(cx)
                .open_session
                .as_ref()
                .map(|session| session.study_report_version.unwrap_or(session.version)),
        ) else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.reports.as_mut(cx).positions_loading = true;
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            facade.study_report_history(report_id, version).await
        });
        cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.reports.read(cx).open_report_id != Some(report_id) {
                    return;
                }
                ws.reports.as_mut(cx).positions_loading = false;
                match res {
                    Ok(history) => {
                        if let Some(review) = ws
                            .reports
                            .read(cx)
                            .open_session
                            .as_ref()
                            .and_then(|s| s.review.as_ref())
                        {
                            ws.reports.as_mut(cx).positions =
                                build_learning_review_positions(review, &history);
                            ws.reports
                                .update(cx, |state, cx| state.sync_preview_board(cx));
                        }
                    }
                    Err(err) => ws.reports.as_mut(cx).positions_error = Some(err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── Flashcards PressEnter Helpers & Inline Single-Card Tag Editor ───────

    fn create_deck_from_input(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move { facade.create_deck(name).await });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(deck)) => {
                        w.flashcards.as_mut(cx).show_create_deck = false;
                        w.flashcards
                            .read(cx)
                            .new_deck_input
                            .clone()
                            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
                        w.flashcards.as_mut(cx).selected_deck = deck.id.to_string();
                        update_local_ui_state(cx, |s| s.study.deck_id = deck.id.to_string());
                        w.load_decks_and_cards(cx);
                    }
                    Ok(Err(err)) => {
                        w.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                    Err(err) => {
                        w.flashcards.as_mut(cx).transfer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_topic_from_input(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        self.flashcards
            .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
        let sel = self.flashcards.read(cx).selected_deck.clone();
        let mut query = self.flashcards.read(cx).filters.to_query(&sel, 1, None);
        query.page = None;
        let locale = current_locale(cx);
        let task = TokioBridge::write(cx, move || async move {
            facade
                .save_card_topic(SaveCardTopic {
                    name,
                    filter: query,
                })
                .await
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(topic)) => {
                        w.flashcards.as_mut(cx).saved_topics.push(topic);
                        w.flashcards
                            .read(cx)
                            .topic_name_input
                            .clone()
                            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
                    }
                    Ok(Err(err)) => {
                        w.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                    Err(err) => {
                        w.flashcards.as_mut(cx).transfer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_tag_to_selection(
        &mut self,
        add_flag: bool,
        tag: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let cards: Vec<TagCard> = self
            .flashcards
            .read(cx)
            .selection
            .metas()
            .into_iter()
            .map(|m| TagCard {
                id: m.id,
                tags_version: m.tags_version,
            })
            .collect();
        if cards.is_empty() {
            return;
        }
        let req = EditCardTags {
            cards,
            add: if add_flag {
                vec![tag.clone()]
            } else {
                Vec::new()
            },
            remove: if !add_flag { vec![tag] } else { Vec::new() },
        };
        let locale = current_locale(cx);
        let task = TokioBridge::write(
            cx,
            move || async move { facade.update_card_tags(req).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                match res {
                    Ok(Ok(_)) => {
                        w.flashcards
                            .read(cx)
                            .edit_tag_input
                            .clone()
                            .update(cx, |i, cx| i.set_value(String::new(), window, cx));
                        w.load_cards_only(cx);
                    }
                    Ok(Err(err)) => {
                        w.flashcards.as_mut(cx).transfer_error =
                            Some(format_domain_error(locale, &err));
                    }
                    Err(err) => {
                        w.flashcards.as_mut(cx).transfer_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_single_card_tags_modal(
        &mut self,
        card_id: Uuid,
        tags_version: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let locale = current_locale(cx);
        let tag_input = cx
            .new(|cx| InputState::new(window, cx).placeholder(I18n::t(locale, "learning", "tags")));
        let status: Entity<Option<String>> = cx.new(|_| None);
        let version_holder: Entity<i64> = cx.new(|_| tags_version);
        let ws_weak = cx.weak_entity();
        let apply_tag = move |add_flag: bool,
                              input: Entity<InputState>,
                              status: Entity<Option<String>>,
                              ver: Entity<i64>,
                              ws: gpui_kit::WeakEntity<StudyWorkspace>,
                              window: &mut Window,
                              cx: &mut App| {
            let tag = input.read(cx).value().trim().to_string();
            if tag.is_empty() {
                return;
            }
            let Some(facade) = StudyWorkspace::facade(cx) else {
                return;
            };
            let current_ver = *ver.read(cx);
            let req = EditCardTags {
                cards: vec![TagCard {
                    id: card_id,
                    tags_version: current_ver,
                }],
                add: if add_flag {
                    vec![tag.clone()]
                } else {
                    Vec::new()
                },
                remove: if !add_flag { vec![tag] } else { Vec::new() },
            };
            let locale = current_locale(cx);
            let task = TokioBridge::write(
                cx,
                move || async move { facade.update_card_tags(req).await },
            );
            let input_c = input.clone();
            let status_c = status.clone();
            let ver_c = ver.clone();
            let ws_c = ws.clone();
            window
                .spawn(cx, async move |cx| {
                    let res = task.await;
                    let _ = cx.update(|window, cx| match res {
                        Ok(Ok(updated)) => {
                            if let Some(first) = updated.first() {
                                ver_c.update(cx, |v, _| *v = first.tags_version);
                            }
                            input_c.update(cx, |i, cx| i.set_value(String::new(), window, cx));
                            status_c.update(cx, |s, cx| {
                                *s = Some(I18n::t(locale, "study", "tagsUpdated").to_string());
                                cx.notify();
                            });
                            let _ = ws_c.update(cx, |w, cx| {
                                w.load_cards_only(cx);
                                if w.fsrs.read(cx).active {
                                    w.load_next_fsrs_card(cx);
                                }
                            });
                        }
                        Ok(Err(err)) => {
                            status_c.update(cx, |s, cx| {
                                *s = Some(format_domain_error(locale, &err));
                                cx.notify();
                            });
                        }
                        Err(err) => {
                            status_c.update(cx, |s, cx| {
                                *s = Some(err.to_string());
                                cx.notify();
                            });
                        }
                    });
                })
                .detach();
        };

        let input_body = tag_input.clone();
        let status_body = status.clone();
        let ver_body = version_holder.clone();
        let ws_body = ws_weak.clone();
        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "study", "editTags")).size(ModalSize::Compact),
            move |_window, cx| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let notice = status_body.read(cx).clone();
                let inp_add = input_body.clone();
                let st_add = status_body.clone();
                let ver_add = ver_body.clone();
                let ws_add = ws_body.clone();
                let inp_rm = input_body.clone();
                let st_rm = status_body.clone();
                let ver_rm = ver_body.clone();
                let ws_rm = ws_body.clone();
                div()
                    .id("study-single-card-tags-modal")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .child(
                        gpui_kit::component::input::Input::new(&input_body)
                            .id("single-card-tag-input"),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap(px(8.0))
                            .child(
                                ActionButton::new("single-card-tag-add")
                                    .label(I18n::t(locale, "card-practice", "addTag"))
                                    .primary()
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        apply_tag(
                                            true,
                                            inp_add.clone(),
                                            st_add.clone(),
                                            ver_add.clone(),
                                            ws_add.clone(),
                                            window,
                                            cx,
                                        )
                                    }),
                            )
                            .child(
                                ActionButton::new("single-card-tag-remove")
                                    .label(I18n::t(locale, "card-practice", "removeTag"))
                                    .palette(p)
                                    .on_click(move |_, window, cx| {
                                        apply_tag(
                                            false,
                                            inp_rm.clone(),
                                            st_rm.clone(),
                                            ver_rm.clone(),
                                            ws_rm.clone(),
                                            window,
                                            cx,
                                        )
                                    }),
                            ),
                    )
                    .when_some(notice, |this, msg| {
                        this.child(div().text_meta().text_color(p.muted).child(msg))
                    })
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                ActionButton::new("single-card-tags-close")
                    .label(I18n::t(locale, "library", "close"))
                    .palette(p)
                    .on_click(|_, window, cx| window.close_dialog(cx))
                    .into_any_element()
            }),
            None,
        );
    }

    // ── Recurring Mistakes & Practice Modal ─────────────────────────────────

    fn set_mistake_database(&mut self, db: Option<Uuid>, cx: &mut Context<Self>) {
        self.mistakes.as_mut(cx).database_id = db;
        update_local_ui_state(cx, |s| {
            s.study.mistakes_database_id = db.map(|id| id.to_string());
        });
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    pub(super) fn set_mistake_game_plan(&mut self, gp: Option<GamePlan>, cx: &mut Context<Self>) {
        self.mistakes.as_mut(cx).game_plan = gp;
        update_local_ui_state(cx, |s| {
            s.study.mistakes_game_plan = gp.map(|p| game_plan_slug(p).to_string());
        });
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    fn on_mistake_min_loss_changed(&mut self, canonical: String, cx: &mut Context<Self>) {
        self.mistakes.as_mut(cx).min_loss_canonical = canonical.clone();
        update_local_ui_state(cx, |s| {
            s.study.mistakes_min_loss = (!canonical.trim().is_empty()).then_some(canonical);
        });
        self.min_loss_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.load_mistakes(cx);
                ws.reload_mistake_inspector_if_open(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn reset_mistake_min_loss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.min_loss_debounce_task = None;
        let inp = self.mistakes.read(cx).min_loss_input.clone();
        inp.update(cx, |d, cx| d.set_canonical_value("0.08", window, cx));
        self.mistakes.as_mut(cx).min_loss_canonical = "0.08".to_string();
        update_local_ui_state(cx, |s| s.study.mistakes_min_loss = None);
        self.load_mistakes(cx);
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    fn load_mistakes(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut mistakes = self.mistakes.as_mut(cx);
            mistakes.loading = true;
            mistakes.error = None;
        }
        let query = self.mistakes.read(cx).build_query(
            &self.selected_player,
            self.independent_only,
            (!self.configured_player.is_empty()).then(|| self.configured_player.clone()),
            cx,
        );
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            facade.list_recurring_mistakes(query).await
        });
        self.mistakes_read = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                ws.mistakes.as_mut(cx).loading = false;
                match res {
                    Ok(mut data) => {
                        ws.mistakes_player_picker
                            .as_mut(cx)
                            .set_players(std::mem::take(&mut data.players));
                        ws.mistakes.as_mut(cx).data = Some(data);
                    }
                    Err(err) => ws.mistakes.as_mut(cx).error = Some(err),
                }
                cx.notify();
            });
        }));
        if self.mistakes.read(cx).unanalyzed_open {
            self.load_unanalyzed_matches(cx);
        }
    }

    pub(super) fn select_mistake_group(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        cx: &mut Context<Self>,
    ) {
        self.mistakes.as_mut(cx).selected_group = Some((game_plan, mistake_kind));
        self.mistakes.as_mut(cx).inspector_hit_index = 0;
        self.reload_mistake_inspector_if_open(cx);
        cx.notify();
    }

    fn analysis_link_callback(
        ws: gpui_kit::WeakEntity<Self>,
    ) -> common::UiCallback<common::AnalysisLink> {
        Rc::new(move |link, _, cx| {
            let _ = ws.update(cx, |_, cx| cx.emit(link.event()));
        })
    }

    fn mistake_group_query(
        &self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        cx: &App,
    ) -> DecisionSearchQuery {
        let m = self.mistakes.read(cx);
        DecisionSearchQuery {
            player: Some(self.selected_player.trim().to_string()),
            database_id: m.database_id,
            mistake_kind: Some(mistake_kind),
            game_plan: Some(game_plan),
            min_loss: m.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            direction: Some(LossDirection::Desc),
            page: Some(1),
            limit: Some(20),
            independent_only: Some(self.independent_only),
            theme: m.theme,
            score_situation: m.score_situation,
            ..Default::default()
        }
    }

    pub(super) fn reload_mistake_inspector_if_open(&mut self, cx: &mut Context<Self>) {
        let Some((game_plan, mistake_kind)) = self.mistakes.read(cx).selected_group else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if self.selected_player.trim().is_empty() {
            return;
        }
        self.inspector_load_gen = self.inspector_load_gen.wrapping_add(1);
        let load_gen = self.inspector_load_gen;
        let query = self.mistake_group_query(game_plan, mistake_kind, cx);
        {
            let mut m = self.mistakes.as_mut(cx);
            m.inspector_hits.clear();
            m.inspector_loading = true;
            m.inspector_error = None;
        }
        let locale = current_locale(cx);
        let read = TokioBridge::read(
            cx,
            move || async move { facade.search_decisions(query).await },
        );
        self.inspector_load_task = Some(cx.spawn(async move |this, cx| {
            let res = format_facade_task_result(locale, read.await);
            let _ = this.update(cx, |ws, cx| {
                if ws.inspector_load_gen != load_gen {
                    return;
                }
                ws.mistakes.as_mut(cx).inspector_loading = false;
                match res {
                    Ok(page) => {
                        let hits: Vec<InspectorHit> = page
                            .items
                            .iter()
                            .filter_map(InspectorHit::from_json)
                            .collect();
                        {
                            let mut m = ws.mistakes.as_mut(cx);
                            m.inspector_hits = hits;
                            if m.inspector_hit_index >= m.inspector_hits.len() {
                                m.inspector_hit_index = 0;
                            }
                        }
                        ws.mistakes
                            .update(cx, |state, cx| state.sync_inspector_board(cx));
                    }
                    Err(err) => {
                        ws.mistakes.as_mut(cx).inspector_error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn explore_mistake_group_in_positions(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        cx: &mut Context<Self>,
    ) {
        let m = self.mistakes.read(cx);
        let preset = DecisionSearchPreset {
            player_name: (!self.selected_player.trim().is_empty())
                .then(|| self.selected_player.trim().to_string()),
            database_id: m.database_id,
            kind: None,
            mistake_kind: Some(mistake_kind),
            game_plan: Some(game_plan),
            checker_theme: m.theme,
            coach_note: None,
            cube_error: (mistake_kind != MistakeKind::Checker).then_some(mistake_kind),
            independent_only: Some(self.independent_only),
            period: None,
            min_loss: m.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            score_situation: m.score_situation,
        };
        cx.emit(WorkspaceEvent::SearchDecisions(preset));
    }

    pub(super) fn add_mistake_group_to_deck(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Reuse already-loaded inspector hits if this group is active; otherwise fetch top 20.
        if self.mistakes.read(cx).selected_group == Some((game_plan, mistake_kind))
            && !self.mistakes.read(cx).inspector_hits.is_empty()
        {
            let refs: Vec<MistakeReference> = self
                .mistakes
                .read(cx)
                .inspector_hits
                .iter()
                .map(|h| h.hit.question.reference.clone())
                .collect();
            self.open_add_decisions_to_deck_modal(refs, window, cx);
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        if self.selected_player.trim().is_empty() {
            return;
        }
        let query = self.mistake_group_query(game_plan, mistake_kind, cx);
        let read = TokioBridge::read(
            cx,
            move || async move { facade.search_decisions(query).await },
        );
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(page)) = read.await {
                let refs: Vec<MistakeReference> = page
                    .items
                    .iter()
                    .filter_map(InspectorHit::from_json)
                    .map(|h| h.hit.question.reference)
                    .collect();
                if !refs.is_empty() {
                    let _ = this.update_in(cx, |ws, window, cx| {
                        ws.open_add_decisions_to_deck_modal(refs, window, cx);
                    });
                }
            }
        })
        .detach();
    }

    pub(super) fn open_add_decisions_to_deck_modal(
        &mut self,
        references: Vec<MistakeReference>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if references.is_empty() {
            return;
        }
        let locale = current_locale(cx);
        let decks = self.flashcards.read(cx).decks.clone();
        let initial_deck = self
            .flashcards
            .read(cx)
            .selected_deck_uuid()
            .or_else(|| decks.first().map(|d| d.id));
        let chosen_deck: Entity<Option<Uuid>> = cx.new(|_| initial_deck);
        let new_deck_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18n::t(locale, "learning", "deckName"))
        });
        let status: Entity<Option<String>> = cx.new(|_| None);
        let busy: Entity<bool> = cx.new(|_| false);
        let refs_rc = Rc::new(references);
        let ws_weak = cx.weak_entity();

        let decks_body = decks.clone();
        let chosen_body = chosen_deck.clone();
        let new_inp_body = new_deck_input.clone();
        let status_body = status.clone();
        let count = refs_rc.len() as i64;

        let chosen_footer = chosen_deck.clone();
        let new_inp_footer = new_deck_input.clone();
        let status_footer = status.clone();
        let busy_footer = busy.clone();
        let refs_footer = refs_rc.clone();

        open_modal_dialog(
            window,
            cx,
            ModalConfig::new(I18n::t(locale, "player-insights", "addToDeck"))
                .size(ModalSize::Compact),
            move |_window, cx| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let selected_id = *chosen_body.read(cx);
                let notice = status_body.read(cx).clone();
                let mut deck_list = div()
                    .id("add-decisions-deck-list")
                    .v_flex()
                    .gap(px(4.0))
                    .max_h(px(200.0))
                    .overflow_y_scroll();
                for deck in &decks_body {
                    let did = deck.id;
                    let active = selected_id == Some(did);
                    let chosen_c = chosen_body.clone();
                    deck_list = deck_list.child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "add-decisions-deck-{did}"
                        )))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(if active { p.accent } else { p.border })
                        .bg(if active { p.selected } else { p.surface_alt })
                        .text_table()
                        .text_color(if active { p.accent } else { p.text })
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            chosen_c.update(cx, |s, cx| {
                                *s = Some(did);
                                cx.notify();
                            });
                        })
                        .child(deck.name.clone()),
                    );
                }
                div()
                    .id("study-add-decisions-to-deck-modal")
                    .test_support()
                    .v_flex()
                    .gap(px(10.0))
                    .child(div().text_meta().text_color(p.muted).child(I18n::format(
                        locale,
                        "player-insights",
                        "decisionsCount",
                        &[("count", Param::from(count))],
                    )))
                    .when(!decks_body.is_empty(), |this| this.child(deck_list))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_micro()
                                    .text_color(p.muted)
                                    .child(I18n::t(locale, "learning", "newDeck")),
                            )
                            .child(
                                gpui_kit::component::input::Input::new(&new_inp_body)
                                    .id("add-decisions-new-deck-input"),
                            ),
                    )
                    .when_some(notice, |this, msg| {
                        this.child(div().text_meta().text_color(p.muted).child(msg))
                    })
                    .into_any_element()
            },
            Some(move |_: &mut Window, cx: &mut App| {
                let p = NeonTheme::current_palette(cx);
                let locale = current_locale(cx);
                let is_busy = *busy_footer.read(cx);
                let has_target = chosen_footer.read(cx).is_some()
                    || !new_inp_footer.read(cx).value().trim().is_empty();
                let chosen_c = chosen_footer.clone();
                let new_inp_c = new_inp_footer.clone();
                let status_c = status_footer.clone();
                let busy_c = busy_footer.clone();
                let refs_c = refs_footer.clone();
                let ws_c = ws_weak.clone();
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("add-decisions-cancel")
                            .label(I18n::t(locale, "library", "cancel"))
                            .palette(p)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        ActionButton::new("add-decisions-confirm")
                            .label(I18n::t(locale, "card-suggestion", "add"))
                            .primary()
                            .disabled(is_busy || !has_target)
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                let Some(facade) = StudyWorkspace::facade(cx) else {
                                    return;
                                };
                                let new_name = new_inp_c.read(cx).value().trim().to_string();
                                let selected_id = *chosen_c.read(cx);
                                let decisions = (*refs_c).clone();
                                busy_c.update(cx, |b, cx| {
                                    *b = true;
                                    cx.notify();
                                });
                                let task = TokioBridge::write(cx, move || async move {
                                    let deck_id = if !new_name.is_empty() {
                                        facade.create_deck(new_name).await?.id
                                    } else if let Some(id) = selected_id {
                                        id
                                    } else {
                                        return Err(DomainError::invalid("Choose a deck"));
                                    };
                                    facade.add_decisions_to_deck(deck_id, decisions).await
                                });
                                let status_r = status_c.clone();
                                let busy_r = busy_c.clone();
                                let ws_r = ws_c.clone();
                                window
                                    .spawn(cx, async move |cx| {
                                        let res = task.await;
                                        let _ = cx.update(|window, cx| {
                                            busy_r.update(cx, |b, _| *b = false);
                                            match res {
                                                Ok(Ok(outcome)) => {
                                                    let _ = ws_r.update(cx, |w, cx| {
                                                        w.load_decks_and_cards(cx);
                                                        w.load_overview(cx);
                                                    });
                                                    let msg = I18n::format(
                                                        locale,
                                                        "card-suggestion",
                                                        "cardsAdded",
                                                        &[
                                                            ("added", Param::from(outcome.added)),
                                                            (
                                                                "updated",
                                                                Param::from(outcome.updated),
                                                            ),
                                                            ("total", Param::from(outcome.total)),
                                                        ],
                                                    );
                                                    status_r.update(cx, |s, cx| {
                                                        *s = Some(msg);
                                                        cx.notify();
                                                    });
                                                    window.close_dialog(cx);
                                                }
                                                Ok(Err(err)) => {
                                                    status_r.update(cx, |s, cx| {
                                                        *s =
                                                            Some(format_domain_error(locale, &err));
                                                        cx.notify();
                                                    });
                                                }
                                                Err(err) => {
                                                    status_r.update(cx, |s, cx| {
                                                        *s = Some(err.to_string());
                                                        cx.notify();
                                                    });
                                                }
                                            }
                                        });
                                    })
                                    .detach();
                            }),
                    )
                    .into_any_element()
            }),
            None,
        );
    }

    pub(super) fn current_mistakes_practice_scope(&self, cx: &App) -> MistakePracticeScope {
        let m = self.mistakes.read(cx);
        MistakePracticeScope {
            player: self.selected_player.clone(),
            database_id: m.database_id,
            min_loss: m.parsed_min_loss(cx).or(Some(DEFAULT_MIN_LOSS)),
            theme: m.theme,
            score_situation: m.score_situation,
        }
    }

    fn load_unanalyzed_matches(&mut self, cx: &mut Context<Self>) {
        self.unanalyzed_read = None;
        self.mistakes.as_mut(cx).unanalyzed.clear();
        self.mistakes.as_mut(cx).unanalyzed_loading = false;
        self.mistakes.as_mut(cx).unanalyzed_error = None;
        if self.selected_player.trim().is_empty() {
            return;
        }
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let player = self.selected_player.clone();
        let db = self.mistakes.read(cx).database_id;
        let indep = self.independent_only;
        self.mistakes.as_mut(cx).unanalyzed_loading = true;
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            facade
                .list_unanalyzed_matches(&player, db, indep, Some(100))
                .await
        });
        self.unanalyzed_read = Some(cx.spawn(async move |this, cx| {
            let result = match read.await {
                Ok(Ok(items)) => Ok(items),
                Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                Err(err) => Err(err.to_string()),
            };
            let _ = this.update(cx, |ws, cx| {
                ws.mistakes
                    .update(cx, |state, _| state.finish_unanalyzed(result));
                cx.notify();
            });
        }));
    }

    #[allow(dead_code)]
    fn launch_mistake_practice(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MistakePracticeModalState> {
        let scope = self.current_mistakes_practice_scope(cx);
        self.launch_mistake_practice_scoped(game_plan, mistake_kind, scope, window, cx)
    }

    pub(super) fn launch_mistake_practice_scoped(
        &mut self,
        game_plan: GamePlan,
        mistake_kind: MistakeKind,
        scope: MistakePracticeScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MistakePracticeModalState> {
        let locale = current_locale(cx);
        let title = format!(
            "{} · {}",
            game_plan_label(locale, game_plan),
            mistake_kind_label(locale, mistake_kind)
        );
        let board_view = cx.new(|cx| themed_board("study-mistake-practice-board", cx));
        let initial_board_width = self.study_board_width;
        let modal_state = cx.new(|cx| MistakePracticeModalState {
            title,
            items: Vec::new(),
            index: 0,
            loading: true,
            busy: false,
            error: None,
            checker: None,
            selected_cube_offer: None,
            selected_cube_response: None,
            attempt: None,
            revealed: None,
            arrow_target: fsrs_review::ArrowComparisonTarget::BestPlay,
            preview_mode: neondojo_board::BoardViewMode::Arrows,
            outcomes: Vec::new(),
            board_view: board_view.clone(),
            board_width: initial_board_width,
            modal_focus: cx.focus_handle(),
            splitter_focus: cx.focus_handle(),
            dragging_splitter: false,
            drag_start_x: 0.0,
            drag_start_width: initial_board_width,
        });
        self.mistake_practice_modal = Some(modal_state.downgrade());

        // Subscribe board clicks directly to modal_state
        let ms_board = modal_state.clone();
        let sub = cx.subscribe(&board_view, move |_, _, event: &BoardEvent, cx| {
            ms_board.update(cx, |s, cx| {
                if s.attempt.is_some() || s.revealed.is_some() {
                    return;
                }
                let Some(ctrl) = s.checker.as_mut() else {
                    return;
                };
                match event {
                    BoardEvent::PointClicked(pt) => {
                        if ctrl.handle_point_click(*pt) {
                            s.sync_board(cx);
                            cx.notify();
                        }
                    }
                    BoardEvent::DiceClicked => {
                        if ctrl.swap_dice() {
                            s.sync_board(cx);
                            cx.notify();
                        }
                    }
                    BoardEvent::SourceHovered(src) => {
                        if ctrl.set_hover(*src) {
                            s.sync_board(cx);
                        }
                    }
                    BoardEvent::CubeClicked => {}
                    BoardEvent::RightClicked => {
                        if ctrl.undo_step() {
                            s.sync_board(cx);
                            cx.notify();
                        }
                    }
                }
            });
        });
        self.mistake_practice_board_sub = Some(sub);

        if let Some(facade) = Self::facade(cx) {
            let req = MistakePracticeRequest {
                player: scope.player,
                database_id: scope.database_id,
                game_plan,
                min_loss: scope.min_loss.or(Some(DEFAULT_MIN_LOSS)),
                mistake_kind,
                independent_only: self.independent_only,
                theme: scope.theme,
                score_situation: scope.score_situation,
            };
            let facade_turns = facade.clone();
            let ms_load = modal_state.clone();
            let task = TokioBridge::write(cx, move || async move {
                facade.practice_recurring_mistake(req).await
            });
            cx.spawn(async move |_, cx| {
                let res = task.await;
                cx.update(|cx| {
                    ms_load.update(cx, |s, cx| {
                        s.loading = false;
                        match res {
                            Ok(Ok(practice)) => {
                                s.items = practice.items;
                                s.index = 0;
                                s.load_current_question(Some(&facade_turns), cx);
                            }
                            Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                            Err(_) => {}
                        }
                        cx.notify();
                    });
                });
            })
            .detach();
        } else {
            modal_state.update(cx, |s, _| s.loading = false);
        }

        let on_check = Rc::new(
            move |st: Entity<MistakePracticeModalState>, _: &mut Window, cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let (reference, answer) = {
                    let s = st.read(cx);
                    let Some(q) = s.current() else {
                        return;
                    };
                    let Some(ans) = s.build_pending_answer() else {
                        return;
                    };
                    (q.reference.clone(), ans)
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade
                        .attempt_recurring_mistake(MistakeAttemptRequest { reference, answer })
                        .await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(att)) => {
                                    s.attempt = Some(att);
                                    s.record_current_outcome();
                                    s.sync_board(cx);
                                }
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        let on_reveal = Rc::new(
            move |st: Entity<MistakePracticeModalState>, _: &mut Window, cx: &mut App| {
                let Some(facade) = Self::facade(cx) else {
                    return;
                };
                let Some(reference) = st.read(cx).current().map(|q| q.reference.clone()) else {
                    return;
                };
                let locale = current_locale(cx);
                st.update(cx, |s, cx| {
                    s.busy = true;
                    s.error = None;
                    cx.notify();
                });
                let task = TokioBridge::write(cx, move || async move {
                    facade.reveal_recurring_mistake(&reference).await
                });
                cx.spawn(async move |cx| {
                    let res = task.await;
                    cx.update(|cx| {
                        st.update(cx, |s, cx| {
                            s.busy = false;
                            match res {
                                Ok(Ok(ans)) => {
                                    s.revealed = Some(ans);
                                    s.record_current_outcome();
                                    s.sync_board(cx);
                                }
                                Ok(Err(err)) => s.error = Some(format_domain_error(locale, &err)),
                                Err(_) => {}
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );

        let on_next = Rc::new(
            move |st: Entity<MistakePracticeModalState>, _: &mut Window, cx: &mut App| {
                let facade = Self::facade(cx);
                st.update(cx, |s, cx| {
                    s.record_current_outcome();
                    s.index += 1;
                    s.load_current_question(facade.as_ref(), cx);
                    cx.notify();
                });
            },
        );

        let ws_add = cx.entity().downgrade();
        let on_add_references_to_deck = Rc::new(
            move |refs: Vec<MistakeReference>, window: &mut Window, cx: &mut App| {
                let _ = ws_add.update(cx, |ws, cx| {
                    ws.open_add_decisions_to_deck_modal(refs, window, cx);
                });
            },
        );
        let on_open_in_analysis = Self::analysis_link_callback(cx.entity().downgrade());

        let ws_width = cx.entity().downgrade();
        let on_board_width_commit: crate::workspaces::study::common::UiCallback<u32> =
            Rc::new(move |width: u32, _: &mut Window, cx: &mut App| {
                let next = clamp_study_board_width(width);
                if ws_width
                    .update(cx, |ws, cx| {
                        ws.study_board_width = next;
                        update_local_ui_state(cx, |s| s.study_board_width = Some(next));
                        cx.notify();
                    })
                    .is_err()
                {
                    update_local_ui_state(cx, |s| s.study_board_width = Some(next));
                }
            });

        let ws_close = cx.entity().downgrade();
        let on_close = Some(Rc::new(
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = ws_close.update(cx, |ws, _| {
                    ws.mistake_practice_modal = None;
                    ws.mistake_practice_board_sub = None;
                });
            },
        )
            as Rc<dyn Fn(&gpui_kit::ClickEvent, &mut Window, &mut App)>);

        open_mistake_practice_modal(
            modal_state.clone(),
            MistakePracticeCallbacks {
                on_check,
                on_reveal,
                on_next,
                on_add_references_to_deck,
                on_open_in_analysis,
                on_board_width_commit,
                on_close,
            },
            window,
            cx,
        );
        modal_state
    }

    // ── Practice History Loader ─────────────────────────────────────────────

    fn load_history(&mut self, cx: &mut Context<Self>) {
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        let seq = self.history.as_mut(cx).begin_refresh();
        cx.notify();
        let locale = current_locale(cx);

        let read = TokioBridge::read(cx, move || async move {
            let mistakes = facade.list_mistake_practice_history().await;
            let similar = facade.list_similar_practice_history(None).await;
            let transfer = facade.transfer_practice_history().await;
            (mistakes, similar, transfer)
        });
        self.history_load_task = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |ws, cx| {
                if ws.history.read(cx).generation != seq {
                    return;
                }
                ws.history.as_mut(cx).loading = false;
                let (mistakes, similar, transfer) = match result {
                    Ok(lists) => lists,
                    Err(err) => {
                        ws.history.as_mut(cx).error = Some(err.to_string());
                        cx.notify();
                        return;
                    }
                };
                // Each failed list keeps what was shown before; the first failure is reported.
                let mut first_error = None;
                let mut keep = |err: DomainError| {
                    first_error.get_or_insert_with(|| format_domain_error(locale, &err));
                };
                match mistakes {
                    Ok(h) => ws.history.as_mut(cx).mistake_days = h.items,
                    Err(err) => keep(err),
                }
                match similar {
                    Ok(sim) => ws
                        .history
                        .update(cx, |state, cx| state.apply_similar_page(sim, false, cx)),
                    Err(err) => keep(err),
                }
                match transfer {
                    Ok(tr) => ws.history.as_mut(cx).transfer_rounds = tr,
                    Err(err) => keep(err),
                }
                ws.history.as_mut(cx).error = first_error;
                cx.notify();
            });
        }));
    }

    fn load_more_similar_history(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.history.read(cx).next_similar_page() else {
            return;
        };
        let Some(facade) = Self::facade(cx) else {
            return;
        };
        {
            let mut history = self.history.as_mut(cx);
            history.loading_more_similar = true;
            history.similar_more_error = None;
        }
        cx.notify();
        let seq = self.history.read(cx).generation;
        let locale = current_locale(cx);
        let read = TokioBridge::read(cx, move || async move {
            facade.list_similar_practice_history(Some(cursor)).await
        });
        cx.spawn(async move |this, cx| {
            let result = match read.await {
                Ok(Ok(page)) => Ok(page),
                Ok(Err(err)) => Err(format_domain_error(locale, &err)),
                Err(err) => Err(err.to_string()),
            };
            let _ = this.update(cx, |ws, cx| {
                ws.history
                    .update(cx, |state, cx| state.finish_more_similar(seq, result, cx));
                cx.notify();
            });
        })
        .detach();
    }

    // ── Keyboard Shortcuts (Study Exercise + Splitter + Report Escape/Arrows)

    /// Whether the card of an FSRS review or practice round is on screen. A
    /// review keeps running while another tab is shown; its shortcuts and
    /// splitter keys must not reach a card the user cannot see.
    fn is_review_board_active(&self, cx: &App) -> bool {
        self.active_tab == StudyTab::Flashcards
            && (self.fsrs.read(cx).active || self.practice_round.read(cx).round.is_some())
    }

    fn adjust_preview_width(&mut self, delta: i32, cx: &mut Context<Self>) {
        let base = clamp_preview_width_for_viewport(
            self.flashcards.read(cx).preview_width,
            self.last_viewport_width,
        );
        let next = clamp_preview_width_for_viewport(
            (base as i32 + delta).max(MIN_CARD_PREVIEW_WIDTH as i32) as u32,
            self.last_viewport_width,
        );
        self.flashcards.as_mut(cx).preview_width = next;
        update_local_ui_state(cx, |s| s.card_preview_width = Some(next));
        cx.notify();
    }

    fn set_preview_width(&mut self, width: u32, cx: &mut Context<Self>) {
        let next = clamp_preview_width_for_viewport(width, self.last_viewport_width);
        self.flashcards.as_mut(cx).preview_width = next;
        update_local_ui_state(cx, |s| s.card_preview_width = Some(next));
        cx.notify();
    }

    fn adjust_study_board_width(&mut self, delta: i32, cx: &mut Context<Self>) {
        let base =
            clamp_study_board_width_for_viewport(self.study_board_width, self.last_viewport_width);
        let next = clamp_study_board_width_for_viewport(
            (base as i32 + delta).max(MIN_STUDY_BOARD_WIDTH as i32) as u32,
            self.last_viewport_width,
        );
        self.study_board_width = next;
        update_local_ui_state(cx, |s| s.study_board_width = Some(next));
        cx.notify();
    }

    fn set_study_board_width(&mut self, width: u32, cx: &mut Context<Self>) {
        let next = clamp_study_board_width_for_viewport(width, self.last_viewport_width);
        self.study_board_width = next;
        update_local_ui_state(cx, |s| s.study_board_width = Some(next));
        cx.notify();
    }

    /// Resets both the Flashcards preview pane and review/practice board pane widths to defaults.
    pub fn reset_pane_widths(&mut self, cx: &mut Context<Self>) {
        self.dragging_preview_splitter = false;
        self.dragging_board_splitter = false;
        self.flashcards.as_mut(cx).preview_width = DEFAULT_CARD_PREVIEW_WIDTH;
        self.study_board_width = DEFAULT_STUDY_BOARD_WIDTH;
        if let Some(modal) = self
            .mistake_practice_modal
            .as_ref()
            .and_then(|weak| weak.upgrade())
        {
            modal.update(cx, |s, cx| {
                s.dragging_splitter = false;
                s.board_width = DEFAULT_STUDY_BOARD_WIDTH;
                cx.notify();
            });
        }
        update_local_ui_state(cx, |s| {
            s.card_preview_width = Some(DEFAULT_CARD_PREVIEW_WIDTH);
            s.study_board_width = Some(DEFAULT_STUDY_BOARD_WIDTH);
        });
        cx.notify();
    }

    fn finish_splitter_drag(&mut self, cx: &mut Context<Self>) {
        if self.dragging_preview_splitter {
            self.dragging_preview_splitter = false;
            let width = self.flashcards.read(cx).preview_width;
            update_local_ui_state(cx, |s| s.card_preview_width = Some(width));
            cx.notify();
        }
        if self.dragging_board_splitter {
            self.dragging_board_splitter = false;
            let width = self.study_board_width;
            update_local_ui_state(cx, |s| s.study_board_width = Some(width));
            cx.notify();
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            if self.dragging_preview_splitter {
                self.dragging_preview_splitter = false;
                self.flashcards.as_mut(cx).preview_width =
                    clamp_preview_width(self.preview_drag_start_width);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.dragging_board_splitter {
                self.dragging_board_splitter = false;
                self.study_board_width = clamp_study_board_width(self.board_drag_start_width);
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if event.keystroke.key == "space"
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.function
            && !event.keystroke.modifiers.shift
        {
            if self.fsrs.read(cx).active
                && self.fsrs.read(cx).effective_revealed().is_none()
                && self
                    .fsrs
                    .as_mut(cx)
                    .checker
                    .as_mut()
                    .is_some_and(|ctrl| ctrl.swap_dice())
            {
                self.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self
                .practice_round
                .read(cx)
                .round
                .as_ref()
                .is_some_and(|r| r.result.is_none())
                && self
                    .practice_round
                    .as_mut(cx)
                    .checker
                    .as_mut()
                    .is_some_and(|ctrl| ctrl.swap_dice())
            {
                self.practice_round
                    .update(cx, |state, cx| state.sync_visuals(cx));
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if self.active_tab == StudyTab::Reports
            && self.report_find_open
            && event.keystroke.key == "escape"
        {
            self.report_find_open = false;
            self.focus_handle.focus(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.active_tab == StudyTab::Reports && self.reports.read(cx).open_report_id.is_some() {
            match event.keystroke.key.as_str() {
                "escape" => {
                    self.reports.as_mut(cx).close_open_report();
                    cx.stop_propagation();
                    cx.notify();
                }
                "up" if self
                    .reports
                    .update(cx, |state, cx| state.step_decision(-1, cx)) =>
                {
                    self.ensure_report_history_positions(cx);
                    cx.stop_propagation();
                    cx.notify();
                }
                "down"
                    if self
                        .reports
                        .update(cx, |state, cx| state.step_decision(1, cx)) =>
                {
                    self.ensure_report_history_positions(cx);
                    cx.stop_propagation();
                    cx.notify();
                }
                _ => {}
            }
            return;
        }
        let root_focused = window.focused(cx).is_none() || self.focus_handle.is_focused(window);
        // `Cmd+R` or plain `R` (when no child input/picker is focused) refreshes the active tab.
        if event.keystroke.key.eq_ignore_ascii_case("r")
            && !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && (event.keystroke.modifiers.platform
                || (root_focused
                    && !event.keystroke.modifiers.modified()
                    && !self.is_review_board_active(cx)))
        {
            self.refresh_active_tab(cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // `j`/`k`/`↑`/`↓` row navigation in Flashcards browser and Recurring Mistakes table
        if root_focused && !event.keystroke.modifiers.modified() && !self.is_review_board_active(cx)
        {
            let delta = match event.keystroke.key.as_str() {
                "j" | "down" => Some(1_isize),
                "k" | "up" => Some(-1_isize),
                _ => None,
            };
            if let Some(delta) = delta {
                match self.active_tab {
                    StudyTab::Flashcards => {
                        let stepped = self
                            .flashcards
                            .update(cx, |state, _| state.step_preview_row(delta));
                        if stepped.is_some() {
                            self.flashcards.update(cx, |state, cx| {
                                state.sync_preview_visuals(
                                    self.visible && self.active_tab == StudyTab::Flashcards,
                                    cx,
                                )
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    StudyTab::Mistakes => {
                        let stepped = self
                            .mistakes
                            .update(cx, |state, _| state.step_selected_group(delta));
                        if let Some((gp, mk)) = stepped {
                            self.select_mistake_group(gp, mk, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

impl Render for StudyWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div().id("study-workspace-hidden").test_support();
        }
        self.last_viewport_width = f32::from(window.bounds().size.width);
        self.try_init_backend(cx);
        if let Some(sync_val) = self.overview.read(cx).pending_input_sync {
            self.overview
                .update(cx, |ov, cx| ov.sync_new_cards_input(sync_val, window, cx));
        }

        let palette = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let ws_entity = cx.entity();

        let nav_items: Vec<TextNavItem> = StudyTab::ALL
            .iter()
            .map(|&tab| {
                let mut item =
                    TextNavItem::new(tab.id(), tab.label(locale)).element_id(tab.element_id());
                if tab == StudyTab::Flashcards
                    && let Some(sum) = &self.overview.read(cx).summary
                    && sum.today_count > 0
                {
                    item = item.badge(format_int(locale, sum.today_count));
                }
                item
            })
            .collect();

        let ws_tab = ws_entity.clone();
        let tab_bar = div()
            .id("study-sub-tabs-container")
            .test_support()
            .key_context(CTX_TEXT_NAV)
            .on_action(cx.listener(|this, _: &NavPrev, window, cx| {
                this.step_tab(RovingStep::Prev, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavNext, window, cx| {
                this.step_tab(RovingStep::Next, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavFirst, window, cx| {
                this.step_tab(RovingStep::First, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavLast, window, cx| {
                this.step_tab(RovingStep::Last, window, cx);
            }))
            .border_b_1()
            .border_color(palette.border)
            .child(
                TextNavBar::new("study-sub-tabs", nav_items)
                    .active(Some(self.active_tab.id()))
                    .density(TextNavDensity::Inline)
                    .palette(palette)
                    .on_select(move |id, window, cx| {
                        if let Some(tab) = StudyTab::from_id(id) {
                            ws_tab.update(cx, |w, cx| w.select_tab(tab, window, cx));
                        }
                    }),
            );

        let inputs = tab_view::TabInputs::from_workspace(self, cx);
        let index = self.active_tab.index();
        let content = if let Some(view) = &self.tab_views[index] {
            if view.read(cx).inputs != inputs {
                view.update(cx, |view, cx| {
                    view.inputs = inputs;
                    view.report_find_query = self.report_find_query.clone();
                    cx.notify();
                });
            }
            view.clone()
        } else {
            let workspace = cx.weak_entity();
            let view = cx.new(|_| StudyTabView::new(self, workspace, inputs));
            self.tab_views[index] = Some(view.clone());
            view
        };

        div()
            .id("study-workspace-root")
            .test_support()
            .key_context(CTX_STUDY_EXERCISE)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            // Study exercise keyboard shortcuts (`A`, `Enter`, `Z`, `N`, `D`, `T`, `P`, `1`–`4`).
            // This root carries the exercise key context on every tab, and a
            // review stays active behind the other tabs, so each handler acts
            // only while the card is on screen.
            .on_action(cx.listener(|this, _: &ShowAnswer, window, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    this.reveal_fsrs_card(cx);
                } else if this.practice_round.read(cx).round.is_some() {
                    this.submit_practice_round_item(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CheckOrContinue, window, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    if this.fsrs.read(cx).effective_revealed().is_none() {
                        if this.fsrs.read(cx).build_pending_answer().is_some() {
                            this.check_fsrs_answer(cx);
                        } else {
                            this.reveal_fsrs_card(cx);
                        }
                    }
                } else if this.practice_round.read(cx).round.is_some() {
                    if this
                        .practice_round
                        .read(cx)
                        .round
                        .as_ref()
                        .is_some_and(|r| r.result.is_some())
                    {
                        this.advance_or_mark_round(true, window, cx);
                    } else if this
                        .practice_round
                        .read(cx)
                        .build_pending_answer()
                        .is_some()
                    {
                        this.submit_practice_round_item(true, window, cx);
                    } else {
                        this.submit_practice_round_item(false, window, cx);
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &UndoCheckerStep, _, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    if let Some(c) = this.fsrs.as_mut(cx).checker.as_mut() {
                        c.undo_step();
                    }
                    this.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
                    cx.notify();
                } else if this.practice_round.read(cx).round.is_some() {
                    if let Some(c) = this.practice_round.as_mut(cx).checker.as_mut() {
                        c.undo_step();
                    }
                    this.practice_round
                        .update(cx, |state, cx| state.sync_visuals(cx));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CubeNoDouble, _, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    this.fsrs.as_mut(cx).selected_cube_offer = Some(CubeOfferAction::NoDouble);
                    cx.notify();
                } else if this.practice_round.read(cx).round.is_some() {
                    this.practice_round.as_mut(cx).selected_cube_offer =
                        Some(CubeOfferAction::NoDouble);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CubeDouble, _, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    this.fsrs.as_mut(cx).selected_cube_offer = Some(CubeOfferAction::Double);
                    cx.notify();
                } else if this.practice_round.read(cx).round.is_some() {
                    this.practice_round.as_mut(cx).selected_cube_offer =
                        Some(CubeOfferAction::Double);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CubeTake, _, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    this.fsrs.as_mut(cx).selected_cube_response = Some(CubeResponseAction::Take);
                    cx.notify();
                } else if this.practice_round.read(cx).round.is_some() {
                    this.practice_round.as_mut(cx).selected_cube_response =
                        Some(CubeResponseAction::Take);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &CubeDrop, _, cx| {
                if !this.is_review_board_active(cx) {
                    return;
                }
                if this.fsrs.read(cx).active {
                    this.fsrs.as_mut(cx).selected_cube_response = Some(CubeResponseAction::Drop);
                    cx.notify();
                } else if this.practice_round.read(cx).round.is_some() {
                    this.practice_round.as_mut(cx).selected_cube_response =
                        Some(CubeResponseAction::Drop);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &RateAgain, _, cx| {
                if this.is_review_board_active(cx) {
                    this.submit_fsrs_rating(Rating::Again, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RateHard, _, cx| {
                if this.is_review_board_active(cx) {
                    this.submit_fsrs_rating(Rating::Hard, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RateGood, _, cx| {
                if this.is_review_board_active(cx) {
                    this.submit_fsrs_rating(Rating::Good, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RateEasy, _, cx| {
                if this.is_review_board_active(cx) {
                    this.submit_fsrs_rating(Rating::Easy, cx);
                }
            }))
            // Splitter keyboard actions:
            // - In FSRS Review / Practice Round, the board sits on the left so Right grows it.
            // - In Flashcards browser, the preview sits on the right so Left grows it.
            .on_action(cx.listener(|this, _: &SplitterShrink, _, cx| {
                if this.is_review_board_active(cx) {
                    this.adjust_study_board_width(-24, cx);
                } else {
                    this.adjust_preview_width(24, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SplitterGrow, _, cx| {
                if this.is_review_board_active(cx) {
                    this.adjust_study_board_width(24, cx);
                } else {
                    this.adjust_preview_width(-24, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SplitterShrinkFast, _, cx| {
                if this.is_review_board_active(cx) {
                    this.adjust_study_board_width(-80, cx);
                } else {
                    this.adjust_preview_width(80, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SplitterGrowFast, _, cx| {
                if this.is_review_board_active(cx) {
                    this.adjust_study_board_width(80, cx);
                } else {
                    this.adjust_preview_width(-80, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SplitterMin, _, cx| {
                if this.is_review_board_active(cx) {
                    this.set_study_board_width(MIN_STUDY_BOARD_WIDTH, cx);
                } else {
                    this.set_preview_width(MIN_CARD_PREVIEW_WIDTH, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SplitterMax, _, cx| {
                if this.is_review_board_active(cx) {
                    this.set_study_board_width(MAX_STUDY_BOARD_WIDTH, cx);
                } else {
                    this.set_preview_width(MAX_CARD_PREVIEW_WIDTH, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SplitterReset, _, cx| {
                if this.is_review_board_active(cx) {
                    this.set_study_board_width(DEFAULT_STUDY_BOARD_WIDTH, cx);
                } else {
                    this.set_preview_width(DEFAULT_CARD_PREVIEW_WIDTH, cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, ev: &gpui_kit::MouseMoveEvent, _, cx| {
                if this.dragging_preview_splitter {
                    let dx = f32::from(ev.position.x) - this.preview_drag_start_x;
                    // Dragging left (dx < 0) widens the right preview pane; dragging right shrinks it.
                    let target =
                        (this.preview_drag_start_width as f32 - dx).round().max(0.0) as u32;
                    this.flashcards.as_mut(cx).preview_width =
                        clamp_preview_width_for_viewport(target, this.last_viewport_width);
                    cx.notify();
                } else if this.dragging_board_splitter {
                    let dx = f32::from(ev.position.x) - this.board_drag_start_x;
                    // Dragging right (dx > 0) widens the left board pane; dragging left shrinks it.
                    let target = (this.board_drag_start_width as f32 + dx).round().max(0.0) as u32;
                    this.study_board_width =
                        clamp_study_board_width_for_viewport(target, this.last_viewport_width);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| {
                    this.finish_splitter_drag(cx);
                }),
            )
            .on_mouse_up_out(
                gpui_kit::MouseButton::Left,
                cx.listener(|this, _: &gpui_kit::MouseUpEvent, _, cx| {
                    this.finish_splitter_drag(cx);
                }),
            )
            .v_flex()
            .flex_1()
            .size_full()
            .p(px(20.0))
            .gap(px(14.0))
            .bg(palette.bg)
            .child(div().h_flex().items_center().justify_between().child(
                div().text_page().text_color(palette.text).child(I18n::t(
                    locale,
                    "workspace",
                    "learning",
                )),
            ))
            .child(tab_bar)
            .when(
                self.active_tab == StudyTab::Reports && self.report_find_open,
                |root| root.child(self.render_report_find(palette, cx)),
            )
            .child(
                div()
                    .id("study-workspace-scroll-body")
                    .v_flex()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configure_app;
    use chrono::Utc;
    use gpui_kit::{WindowOptions, test::TestWindowExt};
    use neondojo::learning::{
        CardAnswer, CardQuestion, Deck, NextCard, Rating, RatingIntervals, RevealedCard,
        ReviewCounts, StudyDeck,
    };
    use neondojo::match_analysis::{AnalyzedGame, Decision};
    use neondojo::match_assessment::{
        Assessment, AssessmentJob, AssessmentState, AssessmentStatus, Availability, KeyDecision,
        Topic, TopicName, Training,
    };
    use neondojo::model::Position;
    use neondojo::play::{PlayEngine, PlayMode, PlayPhase, PlayReview, PlaySession};
    use neondojo::recurring_mistakes::{MistakeGroup, MistakeKind, MistakeRates};
    use neondojo::study::StudyReportSummary;
    use neondojo_rules::backgammon::initial_board;
    use std::sync::{Arc, Mutex};

    use self::common::{
        CARD_SELECTION_LIMIT, CardSelectionSet, SelectedCardMeta, clamp_new_cards_per_day,
        parse_and_clamp_new_cards_per_day,
    };
    use self::flashcards::group_decks;
    use self::fsrs_review::FsrsIdempotencyTracker;
    use self::overview::{
        OverviewCardsInput, OverviewMistakesInput, RecommendedStudyAction, default_study_player,
        rank_mistake_groups, recommend_study_action,
    };
    use self::reports::{
        StudyReportGroup, format_evidence_ref_chip, group_study_reports, parse_evidence_ref,
    };

    // The closed pool makes the real facade finish every read/write with a database
    // error. The GPUI test decides exactly when each completion reaches the workspace.
    pub(super) struct TestStudyBackend(pub(super) BackendFacade);
    impl gpui_kit::Global for TestStudyBackend {}

    #[gpui_kit::test]
    fn finder_waits_until_the_active_deck_transfer_releases_the_picker(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.background_executor().allow_parking());
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
        cx.update_window(window, |_, _, cx| {
            use crate::deck_documents::DeckDocuments;
            cx.set_global(TestStudyBackend(facade));
            cx.set_global(DeckDocuments {
                paths: vec![PathBuf::from("finder.apkg")],
                ..Default::default()
            });
            study.update(cx, |ws, cx| {
                assert!(ws.begin_deck_transfer(cx));
                assert!(!ws.begin_deck_transfer(cx));
                ws.import_pending_documents(cx);
                assert_eq!(cx.global::<DeckDocuments>().paths.len(), 1);
                ws.finish_deck_transfer(cx);
                assert!(cx.global::<DeckDocuments>().paths.is_empty());
                assert!(ws.flashcards.read(cx).transfer_busy);
            });
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn filters_preserve_metadata_and_review_actions_release_the_card_on_failure(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.background_executor().allow_parking());
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
        let (metadata, cards) = cx
            .update_window(window, |_, window, cx| {
                cx.set_global(TestStudyBackend(facade));
                study.update(cx, |ws, cx| {
                    ws.initialized_backend = true;
                    ws.select_tab(StudyTab::Flashcards, window, cx);
                    ws.flashcards.as_mut(cx).filters.player = "Alice".into();
                    ws.load_cards_only(cx);
                    assert!(
                        ws.flashcards.read(cx).cards_loading
                            && ws.flashcards.read(cx).decks_loading
                    );
                    (
                        ws.decks_load_task.take().unwrap(),
                        ws.cards_load_task.take().unwrap(),
                    )
                })
            })
            .unwrap();
        metadata.await;
        cards.await;
        cx.update(|cx| {
            let ws = study.read(cx);
            let cards = ws.flashcards.read(cx);
            assert!(!cards.decks_loading && !cards.cards_loading);
            assert!(cards.decks_error.is_some() && cards.cards_error.is_some());
        });
        cx.update(|cx| {
            study.update(cx, |ws, cx| {
                ws.fsrs.update(cx, |review, cx| {
                    review.active = true;
                    review.deck_id = Some(Uuid::new_v4());
                    review.apply_next_card(
                        NextCard {
                            card: Some(study_card_question("cube_offer")),
                            counts: ReviewCounts {
                                total: 1,
                                due: 1,
                                new: 0,
                                new_available: 0,
                            },
                            active_attempt: None,
                        },
                        None,
                        cx,
                    );
                    review.selected_cube_offer = Some(CubeOfferAction::Double);
                });
            })
        });
        for reveal_first in [true, false] {
            let action = cx
                .update_window(window, |_, window, cx| {
                    let generation = study.read(cx).fsrs_action_gen;
                    window.focus(&study.read(cx).focus_handle.clone(), cx);
                    window.render_frame(cx);
                    let shortcuts = if reveal_first {
                        ["a", "enter"]
                    } else {
                        ["enter", "a"]
                    };
                    for shortcut in shortcuts {
                        window.press(shortcut, cx);
                    }
                    study.update(cx, |ws, cx| {
                        assert!(ws.fsrs.read(cx).busy);
                        assert_eq!(ws.fsrs_action_gen, generation + 1);
                        ws.fsrs_action_task.take().unwrap()
                    })
                })
                .unwrap();
            action.await;
            cx.update(|cx| {
                let review = study.read(cx).fsrs.read(cx);
                assert!(!review.busy && review.error.is_some());
                assert!(review.effective_revealed().is_none());
            });
        }
    }

    /// A review keeps running behind the other tabs. Its shortcuts must not
    /// check, reveal or grade the card while it is off screen: a grade moves
    /// the card's FSRS schedule and cannot be undone.
    #[gpui_kit::test]
    async fn review_shortcuts_reach_the_card_only_on_the_flashcards_tab(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        const OTHER_TABS: [StudyTab; 4] = [
            StudyTab::Overview,
            StudyTab::Reports,
            StudyTab::Mistakes,
            StudyTab::History,
        ];
        cx.update(|cx| cx.background_executor().allow_parking());
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
        let grade = cx
            .update_window(window, |_, window, cx| {
                cx.set_global(TestStudyBackend(facade));
                let card_id = study.update(cx, |ws, cx| {
                    ws.initialized_backend = true;
                    ws.select_tab(StudyTab::Flashcards, window, cx);
                    let card = study_card_question("cube_offer");
                    let card_id = card.id;
                    ws.fsrs.update(cx, |review, cx| {
                        review.active = true;
                        review.deck_id = Some(Uuid::new_v4());
                        review.apply_next_card(
                            NextCard {
                                card: Some(card),
                                counts: ReviewCounts {
                                    total: 1,
                                    due: 1,
                                    new: 0,
                                    new_available: 0,
                                },
                                active_attempt: None,
                            },
                            None,
                            cx,
                        );
                        review.selected_cube_offer = Some(CubeOfferAction::Double);
                    });
                    card_id
                });
                let generation = study.read(cx).fsrs_action_gen;
                // Presses the keys on every other tab: first with the focus
                // where the click on the tab left it, then on the Study root.
                let press_off_screen = |keys: &[&str], window: &mut Window, cx: &mut App| {
                    for tab in OTHER_TABS {
                        window.click(tab.element_id(), cx);
                        window.render_frame(cx);
                        assert_eq!(study.read(cx).active_tab, tab);
                        for on_root in [false, true] {
                            if on_root {
                                window.focus(&study.read(cx).focus_handle.clone(), cx);
                                window.render_frame(cx);
                            }
                            for key in keys {
                                window.press(key, cx);
                            }
                        }
                        let ws = study.read(cx);
                        let review = ws.fsrs.read(cx);
                        assert!(review.active && !review.busy, "{tab:?}");
                        assert_eq!(ws.fsrs_action_gen, generation, "{tab:?}");
                        assert!(ws.fsrs_action_task.is_none(), "{tab:?}");
                        assert!(
                            matches!(review.selected_cube_offer, Some(CubeOfferAction::Double)),
                            "{tab:?}"
                        );
                    }
                };
                // An unanswered card: no check, no reveal, no changed answer.
                press_off_screen(&["a", "enter", "n"], window, cx);
                assert!(study.read(cx).fsrs.read(cx).effective_revealed().is_none());

                // A revealed card accepts a grade, but only where it is shown.
                study.update(cx, |ws, cx| {
                    ws.fsrs.update(cx, |review, cx| {
                        review.apply_revealed(
                            RevealedCard {
                                card_id,
                                version: 1,
                                session_id: Uuid::new_v4(),
                                answer: CardAnswer {
                                    solution: None,
                                    notes: String::new(),
                                    tags: vec![],
                                    played: String::new(),
                                },
                                intervals: RatingIntervals {
                                    again: 600,
                                    hard: 3600,
                                    good: 86400,
                                    easy: 345600,
                                },
                            },
                            cx,
                        )
                    });
                });
                assert!(study.read(cx).fsrs.read(cx).can_submit_rating());
                press_off_screen(&["1", "2", "3", "4", "enter", "a"], window, cx);

                window.click(StudyTab::Flashcards.element_id(), cx);
                window.focus(&study.read(cx).focus_handle.clone(), cx);
                window.render_frame(cx);
                window.press("3", cx);
                study.update(cx, |ws, cx| {
                    assert!(ws.fsrs.read(cx).busy);
                    assert_eq!(ws.fsrs_action_gen, generation + 1);
                    ws.fsrs_action_task.take().unwrap()
                })
            })
            .unwrap();
        grade.await;
        cx.update(|cx| {
            let review = study.read(cx).fsrs.read(cx);
            assert!(!review.busy && review.error.is_some());
        });
    }

    #[gpui_kit::test]
    fn study_reuses_the_visible_history_tab_when_flashcard_metadata_changes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let (history, initial) = cx
            .update_window(window, |_, window, cx| {
                study.update(cx, |ws, cx| ws.select_tab(StudyTab::History, window, cx));
                window.draw(cx).clear(cx);
                let history = study.read(cx).tab_views[StudyTab::History.index()]
                    .as_ref()
                    .unwrap()
                    .clone();
                let initial = history.read(cx).renders;
                assert!(initial > 0);
                window.reset_layout_stats();
                (history, initial)
            })
            .unwrap();
        cx.update(|cx| {
            study.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).decks_loading = true;
                cx.notify();
            })
        });
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(history.read(cx).renders, initial);
            assert!(window.layout_stats().views_reused > 0);
            study.update(cx, |ws, cx| {
                ws.history.as_mut(cx).loading = true;
                cx.notify();
            });
            window.draw(cx).clear(cx);
            assert!(history.read(cx).renders > initial);
        })
        .unwrap();
    }

    #[test]
    fn clamps_new_cards_per_day_to_zero_through_1000() {
        assert_eq!(clamp_new_cards_per_day(-50), 0);
        assert_eq!(clamp_new_cards_per_day(0), 0);
        assert_eq!(clamp_new_cards_per_day(25), 25);
        assert_eq!(clamp_new_cards_per_day(1000), 1000);
        assert_eq!(clamp_new_cards_per_day(5000), 1000);

        assert_eq!(parse_and_clamp_new_cards_per_day(" -10 "), Some(0));
        assert_eq!(parse_and_clamp_new_cards_per_day("42"), Some(42));
        assert_eq!(parse_and_clamp_new_cards_per_day("9999"), Some(1000));
        assert_eq!(parse_and_clamp_new_cards_per_day(""), None);
        assert_eq!(parse_and_clamp_new_cards_per_day("abc"), None);
    }

    #[test]
    fn overview_recommender_prioritizes_due_deck_then_significant_mistake_group() {
        let deck = StudyDeck {
            id: Uuid::new_v4(),
            name: "Endgames".into(),
        };
        assert_eq!(
            recommend_study_action(
                OverviewCardsInput::Ready { deck: Some(&deck) },
                OverviewMistakesInput::ChoosePlayer
            ),
            RecommendedStudyAction::Deck {
                deck_id: deck.id,
                deck_name: "Endgames".into(),
            }
        );

        let small = MistakeGroup {
            game_plan: GamePlan::Opening,
            mistake_kind: MistakeKind::Checker,
            count: 5,
            match_count: 3,
            total_loss: 1.5,
            rates: Some(MistakeRates {
                decision_count: 12,
                error_rate: 0.4,
                loss_per_100: 12.5,
                small_sample: true,
                trend: None,
            }),
        };
        let major = MistakeGroup {
            game_plan: GamePlan::Priming,
            mistake_kind: MistakeKind::MissedDouble,
            count: 14,
            match_count: 5,
            total_loss: 2.8,
            rates: Some(MistakeRates {
                decision_count: 45,
                error_rate: 0.31,
                loss_per_100: 6.2,
                small_sample: false,
                trend: None,
            }),
        };
        let groups = [small, major];
        let ranked = rank_mistake_groups(&groups);
        assert_eq!(ranked[0].game_plan, GamePlan::Priming);
        assert!(matches!(
            recommend_study_action(
                OverviewCardsInput::Ready { deck: None },
                OverviewMistakesInput::Ready {
                    group: ranked.first().copied()
                }
            ),
            RecommendedStudyAction::Mistake {
                game_plan: GamePlan::Priming,
                mistake_kind: MistakeKind::MissedDouble,
                ..
            }
        ));

        assert_eq!(
            default_study_player("alice", &["Bob".into(), "Alice".into()]),
            "Alice"
        );
        assert_eq!(
            default_study_player("alice", &["Alice".into(), "alice".into()]),
            ""
        );
    }

    #[test]
    fn enforces_200_card_cross_page_selection_cap() {
        let mut sel = CardSelectionSet::default();
        let make_meta = |n: u128| SelectedCardMeta {
            id: Uuid::from_u128(n),
            version: 1,
            tags_version: 1,
            deck_ids: Vec::new(),
        };

        let batch: Vec<_> = (1..=250).map(make_meta).collect();
        let added = sel.select_batch(batch);
        assert_eq!(added, CARD_SELECTION_LIMIT);
        assert_eq!(sel.len(), 200);
        assert!(sel.cap_hit());

        // Toggling a 201st card is rejected cleanly
        assert!(!sel.toggle(make_meta(999)));
        assert_eq!(sel.len(), 200);
        assert!(sel.cap_hit());

        // Deselecting one allows adding another
        assert!(!sel.toggle(make_meta(1)));
        assert_eq!(sel.len(), 199);
        assert!(!sel.cap_hit());
        assert!(sel.toggle(make_meta(999)));
        assert_eq!(sel.len(), 200);
    }

    #[test]
    fn fsrs_idempotency_reuses_request_id_on_retry_and_rotates_on_change() {
        let mut tracker = FsrsIdempotencyTracker::default();
        let session_a = Uuid::new_v4();
        let session_b = Uuid::new_v4();

        let first = tracker.grade_request_id(session_a, Rating::Good);
        let retry_same = tracker.grade_request_id(session_a, Rating::Good);
        assert_eq!(
            first, retry_same,
            "retry for same session+rating reuses UUID"
        );

        let diff_rating = tracker.grade_request_id(session_a, Rating::Hard);
        assert_ne!(first, diff_rating, "changing rating mints new UUID");

        let diff_session = tracker.grade_request_id(session_b, Rating::Hard);
        assert_ne!(diff_rating, diff_session, "changing session mints new UUID");

        let card_id = Uuid::new_v4();
        let att1 = tracker.attempt_request_id(card_id, 2);
        let att2 = tracker.attempt_request_id(card_id, 2);
        let att3 = tracker.attempt_request_id(card_id, 3);
        assert_eq!(att1, att2);
        assert_ne!(att1, att3);

        tracker.reset();
        let after_reset = tracker.grade_request_id(session_b, Rating::Hard);
        assert_ne!(diff_session, after_reset);
    }

    #[test]
    fn groups_decks_hierarchically_and_filters_preserving_active_deck() {
        let now = Utc::now();
        let mk = |name: &str| Deck {
            id: Uuid::new_v4(),
            name: name.into(),
            version: 1,
            card_count: 5,
            due_count: 2,
            review_due_count: 1,
            new_count: 1,
            today_due_count: 2,
            created_at: now,
        };
        let decks = vec![
            mk("Cube::Blitz"),
            mk("General"),
            mk("Cube::Holding"),
            mk("Endgame::Bearoff::2-checker"),
        ];
        let grouped = group_decks(&decks, "", None);
        assert_eq!(grouped[0].path, "");
        assert_eq!(grouped[0].decks[0].1, "General");
        assert_eq!(grouped[1].path, "Cube");
        assert_eq!(grouped[1].decks.len(), 2);
        assert_eq!(grouped[2].path, "Endgame › Bearoff");

        let filtered = group_decks(&decks, "bearoff", Some(decks[1].id));
        assert_eq!(
            filtered.len(),
            2,
            "kept deck + matching deck remain visible"
        );
    }

    #[test]
    fn parses_assessment_evidence_refs_and_groups_money_sessions() {
        assert_eq!(parse_evidence_ref("2:14"), Some((2, 14)));
        assert_eq!(parse_evidence_ref("3.7"), Some((3, 7)));
        assert_eq!(parse_evidence_ref("0:5"), None);
        assert_eq!(parse_evidence_ref("bad"), None);
        assert_eq!(format_evidence_ref_chip("2:14"), "2.14");

        let now = Utc::now();
        let money_session = Uuid::new_v4();
        let mk_rep =
            |session_id: Uuid, match_length: i32, game_no: Option<i32>| StudyReportSummary {
                id: Uuid::new_v4(),
                session_id,
                session_scores: vec![3, 1],
                money_session_ended: false,
                library_match_id: None,
                game_no,
                name: "Alice · GNUbg".into(),
                engine_id: "gnubg".into(),
                bot_name: "GNUbg".into(),
                created_at: now,
                updated_at: now,
                human_player: 0,
                human_name: "Alice".into(),
                match_length,
                scores: vec![1, 0],
                play_mode: "coach".into(),
                first_attempt_rating: Some(5.2),
                assisted: false,
                analysis_plies: 3,
                has_assessment: false,
            };
        let list = vec![
            mk_rep(money_session, 0, Some(2)),
            mk_rep(Uuid::new_v4(), 7, None),
            mk_rep(money_session, 0, Some(1)),
        ];
        let groups = group_study_reports(&list);
        assert_eq!(groups.len(), 2);
        match &groups[0] {
            StudyReportGroup::MoneySession { reports, .. } => {
                assert_eq!(reports.len(), 2);
                assert_eq!(reports[0].game_no, Some(1));
                assert_eq!(reports[1].game_no, Some(2));
            }
            _ => panic!("expected grouped money session first"),
        }
    }

    fn study_card_question(kind: &str) -> CardQuestion {
        CardQuestion {
            id: Uuid::new_v4(),
            version: 1,
            kind: kind.into(),
            position: None,
            players: Default::default(),
            prompt: String::new(),
            source: None,
            due_at: Utc::now(),
            review_count: 0,
            tags_version: 1,
            stability: None,
            difficulty: None,
            last_review: None,
            game_plan: None,
        }
    }

    #[test]
    fn study_analysis_links_distinguish_checker_and_cube_on_the_same_move() {
        let mut card = study_card_question("checker");
        let pid = Uuid::new_v4();
        card.source = Some(neondojo::learning::CardSource {
            xg2anki: None,
            kind: "native".into(),
            job_id: None,
            analysis_id: None,
            imported_analysis_id: None,
            match_id: Uuid::new_v4(),
            position_id: Some(pid),
            game_no: 3,
            decision_no: Some(5),
        });
        assert!(
            matches!(common::AnalysisLink::from_card(&card).unwrap().event(),
            WorkspaceEvent::OpenMatchInAnalysis {position_id:Some(id), decision_no:None, game_no:Some(3),..} if id == pid)
        );
        card.kind = "cube_offer".into();
        assert!(matches!(
            common::AnalysisLink::from_card(&card).unwrap().event(),
            WorkspaceEvent::OpenMatchInAnalysis {
                position_id: None,
                decision_no: Some(5),
                game_no: Some(3),
                ..
            }
        ));
    }

    fn cube_practice_round(kind: &str) -> neondojo::learning::PracticeRound {
        use neondojo::learning::{PracticeRound, RoundSummary};
        PracticeRound {
            id: Uuid::new_v4(),
            version: 1,
            pass: 1,
            index: 0,
            total: 1,
            transfer: false,
            missing: false,
            marked: false,
            card: Some(study_card_question(kind)),
            result: None,
            summary: RoundSummary {
                errors: 0,
                correct: 0,
                revealed: 0,
                skipped: 0,
                retry_count: 0,
            },
        }
    }

    #[gpui_kit::test]
    fn recurring_mistake_cube_radios_keep_the_answer_pending(cx: &mut gpui_kit::TestAppContext) {
        use neondojo::recurring_mistakes::{MistakePracticeQuestion, MistakeReference};

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-mistakes", cx);
            let modal = study.update(cx, |ws, cx| {
                ws.launch_mistake_practice(GamePlan::Opening, MistakeKind::MissedDouble, window, cx)
            });
            for (kind, group, labels) in [
                ("cube_offer", "study-cube-offer", ["No double", "Double"]),
                ("cube_response", "study-cube-response", ["Take", "Pass"]),
            ] {
                modal.update(cx, |s, cx| {
                    s.items = vec![MistakePracticeQuestion {
                        reference: MistakeReference {
                            job_id: Some(Uuid::new_v4()),
                            imported_analysis_id: None,
                            game_no: 1,
                            decision_no: 1,
                        },
                        kind: kind.into(),
                        position: Position {
                            cube_enabled: Some(true),
                            id: Uuid::new_v4(),
                            match_uuid: Uuid::new_v4(),
                            ordinal: 1,
                            game_no: 1,
                            ply: 1,
                            player: 0,
                            dice: vec![],
                            board: initial_board().to_vec(),
                            position_id: "4HPwATDgc/ABMA".into(),
                            gnubg_match_id: "cAgAAAAAAAAA".into(),
                            notation: String::new(),
                        },
                        players: ["White".into(), "Black".into()],
                        engine: "gnubg".into(),
                        plies: Some(2),
                        depth: None,
                        method: None,
                        source: None,
                    }];
                    s.load_current_question(None, cx);
                    cx.notify();
                });
                window.render_frame(cx);
                assert!(modal.read(cx).build_pending_answer().is_none());
                for label in labels {
                    assert_eq!(
                        window.within(group).find_by_label(label).checked(),
                        Some(false)
                    );
                }
                for (index, label) in labels.into_iter().enumerate() {
                    window.within(group).click(index, cx);
                    window.render_frame(cx);
                    assert_eq!(
                        window.within(group).find_by_label(label).checked(),
                        Some(true)
                    );
                    let state = modal.read(cx);
                    assert!(matches!(
                        (label, state.build_pending_answer()),
                        (
                            "No double",
                            Some(PracticeAnswer::CubeOffer {
                                action: CubeOfferAction::NoDouble
                            })
                        ) | (
                            "Double",
                            Some(PracticeAnswer::CubeOffer {
                                action: CubeOfferAction::Double
                            })
                        ) | (
                            "Take",
                            Some(PracticeAnswer::CubeResponse {
                                action: CubeResponseAction::Take
                            })
                        ) | (
                            "Pass",
                            Some(PracticeAnswer::CubeResponse {
                                action: CubeResponseAction::Drop
                            })
                        )
                    ));
                    assert!(state.attempt.is_none() && state.revealed.is_none());
                }
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn cube_answer_radios_follow_clicks_and_shortcuts_in_both_reviews(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-flashcards", cx);
            for fsrs in [true, false] {
                for (kind, group, labels, keys) in [
                    (
                        "cube_offer",
                        "study-cube-offer",
                        ["No double", "Double"],
                        ["n", "d"],
                    ),
                    (
                        "cube_response",
                        "study-cube-response",
                        ["Take", "Pass"],
                        ["t", "p"],
                    ),
                ] {
                    study.update(cx, |ws, cx| {
                        let round = cube_practice_round(kind);
                        ws.fsrs.as_mut(cx).active = fsrs;
                        if fsrs {
                            ws.fsrs.update(cx, |state, cx| {
                                state.apply_next_card(
                                    NextCard {
                                        card: round.card,
                                        counts: ReviewCounts {
                                            total: 1,
                                            due: 1,
                                            new: 0,
                                            new_available: 0,
                                        },
                                        active_attempt: None,
                                    },
                                    None,
                                    cx,
                                )
                            });
                        } else {
                            ws.practice_round
                                .update(cx, |state, cx| state.apply_round(round, None, window, cx));
                        }
                        window.focus(&ws.focus_handle, cx);
                        cx.notify();
                    });
                    window.render_frame(cx);
                    for label in labels {
                        assert_eq!(
                            window.within(group).find_by_label(label).checked(),
                            Some(false)
                        );
                    }
                    for (index, label) in labels.into_iter().enumerate() {
                        window.within(group).click(index, cx);
                        window.render_frame(cx);
                        assert_eq!(
                            window.within(group).find_by_label(label).checked(),
                            Some(true)
                        );
                    }
                    for (key, label) in keys.into_iter().zip(labels) {
                        window.press(key, cx);
                        assert_eq!(
                            window.within(group).find_by_label(label).checked(),
                            Some(true)
                        );
                    }
                    let ws = study.read(cx);
                    let answer = if fsrs {
                        assert!(ws.fsrs.read(cx).effective_revealed().is_none());
                        ws.fsrs.read(cx).build_pending_answer()
                    } else {
                        assert!(
                            ws.practice_round
                                .read(cx)
                                .round
                                .as_ref()
                                .unwrap()
                                .result
                                .is_none()
                        );
                        ws.practice_round.read(cx).build_pending_answer()
                    };
                    assert!(matches!(
                        (kind, answer),
                        (
                            "cube_offer",
                            Some(PracticeAnswer::CubeOffer {
                                action: CubeOfferAction::Double
                            })
                        ) | (
                            "cube_response",
                            Some(PracticeAnswer::CubeResponse {
                                action: CubeResponseAction::Drop
                            })
                        )
                    ));
                }
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn practice_round_confidence_and_diagnosis_are_optional(cx: &mut gpui_kit::TestAppContext) {
        use super::fsrs_review::RoundDiagnosis;
        use neondojo::learning::RoundResult;

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-flashcards", cx);
            study.update(cx, |ws, cx| {
                ws.practice_round.as_mut(cx).round = Some(cube_practice_round("cube_offer"));
                cx.notify();
            });
            window.render_frame(cx);
            for (index, label) in ["Sure", "Unsure"].into_iter().enumerate() {
                assert_eq!(
                    window
                        .within("round-confidence")
                        .find_by_label(label)
                        .checked(),
                    Some(false)
                );
                window.within("round-confidence").click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window
                        .within("round-confidence")
                        .find_by_label(label)
                        .checked(),
                    Some(true)
                );
                assert_eq!(
                    study.read(cx).practice_round.read(cx).confidence,
                    Some(index == 0)
                );
            }
            study.update(cx, |ws, cx| {
                let mut practice = ws.practice_round.as_mut(cx);
                let confidence = practice.confidence;
                let round = practice.round.as_mut().unwrap();
                assert!(round.result.is_none());
                round.result = Some(RoundResult {
                    answer: CardAnswer {
                        solution: None,
                        notes: String::new(),
                        tags: vec![],
                        played: String::new(),
                    },
                    evaluation: None,
                    submitted: None,
                    confidence,
                });
                drop(practice);
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                window
                    .within("round-diagnosis")
                    .find_by_label("No diagnosis")
                    .checked(),
                Some(true)
            );
            for (index, label, diagnosis) in [
                (1usize, "Missed pattern", Some(RoundDiagnosis::Pattern)),
                (2, "Unclear principle", Some(RoundDiagnosis::Principle)),
                (3, "Calculation", Some(RoundDiagnosis::Calculation)),
                (0, "No diagnosis", None),
            ] {
                window.within("round-diagnosis").click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window
                        .within("round-diagnosis")
                        .find_by_label(label)
                        .checked(),
                    Some(true)
                );
                assert_eq!(study.read(cx).practice_round.read(cx).diagnosis, diagnosis);
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn manage_deck_picker_updates_rename_and_disarms_delete(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let picker = "manage-deck-picker";
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| {
                ws.flashcards.as_mut(cx).decks = ["Blitz", "Holding", "Race", "Opening", "Bearoff"]
                    .map(|name| Deck {
                        id: Uuid::new_v4(),
                        name: name.into(),
                        version: 1,
                        card_count: 1,
                        due_count: 0,
                        review_due_count: 0,
                        new_count: 0,
                        today_due_count: 0,
                        created_at: Utc::now(),
                    })
                    .into();
                ws.open_deck_management(window, cx);
            });
            window.render_frame(cx);
            assert_eq!(window.find("deck-rename-input").value(), Some("Blitz"));
            window.click("deck-delete-arm", cx);
            assert!(window.find("deck-delete-confirm").visible());
            window.click(picker, cx);
            window.input("bear", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(picker).value(),
                Some("Bearoff (1 card in deck)")
            );
            assert_eq!(window.find("deck-rename-input").value(), Some("Bearoff"));
            assert!(window.try_find("deck-delete-confirm").is_none());
            assert!(window.find("deck-delete-arm").visible());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn batch_deck_picker_uses_eligible_destinations(cx: &mut gpui_kit::TestAppContext) {
        let picker = "batch-deck-picker";
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-flashcards", cx);
            study.read(cx).flashcards.clone().update(cx, |cards, cx| {
                cards.decks = ["Source", "Holding", "Race", "Opening", "Bearoff"]
                    .map(|name| Deck {
                        id: Uuid::new_v4(),
                        name: name.into(),
                        version: 1,
                        card_count: 1,
                        due_count: 0,
                        review_due_count: 0,
                        new_count: 0,
                        today_due_count: 0,
                        created_at: Utc::now(),
                    })
                    .into();
                let source = cards.decks[0].id;
                cards.selected_deck = source.to_string();
                cards.selection.toggle(common::SelectedCardMeta {
                    id: Uuid::new_v4(),
                    version: 1,
                    tags_version: 1,
                    deck_ids: vec![source],
                });
                cx.notify();
            });
            window.render_frame(cx);
            window.click("cards-batch-move", cx);
            let radios = window
                .within(picker)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 4);
            assert!(
                radios
                    .iter()
                    .all(|radio| radio.label() != Some("Source (1 card in deck)"))
            );
            assert_eq!(
                window
                    .within(picker)
                    .find_by_label("Holding (1 card in deck)")
                    .checked(),
                Some(true)
            );
            window.within(picker).click(3usize, cx);
            assert_eq!(
                window
                    .within(picker)
                    .find_by_label("Bearoff (1 card in deck)")
                    .checked(),
                Some(true)
            );
            window.click("batch-cancel", cx);
            window.click("cards-batch-add", cx);
            assert_eq!(window.find(picker).value(), Some("Source (1 card in deck)"));
            window.click(picker, cx);
            window.input("race", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(picker).value(), Some("Race (1 card in deck)"));
            assert_eq!(study.read(cx).flashcards.read(cx).selection.len(), 1);
            window.click("batch-cancel", cx);
            study.read(cx).flashcards.clone().update(cx, |cards, cx| {
                cards.decks.clear();
                cards.selected_deck = ALL_CARDS_DECK.into();
                cx.notify();
            });
            window.render_frame(cx);
            window.click("cards-batch-add", cx);
            assert_eq!(window.find("batch-confirm").disabled(), Some(true));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn transfer_radios_set_up_a_round_without_starting_it(cx: &mut gpui_kit::TestAppContext) {
        use neondojo::learning::CardKind;

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-flashcards", cx);
            window.click("flashcards-study-tools", cx);
            window.render_frame(cx);
            let groups = [
                ("transfer-stage-group", "Baseline", 1usize, "Follow-up"),
                ("transfer-plan-group", "Opening", 5, "Anchoring"),
                ("transfer-kind-group", "Checker play", 2, "Take / pass"),
            ];
            for (group, initial, index, _) in groups {
                assert_eq!(
                    window.within(group).find_by_label(initial).checked(),
                    Some(true)
                );
                window.within(group).click(index, cx);
                window.render_frame(cx);
            }
            window.within("transfer-stage-group").click(1usize, cx);
            window.click("flashcards-study-tools", cx);
            window.click("flashcards-study-tools", cx);
            window.render_frame(cx);
            for (group, initial, _, selected) in groups {
                assert_eq!(
                    window.within(group).find_by_label(initial).checked(),
                    Some(false)
                );
                assert_eq!(
                    window.within(group).find_by_label(selected).checked(),
                    Some(true)
                );
            }
            let practice = study.read(cx).practice_round.read(cx);
            assert!(practice.transfer_follow_up);
            assert_eq!(practice.transfer_game_plan, GamePlan::Anchoring);
            assert_eq!(practice.transfer_kind, CardKind::CubeResponse);
            assert!(!practice.loading);
            assert!(practice.round.is_none());
            window.within("transfer-stage-group").click(0usize, cx);
            assert!(!study.read(cx).practice_round.read(cx).transfer_follow_up);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn anki_deck_sync_switch_reflects_the_selected_decks_profile(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("study-tab-flashcards", cx);
            let switch = "deck-auto-sync-toggle";
            assert!(window.try_find(switch).is_none());
            let deck_id = Uuid::new_v4();
            for linked in [false, true] {
                study.update(cx, |ws, cx| {
                    ws.flashcards.update(cx, |state, _| {
                        state.selected_deck = deck_id.to_string();
                        state.deck_auto_sync = Some(neondojo::learning::AutoSyncSettings {
                            profile: linked.then(|| "Practice".into()),
                            ..Default::default()
                        });
                    });
                    cx.notify();
                });
                window.render_frame(cx);
                let control = window.find(switch);
                assert_eq!(control.checked(), Some(linked));
                assert_eq!(control.label(), Some("Sync reviews automatically"));
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn flashcard_filter_radios_combine_and_clear_independently(cx: &mut gpui_kit::TestAppContext) {
        use neondojo::learning::{CardKind, CardReviewState};

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-flashcards", cx);
            window.click("card-filter-advanced-toggle", cx);
            window.render_frame(cx);
            let groups = [
                ("card-kind-group", "All card types", 3usize, "Take / pass"),
                ("card-status-group", "Any review status", 2, "Due"),
                ("card-plan-group", "Any", 6, "Anchoring"),
            ];
            for (group, initial, index, selected) in groups {
                assert_eq!(
                    window.within(group).find_by_label(initial).checked(),
                    Some(true)
                );
                study.update(cx, |ws, cx| ws.flashcards.as_mut(cx).page = 3);
                window.within(group).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label(selected).checked(),
                    Some(true)
                );
                assert_eq!(study.read(cx).flashcards.read(cx).page, 1);
            }
            let cards = study.read(cx).flashcards.read(cx);
            let query = cards.filters.to_query(
                &cards.selected_deck,
                cards.page,
                Some(cards.page_size as i64),
            );
            assert_eq!(query.kind, Some(CardKind::CubeResponse));
            assert_eq!(query.status, Some(CardReviewState::Due));
            assert_eq!(query.game_plan, Some(GamePlan::Anchoring));

            window.click("card-filter-advanced-toggle", cx);
            window.click("filter-chip-remove-status", cx);
            window.click("card-filter-advanced-toggle", cx);
            window.render_frame(cx);
            for (group, checked) in [
                ("card-kind-group", "Take / pass"),
                ("card-status-group", "Any review status"),
                ("card-plan-group", "Anchoring"),
            ] {
                assert_eq!(
                    window.within(group).find_by_label(checked).checked(),
                    Some(true)
                );
            }
            window.click(
                gpui_kit::ElementId::NamedChild(
                    std::sync::Arc::new("card-applied-filters".into()),
                    "filter-chips-clear-all".into(),
                ),
                cx,
            );
            window.render_frame(cx);
            for (group, initial, _, _) in groups {
                assert_eq!(
                    window.within(group).find_by_label(initial).checked(),
                    Some(true)
                );
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn recurring_mistake_game_plan_radios_follow_filter_and_chip(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-mistakes", cx);
            window.render_frame(cx);
            let group = "mistakes-plan-group";
            let chip = "filter-chip-remove-plan";
            assert_eq!(
                window.within(group).find_by_label("Any").checked(),
                Some(true)
            );
            for (index, &plan) in common::ALL_GAME_PLANS.iter().enumerate() {
                window.within(group).click(index + 1, cx);
                window.render_frame(cx);
                let label = game_plan_label(current_locale(cx), plan);
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
                assert_eq!(study.read(cx).mistakes.read(cx).game_plan, Some(plan));
                assert!(window.find(chip).visible());
            }
            window.within(group).click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(study.read(cx).mistakes.read(cx).game_plan, None);
            assert!(window.try_find(chip).is_none());
            window.within(group).click(1usize, cx);
            window.click(chip, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label("Any").checked(),
                Some(true)
            );
            assert_eq!(study.read(cx).mistakes.read(cx).game_plan, None);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn independent_only_checkboxes_share_the_saved_study_filter(cx: &mut gpui_kit::TestAppContext) {
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            let mut state = LocalUiState::default();
            state.study.independent_only = true;
            configure_app(state, false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            let overview = "study-overview-independent-toggle";
            let mistakes = "mistakes-independent-toggle";
            let remove = "filter-chip-remove-independent";
            window.render_frame(cx);
            assert_eq!(window.find(overview).checked(), Some(true));
            window.click(overview, cx);
            assert!(!cx.global::<LocalUiState>().study.independent_only);
            window.click("study-tab-mistakes", cx);
            window.render_frame(cx);
            assert_eq!(window.find(mistakes).checked(), Some(false));
            assert!(window.try_find(remove).is_none());
            window.click(mistakes, cx);
            window.render_frame(cx);
            assert!(window.find(remove).visible());
            assert!(cx.global::<LocalUiState>().study.independent_only);
            assert_eq!(
                study
                    .read(cx)
                    .mistake_group_query(GamePlan::Opening, MistakeKind::Checker, cx)
                    .independent_only,
                Some(true)
            );
            window.click("study-tab-overview", cx);
            window.render_frame(cx);
            assert_eq!(window.find(overview).checked(), Some(true));
            window.click("study-tab-mistakes", cx);
            window.click(remove, cx);
            window.render_frame(cx);
            assert_eq!(window.find(mistakes).checked(), Some(false));
            assert!(!study.read(cx).independent_only);
            assert!(!cx.global::<LocalUiState>().study.independent_only);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn headless_study_searches_all_players_and_databases(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{Bounds, WindowBounds, point, size};
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1000.), px(680.)),
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    let mut ws = StudyWorkspace::new(window, cx);
                    let players: Vec<_> = (1..=20).map(|i| format!("Player {i:02}")).collect();
                    ws.mistakes.as_mut(cx).databases = (1..=16)
                        .map(|n| neondojo::databases::Database {
                            id: Uuid::from_u128(n),
                            name: format!("Study DB {n:02}"),
                            description: String::new(),
                            version: 1,
                            is_default: false,
                            is_system: false,
                            created_at: Utc::now(),
                            updated_at: Utc::now(),
                            match_count: 0,
                            analyzed_count: 0,
                        })
                        .collect();
                    ws.selected_player = players[0].clone();
                    ws.overview_player_picker
                        .as_mut(cx)
                        .set_players(players.clone());
                    ws.mistakes_player_picker.as_mut(cx).set_players(players);
                    ws
                })
            })
            .unwrap()
        });

        for (tab_id, picker_id) in [
            ("study-tab-overview", "study-overview-player"),
            ("study-tab-mistakes", "mistakes-player"),
        ] {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.click(tab_id, cx);
                window.render_frame(cx);
                window.click(picker_id, cx);
                assert_eq!(window.find(picker_id).expanded(), Some(true));
                window.input("Player 01", cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(150));
            cx.update_window(window, |_, window, cx| window.press("enter", cx))
                .unwrap();
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find(picker_id).value(), Some("Player 01"));
                window.click(picker_id, cx);
                // The last option is below the initial popup viewport.
                for _ in 1..20 {
                    window.press("down", cx);
                }
                window.press("enter", cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find(picker_id).expanded(), Some(false));
                assert_eq!(window.find(picker_id).value(), Some("Player 20"));
                let workspace = study.read(cx);
                assert_eq!(workspace.selected_player, "Player 20");
                if workspace.active_tab == StudyTab::Mistakes {
                    let query = workspace.mistakes.read(cx).build_query(
                        &workspace.selected_player,
                        workspace.independent_only,
                        None,
                        cx,
                    );
                    assert_eq!(query.player.as_deref(), Some("Player 20"));
                }
            })
            .unwrap();
        }
        cx.update_window(window, |_, window, cx| {
            window.click("mistakes-database", cx);
            window.input("Study DB 16", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("mistakes-database").value(),
                Some("Study DB 16")
            );
            assert_eq!(
                study.read(cx).mistakes.read(cx).database_id,
                Some(Uuid::from_u128(16))
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn study_history_charts_the_full_page_and_updates_details_on_hover(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::workspaces::positions::practice_chart::{inner_plot_bounds, map_norm_point};
        use gpui_kit::{InputEvent, MouseMoveEvent};
        use neondojo::similar_positions::{SimilarPracticeHistory, SimilarPracticeSummary};

        let round = |n: u128| {
            let loss = n as f64 / 1000.0;
            SimilarPracticeSummary {
                id: Uuid::from_u128(n),
                completed_at: chrono::DateTime::from_timestamp(1_700_000_000 + n as i64 * 60, 0)
                    .unwrap(),
                total_positions: 1,
                scored_moves: 1,
                missed_moves: 0,
                total_equity_loss: loss,
                average_equity_loss: loss,
                is_retry: n.is_multiple_of(2),
            }
        };
        let (window, study) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                configure_app(LocalUiState::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| StudyWorkspace::new(window, cx))
                })
            })
            .unwrap();

        cx.update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| {
                ws.active_tab = StudyTab::History;
                ws.history.update(cx, |state, cx| {
                    state.apply_similar_page(
                        SimilarPracticeHistory {
                            items: (6..=30).rev().map(round).collect(),
                            next_cursor: Some(Uuid::from_u128(6)),
                        },
                        false,
                        cx,
                    )
                });
                cx.notify();
            });
            window.render_frame(cx);

            let chart = study.read(cx).history.read(cx).similar_chart.clone();
            let header = window
                .within("history-similar-table")
                .find("heading")
                .bounds();
            let row = window.find("history-similar-row-0").bounds();
            assert_eq!(row.size.width, header.size.width);
            let layout = chart.read(cx).layout().unwrap();
            assert_eq!(layout.points.len(), 25);
            assert_eq!(
                chart.read(cx).selected_round_id(),
                Some(Uuid::from_u128(30))
            );
            assert!(window.find("similar-practice-chart-callout").visible());

            let first = &layout.points[0];
            let bounds = window.find("similar-practice-chart-canvas").bounds();
            let position = map_norm_point(inner_plot_bounds(bounds), first.norm_x, first.norm_y);
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            assert_eq!(chart.read(cx).selected_round_id(), Some(Uuid::from_u128(6)));

            study.update(cx, |ws, cx| {
                ws.history.update(cx, |state, cx| {
                    state.apply_similar_page(
                        SimilarPracticeHistory {
                            items: (1..=5).rev().map(round).collect(),
                            next_cursor: None,
                        },
                        true,
                        cx,
                    )
                });
            });
            let layout = chart.read(cx).layout().unwrap();
            assert_eq!(layout.points.len(), 30);
            assert_eq!(layout.points[0].id, Uuid::from_u128(1));
            assert_eq!(layout.points[29].id, Uuid::from_u128(30));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn headless_study_renders_all_5_tabs_anki_scoping_and_assessment_ref_chips(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
        });

        let emitted_events: Arc<Mutex<Vec<WorkspaceEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emitted_clone = Arc::clone(&emitted_events);

        let (window, study) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let entity = cx.new(|cx| StudyWorkspace::new(window, cx));
                    cx.subscribe(&entity, move |_, event: &WorkspaceEvent, _| {
                        emitted_clone.lock().unwrap().push(event.clone());
                    })
                    .detach();
                    entity
                })
            })
            .expect("open headless Study window");

        let match_id = Uuid::new_v4();
        let report_id = Uuid::new_v4();
        let anki_card_id = Uuid::new_v4();

        cx.update_window(window, |_, window, cx| {
            // 1. Overview tab renders cleanly by default
            window.render_frame(cx);
            assert_eq!(study.read(cx).active_tab(), StudyTab::Overview);
            assert!(window.find("study-overview-panel").visible());
            assert!(window.find("study-overview-next-action").visible());
            assert!(window.find("study-overview-due-card").visible());
            assert!(window.find("study-overview-mistakes-card").visible());

            // 2. Switch to Flashcards with >12 decks to verify deck filter input appears
            window.click("study-tab-flashcards", cx);
            study.update(cx, |ws, cx| {
                let now = Utc::now();
                ws.flashcards.as_mut(cx).decks = (1..=14)
                    .map(|i| Deck {
                        id: Uuid::new_v4(),
                        name: format!("Group::Deck {i}"),
                        version: 1,
                        card_count: 10,
                        due_count: 2,
                        review_due_count: 2,
                        new_count: 0,
                        today_due_count: 2,
                        created_at: now,
                    })
                    .collect();
                let deck = &ws.flashcards.read(cx).decks[5];
                ws.overview.as_mut(cx).summary = Some(neondojo::learning::LearningSummary {
                    card_count: 2,
                    due_count: 1,
                    review_due_count: 1,
                    new_count: 0,
                    new_cards_per_day: 10,
                    new_available_today: 0,
                    today_count: 1,
                    next_due_at: None,
                    next_deck: Some(neondojo::learning::StudyDeck {
                        id: deck.id,
                        name: deck.name.clone(),
                    }),
                    reviews_today: 0,
                    retention_7d: None,
                    streak_days: 0,
                    upcoming_7d: [0; 7],
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(study.read(cx).active_tab(), StudyTab::Flashcards);
            assert!(window.find("study-flashcards-panel").visible());
            assert!(
                window.find("deck-filter-wrapper").visible(),
                "deck filter input must appear when decks > 12"
            );

            let recommended_deck = study.read(cx).flashcards.read(cx).decks[5].id;
            window.click("flashcards-study-now", cx);
            assert_eq!(study.read(cx).fsrs.read(cx).deck_id, Some(recommended_deck));
            assert!(study.read(cx).fsrs.read(cx).active);

            // 3. FSRS Review: check answer vs rating separation + scoped AnkiCardFaceView
            study.update(cx, |ws, cx| {
                ws.fsrs.as_mut(cx).active = true;
                ws.fsrs.as_mut(cx).deck_id = Some(ws.flashcards.read(cx).decks[0].id);
                ws.fsrs.as_mut(cx).deck_name = "Anki Deck".into();
                ws.fsrs.update(cx, |state, cx| {
                    state.apply_next_card(
                        NextCard {
                            card: Some(CardQuestion {
                                id: anki_card_id,
                                version: 1,
                                kind: "anki".into(),
                                position: None,
                                players: [String::new(), String::new()],
                                prompt: "Third-party Anki card".into(),
                                source: None,
                                due_at: Utc::now(),
                                review_count: 0,
                                tags_version: 1,
                                stability: None,
                                difficulty: None,
                                last_review: None,
                                game_plan: None,
                            }),
                            counts: ReviewCounts {
                                total: 1,
                                due: 1,
                                new: 0,
                                new_available: 0,
                            },
                            active_attempt: None,
                        },
                        None,
                        cx,
                    )
                });
                assert!(
                    !ws.fsrs.read(cx).can_submit_rating(),
                    "rating must stay blocked before reveal/check"
                );
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.find("study-fsrs-review").visible());
            assert!(
                window.find("anki-card-face-view").visible(),
                "AnkiCardFaceView must mount when card.kind == 'anki'"
            );

            // Reveal card -> rating bar appears and can_submit_rating() flips true
            study.update(cx, |ws, cx| {
                ws.fsrs.update(cx, |state, cx| {
                    state.apply_revealed(
                        RevealedCard {
                            card_id: anki_card_id,
                            version: 1,
                            answer: CardAnswer {
                                solution: None,
                                notes: String::new(),
                                tags: Vec::new(),
                                played: String::new(),
                            },
                            intervals: RatingIntervals {
                                again: 600,
                                hard: 3600,
                                good: 86_400,
                                easy: 345_600,
                            },
                            session_id: Uuid::new_v4(),
                        },
                        cx,
                    )
                });
                assert!(ws.fsrs.read(cx).can_submit_rating());
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.find("fsrs-rating-bar").visible());
            study.update(cx, |ws, cx| ws.fsrs.update(cx, |state, cx| state.stop(cx)));

            // 4. Reports + Structured JSON AI Assessment with clickable game.decision ref chips
            study.update(cx, |ws, cx| {
                ws.open_report_for_match(match_id, cx);
                {
                    let mut reports = ws.reports.as_mut(cx);
                    reports.open_report_id = Some(report_id);
                    reports.open_loading = false;
                    reports.detail_tab = ReportDetailTab::Assessment;
                }
                ws.reports.as_mut(cx).open_session = Some(PlaySession {
                    opponent: neondojo::play::PlayOpponent::Bot,
                    opponent_name: None,
                    manual_dice: false,
                    can_take_back: false,
                    take_back_count: 0,
                    paused: false,
                    engine_snapshots: {
                        let snapshot = neondojo::settings::EngineSnapshot::gnubg("gnubg");
                        neondojo::play::PlayEngineSnapshots {
                            rules: snapshot.clone(),
                            bot: snapshot.clone(),
                            analysis: snapshot,
                        }
                    },
                    game_results: None,
                    library_match_id: Some(match_id),
                    learning_used: false,
                    game_learning_used: false,
                    money_session_ended: false,
                    match_forfeited: false,
                    study_report_id: Some(report_id),
                    study_report_version: Some(1),
                    review_game_no: None,
                    review: Some(PlayReview {
                        analysis_plies: 3,
                        games: vec![AnalyzedGame {
                            cube_enabled: true,
                            engine: "gnubg".into(),
                            game_no: 2,
                            decisions: vec![Decision {
                                decision_no: 14,
                                checker_no: Some(1),
                                player: 0,
                                kind: "checker".into(),
                                played: "13/10 24/23".into(),
                                best: "8/5 6/5".into(),
                                played_equity: Some(0.05),
                                best_equity: Some(0.18),
                                equity_loss: 0.13,
                                severity: "blunder".into(),
                                dice: Some([3, 1]),
                                evaluation_status: "evaluated".into(),
                                checker_candidates: Vec::new(),
                                cube_evaluation: None,
                            }],
                            statistics: None,
                        }],
                        assisted: false,
                        first_attempt_loss: 0.13,
                        final_choice_loss: 0.13,
                        first_attempt_count: 1,
                        retry_count: 0,
                        first_attempt_rating: Some(6.5),
                        first_attempt_rating_decisions: 10,
                        first_attempt_rating_method: "gnubg_emg_500_v1".into(),
                        first_attempt_rating_profile: "gnubg; 3-ply".into(),
                        independent_first_attempt_count: 1,
                        assisted_first_attempt_count: 0,
                    }),
                    play_mode: PlayMode::Coach,
                    tutor_threshold: 0.04,
                    error_thresholds: Default::default(),
                    training_auto_analysis: true,
                    analysis_plies: 3,
                    pending_decision: None,
                    decisions: Vec::new(),
                    id: report_id,
                    version: 1,
                    human_player: 0,
                    human_name: "Alice".into(),
                    match_length: 7,
                    bearoff_direction: "right".into(),
                    engine: PlayEngine {
                        id: "gnubg".into(),
                        version: "1.08".into(),
                        plies: 3,
                        top_two: false,
                        difficulty: None,
                    },
                    position: Position {
                        cube_enabled: Some(true),
                        id: Uuid::new_v4(),
                        match_uuid: match_id,
                        ordinal: 0,
                        game_no: 2,
                        ply: 1,
                        player: 0,
                        dice: vec![3, 1],
                        board: initial_board().to_vec(),
                        position_id: "4HPwATDgc/ABMA".into(),
                        gnubg_match_id: "MAAAAAAAAAAA".into(),
                        notation: String::new(),
                    },
                    phase: PlayPhase::MatchOver,
                    can_double: false,
                    legal_moves: Vec::new(),
                    legal_turns: None,
                    history: Vec::new(),
                    scores: [7, 4],
                    game_no: 2,
                    winner: Some(0),
                    opening: None,
                });
                ws.reports.as_mut(cx).assessment = Some(AssessmentState {
                    availability: Availability::Ready,
                    abbreviated_match: false,
                    job: Some(AssessmentJob {
                        status: AssessmentStatus::Completed,
                        model: "gpt-5".into(),
                        reasoning_effort: None,
                        error: None,
                        result: Some(Assessment {
                            summary: "Solid race, missed key opening point.".into(),
                            next_match_focus: "Prioritize 5-point anchor and inner points.".into(),
                            topics: vec![Topic {
                                topic: TopicName::Opening,
                                observation: "Missed making the 5-point on 3-1.".into(),
                                evidence_refs: vec!["2:14".into()],
                            }],
                            key_decisions: vec![KeyDecision {
                                evidence_ref: "2:14".into(),
                                explanation: "8/5 6/5 dominates 13/10 24/23.".into(),
                                next_question: "Which point builds the strongest prime?".into(),
                            }],
                            training: vec![Training {
                                focus: "Opening 3-1".into(),
                                exercise: "Drill opening replies".into(),
                                success_criterion: "0 blunders".into(),
                                evidence_refs: vec!["2:14".into()],
                            }],
                            limitations: vec!["Single match sample".into()],
                        }),
                    }),
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(study.read(cx).active_tab(), StudyTab::Reports);
            assert!(window.find("study-match-assessment-panel").visible());
            assert!(window.find("assessment-summary").visible());
            assert!(window.find("assessment-topics").visible());
            assert!(window.find("assessment-key-decisions").visible());
            assert!(window.find("assessment-training").visible());
            assert!(window.find("assessment-limitations").visible());

            // Find must stay in the archived assessment, including matches in later sections.
            study.update(cx, |ws, cx| {
                ws.focus_search(window, cx);
                ws.report_find_input
                    .update(cx, |input, cx| input.set_value("5-point", window, cx));
            });
            window.render_frame(cx);
            assert_eq!(study.read(cx).active_tab(), StudyTab::Reports);
            assert!(study.read(cx).report_find_open);
            assert!(window.find("close-report-find").visible());
            window.click("close-report-find", cx);
            window.render_frame(cx);

            // Click `2.14` ref chip -> opens preview + click `Open in Analysis` emits event
            window.click("assessment-topic-ref-0-0", cx);
            window.render_frame(cx);
            assert!(window.find("study-report-decision-preview").visible());

            window.click("preview-open-in-analysis", cx);
            window.render_frame(cx);

            // Switch to Decisions & Attempts tab
            window.click("report-tab-decisions", cx);
            window.render_frame(cx);
            assert!(window.find("study-play-learning-review").visible());
            assert_eq!(
                window.find("play-learning-review-decisions").role(),
                Some(gpui_kit::accesskit::Role::Table),
            );
            assert_eq!(
                window.find("learning-review-row-0").role(),
                Some(gpui_kit::accesskit::Role::Row),
            );

            // 5. Switch to Recurring Mistakes tab
            window.click("study-tab-mistakes", cx);
            window.render_frame(cx);
            assert_eq!(study.read(cx).active_tab(), StudyTab::Mistakes);
            assert!(window.find("study-mistakes-panel").visible());

            // 6. Switch to Practice History tab
            window.click("study-tab-history", cx);
            window.render_frame(cx);
            assert_eq!(study.read(cx).active_tab(), StudyTab::History);
            assert!(window.find("study-history-panel").visible());

            // 7. Visibility toggle hides cleanly (renders 0-size hidden sentinel)
            study.update(cx, |ws, cx| ws.set_visible(false, cx));
            window.render_frame(cx);
            assert!(!study.read(cx).visible);
            assert!(!window.find("study-workspace-hidden").visible());
        })
        .expect("render all 5 Study sub-tabs in headless mode");

        let events = emitted_events.lock().unwrap();
        assert!(
            events.iter().any(|ev| matches!(
                ev,
                WorkspaceEvent::OpenMatchInAnalysis {
                    match_id: mid,
                    game_no: Some(2),
                    decision_no: Some(14),
                    ..
                } if *mid == match_id
            )),
            "clicking Open in Analysis on ref chip must emit OpenMatchInAnalysis(match_id, game=2, decision=14)"
        );
    }

    fn opening_checker_position() -> Position {
        Position {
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
        }
    }

    #[test]
    fn checker_exercise_controller_plays_opening_31_and_undoes() {
        let pos = opening_checker_position();
        let mut ctrl = common::CheckerExerciseController::from_position(&pos, None);
        assert!(!ctrl.is_forced_pass());
        assert!(!ctrl.is_complete());
        // Single-click 8 advances with preferred first die (3) -> 8/5
        assert!(ctrl.handle_point_click(8));
        assert!(!ctrl.is_complete());
        assert_eq!(ctrl.play_steps().len(), 1);
        // With only the 1-die remaining, clicking 6 plays 6/5
        assert!(ctrl.handle_point_click(6));
        assert!(ctrl.is_complete());
        assert_eq!(ctrl.play_steps().len(), 2);
        assert!(ctrl.undo_step());
        assert!(!ctrl.is_complete());
        assert_eq!(ctrl.play_steps().len(), 1);
    }

    #[gpui_kit::test]
    fn flashcard_move_preview_radios_follow_reveal(cx: &mut gpui_kit::TestAppContext) {
        use crate::review::preview_controls::ArrowComparisonTarget;

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        cx.update_window(window, |_, window, cx| {
            window.click("study-tab-flashcards", cx);
            let card_id = study.update(cx, |ws, cx| {
                let mut card = study_card_question("checker");
                card.position = Some(opening_checker_position());
                let id = card.id;
                ws.fsrs.as_mut(cx).active = true;
                ws.fsrs.update(cx, |state, cx| {
                    state.apply_next_card(
                        NextCard {
                            card: Some(card),
                            counts: ReviewCounts {
                                total: 1,
                                due: 1,
                                new: 0,
                                new_available: 0,
                            },
                            active_attempt: None,
                        },
                        None,
                        cx,
                    )
                });
                cx.notify();
                id
            });
            let group = "fsrs-arrow-target";
            window.render_frame(cx);
            assert!(window.try_find(group).is_none());
            study.update(cx, |ws, cx| {
                ws.fsrs.update(cx, |state, cx| {
                    state.apply_revealed(
                        RevealedCard {
                            card_id,
                            version: 1,
                            session_id: Uuid::new_v4(),
                            answer: CardAnswer {
                                solution: None,
                                notes: String::new(),
                                tags: vec![],
                                played: "13/10 24/23".into(),
                            },
                            intervals: RatingIntervals {
                                again: 600,
                                hard: 3600,
                                good: 86400,
                                easy: 345600,
                            },
                        },
                        cx,
                    )
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                window
                    .within(group)
                    .find_by_label("Best decision")
                    .checked(),
                Some(true)
            );
            for (index, label, target) in [
                (1usize, "Your answer", ArrowComparisonTarget::YourMove),
                (0, "Best decision", ArrowComparisonTarget::BestPlay),
            ] {
                window.within(group).click(index, cx);
                window.render_frame(cx);
                assert_eq!(study.read(cx).fsrs.read(cx).arrow_target, target);
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn fsrs_conflict_reload_clears_active_card_and_switches_anki_scoping(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);

            let atlas = Arc::new(Mutex::new(ThemeAtlasCache::new(None, 0)));
            let board_view = cx.new(|_| BoardView::new("test-fsrs-board", atlas));
            let mut fsrs = FsrsReviewState::new(board_view, cx);

            let anki_id = Uuid::new_v4();
            fsrs.apply_next_card(
                NextCard {
                    card: Some(CardQuestion {
                        id: anki_id,
                        version: 1,
                        kind: "anki".into(),
                        position: None,
                        players: [String::new(), String::new()],
                        prompt: "Anki card".into(),
                        source: None,
                        due_at: Utc::now(),
                        review_count: 0,
                        tags_version: 1,
                        stability: None,
                        difficulty: None,
                        last_review: None,
                        game_plan: None,
                    }),
                    counts: ReviewCounts {
                        total: 1,
                        due: 1,
                        new: 1,
                        new_available: 1,
                    },
                    active_attempt: None,
                },
                None,
                cx,
            );
            assert!(fsrs.anki_face_view.read(cx).request().is_some());

            // 409 Conflict reload clears active card, records conflict notice, and clears AnkiCardFaceView
            fsrs.handle_conflict_reload("409 revision conflict".into(), cx);
            assert!(fsrs.current_card().is_none());
            assert_eq!(
                fsrs.conflict_notice.as_deref(),
                Some("409 revision conflict")
            );
            assert!(fsrs.anki_face_view.read(cx).request().is_none());

            // Native checker card must keep AnkiCardFaceView strictly cleared
            let checker_id = Uuid::new_v4();
            fsrs.apply_next_card(
                NextCard {
                    card: Some(CardQuestion {
                        id: checker_id,
                        version: 1,
                        kind: "checker".into(),
                        position: Some(Position {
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
                        }),
                        players: ["Alice".into(), "Bob".into()],
                        prompt: "Checker card".into(),
                        source: None,
                        due_at: Utc::now(),
                        review_count: 2,
                        tags_version: 1,
                        stability: None,
                        difficulty: None,
                        last_review: None,
                        game_plan: None,
                    }),
                    counts: ReviewCounts {
                        total: 1,
                        due: 1,
                        new: 0,
                        new_available: 0,
                    },
                    active_attempt: None,
                },
                None,
                cx,
            );
            assert!(fsrs.anki_face_view.read(cx).request().is_none());
            assert!(!fsrs.can_submit_rating());
        });
    }

    #[gpui_kit::test]
    async fn flashcards_preview_splitter_drag_grows_board_proportionally_and_persists(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            Bounds, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            WindowBounds, WindowOptions, point, size, test::TestWindowExt,
        };
        use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardPage, CardQuestion};

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(1440.0), px(900.0)),
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .expect("open study window")
        });

        let card_id = Uuid::new_v4();
        cx.update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| {
                ws.select_tab(StudyTab::Flashcards, window, cx);
                ws.flashcards.update(cx, |fc, cx| {
                    fc.card_page = Some(CardPage {
                        items: vec![CardBrowseItem {
                            card: CardQuestion {
                                id: card_id,
                                version: 1,
                                kind: "checker".into(),
                                position: Some(Position {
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
                                }),
                                players: ["Alice".into(), "Bob".into()],
                                prompt: "Opening 3-1".into(),
                                source: None,
                                due_at: Utc::now(),
                                review_count: 0,
                                tags_version: 1,
                                stability: None,
                                difficulty: None,
                                last_review: None,
                                game_plan: None,
                            },
                            browse: CardBrowseContext::default(),
                        }],
                        next_cursor: None,
                        total: 1,
                    });
                    fc.preview_card_id = Some(card_id);
                    fc.sync_preview_visuals(true, cx);
                });
                cx.notify();
            });
            window.render_frame(cx);

            let initial_pane = window.find("study-card-preview-pane").bounds();
            let initial_board = window.find("study-preview-board-frame").bounds();
            assert_eq!(initial_pane.size.width, px(DEFAULT_CARD_PREVIEW_WIDTH as f32));

            let start = window.find("card-preview-splitter").bounds().center();
            let finish = point(start.x - px(240.0), start.y);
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

            let grown_pane = window.find("study-card-preview-pane").bounds();
            let grown_board = window.find("study-preview-board-frame").bounds();
            assert!(
                grown_pane.size.width >= initial_pane.size.width + px(230.0),
                "preview pane should widen on splitter drag: initial={:?}, grown={:?}",
                initial_pane.size.width,
                grown_pane.size.width
            );
            assert!(
                grown_board.size.height >= initial_board.size.height + px(150.0),
                "preview board height must scale with preview width instead of staying fixed: initial={:?}, grown={:?}",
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
                cx.global::<LocalUiState>().card_preview_width,
                Some(DEFAULT_CARD_PREVIEW_WIDTH + 240)
            );
        })
        .expect("flashcards preview splitter drag test");
    }

    #[gpui_kit::test]
    async fn fsrs_and_practice_round_board_splitter_drag_grows_board_and_resets(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            Bounds, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            WindowBounds, WindowOptions, point, size, test::TestWindowExt,
        };
        use neondojo::learning::{CardQuestion, NextCard, ReviewCounts};

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::configure_app(LocalUiState::default(), false, cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(1440.0), px(900.0)),
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .expect("open study window")
        });

        let sample_card = || CardQuestion {
            id: Uuid::new_v4(),
            version: 1,
            kind: "checker".into(),
            position: Some(Position {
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
            }),
            players: ["Alice".into(), "Bob".into()],
            prompt: "Opening 3-1".into(),
            source: None,
            due_at: Utc::now(),
            review_count: 1,
            tags_version: 1,
            stability: None,
            difficulty: None,
            last_review: None,
            game_plan: None,
        };

        cx.update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| {
                ws.select_tab(StudyTab::Flashcards, window, cx);
                ws.fsrs.update(cx, |fsrs, cx| {
                    fsrs.active = true;
                    fsrs.deck_id = None;
                    fsrs.deck_name = "All cards".into();
                    fsrs.apply_next_card(
                        NextCard {
                            card: Some(sample_card()),
                            counts: ReviewCounts {
                                total: 1,
                                due: 1,
                                new: 0,
                                new_available: 0,
                            },
                            active_attempt: None,
                        },
                        None,
                        cx,
                    );
                });
                cx.notify();
            });
            window.render_frame(cx);

            let initial_pane = window.find("fsrs-board-pane").bounds();
            let initial_board = window.find("fsrs-board-canvas-frame").bounds();
            assert_eq!(initial_pane.size.width, px(DEFAULT_STUDY_BOARD_WIDTH as f32));

            let start = window.find("fsrs-board-splitter").bounds().center();
            let finish = point(start.x + px(200.0), start.y);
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

            let grown_pane = window.find("fsrs-board-pane").bounds();
            let grown_board = window.find("fsrs-board-canvas-frame").bounds();
            assert_eq!(
                grown_pane.size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
            );
            assert!(
                grown_board.size.height >= initial_board.size.height + px(130.0),
                "FSRS board height must grow proportionally with dragged width: initial={:?}, grown={:?}",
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

            // Double-clicking the splitter resets to default width.
            let splitter_center = window.find("fsrs-board-splitter").bounds().center();
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: splitter_center,
                    modifiers: Default::default(),
                    click_count: 2,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(
                window.find("fsrs-board-pane").bounds().size.width,
                px(DEFAULT_STUDY_BOARD_WIDTH as f32)
            );
            assert_eq!(
                cx.global::<LocalUiState>().study_board_width,
                Some(DEFAULT_STUDY_BOARD_WIDTH)
            );

            // Practice Round shares the same resizable board pane and splitter.
            study.update(cx, |ws, cx| {
                ws.fsrs.update(cx, |fsrs, cx| fsrs.stop(cx));
                ws.practice_round.update(cx, |pr, cx| {
                    pr.apply_round(cube_practice_round("checker"), None, window, cx);
                });
                ws.set_study_board_width(DEFAULT_STUDY_BOARD_WIDTH + 160, cx);
            });
            window.render_frame(cx);

            let round_pane = window.find("round-board-pane").bounds();
            let round_board = window.find("round-board-canvas-frame").bounds();
            assert!(window.find("round-board-splitter").visible());
            assert_eq!(
                round_pane.size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 160) as f32)
            );
            assert!(
                round_board.size.height > initial_board.size.height + px(100.0),
                "Practice Round board height must scale with study_board_width"
            );
        })
        .expect("FSRS and Practice Round board splitter drag test");
    }

    #[test]
    fn mistake_practice_board_width_clamps_to_viewport_width_and_height() {
        use super::common::{
            MISTAKE_PRACTICE_MODAL_CHROME_W, clamp_mistake_practice_board_width_for_viewport,
            mistake_practice_modal_width_px, study_board_height_px,
        };

        // Large 2560×1440 monitor supports the full study board width range.
        assert_eq!(
            clamp_mistake_practice_board_width_for_viewport(1680, 2560.0, 1440.0),
            MAX_STUDY_BOARD_WIDTH
        );
        assert_eq!(
            clamp_mistake_practice_board_width_for_viewport(200, 2560.0, 1440.0),
            MIN_STUDY_BOARD_WIDTH
        );

        // Short wide window clamps by vertical height so the centered modal never clips.
        let short_w = clamp_mistake_practice_board_width_for_viewport(1680, 2560.0, 800.0);
        assert!(short_w < 900 && short_w > MIN_STUDY_BOARD_WIDTH);
        assert!(study_board_height_px(short_w as f32) <= 800.0 - 240.0);

        // Narrow tall window clamps by horizontal width while preserving controls + margins.
        let narrow_w = clamp_mistake_practice_board_width_for_viewport(1680, 1024.0, 1200.0);
        assert!(mistake_practice_modal_width_px(narrow_w) <= 1024.0 - 48.0);
        assert_eq!(
            mistake_practice_modal_width_px(680),
            680.0 + MISTAKE_PRACTICE_MODAL_CHROME_W
        );
    }

    #[gpui_kit::test]
    async fn recurring_mistake_practice_modal_board_resizes_smoothly_and_persists(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            Bounds, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            WindowBounds, WindowOptions, component::WindowExt, point, size, test::TestWindowExt,
        };
        use neondojo::recurring_mistakes::{MistakePracticeQuestion, MistakeReference};

        let (window, study) = cx.update(|cx| {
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
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .expect("open study window")
        });

        cx.update_window(window, |_, window, cx| {
            let modal = study.update(cx, |ws, cx| {
                ws.launch_mistake_practice(GamePlan::Opening, MistakeKind::Checker, window, cx)
            });
            modal.update(cx, |s, cx| {
                s.loading = false;
                s.items = vec![MistakePracticeQuestion {
                    reference: MistakeReference {
                        job_id: Some(Uuid::new_v4()),
                        imported_analysis_id: None,
                        game_no: 1,
                        decision_no: 1,
                    },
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
                        board: initial_board().to_vec(),
                        position_id: "4HPwATDgc/ABMA".into(),
                        gnubg_match_id: "cAgAAAAAAAAA".into(),
                        notation: String::new(),
                    },
                    players: ["Alice".into(), "Bob".into()],
                    engine: "gnubg".into(),
                    plies: Some(2),
                    depth: None,
                    method: None,
                    source: None,
                }];
                s.load_current_question(None, cx);
                cx.notify();
            });
            window.render_frame(cx);

            let initial_pane = window.find("mistake-practice-board-pane").bounds();
            let initial_board = window.find("mistake-practice-board-canvas-frame").bounds();
            assert_eq!(initial_pane.size.width, px(DEFAULT_STUDY_BOARD_WIDTH as f32));

            // Drag the vertical splitter right by +100px: centered dialog expands symmetrically
            // by +200px so the splitter stays 1:1 under the pointer and the board grows taller.
            let start = window
                .find("mistake-practice-board-splitter")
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

            let grown_pane = window.find("mistake-practice-board-pane").bounds();
            let grown_board = window.find("mistake-practice-board-canvas-frame").bounds();
            let moved_splitter = window
                .find("mistake-practice-board-splitter")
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
                "practice modal board height must scale proportionally with width: initial={:?}, grown={:?}",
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
            assert_eq!(
                study.read(cx).study_board_width,
                DEFAULT_STUDY_BOARD_WIDTH + 200
            );

            // Pressing Escape mid-drag cancels the drag and restores width without closing the modal.
            let mid_start = window
                .find("mistake-practice-board-splitter")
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
                window.find("mistake-practice-board-pane").bounds().size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 320) as f32)
            );
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(
                window.has_active_dialog(cx),
                "Escape during splitter drag must cancel the drag without dismissing the modal"
            );
            assert_eq!(
                window.find("mistake-practice-board-pane").bounds().size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
            );

            // Keyboard arrows resize when the splitter is focused, and Enter resets to default.
            window.press("right", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("mistake-practice-board-pane").bounds().size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 224) as f32)
            );
            assert_eq!(
                cx.global::<LocalUiState>().study_board_width,
                Some(DEFAULT_STUDY_BOARD_WIDTH + 224)
            );
            window.press("shift-right", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("mistake-practice-board-pane").bounds().size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 304) as f32)
            );

            // Double-clicking the splitter resets back to the default width.
            let reset_center = window
                .find("mistake-practice-board-splitter")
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
                window.find("mistake-practice-board-pane").bounds().size.width,
                px(DEFAULT_STUDY_BOARD_WIDTH as f32)
            );
            assert_eq!(
                cx.global::<LocalUiState>().study_board_width,
                Some(DEFAULT_STUDY_BOARD_WIDTH)
            );

            // StudyWorkspace::reset_pane_widths also resets an open practice modal.
            window.press("shift-right", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("mistake-practice-board-pane").bounds().size.width,
                px((DEFAULT_STUDY_BOARD_WIDTH + 80) as f32)
            );
            study.update(cx, |ws, cx| ws.reset_pane_widths(cx));
            window.render_frame(cx);
            assert_eq!(
                window.find("mistake-practice-board-pane").bounds().size.width,
                px(DEFAULT_STUDY_BOARD_WIDTH as f32)
            );
        })
        .expect("recurring mistake practice modal resize test");
    }

    fn join_error() -> tokio::task::JoinError {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                let task = tokio::spawn(std::future::pending::<()>());
                task.abort();
                task.await.unwrap_err()
            })
    }

    fn saved_topic(name: &str) -> neondojo::learning::CardTopic {
        neondojo::learning::CardTopic {
            id: Uuid::new_v4(),
            name: name.into(),
            filter: Default::default(),
        }
    }

    #[gpui_kit::test]
    async fn cancelled_study_tasks_release_their_controls(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| cx.background_executor().allow_parking());
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            let facade = crate::app_context::closed_test_facade(cx);
            cx.set_global(TestStudyBackend(facade));
            TokioBridge::use_shutdown_runtime_for_test(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let reads = cx
            .update_window(window, |_, window, cx| {
                study.update(cx, |ws, cx| {
                    ws.load_overview(cx);
                    ws.load_cards_only(cx);
                    ws.load_reports(false, cx);
                    ws.open_report_by_id(Uuid::new_v4(), cx);
                    ws.load_assessment_for_open_report(cx);
                    ws.save_new_cards_per_day(10, window, cx);
                    ws.start_practice_round(10, window, cx);
                    ws.practice_round.as_mut(cx).round = Some(cube_practice_round("cube_offer"));
                    ws.retry_practice_round(window, cx);
                    ws.send_deck_to_anki(Uuid::new_v4(), cx);
                    [
                        ws.overview_read.take().unwrap(),
                        ws.cards_load_task.take().unwrap(),
                        ws.reports_load_task.take().unwrap(),
                        ws.open_report_task.take().unwrap(),
                        ws.assessment_task.take().unwrap(),
                    ]
                })
            })
            .unwrap();
        for read in reads {
            read.await;
        }
        cx.run_until_parked();
        study.read_with(cx, |ws, cx| {
            let overview = ws.overview.read(cx);
            assert!(!overview.summary_loading && overview.summary_error.is_some());
            assert!(!overview.mistakes_loading && overview.mistakes_error.is_some());
            assert!(!overview.saving_preferences);
            let cards = ws.flashcards.read(cx);
            assert!(!cards.cards_loading && cards.cards_error.is_some());
            assert!(!cards.transfer_busy && cards.transfer_status.is_none());
            assert!(cards.transfer_error.is_some());
            let practice = ws.practice_round.read(cx);
            assert!(!practice.loading);
            assert!(!practice.busy && practice.error.is_some());
            let reports = ws.reports.read(cx);
            assert!(!reports.loading && !reports.loading_more && reports.error.is_some());
            assert!(!reports.open_loading && reports.open_error.is_some());
            assert!(!reports.assessment_loading && reports.assessment_error.is_some());
        });
    }

    #[gpui_kit::test]
    async fn failed_study_loads_report_errors_and_keep_what_was_shown(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.background_executor().allow_parking());
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            TokioBridge::init(cx).unwrap();
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
        let topic = saved_topic("Prime vs prime");
        let (decks, history) = cx
            .update_window(window, |_, window, cx| {
                cx.set_global(TestStudyBackend(facade));
                study.update(cx, |ws, cx| {
                    ws.initialized_backend = true;
                    ws.select_tab(StudyTab::Flashcards, window, cx);
                    {
                        let mut cards = ws.flashcards.as_mut(cx);
                        cards.saved_topics = vec![saved_topic("Prime vs prime")];
                        cards.saved_topics[0].id = topic.id;
                        cards.suggested_tags = vec!["blitz".into()];
                    }
                    ws.load_decks_and_cards(cx);
                    let decks = ws.decks_load_task.take().unwrap();
                    ws.load_history(cx);
                    (decks, ws.history_load_task.take().unwrap())
                })
            })
            .unwrap();
        decks.await;
        history.await;
        cx.update(|cx| {
            let ws = study.read(cx);
            let cards = ws.flashcards.read(cx);
            // Saved topics and tags that fail to reload stay visible instead of vanishing.
            assert!(cards.decks_error.is_some());
            assert_eq!(cards.saved_topics.len(), 1);
            assert_eq!(cards.suggested_tags, vec!["blitz".to_string()]);
            let history = ws.history.read(cx);
            assert!(!history.loading && history.error.is_some());
        });

        cx.update(|cx| {
            study.update(cx, |ws, cx| {
                let locale = current_locale(cx);
                let round = Uuid::new_v4();
                ws.resumable_round_id = Some(round);

                // Only a round the backend no longer has is forgotten.
                for failure in [
                    Ok(DomainError::unavailable("database is busy")),
                    Ok(DomainError::new(ErrorKind::Internal, "boom")),
                    Err(join_error()),
                ] {
                    ws.practice_round.as_mut(cx).loading = true;
                    ws.flashcards.as_mut(cx).transfer_error = None;
                    ws.resume_failed(failure, locale, cx);
                    assert!(!ws.practice_round.read(cx).loading);
                    assert!(ws.flashcards.read(cx).transfer_error.is_some());
                    assert_eq!(ws.resumable_round_id, Some(round));
                }
                ws.resume_failed(Ok(DomainError::missing()), locale, cx);
                assert_eq!(ws.resumable_round_id, None);

                // A failed "More" frees the button and keeps the cursor for another try.
                let cursor = Uuid::new_v4();
                {
                    let mut history = ws.history.as_mut(cx);
                    history.similar_next_cursor = Some(cursor);
                    history.loading = true;
                    assert_eq!(history.next_similar_page(), None, "refresh owns the list");
                    history.loading = false;
                    assert_eq!(history.next_similar_page(), Some(cursor));
                    history.loading_more_similar = true;
                    assert_eq!(history.next_similar_page(), None, "one append at a time");
                }
                ws.history.update(cx, |history, cx| {
                    history.finish_more_similar(history.generation, Err("offline".into()), cx)
                });
                let history = ws.history.read(cx);
                assert!(!history.loading_more_similar);
                assert_eq!(history.similar_more_error.as_deref(), Some("offline"));
                assert_eq!(history.similar_next_cursor, Some(cursor));

                // Unanalyzed matches report their failure instead of an empty list.
                ws.mistakes.update(cx, |mistakes, _| {
                    mistakes.unanalyzed_loading = true;
                    mistakes.finish_unanalyzed(Err("offline".into()));
                });
                let mistakes = ws.mistakes.read(cx);
                assert!(!mistakes.unanalyzed_loading);
                assert_eq!(mistakes.unanalyzed_error.as_deref(), Some("offline"));

                // A failed topic deletion keeps the chip; a successful one removes it.
                ws.finish_delete_topic(topic.id, Err("locked".into()), cx);
                assert_eq!(ws.flashcards.read(cx).saved_topics.len(), 1);
                assert_eq!(
                    ws.flashcards.read(cx).transfer_error.as_deref(),
                    Some("locked")
                );
                ws.finish_delete_topic(topic.id, Ok(()), cx);
                assert!(ws.flashcards.read(cx).saved_topics.is_empty());
            });
        });
    }

    #[test]
    fn anki_history_failures_end_loading_and_ignore_other_decks() {
        let deck = Uuid::new_v4();
        let mut state = AnkiSyncOverviewModalState {
            decks: Vec::new(),
            loading: false,
            busy: false,
            error: None,
            status_notice: None,
            only_open_errors: false,
            history_generation: 0,
            expanded_history_deck: None,
            history_rows: Vec::new(),
            history_loading: true,
            history_error: None,
            history_open_only: false,
            retry_progress: None,
        };
        let stale = state.toggle_history(deck).unwrap();
        assert_eq!(state.toggle_history(deck), None);
        let current = state.toggle_history(deck).unwrap();
        state.finish_history_load(stale, Err("stale".into()));
        assert!(state.history_loading && state.history_error.is_none());
        state.finish_history_load(current, Err("offline".into()));
        assert!(!state.history_loading);
        assert_eq!(state.history_error.as_deref(), Some("offline"));
        assert_eq!(state.toggle_history(deck), None);
        let retry = state.toggle_history(deck).unwrap();
        state.finish_history_load(retry, Ok(Vec::new()));
        state.finish_history_load(current, Err("stale failure".into()));
        assert!(!state.history_loading && state.history_error.is_none());
    }

    #[test]
    fn native_match_context_decodes_match_score_crawford_money_cube_and_dice() {
        use neondojo::backgammon::ids::{Field, MatchId};

        // 7-point match, 2-away vs 3-away, Crawford, 2-cube owned by player 0, dice 6-1
        let mut match_bits = MatchId::decode("AAAAAAAAAAAA").unwrap();
        match_bits.set(Field::LENGTH, 7);
        match_bits.set(Field::SCORE_0, 5); // 2-away
        match_bits.set(Field::SCORE_1, 4); // 3-away
        match_bits.set(Field::CRAWFORD, 1);
        match_bits.set(Field::CUBE_LOG2, 1); // 2-cube
        match_bits.set(Field::CUBE_OWNER, 0);
        match_bits.set(Field::TURN, 0);
        match_bits.set(Field::DIE_0, 6);
        match_bits.set(Field::DIE_1, 1);

        let pos = Position {
            cube_enabled: Some(true),
            id: Uuid::new_v4(),
            match_uuid: Uuid::new_v4(),
            ordinal: 1,
            game_no: 1,
            ply: 1,
            player: 0,
            dice: vec![6, 1],
            board: initial_board().to_vec(),
            position_id: "4HPwATDgc/ABMA".into(),
            gnubg_match_id: match_bits.encode(),
            notation: String::new(),
        };
        let ctx = common::decode_match_context(&pos, None).expect("decoded point match");
        assert_eq!(ctx.match_length, 7);
        assert_eq!(ctx.away, Some([2, 3]));
        assert!(ctx.crawford);
        assert_eq!(ctx.cube_value, 2);
        assert_eq!(ctx.cube_owner, Some(0));
        assert_eq!(ctx.dice, Some([6, 1]));

        let badges = common::format_match_context_badges(
            &ctx,
            &["Alice".into(), "Bob".into()],
            "checker",
            Locale::En,
        );
        let joined = badges.join(" | ");
        assert!(joined.contains("7-point"), "missing match length: {joined}");
        assert!(joined.contains("2a / 3a"), "missing away scores: {joined}");
        assert!(joined.contains("Crawford"), "missing Crawford: {joined}");
        assert!(joined.contains("Cube 2"), "missing cube: {joined}");
        assert!(joined.contains("6-1"), "missing roll: {joined}");

        // Money game (match_length == 0), centered 1-cube, cube offer
        let mut money_bits = MatchId::decode("AAAAAAAAAAAA").unwrap();
        money_bits.set(Field::LENGTH, 0);
        money_bits.set(Field::CUBE_LOG2, 0);
        money_bits.set(Field::CUBE_OWNER, 3);
        let money_pos = Position {
            dice: vec![],
            gnubg_match_id: money_bits.encode(),
            ..pos
        };
        let money_ctx = common::decode_match_context(&money_pos, None).expect("decoded money");
        assert_eq!(money_ctx.match_length, 0);
        assert_eq!(money_ctx.away, None);
        assert_eq!(money_ctx.cube_owner, None);
        let money_badges = common::format_match_context_badges(
            &money_ctx,
            &["Alice".into(), "Bob".into()],
            "cube_offer",
            Locale::En,
        );
        let money_joined = money_badges.join(" | ");
        assert!(
            money_joined.contains("Money"),
            "expected Money label: {money_joined}"
        );
        assert!(
            !money_joined.contains("0 pt") && !money_joined.contains("0-point"),
            "must never render 0-point: {money_joined}"
        );
    }

    #[test]
    fn engine_display_name_maps_puretd_and_tachiai_cleanly() {
        assert_eq!(common::engine_display_name("neongammon"), "NeonGammon");
        assert_eq!(common::engine_display_name("gnubg"), "GNUbg");
        assert_eq!(common::engine_display_name("puretd"), "PureTD");
        assert_eq!(common::engine_display_name("tachiai"), "TachiAI");
    }

    #[gpui_kit::test]
    fn flashcards_table_and_preview_render_merged_user_card_tags_and_match_context(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardDeck, CardPage};

        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });

        let card_id = Uuid::new_v4();
        cx.update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| {
                ws.select_tab(StudyTab::Flashcards, window, cx);
                ws.flashcards.update(cx, |fc, cx| {
                    let browse = CardBrowseContext {
                        decks: vec![CardDeck {
                            id: Uuid::new_v4(),
                            name: "Opening Drills".into(),
                        }],
                        tags: vec!["opening".into()],
                        card_tags: vec!["user-blitz".into(), "opening".into()],
                        comment_excerpt: "Remember to slot the 5-point".into(),
                        ..Default::default()
                    };
                    let mut card = study_card_question("checker");
                    card.id = card_id;
                    card.position = Some(opening_checker_position());
                    card.players = ["Alice".into(), "Bob".into()];
                    let item = CardBrowseItem { card, browse };
                    assert_eq!(
                        common::merged_card_tags(&item),
                        vec!["opening".to_string(), "user-blitz".to_string()]
                    );
                    fc.card_page = Some(CardPage {
                        items: vec![item],
                        next_cursor: None,
                        total: 1,
                    });
                    fc.preview_card_id = Some(card_id);
                    fc.sync_preview_visuals(true, cx);
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.find("study-card-preview-pane").visible());
            assert!(
                window.find("study-preview-match-context").visible(),
                "native card preview must render match context badge strip"
            );
            assert!(
                window.find("study-preview-tags").visible(),
                "native card preview must render merged user card_tags + tags"
            );
            assert!(
                window.find("study-preview-metadata").visible(),
                "native card preview must render metadata including browse.decks"
            );
            assert!(
                window.find("study-preview-comment-excerpt").visible(),
                "native card preview must render browse.comment_excerpt"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn overview_new_cards_input_defaults_to_10_and_syncs_from_summary(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, study) = cx.update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                study
                    .read(cx)
                    .overview
                    .read(cx)
                    .new_cards_input
                    .read(cx)
                    .value()
                    .as_ref(),
                "10",
                "default new_cards_per_day input must match backend default (10)"
            );
            // Simulate backend returning new_cards_per_day = 25
            study.update(cx, |ws, cx| {
                {
                    let mut ov = ws.overview.as_mut(cx);
                    ov.summary = Some(neondojo::learning::LearningSummary {
                        card_count: 5,
                        due_count: 2,
                        review_due_count: 1,
                        new_count: 1,
                        new_cards_per_day: 25,
                        new_available_today: 1,
                        today_count: 2,
                        next_due_at: None,
                        next_deck: None,
                        reviews_today: 4,
                        retention_7d: Some(0.85),
                        streak_days: 3,
                        upcoming_7d: [2, 1, 0, 1, 0, 0, 0],
                    });
                    ov.pending_input_sync = Some(25);
                }
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                study
                    .read(cx)
                    .overview
                    .read(cx)
                    .new_cards_input
                    .read(cx)
                    .value()
                    .as_ref(),
                "25",
                "new_cards_input must sync to backend summary value on render"
            );
            assert_eq!(
                window.find("study-save-new-cards-per-day").disabled(),
                Some(true),
                "Save limit must remain disabled once input matches backend value"
            );
            assert!(
                window.find("study-overview-retention-strip").visible(),
                "FSRS retention & forecast strip must render when summary has retention/upcoming data"
            );
        })
        .unwrap();
    }
}
