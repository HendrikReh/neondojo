//! Isolated Live Play board stage (`PlayBoardStage`).
//!
//! Architecture invariant:
//! - `PlayBoardStage` observes ONLY `Entity<PlayAnimationEntity>` and
//!   `Entity<PlayTurnEntity>`, isolating 60–120fps animation frame updates
//!   exclusively to the board stage so `PlayWorkspace`, match header, and
//!   `PlayHistory` NEVER re-render during checker flights or dice rolls.
//! - Owns the primary `Entity<BoardView>` (with `audio = None`, since
//!   `PlayAnimationEntity` is the single audio owner).
//! - Wires `BoardEvent::{PointClicked, SourceHovered, DiceClicked, CubeClicked}`
//!   for single-click-to-move (never drag-and-drop), hover move-preview arrows,
//!   die swap/confirm/roll/pass, and cube doubling.

use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::ActionIconName;
use crate::workspaces::play::animation::{AnimationStageKey, PlayAnimationEntity};
use crate::workspaces::play::dialogs::{PLAY_SIDE_PANEL_WIDTH, render_coach_panel};
use crate::workspaces::play::history::PlayHistoryReviewState;
use crate::workspaces::play::interruption::{
    PlayActionKind, board_array, double_unavailable_reason_key, is_money_game_finished,
    play_feedback_state, position_to_board_position,
};
use crate::workspaces::play::turn::PlayTurnEntity;
use gpui_kit::{
    AnyElement, AnyView, AppContext, ClickEvent, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, RenderImage,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt, Window, base::StyledExt, div,
    img, prelude::FluentBuilder, px, rgb,
};
use neondojo::play::{PlayPhase, PlaySession};
use neondojo_board::{
    ActiveVisual, BearoffDirection, BoardEvent, BoardLayoutChanged, BoardPosition,
    BoardThemeConfig, BoardView, BoardViewMode, BuiltInThemeId, DieUsage, MovePreview, PlayFrame,
    PlayOrientation, ThemeAtlasCache, apply_absolute_steps, borne_off_counts, decode_match_context,
    pip_counts, project_move,
};
use neondojo_i18n::{I18n, Locale, Param, format_int, format_ply};
use neondojo_rules::backgammon::initial_board;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// High-level user interactions emitted by [`PlayBoardStage`] up to `PlayWorkspace`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayStageEvent {
    Roll,
    SetManualDie(usize, u8),
    SubmitManualDice,
    Double,
    Confirm(usize),
    Pass,
    ContinueDecision,
    OpenCoachDetails,
    RequestHint,
    Undo,
    RetrySession,
}

/// Snapshot of non-animation props pushed from `PlayWorkspace` into [`PlayBoardStage`]
/// only when session, review, mode, theme, or interruption state changes.
#[derive(Clone)]
pub struct PlayStageSnapshot {
    pub session: Option<PlaySession>,
    pub idle_human: u8,
    pub idle_direction: BearoffDirection,
    pub theme_config: BoardThemeConfig,
    pub paused: bool,
    pub busy: bool,
    pub review: PlayHistoryReviewState,
    pub interrupted: bool,
    pub show_board_actions: bool,
    pub can_move: bool,
    pub roll_ready: bool,
    pub can_pass: bool,
    pub can_continue_coach_move: bool,
    pub can_continue_coach_pass: bool,
    /// Coach feedback on a skipped double is pending; clicking the dice
    /// continues it like the **Continue** button and rolls.
    pub can_continue_coach_roll: bool,
    /// Coach feedback on a double, take or drop is pending; clicking the cube
    /// (or visible dice) continues it like the **Continue** button.
    pub can_continue_coach_cube: bool,
    /// Inline Coach feedback is pending; the side column shows the Coach panel
    /// in place of the turn toolbar.
    pub coach_feedback: bool,
    pub opening_phase: bool,
    pub manual_dice_draft: [Option<u8>; 2],
    pub white_name: String,
    pub black_name: String,
}

impl Default for PlayStageSnapshot {
    fn default() -> Self {
        Self {
            session: None,
            idle_human: 0,
            idle_direction: BearoffDirection::Right,
            theme_config: BoardThemeConfig::default(),
            paused: false,
            busy: false,
            review: PlayHistoryReviewState::default(),
            interrupted: false,
            show_board_actions: false,
            can_move: false,
            roll_ready: false,
            can_pass: false,
            can_continue_coach_move: false,
            can_continue_coach_pass: false,
            can_continue_coach_roll: false,
            can_continue_coach_cube: false,
            coach_feedback: false,
            opening_phase: false,
            manual_dice_draft: [None, None],
            white_name: "White".to_string(),
            black_name: "Black".to_string(),
        }
    }
}

/// Returns the opponent's most recent dice roll in the current game so it stays
/// dimmed on their half of the board until the active player rolls (`PlayBoardStage.tsx:71`).
pub fn last_bot_roll(session: &PlaySession) -> Option<(u8, [u8; 2])> {
    if !matches!(session.phase, PlayPhase::Roll) {
        return None;
    }
    let last_result = session
        .game_results
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|g| g.game_no == session.game_no - 1);
    if session.game_no > 1 && last_result.is_none() {
        return None;
    }
    let first = last_result.map_or(0, |r| r.history_index + 1);
    for turn in session.history.get(first..).unwrap_or(&[]).iter().rev() {
        if turn.player != session.position.player && turn.dice.len() == 2 {
            let d0 = u8::try_from(turn.dice[0]).ok()?;
            let d1 = u8::try_from(turn.dice[1]).ok()?;
            if (1..=6).contains(&d0) && (1..=6).contains(&d1) {
                return Some((u8::try_from(turn.player).unwrap_or(1).min(1), [d0, d1]));
            }
        }
    }
    None
}

/// Pip and borne-off counts of the displayed live or reviewed position, shown in
/// the player cards beside the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SideCounts {
    pips: [i32; 2],
    off: [i32; 2],
    show_pips: bool,
}

/// Size of the checker shown beside each player's name.
const PLAYER_CHECKER_SIZE: f32 = 28.0;

/// Bot engine and playing strength, e.g. `NeonGammon · 3-ply`.
pub fn bot_engine_label(locale: Locale, session: &PlaySession) -> String {
    let strength = if let Some(diff) = session.engine.difficulty {
        let key = match diff {
            neondojo::engines::SageDifficulty::Beginner => "beginner",
            neondojo::engines::SageDifficulty::Casual => "casual",
            neondojo::engines::SageDifficulty::Intermediate => "intermediate",
            neondojo::engines::SageDifficulty::FullStrength => "full_strength",
        };
        I18n::t(locale, "play", key).to_string()
    } else if session.engine.top_two {
        format!(
            "{} + {}",
            format_ply(locale, session.engine.plies.max(1) as u32),
            I18n::t(locale, "profile", "top_two")
        )
    } else {
        format_ply(locale, session.engine.plies.max(1) as u32)
    };
    let bot_name = match session.engine.id.as_str() {
        id @ ("bgsage" | "neongammon") => crate::review::engine_display_name(id),
        _ => "GNUbg",
    };
    format!("{bot_name} · {strength}")
}

/// Match format and game number, e.g. `5 points · Game 3 · Crawford`.
pub fn match_format_label(locale: Locale, session: &PlaySession) -> String {
    let format = if session.match_length > 0 {
        I18n::format(
            locale,
            "app",
            "board.points",
            &[("count", Param::from(session.match_length))],
        )
    } else {
        I18n::t(locale, "app", "common.moneyGame").to_string()
    };
    let mut line = format!(
        "{format} · {} {}",
        I18n::t(locale, "play", "game"),
        format_int(locale, i64::from(session.game_no))
    );
    if session.match_length > 0 && decode_match_context(&session.position.gnubg_match_id).crawford {
        line.push_str(" · ");
        line.push_str(I18n::t(locale, "app", "board.crawford"));
    }
    line
}

/// Isolated GPUI view rendering the Live Play turn toolbar + GPU `BoardView`.
pub struct PlayBoardStage {
    board_view: Entity<BoardView>,
    animation: Entity<PlayAnimationEntity>,
    turn: Entity<PlayTurnEntity>,
    snapshot: PlayStageSnapshot,
    hovered_source: Option<i32>,
    last_turn_context: (Vec<u8>, Vec<(i32, i32)>),
    last_forwarded_batch_seq: u64,
    last_anim_stage_key: AnimationStageKey,
    side_counts: Option<SideCounts>,
    status_view: Option<AnyView>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PlayStageEvent> for PlayBoardStage {}

impl PlayBoardStage {
    pub fn new(
        atlas: Arc<Mutex<ThemeAtlasCache>>,
        animation: Entity<PlayAnimationEntity>,
        turn: Entity<PlayTurnEntity>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let board_view = cx.new(|cx| {
            let mut bv = BoardView::new("play-live-board", atlas);
            crate::app_context::bind_localized_board_labels(&mut bv, cx);
            // Audio is owned exclusively by PlayAnimationEntity (no duplicate cues).
            bv.set_audio(None);
            // The column beside the board shows names, scores and the move chooser.
            bv.set_show_player_bars(false, cx);
            bv.set_show_move_chooser(false, cx);
            bv
        });

        let sub_anim = cx.observe(&animation, |this, anim, cx| {
            let (seq, key) = {
                let anim_ref = anim.read(cx);
                (anim_ref.batch_seq(), anim_ref.stage_key())
            };
            let batch_changed = seq != this.last_forwarded_batch_seq;
            let key_changed = key != this.last_anim_stage_key;
            if batch_changed {
                this.last_forwarded_batch_seq = seq;
                let batch = anim.read(cx).last_enqueued_batch().to_vec();
                this.board_view.update(cx, |bv, cx| {
                    if batch.is_empty() {
                        bv.cancel_animation(cx);
                    } else {
                        bv.enqueue_animation(batch, cx);
                    }
                });
            }
            if batch_changed || key_changed {
                this.last_anim_stage_key = key;
                this.sync_board_view(cx);
                cx.notify();
            }
        });

        let sub_turn = cx.observe(&turn, |this, turn, cx| {
            let turn_context = {
                let checker = turn.read(cx).checker();
                (checker.saved_dice().to_vec(), checker.step_pairs())
            };
            // Preserve hover across dice-order swaps so move-preview arrows flip
            // live under the cursor; clear hover on step play/undo or new rolls.
            if this.last_turn_context != turn_context {
                this.last_turn_context = turn_context;
                this.hovered_source = None;
            }
            this.sync_board_view(cx);
            cx.notify();
        });

        let sub_theme = cx.observe_global::<NeonTheme>(|this, cx| {
            this.sync_board_view(cx);
            cx.notify();
        });

        let sub_board = cx.subscribe_in(
            &board_view,
            window,
            |this, _bv, event: &BoardEvent, window, cx| {
                this.handle_board_event(*event, window, cx);
            },
        );
        let sub_board_layout = cx.subscribe(&board_view, |_, _, _: &BoardLayoutChanged, cx| {
            cx.notify();
        });

        let initial_seq = animation.read(cx).batch_seq();
        let initial_key = animation.read(cx).stage_key();
        let initial_turn_context = {
            let checker = turn.read(cx).checker();
            (checker.saved_dice().to_vec(), checker.step_pairs())
        };
        let mut stage = Self {
            board_view,
            animation,
            turn,
            snapshot: PlayStageSnapshot::default(),
            hovered_source: None,
            last_turn_context: initial_turn_context,
            last_forwarded_batch_seq: initial_seq,
            last_anim_stage_key: initial_key,
            side_counts: None,
            status_view: None,
            _subscriptions: vec![sub_anim, sub_turn, sub_theme, sub_board, sub_board_layout],
        };
        stage.sync_board_view(cx);
        stage
    }

    #[cfg(test)]
    pub(super) fn hovered_source(&self) -> Option<i32> {
        self.hovered_source
    }

    pub fn board_view(&self) -> &Entity<BoardView> {
        &self.board_view
    }

    /// Shows the live turn status (owned by `PlayWorkspace`) in the side column.
    pub fn set_status_view(&mut self, view: AnyView, cx: &mut Context<Self>) {
        self.status_view = Some(view);
        cx.notify();
    }

    /// Updates stage props from `PlayWorkspace` on session/mode/review changes.
    pub fn update_snapshot(&mut self, snapshot: PlayStageSnapshot, cx: &mut Context<Self>) {
        self.snapshot = snapshot;
        self.hovered_source = None;
        self.sync_board_view(cx);
        cx.notify();
    }

    fn handle_board_event(
        &mut self,
        event: BoardEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.snapshot.session.as_ref() else {
            return;
        };
        let review_active = self.snapshot.review.is_active(Some(session));
        let animating = self.animation.read(cx).is_animating();
        let ui_busy = self.snapshot.busy || animating;
        if review_active {
            return;
        }

        match event {
            BoardEvent::SourceHovered(pt) => {
                if self.hovered_source != pt {
                    self.hovered_source = pt;
                    self.sync_board_view(cx);
                }
            }
            BoardEvent::PointClicked(pt) => {
                if !self.snapshot.can_move || ui_busy {
                    return;
                }
                let base_board = board_array(&session.position.board);
                let mover = u8::try_from(session.position.player).unwrap_or(0).min(1);
                let frame = self.turn.update(cx, |t, cx| {
                    t.click_point(pt, &base_board, mover, self.snapshot.can_move, false, cx)
                });
                if let Some(checker) = frame {
                    self.animation.update(cx, |anim, cx| {
                        anim.enqueue(vec![PlayFrame::Checker(checker)], Some(window), cx);
                    });
                }
            }
            BoardEvent::CubeClicked => {
                if self.snapshot.can_continue_coach_cube {
                    cx.emit(PlayStageEvent::ContinueDecision);
                    return;
                }
                let fb = play_feedback_state(Some(session));
                if self.snapshot.roll_ready
                    && session.is_human_turn()
                    && session.can_double
                    && fb.routine_roll.is_none()
                {
                    cx.emit(PlayStageEvent::Double);
                }
            }
            BoardEvent::DiceClicked => {
                if ui_busy {
                    return;
                }
                let prev_roll = last_bot_roll(session);
                if self.snapshot.roll_ready && !session.manual_dice && prev_roll.is_some() {
                    cx.emit(PlayStageEvent::Roll);
                    return;
                }
                if self.snapshot.can_continue_coach_pass
                    || self.snapshot.can_continue_coach_roll
                    || self.snapshot.can_continue_coach_cube
                {
                    cx.emit(PlayStageEvent::ContinueDecision);
                    return;
                }
                if self.snapshot.can_pass {
                    cx.emit(PlayStageEvent::Pass);
                    return;
                }
                if self.snapshot.can_continue_coach_move {
                    cx.emit(PlayStageEvent::ContinueDecision);
                    return;
                }
                let completed = self
                    .turn
                    .read(cx)
                    .completed_move_index(self.snapshot.can_move);
                if let Some(move_index) = completed {
                    cx.emit(PlayStageEvent::Confirm(move_index));
                    return;
                }
                let can_move = self.snapshot.can_move;
                self.turn.update(cx, |t, cx| {
                    t.swap_dice(can_move, animating, false, cx);
                });
            }
            BoardEvent::RightClicked => {
                if !ui_busy {
                    cx.emit(PlayStageEvent::Undo);
                }
            }
        }
    }

    fn sync_board_view(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.snapshot.session.as_ref() else {
            // Idle board shown behind empty-state PlaySetupDialog.
            let idle_pos = BoardPosition {
                board: initial_board(),
                player: self.snapshot.idle_human,
                dice: Vec::new(),
                gnubg_match_id: "MAAAAAAAAAAA".to_string(),
                notation: String::new(),
            };
            let orientation = PlayOrientation {
                human: self.snapshot.idle_human,
                direction: self.snapshot.idle_direction,
            };
            let theme_cfg = self.snapshot.theme_config.clone();
            let white = self.snapshot.white_name.clone();
            let black = self.snapshot.black_name.clone();
            self.board_view.update(cx, |bv, cx| {
                bv.set_theme_config(theme_cfg, cx);
                bv.set_play_orientation(Some(orientation), cx);
                bv.set_play_number_player(None, cx);
                bv.set_players(white, black, cx);
                bv.set_position(idle_pos, cx);
                bv.set_preview(None, BoardViewMode::Before, cx);
                bv.set_cube_offer_pending(false, cx);
                bv.set_show_pip_counts(false, cx);
                bv.set_show_player_bars(false, cx);
                bv.set_interaction(None, cx);
                bv.set_review_outline(None, cx);
            });
            self.side_counts = None;
            return;
        };

        let anim_ref = self.animation.read(cx);
        let animating = anim_ref.is_animating();
        let pending_roll = anim_ref.pending_roll();
        let visual = anim_ref.current_visual().cloned();

        let fb = play_feedback_state(Some(session));
        let review_active = self.snapshot.review.is_active(Some(session));
        let historical = self.snapshot.review.entry(Some(session));
        let history_view = self.snapshot.review.effective_view_mode(Some(session));

        let turn_ref = self.turn.read(cx);
        let checker = turn_ref.checker();
        let human_u8 = u8::try_from(session.human_player).unwrap_or(0).min(1);
        let active_u8 = u8::try_from(session.position.player).unwrap_or(0).min(1);
        let selected_steps: Vec<(i32, i32)> = if !self.snapshot.paused
            && fb.pending.and_then(|d| d.action.as_deref()) == Some("move")
            && let Some(idx) = fb.pending.and_then(|d| d.move_index)
            && let Some(mv) = session.legal_moves.get(idx)
        {
            mv.steps.iter().map(|s| (s.from, s.to)).collect()
        } else {
            checker.step_pairs()
        };
        let draft_dice = checker.dice();
        let can_move = self.snapshot.can_move && !animating && !self.snapshot.busy;
        let completed = turn_ref.completed_move_index(self.snapshot.can_move);

        let base_board = board_array(&session.position.board);
        let live_board = apply_absolute_steps(&base_board, &selected_steps, active_u8);

        let (position, preview, view_mode) = if let Some(snap) = historical {
            let pos = if snap.kind == "checker" || history_view == BoardViewMode::Before {
                position_to_board_position(&snap.before)
            } else {
                position_to_board_position(&snap.after)
            };
            let prev = if snap.kind == "checker" {
                let before_b = board_array(&snap.before.board);
                let after_b = board_array(&snap.after.board);
                let player_u8 = u8::try_from(snap.before.player).unwrap_or(0).min(1);
                let dice_u8: Vec<u8> = snap
                    .before
                    .dice
                    .iter()
                    .filter_map(|&d| u8::try_from(d).ok())
                    .collect();
                let proj = project_move(&before_b, player_u8, &dice_u8, &snap.before.notation);
                Some(MovePreview::Ok {
                    board: after_b,
                    steps: proj.steps().map(|s| s.to_vec()).unwrap_or_default(),
                    forced: matches!(proj, MovePreview::Ok { forced: true, .. }),
                })
            } else {
                None
            };
            (pos, prev, history_view)
        } else {
            let dice = if self.snapshot.opening_phase {
                Vec::new()
            } else {
                draft_dice.clone()
            };
            let mut pos = position_to_board_position(&session.position);
            pos.board = live_board;
            pos.dice = dice;
            (pos, None, BoardViewMode::Before)
        };

        let opening_values = if self.snapshot.opening_phase {
            match &visual {
                Some(ActiveVisual::Dice {
                    opening: true,
                    dice,
                    ..
                }) => Some([dice.first().copied(), dice.get(1).copied()]),
                _ if pending_roll == Some(PlayActionKind::OpeningRoll) => Some([Some(3), Some(5)]),
                _ if matches!(session.phase, PlayPhase::OpeningResult) => {
                    session.opening.as_ref().map(|op| {
                        [
                            u8::try_from(op.white_die).ok(),
                            u8::try_from(op.black_die).ok(),
                        ]
                    })
                }
                _ => Some([None, None]),
            }
        } else {
            None
        };

        let prev_roll = if !review_active && !animating && pending_roll.is_none() {
            last_bot_roll(session)
        } else {
            None
        };

        let can_confirm =
            (self.snapshot.can_move && !self.snapshot.busy && !animating && completed.is_some())
                || self.snapshot.can_continue_coach_move
                || self.snapshot.can_continue_coach_roll
                || self.snapshot.can_continue_coach_cube;
        let may_double = session.is_human_turn() && session.can_double && fb.routine_roll.is_none();

        let interaction = if review_active {
            None
        } else {
            let mut interaction = checker.interaction_state_at(can_move, self.hovered_source);
            let dice = interaction.dice.get_or_insert_default();
            dice.can_confirm = can_confirm;
            dice.can_roll = self.snapshot.roll_ready && !session.manual_dice && prev_roll.is_some();
            dice.can_pass = self.snapshot.can_pass || self.snapshot.can_continue_coach_pass;
            if matches!(session.phase, PlayPhase::Move) && session.is_human_turn() {
                // Grey out dice that no legal move can still play.
                dice.used = checker.dice_usage_with_blocked();
            }
            if animating || pending_roll.is_some() {
                dice.used = [DieUsage::Unused, DieUsage::Unused];
            } else if prev_roll.is_some() {
                dice.used = [DieUsage::Used, DieUsage::Used];
            }
            dice.previous_roll = prev_roll;
            dice.opening = opening_values;
            dice.rolling = matches!(visual, Some(ActiveVisual::Dice { rolling: true, .. }))
                || matches!(
                    pending_roll,
                    Some(PlayActionKind::Roll | PlayActionKind::OpeningRoll)
                );
            interaction.can_double =
                (self.snapshot.roll_ready && may_double) || self.snapshot.can_continue_coach_cube;
            interaction.cube_interactive = (self.snapshot.roll_ready && session.is_human_turn())
                || self.snapshot.can_continue_coach_cube;
            Some(interaction)
        };

        let direction = if session.bearoff_direction == "left" {
            BearoffDirection::Left
        } else {
            BearoffDirection::Right
        };
        let orientation = PlayOrientation {
            human: human_u8,
            direction,
        };
        // In Human vs Human matches the board stays fixed (never flips), while
        // point numbers follow the active player on roll (or historical mover).
        let number_player_override = session.is_human_vs_human().then(|| {
            historical.map_or(active_u8, |snap| {
                u8::try_from(snap.before.player).unwrap_or(0).min(1)
            })
        });
        let show_pips = !fb.competition
            || matches!(session.phase, PlayPhase::MatchOver)
            || is_money_game_finished(Some(session));
        let counts = SideCounts {
            pips: pip_counts(&position.board),
            off: borne_off_counts(&position.board),
            show_pips,
        };
        let theme_cfg = self.snapshot.theme_config.clone();
        let white = self.snapshot.white_name.clone();
        let black = self.snapshot.black_name.clone();
        let review_outline = review_active.then(|| NeonTheme::current_palette(cx).accent);
        let cube_pending = matches!(session.phase, PlayPhase::DoubleResponse);

        self.board_view.update(cx, |bv, cx| {
            bv.set_theme_config(theme_cfg, cx);
            bv.set_play_orientation(Some(orientation), cx);
            bv.set_play_number_player(number_player_override, cx);
            bv.set_players(white, black, cx);
            bv.set_position(position, cx);
            bv.set_preview(preview, view_mode, cx);
            bv.set_cube_offer_pending(cube_pending, cx);
            bv.set_show_pip_counts(show_pips, cx);
            // Names, scores and pip counts are shown in the side column instead.
            bv.set_show_player_bars(false, cx);
            bv.set_interaction(interaction, cx);
            bv.set_review_outline(review_outline, cx);
        });
        self.side_counts = Some(counts);
    }

    fn render_manual_die_row(
        &self,
        slot: usize,
        label: String,
        selected: Option<u8>,
        disabled: bool,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = div().h_flex().w_full().items_center().gap(px(4.0));
        for die in 1u8..=6 {
            let active = selected == Some(die);
            let id = format!("play-manual-die-{slot}-{die}");
            let mut btn = gpui_kit::base::Button::new(gpui_kit::SharedString::from(id))
                .flex_1()
                .h(px(28.0))
                .h_flex()
                .items_center()
                .justify_center()
                .rounded(px(5.0))
                .border_1()
                .border_color(if active { p.accent } else { p.border })
                .bg(if active { p.accent } else { p.surface_alt })
                .text_label()
                .tabular_nums()
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active { p.bg } else { p.text })
                .aria_label(format!("{label}: {die}"))
                .disabled(disabled)
                .child(die.to_string());
            if !disabled {
                btn = btn.on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    cx.emit(PlayStageEvent::SetManualDie(slot, die));
                }));
            }
            row = row.child(btn);
        }
        div()
            .v_flex()
            .w_full()
            .gap(px(4.0))
            .child(div().text_meta().text_color(p.muted).child(label))
            .child(row)
            .into_any_element()
    }

    fn render_turn_toolbar(&self, p: NeonPalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.snapshot.session.as_ref()?;
        if !self.snapshot.show_board_actions {
            return None;
        }
        let locale = current_locale(cx);
        let anim_busy = self.animation.read(cx).is_animating();
        let ui_busy = self.snapshot.busy || anim_busy;
        let fb = play_feedback_state(Some(session));
        let manual_opening = session.manual_dice && matches!(session.phase, PlayPhase::OpeningRoll);
        let before_roll = matches!(session.phase, PlayPhase::Roll);
        let manual_entry = session.manual_dice && (manual_opening || before_roll);
        let turn = self.turn.read(cx);
        let forced_pass = turn.forced_pass(self.snapshot.can_move);
        let steps_len = turn.checker().steps().len();
        let completed_idx = turn.completed_move_index(self.snapshot.can_move);
        let missing_paths = turn.missing_checker_paths(self.snapshot.can_move);
        let active_u8 = u8::try_from(session.position.player).unwrap_or(0).min(1);
        let notation = turn.notation_summary(locale, active_u8);
        let active_name = if active_u8 == 0 {
            self.snapshot.white_name.as_str()
        } else {
            self.snapshot.black_name.as_str()
        };

        let heading = if manual_opening {
            I18n::t(locale, "play", "opening_roll").to_string()
        } else if before_roll && !session.is_human_turn() {
            I18n::format(
                locale,
                "play",
                "manualBotRoll",
                &[("player", Param::from(active_name))],
            )
        } else if session.is_human_vs_human() {
            active_name.to_string()
        } else if before_roll {
            I18n::t(locale, "play", "yourTurn").to_string()
        } else if forced_pass {
            I18n::t(locale, "play", "pass").to_string()
        } else {
            I18n::t(locale, "play", "move").to_string()
        };

        let can_confirm = self.snapshot.can_move && !ui_busy && completed_idx.is_some();
        let only_move = (self.snapshot.can_move
            && !before_roll
            && !manual_opening
            && !forced_pass
            && session.legal_moves.len() == 1)
            .then(|| session.legal_moves[0].notation.clone());

        let [draft_0, draft_1] = self.snapshot.manual_dice_draft;
        let equal_opening =
            manual_opening && matches!((draft_0, draft_1), (Some(a), Some(b)) if a == b);
        let manual_ready = draft_0.is_some()
            && draft_1.is_some()
            && !equal_opening
            && !ui_busy
            && (manual_opening || self.snapshot.roll_ready);

        let main_btn = if manual_entry {
            ActionButton::new("play-action-manual-roll")
                .icon(ActionIconName::Roll)
                .label(I18n::t(locale, "play", "setDice"))
                .shortcut("Enter")
                .primary()
                .disabled(!manual_ready)
                .palette(p)
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                    cx.emit(PlayStageEvent::SubmitManualDice);
                }))
        } else if before_roll {
            let disabled = !self.snapshot.roll_ready || ui_busy;
            ActionButton::new("play-action-roll")
                .icon(ActionIconName::Roll)
                .label(I18n::t(locale, "play", "roll"))
                .shortcut("Enter")
                .primary()
                .disabled(disabled)
                .palette(p)
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PlayStageEvent::Roll)))
        } else if forced_pass {
            let disabled = !self.snapshot.can_pass || ui_busy;
            ActionButton::new("play-action-pass")
                .icon(ActionIconName::Pass)
                .label(I18n::t(locale, "play", "passTurn"))
                .shortcut("Enter")
                .primary()
                .disabled(disabled)
                .palette(p)
                .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(PlayStageEvent::Pass)))
        } else {
            let move_idx = completed_idx;
            ActionButton::new("play-action-confirm")
                .icon(ActionIconName::Confirm)
                .label(I18n::t(locale, "play", "confirm"))
                .shortcut("Enter")
                .primary()
                .disabled(!can_confirm)
                .palette(p)
                .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                    if let Some(idx) = move_idx {
                        cx.emit(PlayStageEvent::Confirm(idx));
                    }
                }))
        };

        let show_double = before_roll && session.is_human_turn() && fb.routine_roll.is_none();
        let show_hint = !manual_opening
            && session.is_human_turn()
            && !fb.competition
            && fb.routine_roll.is_none()
            && !forced_pass
            && (!before_roll || session.can_double);

        let double_reason = I18n::t(locale, "play", double_unavailable_reason_key(Some(session)));

        let help_text = if manual_entry {
            if equal_opening {
                Some(I18n::t(locale, "play", "openingDiceMustDiffer").to_string())
            } else {
                Some(I18n::t(locale, "play", "manualDiceKeysHelp").to_string())
            }
        } else if !before_roll {
            if forced_pass {
                Some(I18n::t(locale, "play", "passReady").to_string())
            } else if completed_idx.is_some() {
                Some(I18n::t(locale, "play", "ready").to_string())
            } else if let Some(mv) = only_move {
                Some(I18n::format(
                    locale,
                    "play",
                    "onlyMove",
                    &[("move", Param::from(mv))],
                ))
            } else {
                Some(I18n::t(locale, "play", "select").to_string())
            }
        } else {
            None
        };

        // Keyboard and VoiceOver alternative to clicking the points.
        let move_chooser = (!before_roll && !manual_opening && !forced_pass)
            .then(|| BoardView::move_chooser_for(&self.board_view, cx))
            .flatten();

        let manual_picker = manual_entry.then(|| {
            let (slot0_label, slot1_label) = if manual_opening {
                (
                    self.snapshot.white_name.clone(),
                    self.snapshot.black_name.clone(),
                )
            } else {
                (
                    I18n::t(locale, "play", "die1").to_string(),
                    I18n::t(locale, "play", "die2").to_string(),
                )
            };
            div()
                .id("play-manual-dice-picker")
                .test_support()
                .v_flex()
                .gap(px(6.0))
                .child(self.render_manual_die_row(0, slot0_label, draft_0, ui_busy, p, cx))
                .child(self.render_manual_die_row(1, slot1_label, draft_1, ui_busy, p, cx))
                .into_any_element()
        });

        Some(
            div()
                .id("play-board-toolbar")
                .test_support()
                .v_flex()
                .w_full()
                .gap(px(6.0))
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.surface)
                .child(
                    div()
                        .v_flex()
                        .gap(px(8.0))
                        .child(div().text_panel().text_color(p.text).child(heading))
                        .when_some(manual_picker, |this, picker| this.child(picker))
                        .child(main_btn)
                        .when(show_double, |this| {
                            this.child(
                                ActionButton::new("play-action-double")
                                    .icon(ActionIconName::Double)
                                    .label(I18n::t(locale, "play", "double"))
                                    .shortcut("D")
                                    .disabled(
                                        !self.snapshot.roll_ready || ui_busy || !session.can_double,
                                    )
                                    .palette(p)
                                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                        cx.emit(PlayStageEvent::Double);
                                    })),
                            )
                        })
                        .when(show_hint, |this| {
                            this.child(
                                ActionButton::new("play-action-hint")
                                    .icon(ActionIconName::Hint)
                                    .label(I18n::t(locale, "play-mode", "hint"))
                                    .shortcut("H")
                                    .disabled(ui_busy)
                                    .palette(p)
                                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                        cx.emit(PlayStageEvent::RequestHint);
                                    })),
                            )
                        })
                        .when(!before_roll && !manual_opening && !forced_pass, |this| {
                            let undo_label = if steps_len > 0 {
                                format!(
                                    "{} ({})",
                                    I18n::t(locale, "play", "undo"),
                                    format_int(locale, steps_len as i64)
                                )
                            } else {
                                I18n::t(locale, "play", "undo").to_string()
                            };
                            this.child(
                                ActionButton::new("play-action-undo")
                                    .icon(ActionIconName::Undo)
                                    .label(undo_label)
                                    .shortcut("Z")
                                    .disabled(ui_busy || !self.snapshot.can_move || steps_len == 0)
                                    .palette(p)
                                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                        cx.emit(PlayStageEvent::Undo);
                                    })),
                            )
                        })
                        .when(!notation.is_empty(), |this| {
                            this.child(
                                div()
                                    .id("play-selected-steps")
                                    .test_support()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(p.surface_alt)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_table()
                                    .mono_font()
                                    .text_color(p.text)
                                    .child(notation),
                            )
                        }),
                )
                .when_some(move_chooser, |this, chooser| this.child(chooser))
                .when(show_double && !session.can_double, |this| {
                    this.child(div().text_meta().text_color(p.muted).child(double_reason))
                })
                .when(missing_paths, |this| {
                    this.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(p.danger_bg)
                            .text_color(p.danger_text)
                            .child(div().text_meta().child(I18n::t(
                                locale,
                                "play",
                                "checkerTurnsError",
                            )))
                            .child(
                                ActionButton::new("play-paths-retry")
                                    .icon(ActionIconName::Refresh)
                                    .label(I18n::t(locale, "play", "retry"))
                                    .palette(p)
                                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                                        cx.emit(PlayStageEvent::RetrySession);
                                    })),
                            ),
                    )
                })
                .when_some(help_text, |this, text| {
                    this.child(
                        div()
                            .text_meta()
                            .text_color(if equal_opening {
                                p.danger_text
                            } else {
                                p.muted
                            })
                            .child(text),
                    )
                })
                .into_any_element(),
        )
    }
}

impl PlayBoardStage {
    /// Renders one player's card: checker color, name, score, pip and
    /// borne-off counts, and for the bot its engine and strength.
    fn render_player_card(
        &self,
        session: &PlaySession,
        player: usize,
        p: NeonPalette,
        locale: Locale,
        sprite: Option<Arc<RenderImage>>,
    ) -> AnyElement {
        let is_human = player == usize::try_from(session.human_player).unwrap_or(0).min(1);
        let name = if player == 0 {
            self.snapshot.white_name.clone()
        } else {
            self.snapshot.black_name.clone()
        };
        let checker_palette =
            BuiltInThemeId::parse(self.snapshot.theme_config.resolved_checker_id())
                .unwrap_or(BuiltInThemeId::Forest)
                .palette();
        let checker_color = if player == 0 {
            checker_palette.white_checker
        } else {
            checker_palette.black_checker
        };
        let score = session.scores.get(player).copied().unwrap_or(0);
        let counts_line = self.side_counts.filter(|c| c.show_pips).map(|c| {
            format!(
                "{} {} · {} {}",
                format_int(locale, i64::from(c.pips[player])),
                I18n::t(locale, "app", "board.pips"),
                format_int(locale, i64::from(c.off[player])),
                I18n::t(locale, "app", "board.off"),
            )
        });
        let engine_line =
            (!session.is_human_vs_human() && !is_human).then(|| bot_engine_label(locale, session));
        let active_card = session.is_human_vs_human()
            && !self.snapshot.paused
            && matches!(
                session.phase,
                PlayPhase::Roll | PlayPhase::Move | PlayPhase::DoubleResponse
            )
            && usize::try_from(session.position.player).ok() == Some(player);
        let id = if is_human {
            "play-player-card-human"
        } else {
            "play-player-card-opponent"
        };
        let summary = [
            Some(name.clone()),
            Some(format_int(locale, i64::from(score))),
            counts_line.clone(),
            engine_line.clone(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");

        div()
            .id(id)
            .test_support()
            .aria_label(summary)
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap(px(6.0))
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(if active_card {
                p.accent
            } else {
                p.border_strong
            })
            .bg(p.surface)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(match sprite {
                        Some(sprite) => div()
                            .id(if is_human {
                                "play-player-checker-human"
                            } else {
                                "play-player-checker-opponent"
                            })
                            .w(px(PLAYER_CHECKER_SIZE))
                            .h(px(PLAYER_CHECKER_SIZE))
                            .flex_shrink_0()
                            .child(img(sprite).size_full())
                            .into_any_element(),
                        None => div()
                            .w(px(PLAYER_CHECKER_SIZE))
                            .h(px(PLAYER_CHECKER_SIZE))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(rgb(checker_color))
                            .border_1()
                            .border_color(p.border_strong)
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_subject()
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_subject()
                            .tabular_nums()
                            .text_color(p.text)
                            .child(format_int(locale, i64::from(score))),
                    ),
            )
            .when_some(counts_line, |this, line| {
                this.child(
                    div()
                        .text_meta()
                        .tabular_nums()
                        .text_color(p.muted)
                        .child(line),
                )
            })
            .when_some(engine_line, |this, line| {
                this.child(div().text_meta().text_color(p.muted).child(line))
            })
            .into_any_element()
    }

    /// Renders the Coach feedback panel in the turn toolbar's place.
    fn render_coach_feedback(
        &self,
        session: &PlaySession,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.snapshot.coach_feedback {
            return None;
        }
        let decision = play_feedback_state(Some(session)).pending?;
        let weak_continue = cx.entity().downgrade();
        let weak_details = cx.entity().downgrade();
        Some(render_coach_panel(
            session,
            decision,
            self.snapshot.busy,
            None,
            p,
            Rc::new(move |_window, cx| {
                let _ = weak_continue.update(cx, |_, cx| {
                    cx.emit(PlayStageEvent::ContinueDecision);
                });
            }),
            Rc::new(move |_window, cx| {
                let _ = weak_details.update(cx, |_, cx| {
                    cx.emit(PlayStageEvent::OpenCoachDetails);
                });
            }),
            cx,
        ))
    }

    /// Renders the fixed-width column beside the board: the opponent at the
    /// top, match format and turn status, the turn toolbar or Coach panel, and
    /// the human player at the bottom, matching their sides of the board.
    fn render_side_column(&self, p: NeonPalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.snapshot.session.as_ref()?;
        let locale = current_locale(cx);
        let human = usize::try_from(session.human_player).unwrap_or(0).min(1);
        let (sprites, [top_inset, bottom_inset]) = {
            let board = self.board_view.read(cx);
            (board.checker_sprites(), board.fit_insets())
        };
        let opponent_card =
            self.render_player_card(session, 1 - human, p, locale, sprites[1 - human].clone());
        let human_card = self.render_player_card(session, human, p, locale, sprites[human].clone());
        let actions = self
            .render_coach_feedback(session, p, cx)
            .or_else(|| self.render_turn_toolbar(p, cx));
        let match_info = div()
            .id("play-match-info")
            .test_support()
            .v_flex()
            .w_full()
            .flex_shrink_0()
            .gap(px(2.0))
            .px(px(12.0))
            .child(
                div()
                    .text_meta()
                    .tabular_nums()
                    .text_color(p.muted)
                    .child(match_format_label(locale, session)),
            )
            .when_some(self.status_view.clone(), |this, status| this.child(status));

        Some(
            div()
                .id("play-side-column")
                .test_support()
                .v_flex()
                .w(px(PLAY_SIDE_PANEL_WIDTH))
                .flex_shrink_0()
                .min_h(px(0.0))
                // Align the player cards with the drawn board's top and bottom
                // edges when the board's width limits its size.
                .pt(top_inset)
                .pb(bottom_inset)
                .gap(px(8.0))
                .child(opponent_card)
                .child(
                    div()
                        .id("play-side-actions")
                        .v_flex()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .child(
                            // Auto margins center the turn status between the
                            // player cards and collapse when it overflows, so
                            // the scroll still starts at its top.
                            div()
                                .id("play-side-turn-panel")
                                .test_support()
                                .v_flex()
                                .w_full()
                                .flex_shrink_0()
                                .my_auto()
                                .gap(px(8.0))
                                .child(match_info)
                                .when_some(actions, |this, actions| this.child(actions)),
                        ),
                )
                .child(human_card)
                .into_any_element(),
        )
    }
}

impl Render for PlayBoardStage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let side_column = self.render_side_column(p, cx);

        let is_idle = self.snapshot.session.is_none();

        div()
            .id("play-board-stage")
            .test_support()
            .flex()
            .flex_row()
            .items_stretch()
            .flex_1()
            .size_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .v_flex()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .when(is_idle, |this| this.opacity(0.55))
                    .child(self.board_view.clone()),
            )
            .when_some(side_column, |this, column| this.child(column))
    }
}
