//! Tab navigation, review shortcuts and board splitter controls.

use super::*;

impl StudyWorkspace {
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

    pub(super) fn step_tab(
        &mut self,
        step: RovingStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disabled = [false; 5];
        if let Some(next_idx) = next_roving_index(&disabled, self.active_tab.index(), step) {
            self.select_tab(StudyTab::ALL[next_idx], window, cx);
        }
    }

    /// Whether the card of an FSRS review or practice round is on screen. A
    /// review keeps running while another tab is shown; its shortcuts and
    /// splitter keys must not reach a card the user cannot see.
    pub(super) fn is_review_board_active(&self, cx: &App) -> bool {
        self.active_tab == StudyTab::Flashcards
            && (self.fsrs.read(cx).active || self.practice_round.read(cx).round.is_some())
    }

    pub(super) fn adjust_preview_width(&mut self, delta: i32, cx: &mut Context<Self>) {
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

    pub(super) fn set_preview_width(&mut self, width: u32, cx: &mut Context<Self>) {
        let next = clamp_preview_width_for_viewport(width, self.last_viewport_width);
        self.flashcards.as_mut(cx).preview_width = next;
        update_local_ui_state(cx, |s| s.card_preview_width = Some(next));
        cx.notify();
    }

    pub(super) fn adjust_study_board_width(&mut self, delta: i32, cx: &mut Context<Self>) {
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

    pub(super) fn set_study_board_width(&mut self, width: u32, cx: &mut Context<Self>) {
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

    pub(super) fn finish_splitter_drag(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn handle_key_down(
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
            if self.active_tab != StudyTab::Flashcards {
                return;
            }
            if self.fsrs.read(cx).active
                && self.fsrs.read(cx).active_attempt().is_some()
                && self
                    .fsrs
                    .read(cx)
                    .current_card()
                    .is_some_and(|c| c.kind == "checker")
                && !self.fsrs.read(cx).is_anki_card()
                && (window.focused(cx).is_none() || self.focus_handle.is_focused(window))
            {
                use super::fsrs_review::ArrowComparisonTarget::{BestPlay, YourMove};
                self.fsrs.update(cx, |state, cx| {
                    state.arrow_target = match state.arrow_target {
                        BestPlay => YourMove,
                        YourMove => BestPlay,
                    };
                    state.sync_visuals(cx);
                });
                cx.stop_propagation();
                cx.notify();
                return;
            }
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
