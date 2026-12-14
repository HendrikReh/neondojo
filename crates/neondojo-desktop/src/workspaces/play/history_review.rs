//! Select and load history for the current session revision and restore live play.

use super::*;

impl PlayWorkspace {
    pub(super) fn set_history_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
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

    pub(super) fn step_history(
        &mut self,
        s: &PlaySession,
        idx: usize,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(next) = self
            .rows
            .next_index(idx, forward)
            .filter(|i| *i < s.history.len())
        {
            self.select_history_index(next, window, cx);
        }
    }
    pub(super) fn select_history_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replay_index = None;
        if self.is_ui_busy(cx) || self.original_turn.is_some() {
            return;
        }
        let Some(session) = self.session_entity.read(cx).snapshot() else {
            return;
        };
        if !self.review.select(&session, index) {
            return;
        }
        self.pending_history_scroll_to_bottom = false;
        if self.review.entry(Some(&session)).is_none() && !self.review.is_loading(Some(&session)) {
            self.fetch_history_snapshots(&session, window, cx);
        }
        self.push_stage_snapshot(cx);
        cx.notify();
    }

    pub(super) fn fetch_history_snapshots(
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
            let _ = this.update_in(cx, |ws, window, cx| {
                if !ws
                    .session(cx)
                    .is_some_and(|s| s.id == session_id && s.version == version)
                {
                    return;
                }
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
                ws.complete_replay(window, cx);
                ws.push_stage_snapshot(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn exit_history_review(&mut self, cx: &mut Context<Self>) {
        self.replay_index = None;
        if self.review.reset() {
            self.pending_history_scroll_to_bottom = true;
            // Uncommitted local checker steps in `turn_entity` stay completely untouched!
            self.push_stage_snapshot(cx);
            cx.notify();
        }
    }
}
