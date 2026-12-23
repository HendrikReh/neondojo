//! Native GPUI Live Play workspace (`PlayWorkspace`).
//!
//! Live Play workspace features:
//! - Non-modal empty-state `PlaySetupDialog` preserving the **Play empty-state
//!   focus exception** (never steals focus from shell header tabs).
//! - Single-flight `PlaySessionEntity` (abortable `InitialLoad` via `ReadTask`,
//!   non-abortable `Mutation` via `TokioBridge::spawn_write`).
//! - Synchronous `PlayTurnEntity` (`neondojo_rules::backgammon::checker_paths`)
//!   for hover move-preview arrows, single-click step execution, dice swap,
//!   half-used doubles die masks, `Z` undo with silent reverse animation, and
//!   forced passes.
//! - Isolated `PlayAnimationEntity` & `PlayAudioEngine` observed ONLY by
//!   `PlayBoardStage` (0% idle GPU; header & history never re-render during
//!   checker/dice animations).
//! - Exact `playInterruption` priority stack (`blocked` → `resign` → `hint` →
//!   inline `coaching` → `cube` → `feedback` → `game_over` → `match_over`) and
//!   draggable, clamped `PlayBoardDialog`.
//! - Live mode & Tutor threshold editing (`preserveSteps = true`), inline Coach
//!   toolbar + details modal, Training/Tutor/Hint modals reusing `crate::review::*`
//!   and secondary preview `BoardView`, version-pinned `PlayHistory` review
//!   (`Escape` returns to live board preserving uncommitted steps), Resign dialog
//!   with 422 bot-decline handling, Pause draft warning, Money-game auto-review,
//!   and Study report handoff.

mod actions;
mod clock;
mod debrief;
mod options;
mod practice;
pub use options::PlayOptions;
use options::{Layout, Setting};
mod active_dialog;
pub mod animation;
pub mod board_dialog;
pub mod board_stage;
pub mod dialogs;
pub mod history;
mod history_review;
pub mod interruption;
mod keyboard;
pub mod scoreboard;
pub mod session;
mod session_events;
pub mod setup_dialog;
mod stage_sync;
pub mod turn;

use crate::app_context::DesktopAppContext;
use crate::events::{ChangedMatches, WorkspaceEvent};
use crate::i18n::{current_locale, format_facade_task_result};
use crate::keybindings::{
    CTX_BOARD_REVIEW, CTX_PLAY, CTX_PLAY_SETUP, OfferDouble, PrimaryPlayStep, RequestHint,
    ReturnToLiveGame, ShowFinalBoard, ShowInitialBoard, StartPlayMatch, UndoCheckerStep,
};
use crate::local_state::LocalUiState;
use crate::settings::{SavedPlayDefaults, draft_guard::SettingsCategory};
use crate::shell::{AppNotice, AppNoticeText};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::tokio_bridge::{ReadTask, TokioBridge};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, StatusBanner};
use crate::ui::decimal_input::{DecimalInput, DecimalInputCommit, DecimalInputConfig};
use crate::ui::icons::ActionIconName;
use crate::ui::play_mode::{ModeDescriptions, play_mode_radios};
use crate::workspaces::play::animation::{PlayAnimationEntity, PlayAnimationEvent};
use crate::workspaces::play::board_dialog::{
    PlayBoardDialogDrag, PlayBoardDialogProps, PlayBoardDialogState, render_play_board_dialog,
};
use crate::workspaces::play::board_stage::{PlayBoardStage, PlayStageEvent, PlayStageSnapshot};
use crate::workspaces::play::dialogs::{
    CandidatePreview, PlayArgCallback, PlayCubeCallbacks, PlayDialogMatch, PlayFeedbackCallbacks,
    PlayResignCallbacks, PlayResultCallbacks, PlayVoidCallback, ResignLevel, has_play_move_preview,
    render_cube_dialog_body, render_feedback_body, render_forfeit_dialog_body,
    render_learning_review_body, render_pause_warning_body, render_resign_dialog_body,
    render_result_dialog_body,
};
use crate::workspaces::play::history::{
    PlayHistoryCallbacks, PlayHistoryReviewState, render_play_history_panel,
    render_play_history_review_toolbar, should_autofocus_history,
};
use crate::workspaces::play::interruption::{
    PlayActionKind, PlayInterruption, PlayInterruptionInput, PlayTurnStatusContext, action_frames,
    board_array, compute_play_turn_status, is_money_game_finished, is_new_cube_offer,
    play_feedback_state, position_to_board_position, resolve_play_interruption,
};
use crate::workspaces::play::session::{AcceptedSession, PlaySessionEntity, PlaySessionEvent};
use crate::workspaces::play::setup_dialog::{
    PlaySetupCallbacks, PlaySetupChoices, PlaySetupForm, render_play_setup_form,
};
use crate::workspaces::play::turn::PlayTurnEntity;
use crate::workspaces::study::common::update_local_ui_state;
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyContext, ParentElement, Render, ScrollHandle, SharedString,
    Styled, Subscription, TestSupportExt, Window,
    base::StyledExt,
    component::{
        WindowExt,
        input::{InputEvent, InputState},
        switch::Switch,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::play::{
    FeedbackOperation, PAUSED_MATCHES_DATABASE_ID, PlayMode, PlayPhase, PlayReview, PlaySession,
};
use neondojo::settings::EngineInfo;
use neondojo_board::{
    BearoffDirection, BoardThemeConfig, BoardView, BoardViewMode, PlayFrame, PlayOrientation,
    PlaySoundKind, ThemeAtlasCache, project_move,
};
use neondojo_i18n::I18n;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

/// Narrow child entity rendering `#play-match-status` so animation frames and
/// turn state updates never invalidate `PlayWorkspace::render` under `gpui-fast`.
struct PlayMatchHeaderStatusView {
    session: Entity<PlaySessionEntity>,
    animation: Entity<PlayAnimationEntity>,
    turn: Entity<PlayTurnEntity>,
    white_name: String,
    black_name: String,
    review_active: bool,
    hint_open: bool,
    clock: clock::PracticeClock,
    busy_since: Option<std::time::Instant>,
    timer: Option<gpui_kit::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PlayMatchHeaderStatusView {
    fn new(
        session: Entity<PlaySessionEntity>,
        animation: Entity<PlayAnimationEntity>,
        turn: Entity<PlayTurnEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub_session = cx.observe(&session, |_, _, cx| cx.notify());
        let sub_anim = cx.observe(&animation, |_, _, cx| cx.notify());
        let sub_turn = cx.observe(&turn, |_, _, cx| cx.notify());
        Self {
            session,
            animation,
            turn,
            white_name: String::new(),
            black_name: String::new(),
            review_active: false,
            hint_open: false,
            clock: Default::default(),
            busy_since: None,
            timer: None,
            _subscriptions: vec![sub_session, sub_anim, sub_turn],
        }
    }

    fn sync_time(&mut self, control: clock::TimeControl, playable: bool, cx: &mut Context<Self>) {
        let now = std::time::Instant::now();
        let session = self.session.read(cx);
        self.clock.sync(control, session.session(), playable, now);
        if session.is_busy() {
            self.busy_since.get_or_insert(now);
        } else {
            self.busy_since = None;
        }
        if !self.clock.running() && self.busy_since.is_none() {
            self.timer = None;
        } else if self.timer.is_none() {
            self.timer = Some(cx.spawn(async move |entity, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    if entity.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
        cx.notify();
    }

    fn sync(
        &mut self,
        white_name: String,
        black_name: String,
        review_active: bool,
        hint_open: bool,
        cx: &mut Context<Self>,
    ) {
        if self.white_name != white_name
            || self.black_name != black_name
            || self.review_active != review_active
            || self.hint_open != hint_open
        {
            self.white_name = white_name;
            self.black_name = black_name;
            self.review_active = review_active;
            self.hint_open = hint_open;
            cx.notify();
        }
    }
}

impl Render for PlayMatchHeaderStatusView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let session_ref = self.session.read(cx);
        let session = session_ref.session();
        let busy = session_ref.is_busy();
        let paused = session.is_some_and(|s| s.paused);
        let fb = play_feedback_state(session);
        let visual = self.animation.read(cx).current_visual().cloned();
        let pending_roll = self.animation.read(cx).pending_roll();
        let forced_pass =
            self.turn.read(cx).forced_pass(session.is_some_and(|s| {
                !paused && matches!(s.phase, PlayPhase::Move) && s.is_human_turn()
            }));
        let status_text = compute_play_turn_status(
            locale,
            &PlayTurnStatusContext {
                session,
                review_active: self.review_active,
                paused,
                visual: visual.as_ref(),
                opening_phase: !self.review_active
                    && session.is_some_and(|s| {
                        matches!(s.phase, PlayPhase::OpeningRoll | PlayPhase::OpeningResult)
                    }),
                pending_roll,
                busy,
                hint_open: self.hint_open,
                awaiting_feedback: fb.awaiting,
                forced_pass,
            },
            |pl| {
                if pl == 0 {
                    self.white_name.clone()
                } else {
                    self.black_name.clone()
                }
            },
        );
        let status_text = if busy
            && let Some(s) = session
            && !self.review_active
            && pending_roll.is_none()
        {
            let action = session_ref.pending_action();
            let checking = self.hint_open
                || (s.play_mode != PlayMode::Competition
                    && s.pending_decision.is_none()
                    && (matches!(
                        action,
                        Some(
                            PlayActionKind::Move
                                | PlayActionKind::Pass
                                | PlayActionKind::Take
                                | PlayActionKind::Drop
                                | PlayActionKind::Double
                        )
                    ) || (action == Some(PlayActionKind::Roll) && s.can_double)));
            if checking {
                format!(
                    "{} · {}",
                    I18n::t(locale, "play", "evaluating"),
                    crate::review::engine_display_name(&s.engine_snapshots.analysis.engine_id)
                )
            } else if !s.is_human_vs_human()
                && matches!(
                    action,
                    Some(PlayActionKind::Move | PlayActionKind::Pass | PlayActionKind::Double)
                )
            {
                format!(
                    "{} · {}",
                    I18n::t(locale, "play", "updating"),
                    crate::review::engine_display_name(&s.engine.id)
                )
            } else {
                status_text
            }
        } else {
            status_text
        };
        let now = std::time::Instant::now();
        let clock = self.clock.display(
            now,
            [&self.white_name, &self.black_name],
            session
                .filter(|s| !s.is_human_vs_human())
                .map(|s| s.human_player as usize),
            locale,
        );
        let elapsed = self
            .busy_since
            .filter(|_| busy)
            .map_or(0, |time| time.elapsed().as_secs());
        let status_text = if elapsed >= 2 {
            format!("{status_text} · {elapsed}s")
        } else {
            status_text
        };
        div()
            .v_flex()
            .id("play-match-status")
            .test_support()
            .text_label()
            .text_color(p.accent)
            .child(status_text)
            .when_some(clock, |v, (time, warning)| {
                v.child(
                    div()
                        .tabular_nums()
                        .text_meta()
                        .text_color(if warning { p.danger_text } else { p.text })
                        .child(time),
                )
            })
    }
}

/// Complete native GPUI Live Play workspace.
pub struct PlayWorkspace {
    visible: bool,
    focus_handle: FocusHandle,

    // Core decoupled entities
    session_entity: Entity<PlaySessionEntity>,
    turn_entity: Entity<PlayTurnEntity>,
    animation_entity: Entity<PlayAnimationEntity>,
    board_stage: Entity<PlayBoardStage>,
    match_header_status: Entity<PlayMatchHeaderStatusView>,
    preview_board: Entity<BoardView>,
    sounds_enabled: bool,
    options: PlayOptions,

    // Setup dialog & persistent inputs
    setup_open: bool,
    setup_focus_on_open: bool,
    setup_choices: PlaySetupChoices,
    setup_name_input: Entity<InputState>,
    setup_opponent_name_input: Entity<InputState>,
    engines: Vec<EngineInfo>,
    _engines_read: Option<ReadTask<()>>,

    // Manual dice entry draft (`[white, black]` for opening roll, `[die1, die2]` for turn roll)
    manual_dice_draft: [Option<u8>; 2],

    // Live tutor threshold input
    tutor_threshold_input: Entity<DecimalInput>,
    threshold_saving: bool,
    threshold_saved_indicator: bool,

    // Dialog / modal state
    dialog_state: PlayBoardDialogState,
    resign_open: bool,
    resign_level: ResignLevel,
    forfeit_open: bool,
    pause_warning_open: bool,
    hint_open: bool,
    hint_ready: bool,
    coach_details_open: bool,
    learning_review_open: bool,
    more_menu_open: bool,
    acknowledged_match_key: Option<String>,

    // Secondary candidate preview state (shared by Hint / Feedback / Coach Details)
    selected_candidate: Option<usize>,
    preview_mode: BoardViewMode,

    // Version-pinned history review
    review: PlayHistoryReviewState,
    original_turn: Option<PlayTurnEntity>,
    replay_index: Option<usize>,
    marks: HashSet<practice::Mark>,
    rows: history::HistoryRows,
    history_scroll: ScrollHandle,
    pending_history_scroll_to_bottom: bool,
    /// Move history shown as a slim rail; restored from `LocalUiState`.
    history_collapsed: bool,
    _history_read: Option<gpui_kit::Task<()>>,
    study_read: Option<gpui_kit::Task<()>>,

    // Automatic phase progression & money-game review de-duplication
    auto_money_reviews: HashSet<String>,
    auto_opening_tokens: HashSet<(Uuid, i64)>,
    initialized_restore: bool,

    // Cached local UI prefs for board theme
    theme_config: BoardThemeConfig,
    /// Diagnostic render counter used in tests to prove isolated animation isolation.
    render_count: u64,

    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WorkspaceEvent> for PlayWorkspace {}

impl Focusable for PlayWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PlayWorkspace {
    /// Creates a new Live Play workspace.
    ///
    /// Preserves the **Play empty-state focus exception**: when no saved
    /// session exists, `PlaySetupDialog` opens non-modally with
    /// `focus_on_open = false` so entering empty Play NEVER steals focus from
    /// shell header tabs.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_internal(false, window, cx)
    }

    #[cfg(test)]
    fn new_for_test(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_internal(true, window, cx)
    }

    fn new_internal(silent_audio: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let local_state = cx.try_global::<LocalUiState>().cloned().unwrap_or_default();
        let locale = current_locale(cx);
        let atlas = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| Arc::clone(&ctx.board_atlas))
            .unwrap_or_else(|| Arc::new(Mutex::new(ThemeAtlasCache::default())));

        let stored_session_id = local_state.play_session_id;
        let has_backend = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
            .is_some();
        let initial_setup_open = stored_session_id.is_none() || !has_backend;

        let persist_path = if silent_audio {
            Some(std::env::temp_dir().join(format!("neondojo-play-test-{}.json", Uuid::new_v4())))
        } else {
            None
        };

        let session_entity = cx.new(|_| PlaySessionEntity::new(persist_path));
        let turn_entity = cx.new(|_| PlayTurnEntity::new());
        let animation_entity = cx.new(|_| {
            if silent_audio {
                PlayAnimationEntity::silent(local_state.play_sounds)
            } else {
                PlayAnimationEntity::new(local_state.play_sounds)
            }
        });
        animation_entity.update(cx, |anim, _| {
            anim.set_human_speed(local_state.play_options.human.millis(false))
        });
        let board_stage = cx.new(|cx| {
            PlayBoardStage::new(
                Arc::clone(&atlas),
                animation_entity.clone(),
                turn_entity.clone(),
                window,
                cx,
            )
        });
        let live_board_view = board_stage.read(cx).board_view().clone();
        live_board_view.update(cx, |bv, _| bv.set_external_animation_clock(true));
        animation_entity.update(cx, |anim, _| {
            anim.attach_board_view(live_board_view.downgrade());
        });
        let match_header_status = cx.new(|cx| {
            PlayMatchHeaderStatusView::new(
                session_entity.clone(),
                animation_entity.clone(),
                turn_entity.clone(),
                cx,
            )
        });
        let status_view: gpui_kit::AnyView = match_header_status.clone().into();
        board_stage.update(cx, |stage, cx| stage.set_status_view(status_view, cx));
        let sounds_enabled = local_state.play_sounds;
        let preview_board = cx.new(|cx| {
            let mut bv = BoardView::new("play-candidate-preview-board", atlas);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            bv.set_audio(None);
            bv.set_show_player_bars(false, cx);
            bv
        });

        let setup_choices = PlaySetupChoices {
            saved: cx
                .try_global::<DesktopAppContext>()
                .is_none()
                .then_some(SavedPlayDefaults::default()),
            ..PlaySetupChoices::default()
        };
        let setup_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(I18n::t(locale, "play", "you"))
                .default_value(setup_choices.player_name.clone())
        });
        let setup_opponent_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(I18n::t(locale, "play", "black"))
                .default_value(setup_choices.opponent_name.clone())
        });

        let tutor_threshold_input = cx.new(|cx| {
            DecimalInput::new(
                DecimalInputConfig::new("play-live-tutor-threshold", 0.005)
                    .min(0.001)
                    .max(1.0)
                    .separator(locale.decimal_separator())
                    .width(92.0),
                format!("{:.3}", setup_choices.tutor_threshold),
                None,
                window,
                cx,
            )
        });

        let sub_threshold = cx.subscribe_in(
            &tutor_threshold_input,
            window,
            |this, _, commit: &DecimalInputCommit, window, cx| {
                this.save_tutor_threshold(&commit.0, window, cx);
            },
        );
        let sub_name = cx.subscribe_in(
            &setup_name_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.setup_choices.player_name = state.read(cx).value().to_string();
                    this.setup_choices.name_edited = true;
                    cx.notify();
                } else if matches!(event, InputEvent::PressEnter { .. }) {
                    this.start_setup_match(window, cx);
                }
            },
        );
        let sub_opponent_name = cx.subscribe_in(
            &setup_opponent_name_input,
            window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.setup_choices.opponent_name = state.read(cx).value().to_string();
                    this.setup_choices.opponent_name_edited = true;
                    cx.notify();
                } else if matches!(event, InputEvent::PressEnter { .. }) {
                    this.start_setup_match(window, cx);
                }
            },
        );

        let sub_session = cx.subscribe_in(
            &session_entity,
            window,
            |this, _ent, event: &PlaySessionEvent, window, cx| {
                this.handle_session_event(event.clone(), window, cx);
            },
        );

        // Subscribe ONLY to PlayAnimationEvent (Started / Settled), NEVER to
        // per-frame ticks — keeping PlayWorkspace & PlayHistory out of the 60–120fps loop!
        let sub_anim = cx.subscribe_in(
            &animation_entity,
            window,
            |this, _ent, event: &PlayAnimationEvent, window, cx| {
                this.handle_animation_event(*event, window, cx);
            },
        );

        let sub_stage = cx.subscribe_in(
            &board_stage,
            window,
            |this, _stage, event: &PlayStageEvent, window, cx| {
                this.handle_stage_event(*event, window, cx);
            },
        );

        let theme_config = cx
            .try_global::<DesktopAppContext>()
            .map(|ctx| ctx.board_config.clone())
            .unwrap_or_else(|| BoardThemeConfig {
                board_theme: local_state.board_theme,
                move_preview_arrow_color: local_state.move_preview_arrow_color,
                move_preview_arrow_opacity: local_state.move_preview_arrow_opacity,
                ..BoardThemeConfig::default()
            });

        let mut ws = Self {
            visible: true,
            focus_handle: cx.focus_handle(),
            session_entity,
            turn_entity,
            animation_entity,
            board_stage,
            match_header_status,
            preview_board,
            sounds_enabled,
            options: local_state.play_options,
            setup_open: initial_setup_open,
            // CRITICAL: automatic empty-state setup MUST NOT steal focus!
            setup_focus_on_open: false,
            setup_choices,
            setup_name_input,
            setup_opponent_name_input,
            engines: Vec::new(),
            _engines_read: None,
            manual_dice_draft: [None, None],
            tutor_threshold_input,
            threshold_saving: false,
            threshold_saved_indicator: false,
            dialog_state: PlayBoardDialogState::new(cx.focus_handle()),
            resign_open: false,
            resign_level: ResignLevel::Single,
            forfeit_open: false,
            pause_warning_open: false,
            hint_open: false,
            hint_ready: false,
            coach_details_open: false,
            learning_review_open: false,
            more_menu_open: false,
            acknowledged_match_key: None,
            selected_candidate: None,
            preview_mode: BoardViewMode::Arrows,
            review: PlayHistoryReviewState::default(),
            original_turn: None,
            replay_index: None,
            marks: local_state.play_marks.clone(),
            rows: Default::default(),
            history_scroll: ScrollHandle::new(),
            pending_history_scroll_to_bottom: false,
            history_collapsed: local_state.play_history_collapsed,
            _history_read: None,
            study_read: None,
            auto_money_reviews: HashSet::new(),
            auto_opening_tokens: HashSet::new(),
            initialized_restore: false,
            theme_config,
            render_count: 0,
            _subscriptions: vec![
                sub_threshold,
                sub_name,
                sub_opponent_name,
                sub_session,
                sub_anim,
                sub_stage,
            ],
        };

        if has_backend {
            ws.load_setup_metadata(window, cx);
            if let Some(id) = stored_session_id {
                ws.initialized_restore = true;
                ws.session_entity.update(cx, |s, cx| {
                    s.load_session(id, false, true, window, cx);
                });
            }
        }
        ws.push_stage_snapshot(cx);
        ws
    }

    /// Required public hook: shows or hides the Play workspace.
    ///
    /// Hiding immediately silences `PlayAudioEngine` and cancels running animations.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.animation_entity.update(cx, |anim, cx| {
            anim.set_visible(visible, cx);
        });
        if !visible {
            self.restore_turn(cx);
            self.replay_index = None;
            self.more_menu_open = false;
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    /// Required public hook: opens or resumes a specific play session by ID.
    ///
    /// Replaces any abortable `InitialLoad`, while respecting an in-flight
    /// non-abortable `Mutation`.
    pub fn open_session(
        &mut self,
        session_id: Uuid,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_turn(cx);
        self.initialized_restore = true;
        self.setup_open = false;
        self.more_menu_open = false;
        self.animation_entity.update(cx, |anim, cx| anim.cancel(cx));
        self.session_entity.update(cx, |s, cx| {
            s.load_session(session_id, resume, false, window, cx);
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    /// Explicitly opens the New Match setup dialog (triggered by user action or
    /// `Cmd+N`), which DOES move focus into the dialog unlike empty-state entry.
    pub fn open_new_match_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ui_busy(cx) {
            return;
        }
        self.restore_turn(cx);
        self.show_setup(true);
        self.pause_warning_open = false;
        self.forfeit_open = false;
        self.more_menu_open = false;
        self.session_entity.update(cx, |s, cx| s.clear_error(cx));
        self.load_setup_metadata(window, cx);
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn show_setup(&mut self, focus_on_open: bool) {
        if !self.setup_open {
            if let Some(saved) = self.setup_choices.saved {
                self.setup_choices.restore_bot_default(saved, &self.engines);
            }
            self.setup_choices.mode_override = None;
            self.setup_choices.training_auto_analysis_override = None;
            self.setup_choices.human_player_override = None;
            self.setup_choices.match_length_override = None;
        }
        self.setup_focus_on_open = focus_on_open;
        self.setup_open = true;
    }

    #[cfg(test)]
    pub fn is_setup_open(&self) -> bool {
        self.visible && self.setup_open
    }

    pub fn session<'a>(&self, cx: &'a App) -> Option<&'a PlaySession> {
        self.session_entity.read(cx).session()
    }

    pub fn active_interruption(&self, cx: &App) -> Option<PlayInterruption> {
        let session = self.session(cx);
        let paused = session.is_some_and(|s| s.paused);
        let animating = self.animation_entity.read(cx).is_animating();
        let pending_roll = self.animation_entity.read(cx).pending_roll();
        let review_active = self.review.is_active(session);
        let coach_decision = self.coach_decision(session, cx);
        let match_key = session.map(|s| format!("{}:{}", s.id, s.game_no));
        let acknowledged = match_key.is_some() && self.acknowledged_match_key == match_key;

        resolve_play_interruption(PlayInterruptionInput {
            session,
            blocked: !self.visible
                || self.setup_open
                || paused
                || review_active
                || animating
                || pending_roll.is_some(),
            resign_open: self.resign_open,
            hint_open: self.hint_open,
            coaching: coach_decision.is_some(),
            acknowledged,
        })
    }

    #[cfg(test)]
    pub fn session_entity(&self) -> &Entity<PlaySessionEntity> {
        &self.session_entity
    }

    #[cfg(test)]
    pub fn turn_entity(&self) -> &Entity<PlayTurnEntity> {
        &self.turn_entity
    }

    #[cfg(test)]
    pub fn animation_entity(&self) -> &Entity<PlayAnimationEntity> {
        &self.animation_entity
    }

    #[cfg(test)]
    pub fn board_stage(&self) -> &Entity<PlayBoardStage> {
        &self.board_stage
    }

    #[cfg(test)]
    pub fn render_count(&self) -> u64 {
        self.render_count
    }

    pub(crate) fn set_play_defaults(
        &mut self,
        defaults: SavedPlayDefaults,
        cx: &mut Context<Self>,
    ) {
        if self
            .setup_choices
            .saved
            .is_none_or(|saved| defaults.revision >= saved.revision)
        {
            self.setup_choices.saved = Some(defaults);
            if !self.setup_choices.bot_edited {
                self.setup_choices
                    .restore_bot_default(defaults, &self.engines);
            }
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }

    /// Updates the active board/checker/cube/dice artwork configuration live
    /// (for example after Settings applies a built-in or BGBlitz theme).
    pub fn set_theme_config(&mut self, config: BoardThemeConfig, cx: &mut Context<Self>) {
        self.theme_config = config;
        self.push_stage_snapshot(cx);
        self.sync_preview_board(cx);
        cx.notify();
    }

    fn is_ui_busy(&self, cx: &App) -> bool {
        self.session_entity.read(cx).is_busy() || self.animation_entity.read(cx).is_animating()
    }

    fn coach_decision<'a>(
        &self,
        session: Option<&'a PlaySession>,
        _cx: &App,
    ) -> Option<&'a neondojo::play::PlayDecision> {
        let session = session?;
        if !self.visible || self.setup_open || session.paused {
            return None;
        }
        let fb = play_feedback_state(Some(session));
        if fb.mode == PlayMode::Coach && fb.awaiting {
            fb.pending
        } else {
            None
        }
    }

    fn player_name(&self, session: Option<&PlaySession>, player: i32, cx: &App) -> String {
        let locale = current_locale(cx);
        let fallback_color =
            || I18n::t(locale, "play", if player == 0 { "white" } else { "black" }).to_string();
        match session {
            Some(s) if player == s.human_player => {
                if s.human_name.trim().is_empty() {
                    if s.is_human_vs_human() {
                        fallback_color()
                    } else {
                        I18n::t(locale, "play", "you").to_string()
                    }
                } else {
                    s.human_name.clone()
                }
            }
            Some(s) if s.is_human_vs_human() => s
                .opponent_name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(fallback_color),
            Some(_) => I18n::t(locale, "play", "bot").to_string(),
            None => fallback_color(),
        }
    }

    fn load_setup_metadata(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let (tx, rx) = tokio::sync::oneshot::channel();
        let task = TokioBridge::read(cx, move || async move {
            let engines = facade.list_engines().await.unwrap_or_default();
            let config = facade.get_configuration().await.ok();
            let _ = tx.send((engines, config));
        });
        self._engines_read = Some(task);

        cx.spawn_in(window, async move |this, cx| {
            let Ok((engines, cfg_state)) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |ws, window, cx| {
                ws.engines = engines;
                if let Some(cfg) = cfg_state {
                    ws.set_play_defaults(
                        SavedPlayDefaults::from_profile(
                            &cfg.current_configuration.play,
                            cfg.revision,
                        ),
                        cx,
                    );
                    ws.setup_choices.refresh_profile(&cfg.current_configuration);
                    if !ws.setup_choices.name_edited {
                        ws.setup_name_input.update(cx, |inp, cx| {
                            inp.set_value(ws.setup_choices.player_name.clone(), window, cx);
                        });
                    }
                    ws.theme_config = crate::settings::board::appearance_to_board_config(
                        &cfg.current_configuration.appearance,
                    );
                }
                ws.setup_choices.reconcile_strength(&ws.engines);
                ws.push_stage_snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn export_sgf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let session_id = session.id;
        let filename = format!("neondojo-match-{session_id}.sgf");
        let target = dirs::download_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join(&filename);
        let write_target = target.clone();
        let write_task = TokioBridge::write(cx, move || async move {
            let sgf = facade.play_session_sgf(session_id).await?;
            Ok::<_, neondojo::domain_error::DomainError>(tokio::fs::write(&write_target, sgf).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = write_task.await;
            let _ = this.update_in(cx, |_ws, _window, cx| {
                match format_facade_task_result(current_locale(cx), result) {
                    Ok(Ok(())) => {
                        let locale = current_locale(cx);
                        cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                            id: SharedString::from(format!("play-sgf-{session_id}")),
                            kind: BannerKind::Success,
                            title: None,
                            message: AppNoticeText::Literal(
                                I18n::format(
                                    locale,
                                    "play",
                                    "sgfSaved",
                                    &[("path", target.display().to_string().into())],
                                )
                                .into(),
                            ),
                            dismissible: true,
                        }));
                    }
                    Ok(Err(err)) => {
                        let locale = current_locale(cx);
                        cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                            id: SharedString::from(format!("play-sgf-{session_id}")),
                            kind: BannerKind::Error,
                            title: None,
                            message: AppNoticeText::Literal(
                                I18n::format(
                                    locale,
                                    "play",
                                    "sgfSaveError",
                                    &[("error", err.to_string().into())],
                                )
                                .into(),
                            ),
                            dismissible: true,
                        }));
                    }
                    Err(err) => {
                        cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                            id: SharedString::from("play-sgf-error"),
                            kind: BannerKind::Error,
                            title: None,
                            message: AppNoticeText::Literal(err.into()),
                            dismissible: true,
                        }));
                    }
                }
            });
        })
        .detach();
    }

    fn open_learning_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if session.review.is_some() {
            self.learning_review_open = true;
            cx.notify();
        } else {
            self.learning_review_open = true;
            self.session_entity.update(cx, |s, cx| {
                s.review_session(window, cx);
            });
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }

    fn render_error_banner(&self, p: NeonPalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session_ref = self.session_entity.read(cx);
        let err = session_ref.error()?;
        let non_dismissible = session_ref.requires_reload();
        let locale = current_locale(cx);
        let msg = if self.hint_open {
            format!("{} {}", I18n::t(locale, "play", "hintError"), err.message)
        } else {
            err.message.clone()
        };
        let retry_label = I18n::t(locale, "play", "retry");
        let banner = StatusBanner::new("play-error-banner", BannerKind::Error, msg)
            .palette(p)
            .on_retry(
                retry_label,
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.session_entity.update(cx, |s, cx| {
                        s.retry(window, cx);
                    });
                }),
            );
        let banner = if non_dismissible {
            banner
        } else {
            banner.on_dismiss(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.session_entity.update(cx, |s, cx| s.clear_error(cx));
            }))
        };
        Some(banner.into_any_element())
    }

    fn render_match_header(
        &self,
        session: &PlaySession,
        ui_busy: bool,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = current_locale(cx);
        let paused = session.paused;
        let money_finished = is_money_game_finished(Some(session));
        if self.original_turn.is_some() {
            return div()
                .id("play-exploring")
                .test_support()
                .h_flex()
                .gap(px(12.))
                .items_center()
                .child(div().text_label().text_color(p.accent).child(I18n::t(
                    locale,
                    "play",
                    "exploring",
                )))
                .child(
                    ActionButton::new("play-restore")
                        .label(I18n::t(locale, "play", "restore"))
                        .shortcut("Esc")
                        .primary()
                        .palette(p)
                        .on_click(cx.listener(|ws, _: &ClickEvent, _, cx| ws.restore_turn(cx))),
                )
                .into_any_element();
        }
        let interruption = self.active_interruption(cx);
        let review_active = self.review.is_active(Some(session));
        let fb = play_feedback_state(Some(session));
        let sounds_on = self.sounds_enabled;

        let mode_disabled = ui_busy
            || paused
            || matches!(session.phase, PlayPhase::MatchOver)
            || money_finished
            || interruption.is_some();

        let mode_group = play_mode_radios(
            "play-live-mode-group",
            session.play_mode,
            ModeDescriptions::LabelsOnly,
            locale,
            p,
            mode_disabled,
            cx.processor(Self::switch_mode),
        );

        let show_take_back = session.supports_take_back()
            && !paused
            && !session.money_session_ended
            && !review_active
            && interruption.is_none();
        let can_resign = !paused
            && session.is_human_turn()
            && matches!(session.phase, PlayPhase::Roll | PlayPhase::Move)
            && interruption.is_none()
            && !review_active
            && !fb.awaiting;
        let can_pause = !paused
            && !session.money_session_ended
            && (!matches!(session.phase, PlayPhase::MatchOver) || money_finished)
            && interruption.is_none();
        let can_forfeit =
            session.match_length > 0 && !paused && !matches!(session.phase, PlayPhase::MatchOver);

        div()
            .id("play-match-header")
            .test_support()
            .h_flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(4.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(mode_group)
                    .when(!session.is_human_vs_human(), |row| {
                        row.child(
                            div()
                                .id("play-rating-status")
                                .test_support()
                                .text_meta()
                                .text_color(p.muted)
                                .child(I18n::t(
                                    locale,
                                    "play",
                                    if session.learning_used || !fb.competition {
                                        "assistedMatch"
                                    } else {
                                        "unassistedMatch"
                                    },
                                )),
                        )
                    })
                    .when(session.play_mode == PlayMode::Tutor, |this| {
                        this.child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(div().text_meta().text_color(p.muted).child(I18n::t(
                                    locale,
                                    "play-mode",
                                    "threshold",
                                )))
                                .child(self.tutor_threshold_input.clone())
                                .when(
                                    self.threshold_saving || self.threshold_saved_indicator,
                                    |s| {
                                        let key = if self.threshold_saving {
                                            "thresholdSaving"
                                        } else {
                                            "thresholdSaved"
                                        };
                                        s.child(
                                            div().text_micro().text_color(p.muted).child(I18n::t(
                                                locale,
                                                "play-mode",
                                                key,
                                            )),
                                        )
                                    },
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_wrap()
                    .child(self.option_button("play-human-speed", Setting::Human, p, cx))
                    .child(self.option_button("play-layout", Setting::Layout, p, cx))
                    .child(
                        Switch::new("play-sound-toggle")
                            .label(I18n::t(locale, "play", "sounds"))
                            .checked(sounds_on)
                            .on_change(cx.listener(|this, &enabled, _window, cx| {
                                this.set_sounds_enabled(enabled, cx);
                            })),
                    )
                    .when(show_take_back, |this| {
                        this.child(
                            ActionButton::new("play-header-take-back")
                                .icon(ActionIconName::Undo)
                                .label(I18n::t(locale, "play", "takeBack"))
                                .tooltip(I18n::t(locale, "play", "takeBackHelp"))
                                .disabled(ui_busy || !session.can_take_back)
                                .palette(p)
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.take_back_turn(window, cx);
                                })),
                        )
                    })
                    .when(can_pause, |this| {
                        this.child(
                            ActionButton::new("play-header-pause")
                                .icon(ActionIconName::Pause)
                                .label(I18n::t(locale, "play", "pauseMatch"))
                                .disabled(ui_busy)
                                .palette(p)
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.request_pause(window, cx);
                                })),
                        )
                    })
                    .when(paused, |this| {
                        this.child(
                            ActionButton::new("play-header-resume")
                                .icon(ActionIconName::Resume)
                                .label(I18n::t(locale, "play", "resumeMatch"))
                                .primary()
                                .disabled(ui_busy)
                                .palette(p)
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.resume_match(window, cx);
                                })),
                        )
                    })
                    .child(
                        gpui_kit::component::popover::Popover::new("play-more-popover")
                            .anchor(gpui_kit::Anchor::TopRight)
                            .open(self.more_menu_open)
                            .on_open_change(cx.listener(move |this, &open, _, cx| {
                                this.more_menu_open = open && !ui_busy;
                                cx.notify();
                            }))
                            .trigger(
                                ActionButton::new("play-header-more")
                                    .icon(ActionIconName::More)
                                    .tooltip(I18n::t(locale, "play", "moreActions"))
                                    .compact()
                                    .disabled(ui_busy)
                                    .palette(p),
                            )
                            .appearance(false)
                            .when(self.more_menu_open, |popover| {
                                popover.child(
                                    div()
                                        .id("play-more-menu")
                                        .test_support()
                                        .v_flex()
                                        .gap(px(6.0))
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(p.border_strong)
                                        .bg(p.surface_alt)
                                        .when(self.can_explore(session, cx), |m| {
                                            m.child(
                                                ActionButton::new("play-explore")
                                                    .label(I18n::t(locale, "play", "explore"))
                                                    .palette(p)
                                                    .on_click(cx.listener(
                                                        |ws, _: &ClickEvent, _, cx| ws.explore(cx),
                                                    )),
                                            )
                                        })
                                        .when(
                                            !review_active
                                                && !fb.awaiting
                                                && interruption.is_none()
                                                && session.history
                                                    [history::visible_history_start(session)..]
                                                    .iter()
                                                    .any(|turn| turn.dice.len() == 2),
                                            |m| {
                                                m.child(
                                                    ActionButton::new("play-replay")
                                                        .label(I18n::t(locale, "play", "replay"))
                                                        .palette(p)
                                                        .on_click(cx.listener(
                                                            |ws, _: &ClickEvent, win, cx| {
                                                                ws.replay(win, cx)
                                                            },
                                                        )),
                                                )
                                            },
                                        )
                                        .when_some(self.current_mark(session), |m, key| {
                                            m.child(
                                                ActionButton::new("play-mark")
                                                    .label(I18n::t(
                                                        locale,
                                                        "play",
                                                        if self.marks.contains(&key) {
                                                            "unmark"
                                                        } else {
                                                            "mark"
                                                        },
                                                    ))
                                                    .shortcut("M")
                                                    .palette(p)
                                                    .on_click(cx.listener(
                                                        |ws, _: &ClickEvent, _, cx| {
                                                            ws.toggle_mark(cx)
                                                        },
                                                    )),
                                            )
                                        })
                                        .when(can_resign, |this| {
                                            this.child(
                                                ActionButton::new("play-header-resign")
                                                    .icon(ActionIconName::Resign)
                                                    .label(I18n::t(
                                                        locale,
                                                        "play-resign",
                                                        "confirmGame",
                                                    ))
                                                    .disabled(ui_busy)
                                                    .palette(p)
                                                    .on_click(cx.listener(
                                                        |this, _: &ClickEvent, _window, cx| {
                                                            if !this.is_ui_busy(cx) {
                                                                this.session_entity
                                                                    .update(cx, |s, cx| {
                                                                        s.clear_error(cx)
                                                                    });
                                                                this.more_menu_open = false;
                                                                this.resign_level =
                                                                    ResignLevel::Single;
                                                                this.resign_open = true;
                                                                this.push_stage_snapshot(cx);
                                                                cx.notify();
                                                            }
                                                        },
                                                    )),
                                            )
                                        })
                                        .child(self.option_button(
                                            "play-bot-speed",
                                            Setting::Bot,
                                            p,
                                            cx,
                                        ))
                                        .child(self.option_button(
                                            "play-sources",
                                            Setting::Highlights,
                                            p,
                                            cx,
                                        ))
                                        .child(self.option_button(
                                            "play-clock",
                                            Setting::Clock,
                                            p,
                                            cx,
                                        ))
                                        .when(session.play_mode == PlayMode::Coach, |m| {
                                            m.child(self.option_button(
                                                "play-coaching",
                                                Setting::Coaching,
                                                p,
                                                cx,
                                            ))
                                        })
                                        .when(can_forfeit && interruption.is_none(), |m| {
                                            m.child(
                                                ActionButton::new("play-menu-forfeit")
                                                    .icon(ActionIconName::Resign)
                                                    .label(I18n::t(
                                                        locale,
                                                        "play-resign",
                                                        "forfeitMatch",
                                                    ))
                                                    .danger()
                                                    .disabled(ui_busy || review_active)
                                                    .palette(p)
                                                    .on_click(cx.listener(
                                                        |this, _: &ClickEvent, _window, cx| {
                                                            this.more_menu_open = false;
                                                            this.forfeit_open = true;
                                                            this.push_stage_snapshot(cx);
                                                            cx.notify();
                                                        },
                                                    )),
                                            )
                                        })
                                        .when(
                                            interruption != Some(PlayInterruption::MatchOver),
                                            |m| {
                                                m.child(
                                                    ActionButton::new("play-menu-new-match")
                                                        .icon(ActionIconName::NewGame)
                                                        .label(I18n::t(locale, "play", "newMatch"))
                                                        .disabled(ui_busy)
                                                        .palette(p)
                                                        .on_click(cx.listener(
                                                            |this, _: &ClickEvent, window, cx| {
                                                                this.open_new_match_setup(
                                                                    window, cx,
                                                                );
                                                            },
                                                        )),
                                                )
                                            },
                                        ),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn build_feedback_callbacks(&self, cx: &mut Context<Self>) -> PlayFeedbackCallbacks {
        let weak_retry = cx.weak_entity();
        let weak_reveal = cx.weak_entity();
        let weak_cont = cx.weak_entity();
        let weak_sel = cx.weak_entity();
        let weak_mode = cx.weak_entity();
        let weak_reset = cx.weak_entity();

        PlayFeedbackCallbacks {
            on_retry: Rc::new(move |window, cx| {
                let _ = weak_retry.update(cx, |ws, cx| {
                    ws.request_feedback(FeedbackOperation::Retry, window, cx);
                });
            }),
            on_reveal: Rc::new(move |window, cx| {
                let _ = weak_reveal.update(cx, |ws, cx| {
                    ws.request_feedback(FeedbackOperation::Reveal, window, cx);
                });
            }),
            on_continue: Rc::new(move |window, cx| {
                let _ = weak_cont.update(cx, |ws, cx| {
                    ws.continue_pending_decision(window, cx);
                });
            }),
            on_select_candidate: Rc::new(move |idx, _window, cx| {
                let _ = weak_sel.update(cx, |ws, cx| {
                    ws.selected_candidate = Some(idx);
                    ws.sync_preview_board(cx);
                    cx.notify();
                });
            }),
            on_preview_mode: Rc::new(move |mode, _window, cx| {
                let _ = weak_mode.update(cx, |ws, cx| {
                    ws.preview_mode = mode;
                    ws.sync_preview_board(cx);
                    cx.notify();
                });
            }),
            on_reset_preview: Rc::new(move |_window, cx| {
                let _ = weak_reset.update(cx, |ws, cx| {
                    ws.selected_candidate = None;
                    ws.preview_mode = BoardViewMode::Arrows;
                    ws.sync_preview_board(cx);
                    cx.notify();
                });
            }),
        }
    }
}

impl Render for PlayWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_count = self.render_count.saturating_add(1);
        let locale = current_locale(cx);
        let p = NeonTheme::current_palette(cx);
        let session = self.session_entity.read(cx).snapshot();
        let ui_busy = self.session_entity.read(cx).is_busy();
        let interruption = self.active_interruption(cx);

        let top_error_banner = if !self.setup_open
            && interruption.is_none()
            && !self.pause_warning_open
            && !self.forfeit_open
            && !(self.coach_details_open && self.coach_decision(session.as_deref(), cx).is_some())
        {
            self.render_error_banner(p, cx)
        } else {
            None
        };

        let review_toolbar = session.as_deref().and_then(|s| {
            let w_ret = cx.weak_entity();
            let w_mode = cx.weak_entity();
            let w_retry = cx.weak_entity();
            render_play_history_review_toolbar(
                &self.review,
                s,
                p,
                Rc::new(move |_win, cx| {
                    let _ = w_ret.update(cx, |ws, cx| ws.exit_history_review(cx));
                }),
                Rc::new(move |mode, _win, cx| {
                    let _ = w_mode.update(cx, |ws, cx| {
                        ws.review.set_view_mode(mode);
                        ws.push_stage_snapshot(cx);
                        cx.notify();
                    });
                }),
                Rc::new(move |win, cx| {
                    let _ = w_retry.update(cx, |ws, cx| {
                        if let Some(session) = ws.session_entity.read(cx).snapshot()
                            && ws.review.is_active(Some(&session))
                        {
                            ws.fetch_history_snapshots(&session, win, cx);
                            ws.push_stage_snapshot(cx);
                            cx.notify();
                        }
                    });
                }),
                cx,
            )
        });

        let narrow = window.viewport_size().width < px(900.0);
        let history_panel = session
            .as_ref()
            .filter(|_| self.original_turn.is_none() && self.options.layout != Layout::Focus)
            .map(|s| {
                let follow = std::mem::take(&mut self.pending_history_scroll_to_bottom);
                if follow {
                    self.history_scroll.scroll_to_bottom();
                }
                let fb = play_feedback_state(Some(s));
                let money_finished = is_money_game_finished(Some(s));
                let show_decisions =
                    !fb.competition || matches!(s.phase, PlayPhase::MatchOver) || money_finished;
                let show_review_actions = matches!(s.phase, PlayPhase::MatchOver) || money_finished;
                let white = self.player_name(Some(s), 0, cx);
                let black = self.player_name(Some(s), 1, cx);
                let w = cx.weak_entity();
                render_play_history_panel(
                    s,
                    &white,
                    &black,
                    self.review.selected_index(Some(s)),
                    &self.history_scroll,
                    &mut self.rows,
                    &self.marks,
                    follow,
                    ui_busy || fb.awaiting,
                    show_decisions,
                    show_review_actions,
                    s.paused,
                    narrow,
                    self.history_collapsed,
                    p,
                    PlayHistoryCallbacks {
                        on_filter: {
                            let w = w.clone();
                            Rc::new(move |_, cx| {
                                let _ = w.update(cx, |ws, cx| {
                                    ws.rows.next_filter(show_decisions);
                                    ws.exit_history_review(cx);
                                    cx.notify();
                                });
                            })
                        },
                        on_select: {
                            let w = w.clone();
                            Rc::new(move |idx, win, cx| {
                                let _ =
                                    w.update(cx, |ws, cx| ws.select_history_index(idx, win, cx));
                            })
                        },
                        on_export_sgf: {
                            let w = w.clone();
                            Rc::new(move |win, cx| {
                                let _ = w.update(cx, |ws, cx| ws.export_sgf(win, cx));
                            })
                        },
                        on_open_learning_review: {
                            let w = w.clone();
                            Rc::new(move |win, cx| {
                                let _ = w.update(cx, |ws, cx| ws.open_learning_review(win, cx));
                            })
                        },
                        on_open_study_report: {
                            let w = w.clone();
                            Rc::new(move |mid, _win, cx| {
                                let _ = w.update(cx, |_ws, cx| {
                                    cx.emit(WorkspaceEvent::OpenStudyReport { match_id: mid });
                                });
                            })
                        },
                        on_toggle_collapsed: {
                            let w = w;
                            Rc::new(move |_win, cx| {
                                let _ = w.update(cx, |ws, cx| {
                                    ws.set_history_collapsed(!ws.history_collapsed, cx);
                                });
                            })
                        },
                    },
                    cx,
                )
            });

        let header = match session.as_deref() {
            Some(s) => Some(self.render_match_header(s, ui_busy, p, cx)),
            None if !self.setup_open => Some(
                div()
                    .id("play-empty-header")
                    .test_support()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .child(
                        div()
                            .text_page()
                            .text_color(p.text)
                            .child(I18n::t(locale, "play", "title")),
                    )
                    .child(
                        ActionButton::new("play-empty-new-match")
                            .icon(ActionIconName::NewGame)
                            .label(I18n::t(locale, "play", "newMatch"))
                            .primary()
                            .disabled(ui_busy)
                            .palette(p)
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_new_match_setup(window, cx);
                            })),
                    )
                    .into_any_element(),
            ),
            None => None,
        };

        let mut keys = KeyContext::default();
        if self.setup_open {
            keys.add(CTX_PLAY_SETUP);
        } else {
            keys.add(CTX_PLAY);
            keys.add(CTX_BOARD_REVIEW);
        }
        let dialog = self.render_active_dialog(p, window, cx);
        let (setup_dialog, board_dialog) = if self.setup_open {
            (dialog, None)
        } else {
            (None, dialog)
        };

        div()
            .id("play-workspace")
            .test_support()
            .relative()
            .track_focus(&self.focus_handle)
            .key_context(keys)
            .on_action(
                cx.listener(|ws, _: &StartPlayMatch, window, cx| ws.start_setup_match(window, cx)),
            )
            .on_action(cx.listener(Self::handle_primary_step))
            .on_action(cx.listener(Self::handle_offer_double))
            .on_action(cx.listener(Self::handle_request_hint))
            .on_action(cx.listener(Self::handle_undo_step))
            .on_action(cx.listener(Self::handle_return_to_live))
            .on_action(cx.listener(Self::handle_show_initial))
            .on_action(cx.listener(Self::handle_show_final))
            .on_key_down(cx.listener(Self::handle_play_key_down))
            .v_flex()
            .flex_1()
            .size_full()
            .min_h(px(0.0))
            .p(px(12.0))
            .gap(px(10.0))
            .bg(p.bg)
            .when_some(header, |this, hdr| this.child(hdr))
            .when_some(top_error_banner, |this, err| this.child(err))
            .child(
                div()
                    .flex()
                    .when(narrow, |el| el.flex_col_reverse())
                    .when(!narrow, |el| el.flex_row())
                    .items_stretch()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap(px(12.0))
                    .when_some(history_panel, |this, hist| this.child(hist))
                    .child(
                        div()
                            .id("play-table-stage-container")
                            .test_support()
                            .relative()
                            .v_flex()
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .gap(px(8.0))
                            .when_some(review_toolbar, |this, tb| this.child(tb))
                            .child(self.board_stage.clone())
                            .when_some(board_dialog, |this, dlg| this.child(dlg)),
                    ),
            )
            .when_some(setup_dialog, |this, dlg| this.child(dlg))
    }
}

#[cfg(test)]
mod layout_tests;

#[cfg(test)]
pub(crate) mod tests;
