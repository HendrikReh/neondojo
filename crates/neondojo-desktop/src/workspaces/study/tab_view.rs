//! A Study tab renders only when its inputs change. GPUI callbacks update the workspace
//! and write to the relevant tab model. The workspace retains the active tab view.
use super::*;
use callbacks::*;
use std::cell::Cell;

mod callbacks;

#[derive(PartialEq, Eq)]
pub(super) enum TabInputs {
    Overview {
        player: String,
        independent_only: bool,
    },
    Flashcards {
        player: String,
        recommended: Option<Uuid>,
        round: Option<Uuid>,
        viewport_width_px: u32,
        study_board_width: u32,
        dragging_preview_splitter: bool,
        dragging_board_splitter: bool,
    },
    Reports {
        find_query: Option<String>,
        find_current: usize,
    },
    Mistakes {
        player: String,
        independent_only: bool,
        viewport_width_px: u32,
    },
    History,
}

impl TabInputs {
    pub fn from_workspace(ws: &StudyWorkspace, cx: &App) -> Self {
        match ws.active_tab {
            StudyTab::Overview => Self::Overview {
                player: ws.selected_player.clone(),
                independent_only: ws.independent_only,
            },
            StudyTab::Flashcards => Self::Flashcards {
                player: ws.selected_player.clone(),
                recommended: ws
                    .overview
                    .read(cx)
                    .summary
                    .as_ref()
                    .and_then(|s| s.next_deck.as_ref())
                    .map(|deck| deck.id),
                round: ws.resumable_round_id,
                viewport_width_px: ws.last_viewport_width.round().max(0.0) as u32,
                study_board_width: ws.study_board_width,
                dragging_preview_splitter: ws.dragging_preview_splitter,
                dragging_board_splitter: ws.dragging_board_splitter,
            },
            StudyTab::Reports => Self::Reports {
                find_query: ws
                    .report_find_query
                    .as_ref()
                    .filter(|_| ws.report_find_open)
                    .map(|r| r.as_str().to_owned()),
                find_current: ws.report_find_current,
            },
            StudyTab::Mistakes => Self::Mistakes {
                player: ws.selected_player.clone(),
                independent_only: ws.independent_only,
                viewport_width_px: ws.last_viewport_width.round().max(0.0) as u32,
            },
            StudyTab::History => Self::History,
        }
    }
}

pub(super) struct StudyTabView {
    owner: gpui_kit::WeakEntity<StudyWorkspace>,
    pub inputs: TabInputs,
    pub(super) report_find_query: Option<regex::Regex>,
    report_find_count: Rc<Cell<usize>>,
    overview: Entity<StudyOverviewState>,
    flashcards: Entity<FlashcardsState>,
    fsrs: Entity<FsrsReviewState>,
    practice_round: Entity<PracticeRoundState>,
    reports: Entity<StudyReportsState>,
    mistakes: Entity<RecurringMistakesState>,
    history: Entity<PracticeHistoryState>,
    overview_player_picker: Entity<PlayerPicker>,
    mistakes_player_picker: Entity<PlayerPicker>,
    #[cfg(test)]
    pub renders: usize,
}
impl StudyTabView {
    pub(super) fn new(
        ws: &StudyWorkspace,
        owner: gpui_kit::WeakEntity<StudyWorkspace>,
        inputs: TabInputs,
    ) -> Self {
        Self {
            owner,
            inputs,
            report_find_query: ws.report_find_query.clone(),
            report_find_count: ws.report_find_count.clone(),
            overview: ws.overview.clone(),
            flashcards: ws.flashcards.clone(),
            fsrs: ws.fsrs.clone(),
            practice_round: ws.practice_round.clone(),
            reports: ws.reports.clone(),
            mistakes: ws.mistakes.clone(),
            history: ws.history.clone(),
            overview_player_picker: ws.overview_player_picker.clone(),
            mistakes_player_picker: ws.mistakes_player_picker.clone(),
            #[cfg(test)]
            renders: 0,
        }
    }
}

impl Render for StudyTabView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let Some(ws) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        match &self.inputs {
            TabInputs::Overview {
                player,
                independent_only,
            } => self.render_overview(&ws, player, *independent_only, window, cx),
            TabInputs::Flashcards { .. } => self.render_flashcards(&ws, cx),
            TabInputs::Reports {
                find_current,
                find_query,
            } => self.render_reports(&ws, *find_current, find_query.is_some(), cx),
            TabInputs::Mistakes {
                player,
                independent_only,
                viewport_width_px,
            } => self.render_mistakes(
                &ws,
                player,
                *independent_only,
                *viewport_width_px as f32,
                window,
                cx,
            ),
            TabInputs::History => render_practice_history(
                self.history.read(cx),
                NeonTheme::current_palette(cx),
                history_callbacks(&ws),
                cx,
            )
            .into_any_element(),
        }
    }
}

impl StudyTabView {
    fn render_overview(
        &self,
        ws: &Entity<StudyWorkspace>,
        player: &str,
        independent_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let palette = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let player = self
            .overview_player_picker
            .read(cx)
            .available_player(player);
        let picker = self.overview_player_picker.update(cx, |picker, cx| {
            picker.render("study-overview-player", player, locale, palette, window, cx)
        });
        render_study_overview(
            self.overview.read(cx),
            picker,
            player,
            independent_only,
            palette,
            overview_callbacks(ws),
            cx,
        )
        .into_any_element()
    }

    /// An open review or practice round replaces the card browser.
    fn render_flashcards(
        &self,
        ws: &Entity<StudyWorkspace>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let TabInputs::Flashcards {
            player,
            recommended,
            round,
            viewport_width_px,
            study_board_width,
            dragging_preview_splitter,
            dragging_board_splitter,
        } = &self.inputs
        else {
            return div().into_any_element();
        };
        let palette = NeonTheme::current_palette(cx);
        let viewport_width = *viewport_width_px as f32;
        let board = |cx: &App| {
            board_resize(
                ws,
                *study_board_width,
                viewport_width,
                *dragging_board_splitter,
                cx,
            )
        };
        if self.fsrs.read(cx).active {
            return render_fsrs_review(
                self.fsrs.read(cx),
                board(cx),
                palette,
                fsrs_review_callbacks(ws),
                cx,
            )
            .into_any_element();
        }
        if self.practice_round.read(cx).round.is_some() {
            return render_practice_round(
                self.practice_round.read(cx),
                board(cx),
                palette,
                practice_round_callbacks(ws),
                cx,
            )
            .into_any_element();
        }
        let transfer_section = self.flashcards.read(cx).show_tools_drawer.then(|| {
            render_transfer_practice_section(
                self.practice_round.read(cx),
                player,
                palette,
                transfer_practice_callbacks(ws),
                cx,
            )
            .into_any_element()
        });
        render_flashcards_browser(
            self.flashcards.read(cx),
            FlashcardsBrowserProps {
                recommended_deck: *recommended,
                resumable_round_id: *round,
                transfer_section,
                viewport_width,
                dragging_preview_splitter: *dragging_preview_splitter,
            },
            palette,
            flashcards_callbacks(ws),
            cx,
        )
        .into_any_element()
    }

    fn render_reports(
        &self,
        ws: &Entity<StudyWorkspace>,
        find_current: usize,
        finding: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let palette = NeonTheme::current_palette(cx);
        let mut text = reports::ReportText {
            query: self.report_find_query.as_ref().filter(|_| finding),
            current: find_current,
            count: 0,
            palette,
        };
        let report = render_study_reports(
            self.reports.read(cx),
            palette,
            reports_callbacks(ws),
            &mut text,
            cx,
        )
        .into_any_element();
        if self.report_find_count.replace(text.count) != text.count {
            let _ = self.owner.update(cx, |_, cx| cx.notify());
        }
        if find_current >= text.count && find_current != 0 {
            let _ = self.owner.update(cx, |ws, cx| {
                ws.report_find_current = 0;
                cx.notify();
            });
        }
        report
    }

    fn render_mistakes(
        &self,
        ws: &Entity<StudyWorkspace>,
        player: &str,
        independent_only: bool,
        viewport_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let palette = NeonTheme::current_palette(cx);
        let locale = current_locale(cx);
        let player = self
            .mistakes_player_picker
            .read(cx)
            .available_player(player);
        let picker = self.mistakes_player_picker.update(cx, |picker, cx| {
            picker.render("mistakes-player", player, locale, palette, window, cx)
        });
        let databases = self.mistakes.read(cx).databases.clone();
        let database = database_scope_picker(
            "mistakes-database",
            &databases,
            self.mistakes.read(cx).database_id,
            |view, database, cx| {
                let _ = view
                    .owner
                    .update(cx, |ws, cx| ws.set_mistake_database(database, cx));
            },
            window,
            cx,
        );
        render_recurring_mistakes(
            self.mistakes.read(cx),
            div()
                .h_flex()
                .flex_wrap()
                .gap(px(12.))
                .child(picker)
                .child(database),
            player,
            independent_only,
            viewport_width,
            palette,
            mistakes_callbacks(ws),
            cx,
        )
        .into_any_element()
    }
}
