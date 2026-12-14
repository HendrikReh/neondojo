//! Complete native GPUI Study workspace:
//! - 5 roving sub-tabs via [`TextNavBar`]: `Overview`, `Flashcards`, `Reports`,
//!   `Recurring Mistakes`, and `Practice History`
//! - Scoped [`AnkiCardFaceView`] lifecycle strictly limited to `card.kind == "anki"`
//! - Native `.apkg` file pickers (`cx.prompt_for_new_path` / multi-file `cx.prompt_for_paths`)
//! - Live push subscriptions (`subscribe_assessment_updates`, `subscribe_anki_sync_updates`)
//! - Full FSRS review, Practice Rounds, Transfer Practice, 3 Special Practice modals,
//!   Structured JSON AI Match Assessments with clickable `game.decision` ref chips,
//!   Recurring Mistake Practice, and Practice History with `canvas()` trend chart.

mod anki_sync;
pub mod common;
mod deck_dialogs;
mod deck_transfer;
pub mod flashcards;
pub mod fsrs_review;
pub mod history;
mod loading;
mod mistake_practice;
pub mod mistakes;
mod navigation;
pub mod overview;
mod practice;
mod report_actions;
pub mod reports;
mod review_session;
mod special_practice;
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
    card_count_task: Option<Task<()>>,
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
            card_count_task: None,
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

    pub fn active_tab(&self) -> StudyTab {
        self.active_tab
    }

    pub fn is_visible(&self) -> bool {
        self.visible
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
        // Restoring the Reports tab on startup skips select_tab.
        if self.active_tab == StudyTab::Reports {
            self.load_reports(false, cx);
        }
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
            loop {
                // A connection probe carries no deck ID and cannot change the queue.
                let changed = match anki_rx.recv().await {
                    Ok(deck) => deck.is_some(),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => true,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                };
                if this
                    .update(cx, |ws, cx| {
                        if ws.visible {
                            ws.refresh_anki_sync_modal(cx);
                            if changed
                                && ws.active_tab == StudyTab::Overview
                                && !ws.overview.read(cx).summary_loading
                            {
                                ws.refresh_study_counts(cx);
                            }
                            if changed
                                && ws.active_tab == StudyTab::Flashcards
                                && !ws.is_review_board_active(cx)
                            {
                                ws.load_decks_and_cards(cx);
                                ws.refresh_study_counts(cx);
                                return;
                            }
                            let deck_id = ws.flashcards.read(cx).selected_deck_uuid();
                            if let Some(deck_id) = deck_id {
                                ws.load_deck_auto_sync(deck_id, cx);
                            }
                        } else {
                            ws.anki_sync_dirty_while_hidden = true;
                            ws.library_dirty_while_hidden |= changed;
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
            .when(
                !(self.active_tab == StudyTab::Flashcards
                    && self.fsrs.read(cx).active
                    && self.fsrs.read(cx).session.focus),
                |root| {
                    root.child(div().h_flex().items_center().justify_between().child(
                        div().text_page().text_color(palette.text).child(I18n::t(
                            locale,
                            "workspace",
                            "learning",
                        )),
                    ))
                    .child(tab_bar)
                },
            )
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
mod tests;
