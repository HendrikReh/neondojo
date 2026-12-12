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

mod active_dialog;
pub mod animation;
pub mod board_dialog;
pub mod board_stage;
pub mod dialogs;
pub mod history;
pub mod interruption;
pub mod scoreboard;
pub mod session;
pub mod setup_dialog;
pub mod turn;

use crate::app_context::DesktopAppContext;
use crate::events::{ChangedMatches, WorkspaceEvent};
use crate::i18n::{current_locale, format_domain_error};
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
    PlayBoardDialogProps, PlayBoardDialogState, render_play_board_dialog,
};
use crate::workspaces::play::board_stage::{PlayBoardStage, PlayStageEvent, PlayStageSnapshot};
use crate::workspaces::play::dialogs::{
    PlayFeedbackCallbacks, PlayResultCallbacks, ResignLevel, has_play_move_preview,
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
    PlaySetupCallbacks, PlaySetupChoices, render_play_setup_form,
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
    FeedbackOperation, PAUSED_MATCHES_DATABASE_ID, PlayMode, PlayPhase, PlaySession,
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
            _subscriptions: vec![sub_session, sub_anim, sub_turn],
        }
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
        div()
            .id("play-match-status")
            .test_support()
            .text_label()
            .text_color(p.accent)
            .child(status_text)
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
    history_scroll: ScrollHandle,
    pending_history_scroll_to_bottom: bool,
    /// Move history shown as a slim rail; restored from `LocalUiState`.
    history_collapsed: bool,
    _history_read: Option<ReadTask<()>>,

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
            history_scroll: ScrollHandle::new(),
            pending_history_scroll_to_bottom: false,
            history_collapsed: local_state.play_history_collapsed,
            _history_read: None,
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

    pub fn session_entity(&self) -> &Entity<PlaySessionEntity> {
        &self.session_entity
    }

    pub fn turn_entity(&self) -> &Entity<PlayTurnEntity> {
        &self.turn_entity
    }

    pub fn animation_entity(&self) -> &Entity<PlayAnimationEntity> {
        &self.animation_entity
    }

    pub fn board_stage(&self) -> &Entity<PlayBoardStage> {
        &self.board_stage
    }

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

    fn handle_session_event(
        &mut self,
        event: PlaySessionEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PlaySessionEvent::LoadingStarted => {
                self.animation_entity.update(cx, |anim, cx| anim.cancel(cx));
                self.review.reset();
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlaySessionEvent::StoredSessionMissing => {
                self.show_setup(false);
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlaySessionEvent::SwitchedToCompetition { match_id } => {
                cx.emit(WorkspaceEvent::PlaySwitchedToCompetition { match_id });
            }
            PlaySessionEvent::LibraryMutated => {
                cx.emit(WorkspaceEvent::LibraryMutated {
                    changed: ChangedMatches::None,
                });
            }
            PlaySessionEvent::Error(err) => {
                self.threshold_saving = false;
                if err.session_version_conflict {
                    self.turn_entity.update(cx, |turn, cx| turn.reset(cx));
                    self.resign_open = false;
                    self.forfeit_open = false;
                    self.pause_warning_open = false;
                }
                self.animation_entity
                    .update(cx, |anim, cx| anim.set_pending_roll(None, Some(window), cx));
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlaySessionEvent::Accepted(accepted) => {
                self.on_session_accepted(*accepted, window, cx);
            }
        }
    }

    fn on_session_accepted(
        &mut self,
        accepted: AcceptedSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = &accepted.session;
        self.setup_open = false;
        self.resign_open = false;
        self.forfeit_open = false;
        self.pause_warning_open = false;
        self.more_menu_open = false;
        let coach_id = |state| self.coach_decision(state, cx).map(|d| d.id);
        let pending_coach = coach_id(Some(session));
        if pending_coach != coach_id(accepted.previous.as_ref()) {
            self.coach_details_open = false;
            if pending_coach.is_some() {
                window.focus(&self.focus_handle, cx);
            }
        } else if accepted.previous.is_none() && self.visible && !window.has_active_dialog(cx) {
            // Transitioning from empty Play into an active session enables
            // Play keyboard shortcuts immediately without requiring a board click.
            window.focus(&self.focus_handle, cx);
        }
        if !accepted.preserve_steps {
            self.selected_candidate = None;
            // Keep staged manual dice only while a Coach/Tutor skipped-double
            // feedback decision is awaiting confirmation on the same roll.
            let pending_manual_roll = session.manual_dice
                && matches!(session.phase, PlayPhase::Roll)
                && session
                    .pending_decision
                    .as_ref()
                    .and_then(|d| d.action.as_deref())
                    == Some("roll");
            if !pending_manual_roll {
                self.manual_dice_draft = [None, None];
            }
        }
        if !accepted.same_session
            || !accepted.same_game
            || accepted.action == Some(PlayActionKind::TakeBack)
        {
            self.learning_review_open = false;
            self.acknowledged_match_key = None;
        }
        if self.hint_open
            && session
                .pending_decision
                .as_ref()
                .is_some_and(|d| d.revealed)
        {
            self.hint_ready = true;
        }
        if self.threshold_saving {
            self.threshold_saving = false;
            self.threshold_saved_indicator = true;
        }

        let review_reset = self.review.reset();
        if review_reset
            || should_autofocus_history(
                accepted.previous.as_ref(),
                session,
                accepted.same_session,
                accepted.same_game,
            )
        {
            self.pending_history_scroll_to_bottom = true;
        }
        if !accepted.same_session
            || accepted.previous.as_ref().is_none_or(|previous| {
                previous.play_mode != session.play_mode
                    || previous.tutor_threshold != session.tutor_threshold
            }) && !self
                .tutor_threshold_input
                .focus_handle(cx)
                .is_focused(window)
        {
            self.tutor_threshold_input.update(cx, |inp, cx| {
                inp.set_canonical_value(&format!("{:.3}", session.tutor_threshold), window, cx);
            });
        }

        let session_clone = session.clone();
        self.turn_entity.update(cx, |t, cx| {
            t.sync_session(Some(&session_clone), accepted.preserve_steps, cx);
        });

        // Clear indeterminate pending-roll spinner and play server action animations / cube sound.
        self.animation_entity
            .update(cx, |anim, cx| anim.set_pending_roll(None, Some(window), cx));
        if !accepted.from_load
            && self.visible
            && let (Some(prev), Some(act)) = (accepted.previous.as_ref(), accepted.action)
        {
            let awaiting_staged = session
                .pending_decision
                .as_ref()
                .and_then(|d| d.action.as_ref())
                .is_some();
            if !awaiting_staged {
                let frames = action_frames(prev, session, act);
                if !frames.is_empty() {
                    self.animation_entity.update(cx, |anim, cx| {
                        anim.enqueue(frames, Some(window), cx);
                    });
                }
            }
            if is_new_cube_offer(prev, session) {
                self.animation_entity.read(cx).play_cue(PlaySoundKind::Cube);
            }
        }

        self.sync_preview_board(cx);
        self.push_stage_snapshot(cx);
        self.maybe_auto_advance(window, cx);
        cx.notify();
    }

    fn handle_animation_event(
        &mut self,
        event: PlayAnimationEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event == PlayAnimationEvent::Settled {
            self.push_stage_snapshot(cx);
            self.maybe_auto_advance(window, cx);
            cx.notify();
        }
    }

    fn handle_stage_event(
        &mut self,
        event: PlayStageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PlayStageEvent::Roll => self.roll_turn(window, cx),
            PlayStageEvent::SetManualDie(slot, value) => {
                self.set_manual_die(slot, value, cx);
            }
            PlayStageEvent::SubmitManualDice => self.submit_manual_dice(window, cx),
            PlayStageEvent::Double => self.double_cube(window, cx),
            PlayStageEvent::Confirm(idx) => {
                self.dispatch_action(PlayActionKind::Move, Some(idx), None, None, window, cx);
            }
            PlayStageEvent::Pass => {
                self.dispatch_action(PlayActionKind::Pass, None, None, None, window, cx);
            }
            PlayStageEvent::ContinueDecision => self.continue_pending_decision(window, cx),
            PlayStageEvent::OpenCoachDetails => {
                self.coach_details_open = true;
                self.sync_preview_board(cx);
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            PlayStageEvent::RequestHint => {
                self.request_feedback(FeedbackOperation::Hint, window, cx)
            }
            PlayStageEvent::Undo => self.undo_checker_step(window, cx),
            PlayStageEvent::RetrySession => {
                self.session_entity.update(cx, |s, cx| {
                    s.retry(window, cx);
                });
            }
        }
    }

    /// Automatically progresses `OpeningRoll`, `OpeningResult`, and finished
    /// money-game auto-review checkpoints once idle.
    fn maybe_auto_advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible
            || self.setup_open
            || self.forfeit_open
            || self.session_entity.read(cx).is_busy()
            || self.session_entity.read(cx).error().is_some()
            || self.animation_entity.read(cx).is_animating()
        {
            return;
        }
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if session.paused || self.review.is_active(Some(&session)) {
            return;
        }

        // Money-game auto-review when a money game finishes.
        if is_money_game_finished(Some(&session)) && session.review.is_none() {
            let review_key = format!("{}:{}:{}", session.id, session.game_no, session.version);
            if self.auto_money_reviews.insert(review_key) {
                self.session_entity.update(cx, |s, cx| {
                    s.review_session(window, cx);
                });
            }
            return;
        }

        let phase_action = match session.phase {
            PlayPhase::OpeningRoll if !session.manual_dice => Some(PlayActionKind::OpeningRoll),
            PlayPhase::OpeningResult => Some(PlayActionKind::StartOpeningMove),
            _ => None,
        };
        if let Some(act) = phase_action
            && self
                .auto_opening_tokens
                .insert((session.id, session.version))
        {
            self.dispatch_action(act, None, None, None, window, cx);
        }
    }

    fn dispatch_action(
        &mut self,
        action: PlayActionKind,
        move_index: Option<usize>,
        decision_id: Option<Uuid>,
        resign_level: Option<i32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_action_with_dice(
            action,
            move_index,
            decision_id,
            resign_level,
            None,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_action_with_dice(
        &mut self,
        action: PlayActionKind,
        move_index: Option<usize>,
        decision_id: Option<Uuid>,
        resign_level: Option<i32>,
        dice: Option<[i32; 2]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if session.paused || self.is_ui_busy(cx) || self.review.is_active(Some(&session)) {
            return;
        }
        let show_pending_roll = !session.manual_dice
            && (action == PlayActionKind::OpeningRoll
                || (action == PlayActionKind::Roll
                    && (decision_id.is_some()
                        || matches!(
                            session.play_mode,
                            PlayMode::Competition | PlayMode::Training
                        )
                        || !session.can_double)));
        if show_pending_roll {
            self.animation_entity.update(cx, |anim, cx| {
                anim.set_pending_roll(Some(action), Some(window), cx);
            });
        }
        let started = self.session_entity.update(cx, |s, cx| {
            s.perform_action(
                action,
                move_index,
                decision_id,
                resign_level,
                dice,
                window,
                cx,
            )
        });
        if !started && show_pending_roll {
            self.animation_entity.update(cx, |anim, cx| {
                anim.set_pending_roll(None, Some(window), cx);
            });
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn set_manual_die(&mut self, slot: usize, value: u8, cx: &mut Context<Self>) {
        if slot >= 2 || !(1..=6).contains(&value) || self.is_ui_busy(cx) {
            return;
        }
        self.manual_dice_draft[slot] = Some(value);
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn submit_manual_dice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if !session.manual_dice
            || self.pause_warning_open
            || self.forfeit_open
            || self.active_interruption(cx).is_some()
        {
            return;
        }
        let [Some(d0), Some(d1)] = self.manual_dice_draft else {
            return;
        };
        let dice = [i32::from(d0), i32::from(d1)];
        match session.phase {
            PlayPhase::OpeningRoll => {
                if d0 == d1 {
                    return;
                }
                self.dispatch_action_with_dice(
                    PlayActionKind::OpeningRoll,
                    None,
                    None,
                    None,
                    Some(dice),
                    window,
                    cx,
                );
            }
            PlayPhase::Roll => {
                let routine_id = play_feedback_state(Some(&session))
                    .routine_roll
                    .map(|d| d.id);
                self.dispatch_action_with_dice(
                    PlayActionKind::Roll,
                    None,
                    routine_id,
                    None,
                    Some(dice),
                    window,
                    cx,
                );
            }
            _ => {}
        }
    }

    fn roll_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if session.manual_dice {
            self.submit_manual_dice(window, cx);
            return;
        }
        if !matches!(session.phase, PlayPhase::Roll)
            || self.pause_warning_open
            || self.active_interruption(cx).is_some()
        {
            return;
        }
        let routine_id = play_feedback_state(Some(&session))
            .routine_roll
            .map(|d| d.id);
        self.dispatch_action(PlayActionKind::Roll, None, routine_id, None, window, cx);
    }

    fn double_cube(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if !matches!(session.phase, PlayPhase::Roll)
            || !session.is_human_turn()
            || !session.can_double
            || self.pause_warning_open
            || self.active_interruption(cx).is_some()
        {
            return;
        }
        self.dispatch_action(PlayActionKind::Double, None, None, None, window, cx);
    }

    fn continue_pending_decision(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        let Some(decision) = session.pending_decision.as_ref() else {
            return;
        };
        let Some(act_str) = decision.action.as_deref() else {
            return;
        };
        let Some(kind) = PlayActionKind::from_action_str(act_str) else {
            return;
        };
        let dice = if kind == PlayActionKind::Roll && session.manual_dice {
            match self.manual_dice_draft {
                [Some(d0), Some(d1)] => Some([i32::from(d0), i32::from(d1)]),
                _ => return,
            }
        } else {
            None
        };
        self.dispatch_action_with_dice(
            kind,
            decision.move_index,
            Some(decision.id),
            None,
            dice,
            window,
            cx,
        );
    }

    fn request_feedback(
        &mut self,
        operation: FeedbackOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if session.paused || self.is_ui_busy(cx) || self.review.is_active(Some(&session)) {
            return;
        }
        if matches!(operation, FeedbackOperation::Hint) {
            if session.play_mode == PlayMode::Competition {
                return;
            }
            self.hint_open = true;
            self.hint_ready = false;
            self.selected_candidate = None;
        }
        self.session_entity.update(cx, |s, cx| {
            s.update_feedback(operation, window, cx);
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn switch_mode(&mut self, mode: PlayMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ui_busy(cx) {
            return;
        }
        self.session_entity.update(cx, |s, cx| {
            s.change_mode(mode, None, window, cx);
        });
        cx.notify();
    }

    fn save_tutor_threshold(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx) else {
            return;
        };
        if session.play_mode != PlayMode::Tutor || self.threshold_saving {
            return;
        }
        let saved = session.tutor_threshold;
        let value = draft.parse::<f64>().ok().filter(|v| *v > 0.0 && *v <= 1.0);
        if value == Some(saved) {
            return;
        }
        let Some(value) = value.filter(|_| {
            !session.paused
                && !matches!(session.phase, PlayPhase::MatchOver)
                && !self.is_ui_busy(cx)
        }) else {
            self.tutor_threshold_input.update(cx, |input, cx| {
                input.set_canonical_value(&format!("{saved:.3}"), window, cx);
            });
            return;
        };
        self.threshold_saved_indicator = false;
        self.threshold_saving = self.session_entity.update(cx, |s, cx| {
            s.change_mode(PlayMode::Tutor, Some(value), window, cx)
        });
        cx.notify();
    }

    fn undo_checker_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible || self.setup_open {
            return;
        }
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        let locked = self.session_entity.read(cx).is_locked();
        let animating = self.animation_entity.read(cx).is_animating();
        let review_active = self.review.is_active(Some(&session));
        let base_board = board_array(&session.position.board);
        let active_u8 = u8::try_from(session.position.player).unwrap_or(0).min(1);
        let reversed = self.turn_entity.update(cx, |t, cx| {
            t.undo(&base_board, active_u8, locked, animating, review_active, cx)
        });
        if let Some(frame) = reversed {
            // `reverse_frame` has `sound: None`, guaranteeing silent undo!
            self.animation_entity.update(cx, |anim, cx| {
                anim.enqueue(vec![PlayFrame::Checker(frame)], Some(window), cx);
            });
        }
    }

    fn take_back_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if !session.supports_take_back()
            || !session.can_take_back
            || session.paused
            || session.money_session_ended
            || self.is_ui_busy(cx)
            || self.review.is_active(Some(&session))
        {
            return;
        }
        self.dispatch_action(PlayActionKind::TakeBack, None, None, None, window, cx);
    }

    fn request_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        let has_draft = !self.turn_entity.read(cx).checker().steps().is_empty()
            && session
                .pending_decision
                .as_ref()
                .and_then(|d| d.action.as_deref())
                != Some("move");
        if has_draft {
            self.session_entity.update(cx, |s, cx| s.clear_error(cx));
            self.pause_warning_open = true;
            cx.notify();
        } else {
            self.pause_match(window, cx);
        }
    }

    fn pause_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.animation_entity.read(cx).is_animating() {
            return;
        }
        self.pause_warning_open = false;
        self.session_entity.update(cx, |s, cx| {
            s.perform_action(PlayActionKind::Pause, None, None, None, None, window, cx);
        });
        cx.notify();
    }

    fn resume_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if session.paused {
            self.session_entity.update(cx, |s, cx| {
                s.perform_action(PlayActionKind::Resume, None, None, None, None, window, cx);
            });
        } else {
            self.setup_open = false;
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn set_sounds_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.sounds_enabled = enabled;
        self.animation_entity.update(cx, |anim, cx| {
            anim.set_sounds_enabled(enabled, cx);
        });
        if let Some(mut state) = cx.try_global::<LocalUiState>().cloned() {
            state.play_sounds = enabled;
            cx.set_global(state);
        }
        cx.notify();
    }

    fn set_history_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if self.history_collapsed == collapsed {
            return;
        }
        self.history_collapsed = collapsed;
        // Moves played while collapsed are not on screen yet: reopen at the
        // newest one unless an older move is being reviewed.
        if !collapsed && !self.review.is_active(self.session(cx)) {
            self.pending_history_scroll_to_bottom = true;
        }
        update_local_ui_state(cx, |state| state.play_history_collapsed = collapsed);
        cx.notify();
    }

    fn select_history_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ui_busy(cx) {
            return;
        }
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if !self.review.select(&session, index) {
            return;
        }
        self.pending_history_scroll_to_bottom = false;
        if !self.review.has_cached_for(&session) {
            self.fetch_history_snapshots(&session, window, cx);
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    fn fetch_history_snapshots(
        &mut self,
        session: &PlaySession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(facade) = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade())
        else {
            return;
        };
        let session_id = session.id;
        let version = session.version;
        let expected_len = session.history.len();
        self.review.mark_loading(session);
        let (tx, rx) = tokio::sync::oneshot::channel();
        let read_task = TokioBridge::read(cx, move || async move {
            let res = async move {
                let f = facade;
                f.play_history(session_id, version).await
            }
            .await;
            let _ = tx.send(res);
        });
        self._history_read = Some(read_task);

        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = rx.await else {
                return;
            };
            let _ = this.update_in(cx, |ws, _window, cx| {
                let locale = current_locale(cx);
                match result {
                    Ok(snaps)
                        if snaps.session_id == session_id
                            && snaps.version == version
                            && snaps.items.len() == expected_len =>
                    {
                        ws.review.set_snapshots(snaps);
                    }
                    Ok(_) => {
                        ws.review.set_error(
                            session_id,
                            version,
                            I18n::t(locale, "app", "error.invalidResponse").to_string(),
                        );
                    }
                    Err(err) => {
                        ws.review
                            .set_error(session_id, version, format_domain_error(locale, &err));
                    }
                }
                ws.push_stage_snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn exit_history_review(&mut self, cx: &mut Context<Self>) {
        if self.review.reset() {
            self.pending_history_scroll_to_bottom = true;
            // Uncommitted local checker steps in `turn_entity` stay completely untouched!
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }

    fn export_sgf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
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
            let Ok(result) = write_task.await else {
                return;
            };
            let _ = this.update_in(cx, |_ws, _window, cx| match result {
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
                    let locale = current_locale(cx);
                    cx.emit(WorkspaceEvent::ShowNotice(AppNotice {
                        id: SharedString::from("play-sgf-error"),
                        kind: BannerKind::Error,
                        title: None,
                        message: AppNoticeText::Literal(format_domain_error(locale, &err).into()),
                        dismissible: true,
                    }));
                }
            });
        })
        .detach();
    }

    fn open_learning_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx).cloned() else {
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
            cx.notify();
        }
    }

    fn sync_preview_board(&self, cx: &mut Context<Self>) {
        let Some(session) = self.session(cx) else {
            return;
        };
        let Some(decision) = session.pending_decision.as_ref() else {
            return;
        };
        let alt = self
            .selected_candidate
            .and_then(|i| decision.alternatives.get(i))
            .filter(|a| a.action == "move")
            .or_else(|| decision.alternatives.iter().find(|a| a.action == "move"));
        let base_pos = position_to_board_position(&session.position);
        let preview = alt.map(|a| {
            project_move(
                &base_pos.board,
                base_pos.player,
                &base_pos.dice,
                &a.notation,
            )
        });
        let direction = if session.bearoff_direction == "left" {
            BearoffDirection::Left
        } else {
            BearoffDirection::Right
        };
        let orientation = PlayOrientation {
            human: u8::try_from(session.human_player).unwrap_or(0).min(1),
            direction,
        };
        let theme_cfg = self.theme_config.clone();
        let view_mode = self.preview_mode;
        self.preview_board.update(cx, |bv, cx| {
            bv.set_theme_config(theme_cfg, cx);
            bv.set_play_orientation(Some(orientation), cx);
            bv.set_position(base_pos, cx);
            bv.set_preview(preview, view_mode, cx);
            bv.set_show_pip_counts(true, cx);
            bv.set_interaction(None, cx);
        });
    }

    fn push_stage_snapshot(&self, cx: &mut Context<Self>) {
        let session = self.session(cx).cloned();
        let busy = self.session_entity.read(cx).is_busy();
        let animating = self.animation_entity.read(cx).is_animating();
        let pending_roll = self.animation_entity.read(cx).pending_roll();
        let ui_busy = busy || animating;
        let paused = session.as_ref().is_some_and(|s| s.paused);
        let review_active = self.review.is_active(session.as_ref());
        let fb = play_feedback_state(session.as_ref());
        let interruption = self.active_interruption(cx);

        let interactive =
            !paused && !self.hint_open && !self.resign_open && !fb.awaiting && !review_active;
        let can_roll = self.visible
            && !self.setup_open
            && interactive
            && session
                .as_ref()
                .is_some_and(|s| matches!(s.phase, PlayPhase::Roll));
        let can_move = session.as_ref().is_some_and(|s| {
            !busy && interactive && matches!(s.phase, PlayPhase::Move) && s.is_human_turn()
        });
        let forced_pass = self.turn_entity.read(cx).forced_pass(can_move);
        let can_pass = forced_pass
            && self.visible
            && !self.setup_open
            && !ui_busy
            && pending_roll.is_none()
            && !self.pause_warning_open
            && !self.forfeit_open;
        let roll_ready = can_roll && !ui_busy && interruption.is_none() && !self.pause_warning_open;

        let coach_pending = (fb.mode == PlayMode::Coach
            && matches!(
                fb.pending.and_then(|d| d.action.as_deref()),
                Some("move" | "pass" | "roll" | "double" | "take" | "drop")
            ))
        .then_some(fb.pending)
        .flatten();
        let can_continue_coach = coach_pending.is_some()
            && self.visible
            && !self.setup_open
            && !paused
            && !ui_busy
            && !self.hint_open
            && !self.resign_open
            && !self.forfeit_open
            && !review_active;

        let before_roll = session
            .as_ref()
            .is_some_and(|s| matches!(s.phase, PlayPhase::Roll));
        let manual_opening = session
            .as_ref()
            .is_some_and(|s| s.manual_dice && matches!(s.phase, PlayPhase::OpeningRoll));
        let show_board_actions = session.as_ref().is_some_and(|s| {
            !paused
                && !review_active
                && interruption.is_none()
                && !fb.awaiting
                && (manual_opening
                    || before_roll
                    || (matches!(s.phase, PlayPhase::Move) && s.is_human_turn()))
        });
        let opening_phase = !review_active
            && session.as_ref().is_some_and(|s| {
                matches!(s.phase, PlayPhase::OpeningRoll | PlayPhase::OpeningResult)
            });

        let white_name = self.player_name(session.as_ref(), 0, cx);
        let black_name = self.player_name(session.as_ref(), 1, cx);
        let idle_direction = if self.setup_choices.bearoff_direction == "left" {
            BearoffDirection::Left
        } else {
            BearoffDirection::Right
        };

        let can_continue_coach_move =
            can_continue_coach && coach_pending.and_then(|d| d.action.as_deref()) == Some("move");
        let can_continue_coach_pass =
            can_continue_coach && coach_pending.and_then(|d| d.action.as_deref()) == Some("pass");
        // A skipped double continues when the dice are clicked again; double,
        // take and drop also continue from the cube.
        let can_continue_coach_roll =
            can_continue_coach && coach_pending.and_then(|d| d.action.as_deref()) == Some("roll");
        let can_continue_coach_cube = can_continue_coach
            && matches!(
                coach_pending.and_then(|d| d.action.as_deref()),
                Some("double" | "take" | "drop")
            );

        let coach_feedback = self.coach_decision(session.as_ref(), cx).is_some();

        let header_white = white_name.clone();
        let header_black = black_name.clone();
        let hint_open = self.hint_open;
        self.match_header_status.update(cx, |status, cx| {
            status.sync(header_white, header_black, review_active, hint_open, cx);
        });

        let snapshot = PlayStageSnapshot {
            session,
            idle_human: self.setup_choices.human_player().unwrap_or(0) as u8,
            idle_direction,
            theme_config: self.theme_config.clone(),
            paused,
            busy,
            review: self.review.clone(),
            interrupted: interruption.is_some(),
            show_board_actions,
            can_move,
            roll_ready,
            can_pass,
            can_continue_coach_move,
            can_continue_coach_pass,
            can_continue_coach_roll,
            can_continue_coach_cube,
            coach_feedback,
            opening_phase,
            manual_dice_draft: self.manual_dice_draft,
            white_name,
            black_name,
        };

        self.board_stage.update(cx, |stage, cx| {
            stage.update_snapshot(snapshot, cx);
        });
    }

    fn start_setup_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible
            && self.setup_open
            && !self.is_ui_busy(cx)
            && let Some(request) = self.setup_choices.to_create_request(&self.engines)
        {
            self.session_entity.update(cx, |session, cx| {
                session.create_session(request, window, cx);
            });
        }
    }

    fn handle_primary_step(
        &mut self,
        _: &PrimaryPlayStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open || self.is_ui_busy(cx) {
            return;
        }
        let Some(session) = self.session(cx).cloned() else {
            return;
        };
        if session.paused || self.review.is_active(Some(&session)) {
            return;
        }
        let fb = play_feedback_state(Some(&session));
        if fb.awaiting {
            self.continue_pending_decision(window, cx);
            return;
        }
        if session.manual_dice && matches!(session.phase, PlayPhase::OpeningRoll | PlayPhase::Roll)
        {
            self.submit_manual_dice(window, cx);
        } else if matches!(session.phase, PlayPhase::Roll) {
            self.roll_turn(window, cx);
        } else if matches!(session.phase, PlayPhase::Move) && session.is_human_turn() {
            let (forced, completed) = {
                let turn = self.turn_entity.read(cx);
                (turn.forced_pass(true), turn.completed_move_index(true))
            };
            if forced {
                self.dispatch_action(PlayActionKind::Pass, None, None, None, window, cx);
            } else if let Some(move_idx) = completed {
                self.dispatch_action(PlayActionKind::Move, Some(move_idx), None, None, window, cx);
            }
        }
    }

    fn handle_play_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible
            || self.setup_open
            || self.is_ui_busy(cx)
            || self.pause_warning_open
            || self.forfeit_open
            || self.active_interruption(cx).is_some()
            || self
                .tutor_threshold_input
                .focus_handle(cx)
                .is_focused(window)
        {
            return;
        }
        let mods = &event.keystroke.modifiers;
        if mods.control || mods.alt || mods.platform || mods.function {
            return;
        }
        let Some(session) = self.session(cx) else {
            return;
        };
        if session.paused
            || self.review.is_active(Some(session))
            || play_feedback_state(Some(session)).awaiting
        {
            return;
        }
        if event.keystroke.key == "space" && !mods.shift {
            if matches!(session.phase, PlayPhase::Move) && session.is_human_turn() {
                let animating = self.animation_entity.read(cx).is_animating();
                if self
                    .turn_entity
                    .update(cx, |t, cx| t.swap_dice(true, animating, false, cx))
                {
                    cx.stop_propagation();
                }
            }
            return;
        }
        if !session.manual_dice
            || !matches!(session.phase, PlayPhase::OpeningRoll | PlayPhase::Roll)
        {
            return;
        }
        match event.keystroke.key.as_str() {
            "1" | "2" | "3" | "4" | "5" | "6" => {
                if let Ok(die) = event.keystroke.key.parse::<u8>() {
                    match self.manual_dice_draft {
                        [None, _] | [Some(_), Some(_)] => {
                            self.manual_dice_draft = [Some(die), None];
                        }
                        [Some(first), None] => {
                            self.manual_dice_draft = [Some(first), Some(die)];
                        }
                    }
                    self.push_stage_snapshot(cx);
                    cx.notify();
                }
            }
            "backspace" => {
                if self.manual_dice_draft[1].is_some() {
                    self.manual_dice_draft[1] = None;
                } else {
                    self.manual_dice_draft[0] = None;
                }
                self.push_stage_snapshot(cx);
                cx.notify();
            }
            _ => {}
        }
    }

    fn handle_offer_double(
        &mut self,
        _: &OfferDouble,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open {
            return;
        }
        self.double_cube(window, cx);
    }

    fn handle_request_hint(
        &mut self,
        _: &RequestHint,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open {
            return;
        }
        self.request_feedback(FeedbackOperation::Hint, window, cx);
    }

    fn handle_undo_step(
        &mut self,
        _: &UndoCheckerStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible || self.setup_open {
            return;
        }
        self.undo_checker_step(window, cx);
    }

    fn handle_return_to_live(
        &mut self,
        _: &ReturnToLiveGame,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.visible {
            return;
        }
        if self.review.is_active(self.session(cx)) {
            self.exit_history_review(cx);
        } else if self.more_menu_open {
            self.more_menu_open = false;
            cx.notify();
        } else if self.setup_open && !self.session_entity.read(cx).is_locked() {
            self.setup_open = false;
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }

    fn handle_show_initial(
        &mut self,
        _: &ShowInitialBoard,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.is_active(self.session(cx)) {
            self.review.set_view_mode(BoardViewMode::Before);
            self.push_stage_snapshot(cx);
            cx.notify();
        } else {
            self.preview_mode = BoardViewMode::Before;
            self.sync_preview_board(cx);
            cx.notify();
        }
    }

    fn handle_show_final(
        &mut self,
        _: &ShowFinalBoard,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.is_active(self.session(cx)) {
            self.review.set_view_mode(BoardViewMode::After);
            self.push_stage_snapshot(cx);
            cx.notify();
        } else {
            self.preview_mode = BoardViewMode::After;
            self.sync_preview_board(cx);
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
            .py(px(10.0))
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
                    .when(can_resign, |this| {
                        this.child(
                            ActionButton::new("play-header-resign")
                                .icon(ActionIconName::Resign)
                                .label(I18n::t(locale, "play-resign", "confirmGame"))
                                .disabled(ui_busy)
                                .palette(p)
                                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    if !this.is_ui_busy(cx) {
                                        this.session_entity.update(cx, |s, cx| s.clear_error(cx));
                                        this.resign_level = ResignLevel::Single;
                                        this.resign_open = true;
                                        this.push_stage_snapshot(cx);
                                        cx.notify();
                                    }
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
        let session = self.session(cx).cloned();
        let ui_busy = self.session_entity.read(cx).is_busy();
        let interruption = self.active_interruption(cx);

        let top_error_banner = if !self.setup_open
            && interruption.is_none()
            && !self.pause_warning_open
            && !self.forfeit_open
            && !(self.coach_details_open && self.coach_decision(session.as_ref(), cx).is_some())
        {
            self.render_error_banner(p, cx)
        } else {
            None
        };

        let review_toolbar = session.as_ref().and_then(|s| {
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
                        ws.session_entity.update(cx, |se, cx| {
                            se.retry(win, cx);
                        });
                    });
                }),
                cx,
            )
        });

        let narrow = window.viewport_size().width < px(900.0);
        let history_panel = session.as_ref().map(|s| {
            if std::mem::take(&mut self.pending_history_scroll_to_bottom) {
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
                ui_busy || fb.awaiting,
                show_decisions,
                show_review_actions,
                s.paused,
                narrow,
                self.history_collapsed,
                p,
                PlayHistoryCallbacks {
                    on_select: {
                        let w = w.clone();
                        Rc::new(move |idx, win, cx| {
                            let _ = w.update(cx, |ws, cx| ws.select_history_index(idx, win, cx));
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

        let header = match session.as_ref() {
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
pub(crate) mod tests {
    use super::*;
    use crate::keybindings::{CloseModal, register_keybindings};
    use crate::theme::{NeonPaletteId, ThemeMode};
    use crate::workspaces::play::board_dialog::{clamp_dialog_center, clamp_drag_offset};
    use crate::workspaces::play::dialogs::project_resignation;
    use crate::workspaces::play::interruption::{
        double_unavailable_reason_key, is_resignation_declined, native_steps,
    };
    use crate::workspaces::play::turn::{PlayTurnEntity, synchronous_checker_turns};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, TestAppContext, WindowOptions};
    use neondojo::configuration::ErrorThresholds;
    use neondojo::domain_error::{DomainError, ErrorKind};
    use neondojo::engines::NeonGammonDifficulty;
    use neondojo::model::Position;
    use neondojo::play::{
        OpeningRoll, PlayDecision, PlayEngine, PlayHistory, PlayMove, PlayPhase, PlayStep,
    };
    use neondojo_board::{DieUsage, checker_frame};
    use neondojo_rules::backgammon::initial_board;
    use std::time::{Duration, Instant};

    pub(crate) fn make_session(phase: PlayPhase, mode: PlayMode) -> PlaySession {
        let id = Uuid::new_v4();
        PlaySession {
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
            library_match_id: Some(Uuid::new_v4()),
            learning_used: false,
            game_learning_used: false,
            money_session_ended: false,
            match_forfeited: false,
            study_report_id: None,
            study_report_version: None,
            review_game_no: None,
            review: None,
            play_mode: mode,
            tutor_threshold: 0.04,
            error_thresholds: ErrorThresholds::default(),
            training_auto_analysis: true,
            analysis_plies: 3,
            pending_decision: None,
            decisions: Vec::new(),
            id,
            version: 1,
            human_player: 0,
            human_name: "Alice".to_string(),
            match_length: 5,
            bearoff_direction: "right".to_string(),
            engine: PlayEngine {
                id: "gnubg".to_string(),
                version: "GNUbg 1.08".to_string(),
                plies: 1,
                top_two: false,
                difficulty: None,
            },
            position: Position {
                cube_enabled: Some(true),
                id: Uuid::new_v4(),
                match_uuid: id,
                ordinal: 0,
                game_no: 1,
                ply: 1,
                player: 0,
                dice: vec![3, 1],
                board: initial_board().to_vec(),
                position_id: "4HPwATDgc/ABMA".to_string(),
                gnubg_match_id: "MAAAAAAAAAAA".to_string(),
                notation: String::new(),
            },
            phase,
            can_double: true,
            legal_moves: vec![
                PlayMove {
                    notation: "8/5 6/5".to_string(),
                    steps: vec![PlayStep { from: 8, to: 5 }, PlayStep { from: 6, to: 5 }],
                },
                PlayMove {
                    notation: "13/10 24/23".to_string(),
                    steps: vec![PlayStep { from: 13, to: 10 }, PlayStep { from: 24, to: 23 }],
                },
            ],
            legal_turns: None,
            history: vec![PlayHistory {
                player: 1,
                dice: vec![6, 5],
                notation: "24/13".to_string(),
            }],
            scores: [0, 0],
            game_no: 1,
            winner: None,
            opening: None,
        }
    }

    pub(super) fn make_pending_decision(
        action: &str,
        warning: bool,
        severity: &str,
    ) -> PlayDecision {
        PlayDecision {
            first_rating_decisions: None,
            rating_decisions: None,
            game_no: 1,
            history_index: 1,
            id: Uuid::new_v4(),
            action: Some(action.to_string()),
            move_index: Some(0),
            original_action: Some(action.to_string()),
            original_move_index: Some(0),
            original_notation: Some("8/5 6/5".to_string()),
            notation: Some("8/5 6/5".to_string()),
            warning,
            revealed: true,
            assisted: false,
            retry_count: 0,
            first_loss: Some(0.05),
            loss: Some(0.05),
            first_severity: Some(severity.to_string()),
            severity: Some(severity.to_string()),
            alternatives: Vec::new(),
            attempts: Vec::new(),
            committed: false,
        }
    }

    #[test]
    fn play_interruption_enforces_exact_eight_level_priority_stack() {
        let mut session = make_session(PlayPhase::DoubleResponse, PlayMode::Tutor);
        session.pending_decision = Some(make_pending_decision("take", true, "bad"));

        // 1. blocked overrides everything
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: true,
                resign_open: true,
                hint_open: true,
                coaching: true,
                acknowledged: false,
            }),
            None
        );

        // 2. resign beats hint, coaching, cube, feedback
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: true,
                hint_open: true,
                coaching: true,
                acknowledged: false,
            }),
            Some(PlayInterruption::Resign)
        );

        // 3. hint beats coaching/cube when NOT competition
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: true,
                coaching: true,
                acknowledged: false,
            }),
            Some(PlayInterruption::Hint)
        );

        // Competition suppresses hint and falls through to cube
        let mut comp_session = session.clone();
        comp_session.play_mode = PlayMode::Competition;
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&comp_session),
                blocked: false,
                resign_open: false,
                hint_open: true,
                coaching: false,
                acknowledged: false,
            }),
            Some(PlayInterruption::Cube)
        );

        // 4. inline coaching suppresses cube/feedback dialogs
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: true,
                acknowledged: false,
            }),
            None
        );

        // 5. cube beats awaiting feedback
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: false,
                acknowledged: false,
            }),
            Some(PlayInterruption::Cube)
        );

        // 6. feedback beats game_over
        session.phase = PlayPhase::GameOver;
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: false,
                acknowledged: false,
            }),
            Some(PlayInterruption::Feedback)
        );

        // Routine roll without warning in Training/Coach is NOT awaiting feedback -> GameOver
        session.play_mode = PlayMode::Training;
        session.pending_decision = Some(make_pending_decision("roll", false, "none"));
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: false,
                acknowledged: false,
            }),
            Some(PlayInterruption::GameOver)
        );

        // 7 & 8. Money game unfinished returns GameOver until money_session_ended, then MatchOver until acknowledged
        session.pending_decision = None;
        session.match_length = 0;
        session.phase = PlayPhase::MatchOver;
        session.money_session_ended = false;
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: false,
                acknowledged: false,
            }),
            Some(PlayInterruption::GameOver)
        );
        session.money_session_ended = true;
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: false,
                acknowledged: false,
            }),
            Some(PlayInterruption::MatchOver)
        );
        assert_eq!(
            resolve_play_interruption(PlayInterruptionInput {
                session: Some(&session),
                blocked: false,
                resign_open: false,
                hint_open: false,
                coaching: false,
                acknowledged: true,
            }),
            None
        );
    }

    #[test]
    fn play_session_single_flight_lock_rejects_concurrent_mutations_and_loads() {
        let mut ent = PlaySessionEntity::new(None);
        assert!(ent.can_start_mutation());
        assert!(ent.can_start_load());
        assert!(ent.acquire_test_mutation_lock());

        // While a non-abortable mutation is in flight, both concurrent mutations AND loads are rejected.
        assert!(ent.is_locked());
        assert!(ent.is_mutation_in_flight());
        assert!(!ent.can_start_mutation());
        assert!(!ent.can_start_load());
        assert!(!ent.acquire_test_mutation_lock());

        ent.release_test_mutation_lock();
        assert!(!ent.is_locked());
        assert!(ent.can_start_mutation());
        assert!(ent.can_start_load());
    }

    #[test]
    fn play_turn_synchronous_legality_swap_undo_doubles_and_forced_pass() {
        let board = initial_board();
        let mut turn = PlayTurnEntity::new();
        turn.load_local_position(&board, 0, [3, 1]);

        assert_eq!(turn.checker().dice(), vec![3, 1]);
        assert!(!turn.forced_pass(true));
        assert!(turn.checker().can_swap(true));

        // Hovering point 8 previews destination 5 (preferred first die = 3).
        assert_eq!(turn.checker().destinations_for(8), vec![5]);

        // Swapping dice changes preferred first die to 1 (point 8 -> 7).
        assert!(turn.swap_dice_local(true, false, false));
        assert_eq!(turn.checker().dice(), vec![1, 3]);
        assert_eq!(turn.checker().destinations_for(8), vec![7]);

        // Swap back and play 8/5 then 6/5 -> complete turn.
        assert!(turn.swap_dice_local(true, false, false));
        let frame1 = turn
            .click_point_local(8, &board, 0, true, false)
            .expect("8/5 step");
        assert_eq!(frame1.motions[0].from, 8);
        assert_eq!(frame1.motions[0].to, 5);
        assert_eq!(frame1.sound, Some(PlaySoundKind::Move));
        assert!(!turn.checker().can_swap(true));
        assert_eq!(
            turn.checker().used_dice(),
            [DieUsage::Used, DieUsage::Unused]
        );

        let frame2 = turn
            .click_point_local(6, &board, 0, true, false)
            .expect("6/5 step");
        assert_eq!(frame2.motions[0].from, 6);
        assert_eq!(frame2.motions[0].to, 5);
        assert_eq!(turn.checker().used_dice(), [DieUsage::Used, DieUsage::Used]);
        assert!(turn.completed_move_index(true).is_some());

        // Z undo returns a SILENT reverse frame (`sound: None`).
        let undone = turn
            .undo_local(&board, 0, false, false, false)
            .expect("undo step");
        assert_eq!(undone.sound, None);
        assert_eq!(undone.motions[0].from, 5);
        assert_eq!(undone.motions[0].to, 6);
        assert_eq!(turn.checker().steps().len(), 1);
        assert!(turn.completed_move_index(true).is_none());

        // Doubles half-used die mask (`Unused` -> `Half` -> `Used` / `Unused` -> `Half` -> `Used`).
        let mut dbl = PlayTurnEntity::new();
        dbl.load_local_position(&board, 0, [6, 6]);
        assert!(!dbl.checker().can_swap(true));
        assert_eq!(
            dbl.checker().used_dice(),
            [DieUsage::Unused, DieUsage::Unused]
        );
        assert!(dbl.click_point_local(13, &board, 0, true, false).is_some());
        assert_eq!(
            dbl.checker().used_dice(),
            [DieUsage::Half, DieUsage::Unused]
        );
        assert!(dbl.click_point_local(13, &board, 0, true, false).is_some());
        assert_eq!(
            dbl.checker().used_dice(),
            [DieUsage::Used, DieUsage::Unused]
        );
        assert!(dbl.click_point_local(24, &board, 0, true, false).is_some());
        assert_eq!(dbl.checker().used_dice(), [DieUsage::Used, DieUsage::Half]);
        assert!(dbl.click_point_local(24, &board, 0, true, false).is_some());
        assert_eq!(dbl.checker().used_dice(), [DieUsage::Used, DieUsage::Used]);
        assert!(dbl.completed_move_index(true).is_some());

        // Forced pass: White on bar (point 25) against a closed Black home board (points 19..=24).
        let mut closed = [0i32; 26];
        closed[25] = 1;
        closed[6] = 14;
        closed[19..=24].fill(-2);
        closed[1] = -3;
        let blocked_turns = synchronous_checker_turns(&closed, 0, [4, 2]);
        assert!(blocked_turns.is_empty());
        let mut pass_turn = PlayTurnEntity::new();
        pass_turn.load_local_position(&closed, 0, [4, 2]);
        assert!(pass_turn.forced_pass(true));
        assert!(pass_turn.checker().sources().is_empty());
    }

    #[test]
    fn setup_choices_enforce_preset_and_top_two_mutual_exclusion() {
        use crate::ui::engine_choices::PlyStrength;
        use neondojo::api::MatchAnalysisEngine;
        use setup_dialog::MatchStrength;
        let engines = [EngineInfo {
            id: "neongammon".into(),
            name: "NeonGammon".into(),
            available: true,
            plies: vec![1, 2, 3, 4],
            version: None,
            fork: None,
            max_parallel_threads: None,
        }];
        let mut choices = PlaySetupChoices::default();
        choices.select_engine(MatchAnalysisEngine::NeonGammonNative, &engines);
        let top_two = MatchStrength::Depth(PlyStrength::TopTwo);
        choices.select_strength(top_two, &engines);
        let req = choices.to_create_request(&engines).unwrap();
        assert_eq!(req.play_engine.as_deref(), Some("neongammon"));
        assert_eq!(
            (req.play_plies, req.play_top_two, req.play_difficulty),
            (Some(2), Some(true), None)
        );

        choices.select_strength(
            MatchStrength::Preset(NeonGammonDifficulty::Intermediate),
            &engines,
        );
        let req = choices.to_create_request(&engines).unwrap();
        assert_eq!(req.play_engine.as_deref(), Some("neongammon"));
        assert_eq!(
            (req.play_plies, req.play_top_two, req.play_difficulty),
            (None, None, Some(NeonGammonDifficulty::Intermediate))
        );

        choices.select_strength(top_two, &engines);
        assert_eq!(choices.strength, top_two);
    }

    #[test]
    fn resignation_projection_decline_detection_and_dialog_clamping() {
        let proj = project_resignation(ResignLevel::Gammon, 2, [2, 1], 0, 5);
        assert_eq!(proj.points, 4);
        assert_eq!(proj.projected_scores, [2, 5]);
        assert!(proj.ends_match);

        let money_proj = project_resignation(ResignLevel::Backgammon, 2, [0, 4], 0, 0);
        assert_eq!(money_proj.points, 6);
        assert_eq!(money_proj.projected_scores, [0, 10]);
        assert!(!money_proj.ends_match);

        let declined = DomainError::new(
            ErrorKind::UnprocessableEntity,
            "The bot declined this resignation.",
        );
        assert!(is_resignation_declined(&declined));
        let gnubg_declined = DomainError::new(
            ErrorKind::UnprocessableEntity,
            "GNUbg declined this resignation. Play on.",
        );
        assert!(is_resignation_declined(&gnubg_declined));
        let other = DomainError::new(ErrorKind::Conflict, "Stale version");
        assert!(!is_resignation_declined(&other));

        let clamped = clamp_dialog_center((2000.0, -100.0), (500.0, 400.0), (1280.0, 800.0), 16.0);
        assert_eq!(clamped, (1280.0 - 250.0 - 16.0, 200.0 + 16.0));
        let offset = clamp_drag_offset((999.0, -999.0), (500.0, 400.0), (1280.0, 800.0), 16.0);
        assert_eq!(offset, (374.0, -184.0));
    }

    #[test]
    fn action_frames_native_steps_and_new_cube_offer_detection() {
        assert_eq!(native_steps("bar/22 6/5", 0), vec![(25, 22), (6, 5)]);
        assert_eq!(native_steps("3/off 1/off", 1), vec![(22, 26), (24, 26)]);

        let before = make_session(PlayPhase::OpeningRoll, PlayMode::Coach);
        let mut after = before.clone();
        after.version = 2;
        after.phase = PlayPhase::OpeningResult;
        after.opening = Some(OpeningRoll {
            white_die: 5,
            black_die: 2,
            winner: 0,
            rolls: vec![[3, 3], [5, 2]],
        });
        let frames = action_frames(&before, &after, PlayActionKind::OpeningRoll);
        assert_eq!(frames.len(), 2);
        assert!(matches!(&frames[0], PlayFrame::Dice(d) if d.opening && d.tied));
        assert!(matches!(&frames[1], PlayFrame::Dice(d) if d.opening && !d.tied && d.player == 0));

        let mut cube_after = before.clone();
        cube_after.version = 2;
        cube_after.phase = PlayPhase::DoubleResponse;
        cube_after.history.push(PlayHistory {
            player: 1,
            dice: Vec::new(),
            notation: "double".to_string(),
        });
        assert!(is_new_cube_offer(&before, &cube_after));
        assert!(!is_new_cube_offer(&cube_after, &cube_after));

        // Double unavailable reason covers match-covered cube.
        let mut covered = make_session(PlayPhase::Roll, PlayMode::Coach);
        covered.match_length = 5;
        covered.scores = [4, 0];
        assert_eq!(
            double_unavailable_reason_key(Some(&covered)),
            "doubleMatchCovered"
        );
    }

    #[gpui_kit::test]
    async fn empty_state_preserves_header_tab_focus_exception(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Light, false, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        struct Harness {
            header_focus: FocusHandle,
            play: Entity<PlayWorkspace>,
        }
        impl Render for Harness {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .size_full()
                    .v_flex()
                    .child(
                        div()
                            .id("header-tab-play")
                            .test_support()
                            .track_focus(&self.header_focus)
                            .child("Playing"),
                    )
                    .child(self.play.clone())
            }
        }

        let (window, harness) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let header_focus = cx.focus_handle();
                    header_focus.focus(window, cx);
                    let play = cx.new(|cx| PlayWorkspace::new_for_test(window, cx));
                    cx.new(|_| Harness { header_focus, play })
                })
            })
            .expect("open empty-state harness window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let h = harness.read(cx);
            assert!(
                h.play.read(cx).is_setup_open(),
                "empty Play should display PlaySetupDialog"
            );
            assert!(
                h.header_focus.is_focused(window),
                "Play empty-state setup dialog MUST NOT steal focus from header tab!"
            );
            assert!(window.find("play-setup-dialog").visible());
            assert!(
                !h.play
                    .read(cx)
                    .board_stage()
                    .read(cx)
                    .board_view()
                    .read(cx)
                    .show_player_bars(),
                "idle Play table behind New Match dialog must hide player score bars"
            );

            // Explicit user-triggered setup (e.g. clicking New Match) DOES focus the dialog.
            let play = h.play.clone();
            play.update(cx, |ws, cx| {
                ws.open_new_match_setup(window, cx);
            });
            window.render_frame(cx);
            assert!(
                !harness.read(cx).header_focus.is_focused(window),
                "explicit New Match setup should focus the dialog"
            );
        })
        .expect("verify empty-state focus exception");
    }

    #[gpui_kit::test]
    async fn modal_dialog_enforces_dismissible_vs_non_dismissible_escape_and_renders_live_session(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play workspace window");

        // Load a live DoubleResponse session -> non-dismissible Cube modal!
        let cube_session = make_session(PlayPhase::DoubleResponse, PlayMode::Tutor);
        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(cube_session, false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                play.read(cx).active_interruption(cx),
                Some(PlayInterruption::Cube)
            );
            assert!(window.find("play-cube-dialog").visible());
            let radios = window
                .within("play-live-mode-group")
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 4);
            assert!(radios.iter().all(|radio| radio.disabled() == Some(true)));
            assert!(
                window.try_find("play-cube-dialog-close").is_none(),
                "non-dismissible Cube dialog must not expose a Close button"
            );
            // Dispatch CloseModal (Escape) -> non-dismissible dialog MUST remain open!
            window.dispatch_action(Box::new(CloseModal), cx);
        })
        .expect("dispatch escape on cube dialog");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                play.read(cx).active_interruption(cx),
                Some(PlayInterruption::Cube)
            );
            assert!(window.find("play-cube-dialog").visible());
        })
        .expect("verify non-dismissible cube dialog stays open");

        // Switch to Move phase and open dismissible Resign dialog -> Escape closes it cleanly.
        let mut move_session = make_session(PlayPhase::Move, PlayMode::Coach);
        move_session.match_length = 3;
        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(move_session, false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("play-header-resign", cx);
            window.render_frame(cx);
            assert_eq!(
                play.read(cx).active_interruption(cx),
                Some(PlayInterruption::Resign)
            );
            assert!(window.find("play-resign-dialog").visible());
            let group = "play-resign-levels";
            assert_eq!(
                window.within(group).find_by_label("Single game").checked(),
                Some(true)
            );
            for (index, label, confirmation) in [
                (2usize, "Backgammon", "Resign match"),
                (0, "Single game", "Resign game"),
                (1, "Gammon", "Resign game"),
            ] {
                window.within(group).click(index, cx);
                window.render_frame(cx);
                let radios = window
                    .within(group)
                    .find_all_by_role(gpui_kit::Role::RadioButton);
                assert_eq!(radios.len(), 3);
                let checked: Vec<_> = radios
                    .iter()
                    .filter(|radio| radio.checked() == Some(true))
                    .map(|radio| radio.label())
                    .collect();
                assert_eq!(checked, [Some(label)]);
                assert_eq!(
                    window.find("play-resign-confirm").label(),
                    Some(confirmation)
                );
                assert_eq!(play.read(cx).session(cx).unwrap().scores, [0, 0]);
            }
            window.dispatch_action(Box::new(CloseModal), cx);
        })
        .expect("dispatch escape on resign dialog");
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(play.read(cx).active_interruption(cx), None);
            assert!(window.try_find("play-resign-dialog").is_none());
            assert!(window.find("play-board-toolbar").visible());
            assert!(window.find("play-history-panel").visible());
            window.click("play-header-resign", cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .within("play-resign-levels")
                    .find_by_label("Single game")
                    .checked(),
                Some(true)
            );
            window.click("play-resign-cancel", cx);
            window.render_frame(cx);
            assert!(window.try_find("play-resign-dialog").is_none());
        })
        .expect("verify dismissible resign dialog closed");
    }

    #[gpui_kit::test]
    async fn history_review_and_mode_edit_preserve_uncommitted_steps_and_animation_isolates_renders(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Paper, ThemeMode::Light, false, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play review/animation window");

        let mut move_session = make_session(PlayPhase::Move, PlayMode::Coach);
        move_session.history[0].dice.clear();
        move_session.history[0].notation = "Double".into();
        let base_board = board_array(&move_session.position.board);

        // First flush session acceptance into PlayWorkspace -> TurnEntity.
        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(move_session.clone(), false, cx);
            });
        });

        // Reverse the dice and play just the 1 (`6/5`).
        cx.update_window(window, |_, window, cx| {
            let turn_ent = play.read(cx).turn_entity().clone();
            turn_ent.update(cx, |t, cx| {
                assert!(t.swap_dice(true, false, false, cx));
                let frame = t.click_point(6, &base_board, 0, true, false, cx);
                assert!(frame.is_some());
            });
            window.render_frame(cx);
            let group = window.within("play-live-mode-group");
            let radios = group.find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 4);
            for (radio, label) in radios
                .iter()
                .zip(["Competition", "Training", "Coach", "Tutor"])
            {
                assert!(radio.visible());
                assert_eq!(radio.label(), Some(label));
                assert_eq!(radio.checked(), Some(label == "Coach"));
                assert_ne!(radio.disabled(), Some(true));
            }
            window.within("play-live-mode-group").click(3usize, cx);
        })
        .expect("select Tutor with a checker step staged");

        // Deliver the confirmed mode change to the headless workspace.
        let mut tutor_session = move_session;
        tutor_session.version += 1;
        tutor_session.play_mode = PlayMode::Tutor;
        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(tutor_session, true, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window
                    .within("play-live-mode-group")
                    .find_by_label("Tutor")
                    .checked(),
                Some(true)
            );
            let turn = play.read(cx).turn_entity().read(cx);
            assert_eq!(turn.checker().step_pairs(), [(6, 5)]);
            assert_eq!(turn.checker().dice(), [1, 3]);
            assert_eq!(
                turn.checker().used_dice(),
                [DieUsage::Used, DieUsage::Unused]
            );
            assert!(turn.checker().sources().contains(&8));

            // Enter history review and return to live board -> uncommitted step survives!
            play.update(cx, |ws, cx| {
                let session = ws.session(cx).unwrap();
                ws.review
                    .set_snapshots(neondojo::play::PlayHistorySnapshots {
                        session_id: session.id,
                        version: session.version,
                        items: vec![neondojo::play::PlayHistorySnapshot {
                            index: 0,
                            game_no: 1,
                            move_no: 1,
                            kind: "cube".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        }],
                    });
                ws.select_history_index(0, window, cx);
            });
            window.render_frame(cx);
            assert!(window.find("play-history-review-toolbar").visible());
            let modes = "play-history-review-modes";
            assert_eq!(
                window
                    .within(modes)
                    .find_all_by_role(gpui_kit::Role::RadioButton)
                    .len(),
                2
            );
            assert_eq!(
                window.within(modes).find_by_label("Final").checked(),
                Some(true)
            );
            for (index, label) in [(0usize, "Initial"), (1, "Final")] {
                window.within(modes).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(modes).find_by_label(label).checked(),
                    Some(true)
                );
            }
            play.update(cx, |ws, cx| {
                ws.exit_history_review(cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("play-history-review-toolbar").is_none());
            assert_eq!(
                play.read(cx).turn_entity().read(cx).checker().steps().len(),
                1,
                "returning from history review must preserve uncommitted local checker steps"
            );
        })
        .expect("verify history review and preserve_steps");

        // Verify animation isolation: PlayAnimationEntity intermediate ticks MUST NOT
        // notify/re-render PlayWorkspace OR PlayBoardStage during checker flights —
        // PlayBoardStage notifies <= 2 times (start + settle) while BoardView renders frames.
        use std::sync::atomic::{AtomicUsize, Ordering};
        let ws_notifies = Arc::new(AtomicUsize::new(0));
        let stage_notifies = Arc::new(AtomicUsize::new(0));
        let (anim, stage_ent) = cx.update(|cx| {
            let ws_flag = Arc::clone(&ws_notifies);
            let stage_flag = Arc::clone(&stage_notifies);
            let stage_ent = play.read(cx).board_stage().clone();
            let anim = play.read(cx).animation_entity().clone();
            cx.observe(&play, move |_, _| {
                ws_flag.fetch_add(1, Ordering::SeqCst);
            })
            .detach();
            cx.observe(&stage_ent, move |_, _| {
                stage_flag.fetch_add(1, Ordering::SeqCst);
            })
            .detach();

            let f = checker_frame(&base_board, 6, 5, 0, vec![3, 1]);
            anim.update(cx, |a, cx| {
                a.enqueue(vec![PlayFrame::Checker(f)], None, cx);
            });
            (anim, stage_ent)
        });
        let _ = stage_ent;
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("render initial animation frame");

        // Enqueue notified PlayBoardStage once (start). Intermediate flight ticks must not notify.
        assert_eq!(
            stage_notifies.load(Ordering::SeqCst),
            1,
            "PlayBoardStage should notify once on animation start"
        );
        ws_notifies.store(0, Ordering::SeqCst);

        let t0 = Instant::now();
        for step in 1..=30 {
            cx.update(|cx| {
                anim.update(cx, |a, cx| {
                    let _ = a.sample_at(t0 + Duration::from_millis(step * 4), cx);
                });
            });
        }
        assert_eq!(
            ws_notifies.load(Ordering::SeqCst),
            0,
            "intermediate PlayAnimationEntity ticks MUST NOT notify/re-render PlayWorkspace"
        );
        assert_eq!(
            stage_notifies.load(Ordering::SeqCst),
            1,
            "intermediate checker flight ticks MUST NOT re-notify PlayBoardStage"
        );

        // Advancing past completion settles to 0% idle GPU (`!is_animating()`) and wakes
        // PlayWorkspace + PlayBoardStage once (total PlayBoardStage notifies <= 2).
        cx.update(|cx| {
            anim.update(cx, |a, cx| {
                assert!(!a.sample_at(t0 + Duration::from_millis(1_000), cx));
                assert!(!a.is_animating());
            });
        });
        assert!(
            ws_notifies.load(Ordering::SeqCst) >= 1,
            "PlayWorkspace should wake once when PlayAnimationEntity emits Settled"
        );
        assert!(
            stage_notifies.load(Ordering::SeqCst) <= 2,
            "PlayBoardStage must notify <= 2 times across a full checker flight (got {})",
            stage_notifies.load(Ordering::SeqCst)
        );

        // Silencing audio on mute toggle & set_visible(false) increments audio generation & cancels animation.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let gen0 = play.read(cx).animation_entity().read(cx).audio_generation();
            assert_eq!(window.find("play-sound-toggle").checked(), Some(true));
            window.click("play-sound-toggle", cx);
            window.render_frame(cx);
            assert_eq!(window.find("play-sound-toggle").checked(), Some(false));
            let gen1 = {
                let anim_ref = play.read(cx).animation_entity().read(cx);
                assert!(!anim_ref.is_sounds_enabled());
                assert!(anim_ref.audio_generation() > gen0);
                anim_ref.audio_generation()
            };

            play.update(cx, |ws, cx| ws.set_visible(false, cx));
            let anim_ref = play.read(cx).animation_entity().read(cx);
            assert!(!anim_ref.is_animating());
            assert!(anim_ref.audio_generation() > gen1);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    async fn setup_settings_button_emits_open_settings_and_coach_panel_renders_inline(
        cx: &mut TestAppContext,
    ) {
        use std::sync::atomic::{AtomicBool, Ordering};

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Light, false, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let opened_play_settings = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&opened_play_settings);

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let ws = cx.new(|cx| PlayWorkspace::new_for_test(window, cx));
                    cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| {
                        if matches!(
                            event,
                            WorkspaceEvent::OpenSettings {
                                category: SettingsCategory::Play
                            }
                        ) {
                            flag.store(true, Ordering::SeqCst);
                        }
                    })
                    .detach();
                    ws
                })
            })
            .expect("open settings/coach test window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-setup-open-settings").visible());
            window.click("play-setup-open-settings", cx);
        })
        .expect("click play settings button");

        assert!(
            opened_play_settings.load(Ordering::SeqCst),
            "clicking settings gear in PlaySetupDialog must emit WorkspaceEvent::OpenSettings {{ category: SettingsCategory::Play }}"
        );

        // Load a Coach session with a pending move decision -> inline PlayCoachToolbar renders without modal interruption.
        let mut coach_session = make_session(PlayPhase::Move, PlayMode::Coach);
        coach_session.pending_decision = Some(make_pending_decision("move", false, "bad"));
        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(coach_session, false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(play.read(cx).active_interruption(cx), None);
            assert!(window.find("play-coach-panel").visible());
            assert!(window.try_find("play-feedback-dialog").is_none());
        })
        .expect("verify inline coach toolbar renders without modal interruption");
    }

    #[gpui_kit::test]
    async fn play_session_version_conflict_clears_steps_and_disables_dismiss_unlike_benchmark_conflict(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play workspace window");

        let session = make_session(PlayPhase::Move, PlayMode::Competition);
        let base_board = board_array(&session.position.board);
        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(session.clone(), false, cx);
            });
        });

        cx.update_window(window, |_, _window, cx| {
            let turn_ent = play.read(cx).turn_entity().clone();
            turn_ent.update(cx, |turn, cx| {
                let frame = turn.click_point(8, &base_board, 0, true, false, cx);
                assert!(
                    frame.is_some(),
                    "must stage a legal checker step from point 8"
                );
                assert_eq!(turn.checker().steps().len(), 1);
            });
        })
        .expect("stage legal checker step");

        // 1. Benchmark 409 conflict: must preserve staged steps and remain dismissible.
        cx.update_window(window, |_, window, cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.inject_domain_error_for_test(
                    DomainError::conflict(
                        "A benchmark is using the engines; retry after it finishes",
                    ),
                    window,
                    cx,
                );
            });
        })
        .expect("inject benchmark conflict");

        let dismiss_id = gpui_kit::ElementId::NamedChild(
            Arc::new(gpui_kit::ElementId::from("play-error-banner")),
            "banner-dismiss".into(),
        );
        let retry_id = gpui_kit::ElementId::NamedChild(
            Arc::new(gpui_kit::ElementId::from("play-error-banner")),
            "banner-retry".into(),
        );

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let turn_ent = play.read(cx).turn_entity().clone();
            assert_eq!(
                turn_ent.read(cx).checker().steps().len(),
                1,
                "benchmark conflict must preserve uncommitted checker steps"
            );
            let session_ent = play.read(cx).session_entity().clone();
            assert!(!session_ent.read(cx).requires_reload());
            assert!(window.find("play-error-banner").visible());
            assert!(
                window.find(dismiss_id.clone()).visible(),
                "benchmark conflict banner must remain dismissible"
            );
            window.click(dismiss_id.clone(), cx);
            assert!(
                session_ent.read(cx).error().is_none(),
                "benchmark conflict must be clearable via Dismiss"
            );
        })
        .expect("verify benchmark conflict handling");

        // 2. Play session-version 409 conflict: must clear uncommitted steps and
        //    keep Reload non-dismissible so Dismiss cannot leave stale state.
        cx.update_window(window, |_, window, cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.inject_domain_error_for_test(
                    DomainError::conflict("Session changed; reload before playing"),
                    window,
                    cx,
                );
            });
        })
        .expect("inject session-version conflict");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let turn_ent = play.read(cx).turn_entity().clone();
            assert!(
                turn_ent.read(cx).checker().steps().is_empty(),
                "session-version conflict must immediately clear uncommitted checker steps"
            );
            let session_ent = play.read(cx).session_entity().clone();
            assert!(session_ent.read(cx).requires_reload());
            assert!(window.find("play-error-banner").visible());
            assert!(
                window.find(retry_id.clone()).visible(),
                "session-version conflict must expose Reload saved state action"
            );
            assert!(
                window.try_find(dismiss_id.clone()).is_none(),
                "session-version conflict banner must not expose a Dismiss button"
            );
            // Attempting to clear the error programmatically must not dismiss a stale session.
            session_ent.update(cx, |se, cx| se.clear_error(cx));
            assert!(
                session_ent.read(cx).error().is_some(),
                "clear_error must refuse to dismiss a session-version conflict"
            );

            // Accepting a freshly loaded session clears the reload requirement and banner.
            let mut reloaded = session.clone();
            reloaded.version += 1;
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(reloaded, false, cx);
            });
        })
        .expect("verify session-version conflict handling");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let session_ent = play.read(cx).session_entity().clone();
            assert!(!session_ent.read(cx).requires_reload());
            assert!(session_ent.read(cx).error().is_none());
            assert!(window.try_find("play-error-banner").is_none());
        })
        .expect("verify reload clears conflict banner");
    }

    #[gpui_kit::test]
    async fn setup_dialog_two_humans_and_manual_dice_flow(cx: &mut TestAppContext) {
        use neondojo::play::PlayOpponent;

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play workspace window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .within("play-setup-opponent-group")
                    .find_by_label("vs Bot")
                    .visible()
            );
            assert!(
                window
                    .within("play-setup-dice-group")
                    .find_by_label("Automatic")
                    .visible()
            );
            assert!(
                window
                    .within("play-setup-engine-group")
                    .find_by_label("GNUbg")
                    .visible()
            );
            assert!(window.try_find("play-setup-opponent-name").is_none());

            // Select Two Humans -> bot engine/color hide, second human name appears,
            // and play mode defaults to Competition.
            window.within("play-setup-opponent-group").click(1usize, cx);
            window.render_frame(cx);
            assert!(window.find("play-setup-opponent-name").visible());
            assert!(
                window
                    .within("play-setup-form")
                    .try_find_by_label("GNUbg")
                    .is_none()
            );
            assert!(
                window
                    .within("play-setup-form")
                    .try_find_by_label("White")
                    .is_none()
            );
            assert_eq!(play.read(cx).setup_choices.opponent, PlayOpponent::Human);
            assert_eq!(play.read(cx).setup_choices.mode(), PlayMode::Competition);

            // Enable Manual dice.
            window.within("play-setup-dice-group").click(1usize, cx);
            window.render_frame(cx);
            assert!(play.read(cx).setup_choices.manual_dice);

            // Build CreatePlaySession request (works even with empty engine list for HvH).
            let req = play
                .read(cx)
                .setup_choices
                .to_create_request(&[])
                .expect("Two Humans setup must build CreatePlaySession without bot engines");
            assert_eq!(req.opponent, PlayOpponent::Human);
            assert!(req.manual_dice);
            assert_eq!(req.human_player, 0);
            assert!(req.play_engine.is_none());
            assert!(req.play_plies.is_none());

            // Switching back to vs Bot keeps Manual dice enabled.
            window.within("play-setup-opponent-group").click(0usize, cx);
            window.render_frame(cx);
            assert_eq!(play.read(cx).setup_choices.opponent, PlayOpponent::Bot);
            assert!(play.read(cx).setup_choices.manual_dice);
            assert!(
                window
                    .within("play-setup-engine-group")
                    .find_by_label("GNUbg")
                    .visible()
            );
        })
        .expect("verify setup dialog Two Humans and Manual Dice");
    }

    #[gpui_kit::test]
    async fn manual_dice_picker_and_human_vs_human_black_turn(cx: &mut TestAppContext) {
        use neondojo::play::PlayOpponent;

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play workspace window");

        // 1. Manual opening roll: equal dice must keep submit disabled; distinct dice enable it.
        let mut opening = make_session(PlayPhase::OpeningRoll, PlayMode::Competition);
        opening.opponent = PlayOpponent::Human;
        opening.opponent_name = Some("Bob".into());
        opening.manual_dice = true;
        opening.engine.id = "human".into();

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(opening.clone(), false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-manual-dice-picker").visible());
            assert_eq!(
                window.find("play-action-manual-roll").disabled(),
                Some(true)
            );

            // Pick 4 for White and 4 for Black -> equal opening dice stays disabled.
            window.click("play-manual-die-0-4", cx);
            window.click("play-manual-die-1-4", cx);
        })
        .expect("click equal opening dice");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(play.read(cx).manual_dice_draft, [Some(4), Some(4)]);
            assert_eq!(
                window.find("play-action-manual-roll").disabled(),
                Some(true)
            );

            // Change Black die to 2 -> distinct opening dice enables submit.
            window.click("play-manual-die-1-2", cx);
        })
        .expect("click distinct opening die");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(play.read(cx).manual_dice_draft, [Some(4), Some(2)]);
            assert_ne!(
                window.find("play-action-manual-roll").disabled(),
                Some(true)
            );
        })
        .expect("verify manual opening dice picker enabled");

        // 2. Human vs Human on Black's Move turn: Black can move checkers and no bot engine label shows.
        let base_board = initial_board();
        let black_turns =
            crate::workspaces::play::turn::synchronous_checker_turns(&base_board, 1, [3, 1]);
        let mut black_move = make_session(PlayPhase::Move, PlayMode::Competition);
        black_move.opponent = PlayOpponent::Human;
        black_move.opponent_name = Some("Bob".into());
        black_move.manual_dice = true;
        black_move.engine.id = "human".into();
        black_move.position.player = 1;
        black_move.position.dice = vec![3, 1];
        black_move.position.board = base_board.to_vec();
        black_move.legal_moves = vec![PlayMove {
            notation: "8/5 6/5".into(),
            steps: vec![],
        }];
        black_move.legal_turns = Some(black_turns);
        black_move.history = vec![PlayHistory {
            player: 0,
            dice: vec![5, 2],
            notation: "13/8 24/22".into(),
        }];

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(black_move.clone(), false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);

            // Opponent card must show Bob without any bot engine/ply subtitle.
            let opponent_label = window
                .find("play-player-card-opponent")
                .label()
                .unwrap_or_default()
                .to_string();
            assert!(opponent_label.contains("Bob"), "{opponent_label}");
            assert!(!opponent_label.contains("GNUbg"), "{opponent_label}");
            assert!(!opponent_label.contains("NeonGammon"), "{opponent_label}");

            // Black's relative point 8 is absolute point 17 (`25 - 8 = 17`).
            let turn_ent = play.read(cx).turn_entity().clone();
            turn_ent.update(cx, |turn, cx| {
                let frame = turn.click_point(17, &base_board, 1, true, false, cx);
                assert!(frame.is_some(), "Black must be able to move from point 17");
                assert_eq!(turn.checker().steps().len(), 1);
            });

            // Switching to Roll phase for Black shows White's previous dice [5, 2].
            let mut black_roll = black_move.clone();
            black_roll.phase = PlayPhase::Roll;
            black_roll.position.dice.clear();
            black_roll.legal_moves.clear();
            black_roll.legal_turns = None;
            assert_eq!(
                crate::workspaces::play::board_stage::last_bot_roll(&black_roll),
                Some((0, [5, 2]))
            );
        })
        .expect("verify Human vs Human Black turn");
    }

    #[gpui_kit::test]
    async fn take_back_button_visibility_across_matchups_and_dialogs(cx: &mut TestAppContext) {
        use neondojo::play::PlayOpponent;

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play workspace window");

        // 1. Auto-dice Bot session hides Take back.
        let bot_auto = make_session(PlayPhase::Roll, PlayMode::Competition);
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(bot_auto, false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("play-header-take-back").is_none());
        })
        .expect("auto-dice bot hides take back");

        // 2. Two Humans with empty stack shows disabled Take back; with stack shows enabled.
        let mut hvh = make_session(PlayPhase::Roll, PlayMode::Competition);
        hvh.opponent = PlayOpponent::Human;
        hvh.opponent_name = Some("Bob".into());
        hvh.can_take_back = false;
        hvh.take_back_count = 0;
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(hvh.clone(), false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-header-take-back").visible());
            assert_eq!(window.find("play-header-take-back").disabled(), Some(true));
        })
        .expect("two humans empty stack disables take back");

        hvh.can_take_back = true;
        hvh.take_back_count = 2;
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(hvh.clone(), false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-header-take-back").visible());
            assert_ne!(window.find("play-header-take-back").disabled(), Some(true));
        })
        .expect("two humans with stack enables take back");

        // 3. Human vs Bot + Manual Dice shows enabled Take back.
        let mut bot_manual = make_session(PlayPhase::Roll, PlayMode::Competition);
        bot_manual.manual_dice = true;
        bot_manual.can_take_back = true;
        bot_manual.take_back_count = 1;
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(bot_manual, false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-header-take-back").visible());
            assert_ne!(window.find("play-header-take-back").disabled(), Some(true));
        })
        .expect("manual-dice bot shows enabled take back");

        // 4. DoubleResponse dialog exposes play-cube-take-back.
        let mut cube = hvh.clone();
        cube.phase = PlayPhase::DoubleResponse;
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(cube, false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-cube-take-back").visible());
            assert_ne!(window.find("play-cube-take-back").disabled(), Some(true));
        })
        .expect("cube dialog shows take back");

        // 5. GameOver dialog exposes play-result-take-back, hidden once money session ended.
        let mut game_over = hvh.clone();
        game_over.phase = PlayPhase::GameOver;
        game_over.winner = Some(0);
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(game_over, false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-result-take-back").visible());
            assert_ne!(window.find("play-result-take-back").disabled(), Some(true));
        })
        .expect("result dialog shows take back");

        let mut money_ended = hvh;
        money_ended.match_length = 0;
        money_ended.phase = PlayPhase::MatchOver;
        money_ended.money_session_ended = true;
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |s, cx| s.set_session_for_test(money_ended, false, cx));
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("play-result-take-back").is_none());
        })
        .expect("ended money session hides take back");
    }

    #[test]
    fn visible_history_start_clears_prior_games_for_money_and_point_matches() {
        use crate::workspaces::play::history::visible_history_start;
        use neondojo::model::{GameResult, GameResultReason};
        use neondojo::play::PlayGameResult;

        let game1_result = PlayGameResult {
            game_no: 1,
            history_index: 1,
            result: GameResult {
                winner: 0,
                points: 1,
                cube: 1,
                multiplier: Some(1),
                reason: GameResultReason::Single,
                scores_after: [1, 0],
            },
        };
        let game2_result = PlayGameResult {
            game_no: 2,
            history_index: 3,
            result: GameResult {
                winner: 1,
                points: 2,
                cube: 2,
                multiplier: Some(1),
                reason: GameResultReason::Drop,
                scores_after: [1, 2],
            },
        };

        for match_length in [0, 5] {
            let mut session = make_session(PlayPhase::GameOver, PlayMode::Competition);
            session.match_length = match_length;
            session.game_no = 1;
            session.history = vec![
                PlayHistory {
                    player: 0,
                    dice: vec![3, 1],
                    notation: "8/5 6/5".into(),
                },
                PlayHistory {
                    player: 1,
                    dice: vec![],
                    notation: "resign".into(),
                },
            ];
            session.game_results = Some(vec![game1_result.clone()]);
            assert_eq!(visible_history_start(&session), 0);

            // Next game starts -> move history clears to empty (starts at len == 2).
            session.game_no = 2;
            session.phase = PlayPhase::OpeningRoll;
            assert_eq!(visible_history_start(&session), 2);

            // Moves in Game 2 start right after Game 1's final move.
            session.phase = PlayPhase::Move;
            session.history.push(PlayHistory {
                player: 0,
                dice: vec![6, 1],
                notation: "13/7 8/7".into(),
            });
            assert_eq!(visible_history_start(&session), 2);

            // Review state rejects prior-game indices and accepts current-game indices.
            let mut review = PlayHistoryReviewState::default();
            assert!(!review.select(&session, 0));
            assert!(!review.select(&session, 1));
            assert!(review.select(&session, 2));
            assert_eq!(review.selected_index(Some(&session)), Some(2));

            // Finishing Game 2 keeps Game 2 visible (not Game 1).
            session.history.push(PlayHistory {
                player: 1,
                dice: vec![],
                notation: "drop".into(),
            });
            session.phase = PlayPhase::GameOver;
            session.game_results = Some(vec![game1_result.clone(), game2_result.clone()]);
            assert_eq!(visible_history_start(&session), 2);

            // Ending the match / money session keeps the just-finished game's moves visible.
            session.phase = PlayPhase::MatchOver;
            session.money_session_ended = match_length == 0;
            assert_eq!(visible_history_start(&session), 2);

            // Starting Game 3 clears Game 1 & Game 2.
            session.money_session_ended = false;
            session.game_no = 3;
            session.phase = PlayPhase::OpeningRoll;
            assert_eq!(visible_history_start(&session), 4);
            assert!(!review.select(&session, 0));
            assert!(!review.select(&session, 2));

            // Fallback when game_results is missing on a fresh game opening clears history.
            session.game_results = None;
            assert_eq!(visible_history_start(&session), 4);
        }
    }

    #[gpui_kit::test]
    async fn move_history_panel_clears_on_new_game_for_money_and_point_matches(
        cx: &mut TestAppContext,
    ) {
        use neondojo::model::{GameResult, GameResultReason};
        use neondojo::play::PlayGameResult;

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Paper, ThemeMode::Light, false, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play window");

        let game1_result = PlayGameResult {
            game_no: 1,
            history_index: 1,
            result: GameResult {
                winner: 0,
                points: 1,
                cube: 1,
                multiplier: Some(1),
                reason: GameResultReason::Single,
                scores_after: [1, 0],
            },
        };

        // 1. Money game Game 1 finished: shows Game 1's 2 moves and its result summary.
        let mut money = make_session(PlayPhase::GameOver, PlayMode::Competition);
        let session_id = money.id;
        money.match_length = 0;
        money.game_no = 1;
        money.scores = [1, 0];
        money.history = vec![
            PlayHistory {
                player: 0,
                dice: vec![3, 1],
                notation: "8/5 6/5".into(),
            },
            PlayHistory {
                player: 1,
                dice: vec![],
                notation: "resign".into(),
            },
        ];
        money.game_results = Some(vec![game1_result.clone()]);

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(money.clone(), false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("play-history-count").label(), Some("2"));
            assert!(
                window
                    .find(format!("play-history-row-{session_id}-0"))
                    .visible()
            );
            assert!(
                window
                    .find(format!("play-history-row-{session_id}-1"))
                    .visible()
            );
            assert!(
                window
                    .find(format!("play-history-result-{session_id}-1"))
                    .visible()
            );
        })
        .expect("verify Game 1 money history");

        // 2. Game 2 starts (OpeningRoll): Game 1's rows and result are cleared, count is 0.
        let mut game2_opening = money.clone();
        game2_opening.version += 1;
        game2_opening.game_no = 2;
        game2_opening.position.game_no = 2;
        game2_opening.phase = PlayPhase::OpeningRoll;
        game2_opening.manual_dice = true;

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(game2_opening.clone(), false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("play-history-count").label(), Some("0"));
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-0"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-1"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(format!("play-history-result-{session_id}-1"))
                    .is_none()
            );
        })
        .expect("verify Game 2 opening clears money move history");

        // 3. Game 2 first move plays: only Game 2's row appears, numbered 1, and reviewing it
        //    labels it move 1 of Game 2 while still fetching global snapshot index 2.
        let mut game2_move = game2_opening.clone();
        game2_move.version += 1;
        game2_move.phase = PlayPhase::Roll;
        game2_move.manual_dice = false;
        game2_move.history.push(PlayHistory {
            player: 0,
            dice: vec![6, 1],
            notation: "13/7 8/7".into(),
        });

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(game2_move.clone(), false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("play-history-count").label(), Some("1"));
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-0"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-1"))
                    .is_none()
            );
            let row = window.find(format!("play-history-row-{session_id}-2"));
            assert!(row.visible());
            assert_eq!(
                row.label().map(|t| t.starts_with('1')),
                Some(true),
                "first row in Game 2 should be numbered 1, got {:?}",
                row.label()
            );

            // Seed full backend snapshots (0..3) and verify reviewing Game 2 move 1 works
            // while selecting prior-game indices is rejected.
            play.update(cx, |ws, cx| {
                let session = ws.session(cx).unwrap().clone();
                ws.review
                    .set_snapshots(neondojo::play::PlayHistorySnapshots {
                        session_id: session.id,
                        version: session.version,
                        items: vec![
                            neondojo::play::PlayHistorySnapshot {
                                index: 0,
                                game_no: 1,
                                move_no: 1,
                                kind: "checker".into(),
                                before: session.position.clone(),
                                after: session.position.clone(),
                            },
                            neondojo::play::PlayHistorySnapshot {
                                index: 1,
                                game_no: 1,
                                move_no: 1,
                                kind: "resign".into(),
                                before: session.position.clone(),
                                after: session.position.clone(),
                            },
                            neondojo::play::PlayHistorySnapshot {
                                index: 2,
                                game_no: 2,
                                move_no: 1,
                                kind: "checker".into(),
                                before: session.position.clone(),
                                after: session.position.clone(),
                            },
                        ],
                    });
                ws.select_history_index(0, window, cx);
                assert!(!ws.review.is_active(Some(&session)));
                ws.select_history_index(2, window, cx);
                assert_eq!(ws.review.selected_index(Some(&session)), Some(2));
            });
            window.render_frame(cx);
            let heading = window
                .find("play-history-review-heading")
                .label()
                .unwrap_or_default()
                .to_string();
            assert!(
                heading.contains("1") && heading.contains("2") && !heading.contains("3"),
                "expected Game 2 move 1 heading, got {heading:?}"
            );
        })
        .expect("verify Game 2 move row numbering and review");

        // 4. Point match Game 2 opening also clears Game 1's rows and result summary.
        let mut point_opening = game2_opening;
        point_opening.version = game2_move.version + 1;
        point_opening.match_length = 5;

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(point_opening, false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("play-history-count").label(), Some("0"));
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-0"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(format!("play-history-result-{session_id}-1"))
                    .is_none()
            );
        })
        .expect("verify point match Game 2 opening clears move history");

        // 5. Point match Game 2 first move starts at move 1 and rejects prior-game selection.
        let mut point_match = game2_move;
        point_match.version += 2;
        point_match.match_length = 5;

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(point_match, false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("play-history-count").label(), Some("1"));
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-0"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(format!("play-history-result-{session_id}-1"))
                    .is_none()
            );
            let row = window.find(format!("play-history-row-{session_id}-2"));
            assert!(row.visible());
            assert_eq!(
                row.label().map(|t| t.starts_with('1')),
                Some(true),
                "first row in point match Game 2 should be numbered 1, got {:?}",
                row.label()
            );

            play.update(cx, |ws, cx| {
                let session = ws.session(cx).unwrap().clone();
                ws.review
                    .set_snapshots(neondojo::play::PlayHistorySnapshots {
                        session_id: session.id,
                        version: session.version,
                        items: vec![
                            neondojo::play::PlayHistorySnapshot {
                                index: 0,
                                game_no: 1,
                                move_no: 1,
                                kind: "checker".into(),
                                before: session.position.clone(),
                                after: session.position.clone(),
                            },
                            neondojo::play::PlayHistorySnapshot {
                                index: 1,
                                game_no: 1,
                                move_no: 1,
                                kind: "resign".into(),
                                before: session.position.clone(),
                                after: session.position.clone(),
                            },
                            neondojo::play::PlayHistorySnapshot {
                                index: 2,
                                game_no: 2,
                                move_no: 1,
                                kind: "checker".into(),
                                before: session.position.clone(),
                                after: session.position.clone(),
                            },
                        ],
                    });
                ws.select_history_index(0, window, cx);
                assert!(!ws.review.is_active(Some(&session)));
                ws.select_history_index(2, window, cx);
                assert_eq!(ws.review.selected_index(Some(&session)), Some(2));
            });
            window.render_frame(cx);
            let heading = window
                .find("play-history-review-heading")
                .label()
                .unwrap_or_default()
                .to_string();
            assert!(
                heading.contains("1") && heading.contains("2") && !heading.contains("3"),
                "expected point match Game 2 move 1 heading, got {heading:?}"
            );
        })
        .expect("verify point match clears prior game and restarts numbering at 1");
    }

    #[gpui_kit::test]
    async fn move_history_panel_variable_height_rows_do_not_overlap(cx: &mut TestAppContext) {
        use neondojo::model::{GameResult, GameResultReason};
        use neondojo::play::{PlayDecision, PlayGameResult};

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Paper, ThemeMode::Light, false, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play window");

        let mut session = make_session(PlayPhase::GameOver, PlayMode::Coach);
        let session_id = session.id;
        session.match_length = 7;
        session.game_no = 1;
        session.scores = [1, 0];
        session.history = vec![
            PlayHistory {
                player: 0,
                dice: vec![3, 1],
                notation: "8/5 6/5".into(),
            },
            PlayHistory {
                player: 1,
                dice: vec![],
                notation: "drop".into(),
            },
        ];
        session.decisions = vec![PlayDecision {
            first_rating_decisions: Some(1),
            rating_decisions: Some(1),
            game_no: 1,
            history_index: 0,
            id: Uuid::new_v4(),
            action: Some("move".into()),
            move_index: Some(0),
            original_action: Some("move".into()),
            original_move_index: Some(1),
            original_notation: Some("24/20 13/11".into()),
            notation: Some("8/5 6/5".into()),
            warning: true,
            revealed: false,
            assisted: false,
            retry_count: 1,
            first_loss: Some(0.120),
            loss: Some(0.0),
            first_severity: Some("blunder".into()),
            severity: Some("none".into()),
            alternatives: vec![],
            attempts: vec![],
            committed: true,
        }];
        session.game_results = Some(vec![PlayGameResult {
            game_no: 1,
            history_index: 1,
            result: GameResult {
                winner: 0,
                points: 1,
                cube: 1,
                multiplier: Some(1),
                reason: GameResultReason::Drop,
                scores_after: [1, 0],
            },
        }]);

        cx.update(|cx| {
            let session_ent = play.read(cx).session_entity().clone();
            session_ent.update(cx, |se, cx| {
                se.set_session_for_test(session, false, cx);
            });
        });

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let row0 = window.find(format!("play-history-row-{session_id}-0"));
            let note0 = window.find(format!("play-history-note-{session_id}-0"));
            let row1 = window.find(format!("play-history-row-{session_id}-1"));
            let result1 = window.find(format!("play-history-result-{session_id}-1"));
            let tol = px(0.5);
            assert!(
                row0.bounds().bottom() <= note0.bounds().top() + tol,
                "row 0 ({:?}) overlapped its retry note ({:?})",
                row0.bounds(),
                note0.bounds()
            );
            assert!(
                note0.bounds().bottom() <= row1.bounds().top() + tol,
                "row 0 retry note ({:?}) overlapped row 1 ({:?})",
                note0.bounds(),
                row1.bounds()
            );
            assert!(
                row1.bounds().bottom() <= result1.bounds().top() + tol,
                "row 1 ({:?}) overlapped game result summary ({:?})",
                row1.bounds(),
                result1.bounds()
            );
        })
        .expect("verify variable-height move history rows do not overlap");
    }

    #[gpui_kit::test]
    async fn move_history_autofocuses_last_move_after_human_and_bot_moves_in_match_and_money_games(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{Bounds, WindowBounds, point, size};

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(1280.0), px(720.0)),
            ))),
            ..WindowOptions::default()
        };
        let (window, play) = cx
            .update(|cx| {
                gpui_kit::open_window(opts, cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play window");

        let make_moves = |count: usize| -> Vec<PlayHistory> {
            (0..count)
                .map(|i| PlayHistory {
                    player: (i % 2) as i32,
                    dice: vec![((i % 6) + 1) as i32, (((i + 2) % 6) + 1) as i32],
                    notation: format!("{}/{} {}/{}", 24 - (i % 6), 20 - (i % 6), 13, 11),
                })
                .collect()
        };

        for (label, match_length) in [("point match", 7), ("money game", 0)] {
            let mut session = make_session(PlayPhase::Roll, PlayMode::Coach);
            let session_id = session.id;
            session.match_length = match_length;
            session.game_no = 1;
            session.version = 20;
            session.history = make_moves(24);

            // 1. Opening a session with overflowing history scrolls to and selects the last move.
            cx.update(|cx| {
                let se = play.read(cx).session_entity().clone();
                se.update(cx, |se, cx| {
                    se.set_session_for_test(session.clone(), false, cx);
                });
            });
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let scroll = play.read(cx).history_scroll.clone();
                assert!(
                    scroll.max_offset().y > px(50.0),
                    "{label}: expected overflowing history list, got max_offset={:?}",
                    scroll.max_offset()
                );
                assert!(
                    scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                    "{label}: expected initial scroll at bottom, offset={:?} max={:?}",
                    scroll.offset(),
                    scroll.max_offset()
                );
                let list_bounds = window.find("play-history-list").bounds();
                let last_row = window.find(format!("play-history-row-{session_id}-23"));
                assert_eq!(
                    last_row.selected(),
                    Some(true),
                    "{label}: last row selected"
                );
                assert!(
                    last_row.bounds().bottom() <= list_bounds.bottom() + px(1.0)
                        && last_row.bounds().top() >= list_bounds.top() - px(1.0),
                    "{label}: last row {:?} should be visible inside list {:?}",
                    last_row.bounds(),
                    list_bounds
                );

                // Scroll to top and select an earlier move to simulate user reviewing history.
                scroll.set_offset(point(px(0.0), px(0.0)));
                play.update(cx, |ws, cx| {
                    ws.select_history_index(0, window, cx);
                });
                window.render_frame(cx);
                assert_eq!(scroll.offset().y, px(0.0));
                assert_eq!(
                    window
                        .find(format!("play-history-row-{session_id}-0"))
                        .selected(),
                    Some(true)
                );
            })
            .expect("verify initial scroll and manual review selection");

            // 2. Human makes a move -> exits review, selects the new human move, and scrolls to bottom.
            session.version += 1;
            session.history.push(PlayHistory {
                player: 0,
                dice: vec![6, 5],
                notation: "24/13".into(),
            });
            cx.update(|cx| {
                let se = play.read(cx).session_entity().clone();
                se.update(cx, |se, cx| {
                    se.set_session_for_test(session.clone(), false, cx);
                });
            });
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let scroll = play.read(cx).history_scroll.clone();
                assert!(
                    scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                    "{label}: expected scroll at bottom after human move, offset={:?} max={:?}",
                    scroll.offset(),
                    scroll.max_offset()
                );
                let list_bounds = window.find("play-history-list").bounds();
                let human_row = window.find(format!("play-history-row-{session_id}-24"));
                assert_eq!(
                    human_row.selected(),
                    Some(true),
                    "{label}: new human move should be selected"
                );
                assert_eq!(
                    window
                        .find(format!("play-history-row-{session_id}-0"))
                        .selected(),
                    Some(false)
                );
                assert!(
                    human_row.bounds().bottom() <= list_bounds.bottom() + px(1.0)
                        && human_row.bounds().top() >= list_bounds.top() - px(1.0),
                    "{label}: human move row {:?} should be visible inside list {:?}",
                    human_row.bounds(),
                    list_bounds
                );

                // Scroll back to top before the bot moves.
                scroll.set_offset(point(px(0.0), px(0.0)));
                window.render_frame(cx);
                assert_eq!(scroll.offset().y, px(0.0));
            })
            .expect("verify autofocus after human move");

            // 3. Bot makes a move -> selects the new bot move and scrolls to bottom.
            session.version += 1;
            session.history.push(PlayHistory {
                player: 1,
                dice: vec![3, 1],
                notation: "8/5 6/5".into(),
            });
            cx.update(|cx| {
                let se = play.read(cx).session_entity().clone();
                se.update(cx, |se, cx| {
                    se.set_session_for_test(session.clone(), false, cx);
                });
            });
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let scroll = play.read(cx).history_scroll.clone();
                assert!(
                    scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                    "{label}: expected scroll at bottom after bot move, offset={:?} max={:?}",
                    scroll.offset(),
                    scroll.max_offset()
                );
                let list_bounds = window.find("play-history-list").bounds();
                let bot_row = window.find(format!("play-history-row-{session_id}-25"));
                assert_eq!(
                    bot_row.selected(),
                    Some(true),
                    "{label}: new bot move should be selected"
                );
                assert!(
                    bot_row.bounds().bottom() <= list_bounds.bottom() + px(1.0)
                        && bot_row.bounds().top() >= list_bounds.top() - px(1.0),
                    "{label}: bot move row {:?} should be visible inside list {:?}",
                    bot_row.bounds(),
                    list_bounds
                );

                // 4. Scrolling up without a new move is preserved across non-move updates (e.g., pause).
                scroll.set_offset(point(px(0.0), px(0.0)));
                window.render_frame(cx);
                assert_eq!(scroll.offset().y, px(0.0));
            })
            .expect("verify autofocus after bot move");

            session.version += 1;
            session.paused = true;
            cx.update(|cx| {
                let se = play.read(cx).session_entity().clone();
                se.update(cx, |se, cx| {
                    se.set_session_for_test(session.clone(), false, cx);
                });
            });
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let scroll = play.read(cx).history_scroll.clone();
                assert_eq!(
                    scroll.offset().y,
                    px(0.0),
                    "{label}: non-move pause update should not yank manual scroll position"
                );

                // 5. Exiting history review returns selection and scroll to the live last move.
                play.update(cx, |ws, cx| {
                    ws.select_history_index(1, window, cx);
                });
                window.render_frame(cx);
                assert_eq!(
                    window
                        .find(format!("play-history-row-{session_id}-1"))
                        .selected(),
                    Some(true)
                );
                play.update(cx, |ws, cx| {
                    ws.exit_history_review(cx);
                });
                window.render_frame(cx);
                assert!(
                    scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                    "{label}: exiting history review should scroll back to the last move"
                );
                assert_eq!(
                    window
                        .find(format!("play-history-row-{session_id}-25"))
                        .selected(),
                    Some(true)
                );
            })
            .expect("verify non-move scroll preservation and exit_history_review autofocus");
        }
    }

    #[gpui_kit::test]
    async fn move_history_collapses_to_a_rail_widens_the_board_and_remembers_the_choice(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::{Bounds, WindowBounds, point, size};

        cx.update(|cx| {
            gpui_kit::init(cx);
            NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Dark, true, cx);
            register_keybindings(cx);
            cx.set_global(LocalUiState::default());
        });

        let open = |width: f32, cx: &mut TestAppContext| {
            let opts = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.0), px(0.0)),
                    size(px(width), px(720.0)),
                ))),
                ..WindowOptions::default()
            };
            cx.update(|cx| {
                gpui_kit::open_window(opts, cx, |window, cx| {
                    cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
                })
            })
            .expect("open play window")
        };
        let mut session = make_session(PlayPhase::Roll, PlayMode::Coach);
        let session_id = session.id;
        session.game_no = 1;
        session.history = (0..24)
            .map(|i| PlayHistory {
                player: i % 2,
                dice: vec![3, 1],
                notation: "8/5 6/5".into(),
            })
            .collect();
        let show =
            |play: &Entity<PlayWorkspace>, session: &PlaySession, cx: &mut TestAppContext| {
                cx.update(|cx| {
                    let se = play.read(cx).session_entity().clone();
                    se.update(cx, |se, cx| {
                        se.set_session_for_test(session.clone(), false, cx)
                    });
                });
            };

        let (window, play) = open(1280.0, cx);
        show(&play, &session, cx);
        let expanded_stage_width = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.find("play-history-list").visible());
                assert_eq!(
                    window.find("play-history-toggle").label(),
                    Some("Collapse move history")
                );
                window
                    .find("play-table-stage-container")
                    .bounds()
                    .size
                    .width
            })
            .expect("render expanded move history");

        // 1. Collapsing leaves a slim rail with the move count; the board takes the width.
        cx.update_window(window, |_, window, cx| {
            window.click("play-history-toggle", cx);
            window.render_frame(cx);
            assert!(window.try_find("play-history-list").is_none());
            assert!(
                window
                    .try_find(format!("play-history-row-{session_id}-0"))
                    .is_none()
            );
            assert_eq!(window.find("play-history-count").label(), Some("24"));
            assert_eq!(
                window.find("play-history-toggle").label(),
                Some("Expand move history")
            );
            let rail = window.find("play-history-panel").bounds();
            assert!(rail.size.width < px(80.0), "rail width {:?}", rail.size);
            let stage_width = window
                .find("play-table-stage-container")
                .bounds()
                .size
                .width;
            assert!(
                stage_width > expanded_stage_width + px(150.0),
                "board stage should widen: {expanded_stage_width:?} -> {stage_width:?}"
            );
            assert!(cx.global::<LocalUiState>().play_history_collapsed);
        })
        .expect("collapse move history");

        // 2. A new workspace restores the choice; below the board only the header row remains.
        let (narrow_window, narrow_play) = open(860.0, cx);
        show(&narrow_play, &session, cx);
        cx.update_window(narrow_window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("play-history-list").is_none());
            let panel = window.find("play-history-panel").bounds();
            let stage = window.find("play-table-stage-container").bounds();
            assert!(panel.top() >= stage.bottom(), "panel sits below the board");
            assert!(panel.size.height < px(70.0), "header row only: {panel:?}");
            assert_eq!(window.find("play-history-count").label(), Some("24"));
            window.click("play-history-toggle", cx);
            window.render_frame(cx);
            assert!(window.find("play-history-list").visible());
            assert!(!cx.global::<LocalUiState>().play_history_collapsed);
        })
        .expect("restore collapsed history below the board");

        // 3. Expanding again scrolls to the newest move, including ones played while collapsed.
        cx.update_window(window, |_, window, cx| {
            play.update(cx, |ws, cx| ws.set_history_collapsed(true, cx));
            window.render_frame(cx);
        })
        .expect("collapse again");
        session.version += 1;
        session.history.push(PlayHistory {
            player: 0,
            dice: vec![6, 5],
            notation: "24/13".into(),
        });
        show(&play, &session, cx);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("play-history-toggle", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let list = window.find("play-history-list").bounds();
            let last = window.find(format!("play-history-row-{session_id}-24"));
            assert_eq!(last.selected(), Some(true));
            assert!(
                last.bounds().bottom() <= list.bottom() + px(1.0)
                    && last.bounds().top() >= list.top() - px(1.0),
                "newest row {:?} should be visible inside list {list:?}",
                last.bounds()
            );
        })
        .expect("expand move history at the newest move");
    }
}
