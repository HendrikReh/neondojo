//! Local tools that never submit a move. Session changes invalidate pending playback.
use super::*;
use neondojo::play::PlayHistorySnapshot;
use neondojo_board::{DiceFrame, checker_frame};

pub(super) type Mark = (Uuid, i32, usize);

fn replay_frames(s: &PlaySession, snap: &PlayHistorySnapshot) -> Option<Vec<PlayFrame>> {
    let record = s.history.get(snap.index)?;
    if snap.kind != "checker" || snap.game_no != s.game_no || snap.before.player != record.player {
        return None;
    }
    let mut board = board_array(&snap.before.board);
    let dice: Vec<_> = record
        .dice
        .iter()
        .filter_map(|&d| u8::try_from(d).ok().filter(|v| (1..=6).contains(v)))
        .collect();
    if dice.len() != 2 {
        return None;
    }
    let player = u8::try_from(record.player).ok()?.min(1);
    let mut frames = vec![PlayFrame::Dice(DiceFrame {
        before: board,
        player,
        dice: dice.clone(),
        roll: false,
        opening: false,
        tied: false,
        sound: None,
    })];
    for (from, to) in interruption::native_steps(&record.notation, record.player) {
        let mut frame = checker_frame(&board, from, to, player, dice.clone());
        frame.sound = None;
        board = frame.after;
        frames.push(PlayFrame::Checker(frame));
    }
    (board == board_array(&snap.after.board)).then_some(frames)
}

impl PlayWorkspace {
    pub(super) fn can_explore(&self, s: &PlaySession, cx: &App) -> bool {
        self.visible
            && !s.paused
            && !self.setup_open
            && self.original_turn.is_none()
            && matches!(s.phase, PlayPhase::Move)
            && s.is_human_turn()
            && s.play_mode != PlayMode::Competition
            && !play_feedback_state(Some(s)).awaiting
            && !self.review.is_active(Some(s))
            && !self.is_ui_busy(cx)
            && self.active_interruption(cx).is_none()
            && !self.turn_entity.read(cx).forced_pass(true)
    }

    pub(super) fn explore(&mut self, cx: &mut Context<Self>) {
        let Some(s) = self
            .session_entity
            .read(cx)
            .snapshot()
            .filter(|s| self.can_explore(s, cx))
        else {
            return;
        };
        self.more_menu_open = false;
        self.original_turn = Some(self.turn_entity.update(cx, |turn, cx| {
            let original = std::mem::take(turn);
            turn.sync_session(Some(&s), false, cx);
            original
        }));
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn restore_turn(&mut self, cx: &mut Context<Self>) {
        if let Some(saved) = self.original_turn.take() {
            self.animation_entity.update(cx, |anim, cx| anim.cancel(cx));
            self.turn_entity.update(cx, |turn, cx| {
                *turn = saved;
                cx.notify()
            });
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }

    pub(super) fn current_mark(&self, s: &PlaySession) -> Option<Mark> {
        let idx = self.review.selected_index(Some(s)).or_else(|| {
            (!s.paused
                && s.is_human_turn()
                && matches!(
                    s.phase,
                    PlayPhase::Roll | PlayPhase::Move | PlayPhase::DoubleResponse
                ))
            .then_some(s.history.len())
        })?;
        Some((s.id, s.game_no, idx))
    }

    pub(super) fn toggle_mark(&mut self, cx: &mut Context<Self>) {
        if self.is_ui_busy(cx) || self.original_turn.is_some() {
            return;
        }
        let Some(mark) = self.session(cx).and_then(|s| self.current_mark(s)) else {
            return;
        };
        self.more_menu_open = false;
        if !self.marks.remove(&mark) {
            self.marks.insert(mark);
        }
        self.save_marks(cx);
    }

    pub(super) fn save_marks(&mut self, cx: &mut Context<Self>) {
        update_local_ui_state(cx, |prefs| prefs.play_marks = self.marks.clone());
        self.rows.invalidate();
        cx.notify();
    }

    pub(super) fn replay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if self.is_ui_busy(cx)
            || self.original_turn.is_some()
            || self.review.is_active(Some(&s))
            || play_feedback_state(Some(&s)).awaiting
        {
            return;
        }
        let Some(index) = (history::visible_history_start(&s)..s.history.len())
            .rev()
            .find(|&idx| s.history[idx].dice.len() == 2)
        else {
            return;
        };
        self.more_menu_open = false;
        self.select_history_index(index, window, cx);
        self.replay_index = Some(index);
        self.complete_replay(window, cx);
    }

    pub(super) fn complete_replay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.replay_index else {
            return;
        };
        let Some(s) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if self.review.is_loading(Some(&s)) {
            return;
        }
        self.replay_index = None;
        if !self.visible
            || self.setup_open
            || self.review.selected_index(Some(&s)) != Some(index)
            || self.is_ui_busy(cx)
        {
            return;
        }
        let Some(snap) = self.review.entry(Some(&s)) else {
            return;
        };
        let Some(frames) = replay_frames(&s, snap) else {
            return;
        };
        self.review.reset();
        self.animation_entity.update(cx, |anim, cx| {
            anim.play_transition(frames, 450, true, window, cx)
        });
        self.push_stage_snapshot(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_is_silent_and_validates_the_result_and_cached_revision() {
        let mut s = super::super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
        s.history[0].player = 0;
        s.history[0].notation = "8/5 6/5".into();
        s.history[0].dice = vec![3, 1];
        let mut snap = PlayHistorySnapshot {
            index: 0,
            game_no: s.game_no,
            move_no: 1,
            kind: "checker".into(),
            before: s.position.clone(),
            after: s.position.clone(),
        };
        assert!(replay_frames(&s, &snap).is_none());
        snap.after.board = neondojo_board::apply_absolute_steps(
            &board_array(&s.position.board),
            &[(8, 5), (6, 5)],
            0,
        )
        .to_vec();
        let frames = replay_frames(&s, &snap).unwrap();
        assert_eq!(frames.len(), 3);
        assert!(frames.iter().all(|f| match f {
            PlayFrame::Dice(d) => d.sound.is_none(),
            PlayFrame::Checker(c) => c.sound.is_none(),
        }));
        let mut review = PlayHistoryReviewState::default();
        review.set_snapshots(neondojo::play::PlayHistorySnapshots {
            session_id: s.id,
            version: s.version,
            items: vec![snap],
        });
        let mut next = s.clone();
        next.version += 1;
        next.history.push(s.history[0].clone());
        review.advance(Some(&s), &next, true);
        assert!(review.select(&next, 0));
        assert!(review.entry(Some(&next)).is_some());
        assert!(review.select(&next, 1));
        assert!(review.entry(Some(&next)).is_none());
        review.advance(Some(&next), &s, false);
        assert!(review.select(&s, 0));
        assert!(review.entry(Some(&s)).is_none());
    }
}
