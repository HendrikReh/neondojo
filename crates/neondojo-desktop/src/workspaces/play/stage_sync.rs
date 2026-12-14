//! Project the current session, review and interaction state onto the board and header.

use super::*;

impl PlayWorkspace {
    pub(super) fn sync_preview_board(&self, cx: &mut Context<Self>) {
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

    pub(super) fn push_stage_snapshot(&self, cx: &mut Context<Self>) {
        let session = self.session_entity.read(cx).snapshot();
        let busy = self.session_entity.read(cx).is_busy();
        let animating = self.animation_entity.read(cx).is_animating();
        let pending_roll = self.animation_entity.read(cx).pending_roll();
        let ui_busy = busy || animating;
        let paused = session.as_deref().is_some_and(|s| s.paused);
        let review_active = self.review.is_active(session.as_deref());
        let fb = play_feedback_state(session.as_deref());
        let interruption = self.active_interruption(cx);

        let interactive = !paused
            && !self.hint_open
            && !self.resign_open
            && !fb.awaiting
            && !review_active
            && !self.pause_warning_open
            && !self.forfeit_open;
        let can_roll = self.visible
            && !self.setup_open
            && interactive
            && session
                .as_ref()
                .is_some_and(|s| matches!(s.phase, PlayPhase::Roll));
        let can_move = session.as_deref().is_some_and(|s| {
            self.visible
                && !self.setup_open
                && !busy
                && interactive
                && matches!(s.phase, PlayPhase::Move)
                && s.is_human_turn()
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
        let show_board_actions = session.as_deref().is_some_and(|s| {
            !paused
                && !review_active
                && interruption.is_none()
                && !fb.awaiting
                && (manual_opening
                    || before_roll
                    || (matches!(s.phase, PlayPhase::Move) && s.is_human_turn()))
        });
        let opening_phase = !review_active
            && session.as_deref().is_some_and(|s| {
                matches!(s.phase, PlayPhase::OpeningRoll | PlayPhase::OpeningResult)
            });

        let white_name = self.player_name(session.as_deref(), 0, cx);
        let black_name = self.player_name(session.as_deref(), 1, cx);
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

        let coach_feedback = self.coach_decision(session.as_deref(), cx).is_some();

        let header_white = white_name.clone();
        let header_black = black_name.clone();
        let hint_open = self.hint_open;
        self.match_header_status.update(cx, |status, cx| {
            status.sync_time(
                self.options.clock,
                self.visible
                    && !self.setup_open
                    && !self.pause_warning_open
                    && !self.forfeit_open
                    && !ui_busy
                    && self.original_turn.is_none()
                    && interactive,
                cx,
            );
            status.sync(header_white, header_black, review_active, hint_open, cx);
        });

        let snapshot = PlayStageSnapshot {
            options: self.options,
            exploring: self.original_turn.is_some(),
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
}
