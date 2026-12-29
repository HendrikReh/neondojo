//! Match-wide navigation and temporary review progress. The session has no FSRS state.
use super::*;
use crate::{
    i18n::current_locale,
    review::severity::SeverityStyle,
    theme::{NeonPalette, NeonTypographyExt},
    ui::{action_button::ActionButton, filter_radios, icons::ActionIconName, table},
};
use gpui_kit::component::tooltip::Tooltip;
use neondojo_i18n::{I18n, Locale, format_decimal, localize_decision};
use std::collections::HashSet;

pub(super) struct ErrorPoint {
    id: String,
    game: i32,
    number: i32,
    player: i32,
    severity: MoveSeverity,
    loss: f64,
    dice: Option<[i32; 2]>,
    played: String,
    best: String,
    target: AnalysisTarget,
    job: Option<Uuid>,
}

impl ErrorPoint {
    pub(super) fn from_review(row: ReviewDecision) -> Option<Self> {
        let d = row.decision;
        let target = match d.kind.as_str() {
            "checker" => AnalysisTarget::Checker(row.position_uuid?),
            "cube" => AnalysisTarget::ReviewDecision(d.decision_no),
            _ => return None,
        };
        Some(Self {
            id: row.id,
            game: row.game_no,
            number: d.decision_no,
            player: d.player,
            severity: state::parse_severity(&d.severity)?,
            loss: d.equity_loss,
            dice: d.dice,
            played: d.played,
            best: d.best,
            target,
            job: row.job_id,
        })
    }

    pub(super) fn checker(&self) -> Option<MatchErrorRef> {
        let AnalysisTarget::Checker(position_id) = self.target else {
            return None;
        };
        Some(MatchErrorRef {
            position_id,
            game_no: self.game,
            player: self.player,
            severity: self.severity,
        })
    }

    fn selected(&self, ws: &AnalysisWorkspace) -> bool {
        match self.target {
            AnalysisTarget::Checker(pid) => {
                matches!(ws.active_target, Some(ActiveBoardTarget::Checker {position_id}) if pid == position_id)
            }
            _ => ws
                .active_cube_decision()
                .is_some_and(|row| row.id == self.id),
        }
    }

    fn glyph(&self) -> &'static str {
        if matches!(self.target, AnalysisTarget::Checker(_)) {
            "●"
        } else {
            "◆"
        }
    }
}

/// What the displayed analysis says about the errors of the match. An empty list of
/// errors only means "none" once the decisions were evaluated.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum ErrorCoverage {
    #[default]
    Loading,
    Failed,
    NotAnalyzed,
    /// Some games or decisions have no evaluation, so there can be more errors.
    Partial,
    Complete,
}

#[derive(Default)]
pub(super) struct Session {
    pub points: Vec<Rc<ErrorPoint>>,
    pub coverage: ErrorCoverage,
    marks: HashMap<Uuid, neondojo::move_catalog::HistoryMarks>,
    marks_task: Option<Task<()>>,
    pub focus: bool,
    pub compact: bool,
    pub mixed: bool,
    pub timeline: bool,
    timeline_player: Option<i32>,
    timeline_scroll: UniformListScrollHandle,
    timeline_selection: Option<usize>,
    reviewed: HashSet<String>,
    skipped: HashSet<String>,
    saved: HashSet<String>,
    answer: Option<(String, String)>,
    pub testing: bool,
    pub choices: Vec<String>,
}

fn label(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "candidate", key)
}

impl AnalysisWorkspace {
    pub(super) fn load_history_marks(&mut self, cx: &mut Context<Self>) {
        self.session.marks.clear();
        let (Some(mid), Some(game), Some(facade)) = (
            self.match_id,
            self.current_game_no,
            cx.try_global::<DesktopAppContext>()
                .and_then(|ctx| ctx.facade()),
        ) else {
            return;
        };
        let epoch = self.game_epoch;
        let read = TokioBridge::read(
            cx,
            move || async move { facade.history_marks(mid, game).await },
        );
        self.session.marks_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(Ok(marks)) = read.await {
                let _ = this.update(cx, |ws, cx| {
                    if ws.game_epoch == epoch && ws.match_id == Some(mid) {
                        ws.session.marks = marks;
                        cx.notify();
                    }
                });
            }
        }));
    }

    fn queue(&self) -> Vec<Rc<ErrorPoint>> {
        self.filtered_errors(self.move_player_filter)
    }

    fn filtered_errors(&self, player: Option<i32>) -> Vec<Rc<ErrorPoint>> {
        let filter = self.effective_error_filter();
        self.session
            .points
            .iter()
            .filter(|point| {
                filter.matches_severity(Some(point.severity))
                    && player.is_none_or(|p| p == point.player)
            })
            .cloned()
            .collect()
    }

    fn current_error(&self) -> Option<&ErrorPoint> {
        self.session
            .points
            .iter()
            .find(|row| row.selected(self))
            .map(Rc::as_ref)
    }

    /// How much of the match the loaded errors cover, from the statistics of the same
    /// analysis. Without them the errors that were found are shown as incomplete.
    pub(super) fn error_coverage(
        &self,
        statistics: Option<&neondojo::analysis_statistics::catalog::MatchAnalysisStatistics>,
    ) -> ErrorCoverage {
        let Some(statistics) = statistics else {
            return if self.session.points.is_empty() {
                ErrorCoverage::Failed
            } else {
                ErrorCoverage::Partial
            };
        };
        if let Some(summary) = &statistics.summary
            && summary
                .players
                .iter()
                .any(|side| side.checker_decisions + side.cube_decisions > 0)
        {
            // An analysis of one game only counts that game.
            return if cube_stats::is_partial_coverage(summary)
                || (summary.completed_games as usize) < self.games.len()
            {
                ErrorCoverage::Partial
            } else {
                ErrorCoverage::Complete
            };
        }
        // An analysis of one position has no match statistics.
        let one_position = self
            .catalog_selected
            .as_ref()
            .is_some_and(|entry| entry.position_id.is_some() && entry.status == "completed");
        match self.match_summary.as_ref().map(|m| m.position_count) {
            Some(1) if one_position => ErrorCoverage::Complete,
            _ if one_position => ErrorCoverage::Partial,
            _ => ErrorCoverage::NotAnalyzed,
        }
    }

    /// Why the number of errors is unknown, or nothing when it can be shown.
    pub(super) fn errors_unknown(&self, locale: Locale) -> Option<&'static str> {
        if !self.session.points.is_empty() {
            return None;
        }
        match self.session.coverage {
            ErrorCoverage::Loading => Some(I18n::t(locale, "workspace", "loading")),
            ErrorCoverage::Failed => Some(label(locale, "errorsNotLoaded")),
            ErrorCoverage::NotAnalyzed => Some(I18n::t(locale, "review-statistics", "notAnalyzed")),
            ErrorCoverage::Partial | ErrorCoverage::Complete => None,
        }
    }

    pub(super) fn queue_caption(&self) -> (Option<usize>, String) {
        let queue = self.queue();
        let index = queue.iter().position(|row| row.selected(self));
        (
            Some(queue.len()),
            format!("{} / {}", index.map_or(0, |i| i + 1), queue.len()),
        )
    }

    fn go_to_error(&mut self, row: &ErrorPoint, window: &mut Window, cx: &mut Context<Self>) {
        self.session.testing = false;
        self.session.answer = None;
        self.active_tab = if matches!(row.target, AnalysisTarget::Checker(_)) {
            self.checker_subtab = CheckerSubTab::Candidates;
            AnalysisDetailTab::Overview
        } else {
            AnalysisDetailTab::Cube
        };
        if self.current_game_no != Some(row.game) {
            self.select_game(row.game, Some(row.target), window, cx);
        } else {
            match row.target {
                AnalysisTarget::Checker(id) => self.select_checker_position(id, window, cx),
                AnalysisTarget::ReviewDecision(no) => {
                    self.select_cube_by_decision_no(no, window, cx)
                }
                _ => {}
            }
        }
        cx.notify();
    }

    pub(super) fn step_mixed(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let queue = self.queue();
        if queue.is_empty() {
            return;
        }
        let current = queue.iter().position(|row| row.selected(self));
        let index = match (current, forward) {
            (Some(i), true) => (i + 1) % queue.len(),
            (Some(i), false) => (i + queue.len() - 1) % queue.len(),
            (None, true) => 0,
            (None, false) => queue.len() - 1,
        };
        self.go_to_error(&queue[index], window, cx);
    }

    pub(super) fn record_saved(&mut self, position: Uuid) {
        if let Some(point) = self
            .session
            .points
            .iter()
            .find(|row| row.target == AnalysisTarget::Checker(position))
        {
            self.session.saved.insert(point.id.clone());
        }
    }

    pub(super) fn mark_suggestions(&mut self, references: &[SuggestionReference]) {
        for row in &self.session.points {
            if references.iter().any(|r| {
                row.job == Some(r.job_id) && row.game == r.game_no && row.number == r.decision_no
            }) {
                self.session.saved.insert(row.id.clone());
            }
        }
    }

    fn review_current(&mut self, skip: bool) {
        if let Some(id) = self.current_error().map(|row| row.id.clone()) {
            if skip {
                self.session.reviewed.remove(&id);
                self.session.skipped.insert(id);
            } else {
                self.session.skipped.remove(&id);
                self.session.reviewed.insert(id);
            }
        }
    }

    /// What to show around the board, how to go through the errors, and the
    /// pinned positions. Sits in the header next to the game selector.
    pub(super) fn review_tools(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let t = |key| label(locale, key);
        let active = self
            .active_cube_decision()
            .is_some_and(|d| d.review_position.is_some())
            || self.selected_checker_decision().is_some();
        let divider = || div().w(px(1.)).h(px(16.)).bg(p.border);
        let unknown = self.errors_unknown(locale);
        let errors = unknown.map_or_else(|| self.queue().len().to_string(), |_| "–".into());
        div()
            .id("analysis-review-tools")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(divider())
            .child(
                ActionButton::new("analysis-focus")
                    .label(t("focusMode"))
                    .tooltip(t("focusHint"))
                    .toggle(self.session.focus)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.session.focus = !ws.session.focus;
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("analysis-compact")
                    .label(t("compactHistory"))
                    .tooltip(t("compactHint"))
                    .toggle(self.session.compact)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.session.compact = !ws.session.compact;
                        if ws.session.compact {
                            ws.load_history_marks(cx);
                        }
                        ws.session.focus = false;
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("analysis-timeline")
                    .label(t("timeline"))
                    .tooltip(t("timelineHelp"))
                    .toggle(self.session.timeline)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.session.timeline = !ws.session.timeline;
                        ws.session.timeline_selection = None;
                        cx.notify();
                    })),
            )
            .child(divider())
            .child(
                ActionButton::new("analysis-mixed")
                    .label(format!("{} · {errors}", t("queue")))
                    .tooltip(unknown.unwrap_or_else(|| {
                        t(if self.session.coverage == ErrorCoverage::Partial {
                            "partialHint"
                        } else {
                            "mixedHint"
                        })
                    }))
                    .toggle(self.session.mixed)
                    .disabled(unknown.is_some() && !self.session.mixed)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, window, cx| {
                        ws.session.mixed = !ws.session.mixed;
                        if ws.session.mixed && ws.current_error().is_none() {
                            ws.step_mixed(true, window, cx);
                        }
                        cx.notify();
                    })),
            )
            .when(active, |el| {
                el.child(
                    ActionButton::new("analysis-test")
                        .label(t("test"))
                        .ghost()
                        .palette(p)
                        .on_click(cx.listener(|ws, _, _, cx| ws.start_test(cx))),
                )
            })
            .children(self.pin_controls(p, cx).map(|pins| {
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(4.))
                    .child(divider())
                    .child(pins)
            }))
    }

    /// Progress and results of the review modes, while one is on.
    pub(super) fn review_panel(
        &mut self,
        viewport_height: f32,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let locale = current_locale(cx);
        let t = |key| label(locale, key);
        let answered = self
            .session
            .answer
            .as_ref()
            .is_some_and(|(id, _)| self.test_id().as_ref() == Some(id));
        let failed = self.session.coverage == ErrorCoverage::Failed;
        if !(self.session.timeline || self.session.mixed || failed || answered) {
            return None;
        }
        let queue = self.queue();
        let count = |set: &HashSet<String>| queue.iter().filter(|r| set.contains(&r.id)).count();
        let reviewed = count(&self.session.reviewed);
        let skipped = count(&self.session.skipped);
        let selected = self.current_error();
        let mut bar = div()
            .id("analysis-review-bar")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .px(px(12.))
            .py(px(4.))
            .text_meta()
            .when(self.session.timeline, |bar| {
                bar.child(filter_radios(
                    "timeline-player",
                    &[0, 1],
                    self.session.timeline_player,
                    t("timelineBoth"),
                    |side| {
                        let key = if side == 0 {
                            "common.white"
                        } else {
                            "common.black"
                        };
                        I18n::t(locale, "app", key).into()
                    },
                    cx.listener(|ws, &side, _, cx| {
                        ws.session.timeline_player = side;
                        ws.session.timeline_selection = None;
                        ws.session.timeline_scroll = UniformListScrollHandle::default();
                        cx.notify();
                    }),
                ))
            })
            .when(failed, |el| {
                el.child(
                    ActionButton::new("analysis-retry-queue")
                        .label(t("retryRead"))
                        .palette(p)
                        .on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(mid) = ws.match_id {
                                ws.load_match_errors(mid, cx);
                            }
                        })),
                )
            });
        let timeline = self
            .session
            .timeline
            .then(|| self.filtered_errors(self.session.timeline_player));
        if let Some(points) = &timeline
            && !points.is_empty()
        {
            for (side, name) in self.player_names(cx).into_iter().enumerate() {
                if self
                    .session
                    .timeline_player
                    .is_some_and(|player| player != side as i32)
                {
                    continue;
                }
                let errors = points
                    .iter()
                    .filter(|row| row.player == side as i32)
                    .count();
                bar = bar.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(6.))
                        .text_label()
                        .child(
                            div()
                                .max_w(px(144.))
                                .truncate()
                                .text_color(p.muted)
                                .child(name),
                        )
                        .child(
                            div()
                                .tabular_nums()
                                .text_color(p.text)
                                .child(errors.to_string()),
                        ),
                );
            }
        }
        if self.session.mixed
            && let Some(reason) = self.errors_unknown(locale)
        {
            bar = bar.child(div().text_color(p.muted).child(reason));
        } else if self.session.mixed {
            bar = bar
                .child(div().text_color(p.muted).child(format!(
                    "{} {} · {} {} · {} {} · {} {}",
                    t("reviewed"),
                    reviewed,
                    t("skipped"),
                    skipped,
                    t("saved"),
                    count(&self.session.saved),
                    t("remaining"),
                    queue.len() - skipped - reviewed
                )))
                .when(selected.is_some(), |el| {
                    el.child(
                        ActionButton::new("analysis-checked")
                            .label(t("checked"))
                            .icon(ActionIconName::Confirm)
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.review_current(false);
                                cx.notify();
                            })),
                    )
                    .child(
                        ActionButton::new("analysis-skip")
                            .label(t("skip"))
                            .palette(p)
                            .on_click(cx.listener(|ws, _, w, cx| {
                                ws.review_current(true);
                                ws.step_mixed(true, w, cx);
                            })),
                    )
                })
                .child(
                    ActionButton::new("analysis-queue-next")
                        .label(t("nextError"))
                        .palette(p)
                        .on_click(cx.listener(|ws, _, w, cx| ws.step_mixed(true, w, cx))),
                );
        }
        if let Some((id, answer)) = &self.session.answer
            && self.test_id().as_ref() == Some(id)
        {
            bar = bar
                .child(
                    div()
                        .text_color(p.text)
                        .child(format!("{} · {}", t("yourChoice"), answer)),
                )
                .child(
                    ActionButton::new("analysis-review-card")
                        .label(t("makeCard"))
                        .palette(p)
                        .on_click(cx.listener(|ws, _, w, cx| {
                            ws.select_detail_tab(AnalysisDetailTab::Cards, w, cx)
                        })),
                );
        }
        Some(
            div()
                .v_flex()
                .flex_shrink_0()
                .min_w_0()
                .bg(p.surface)
                .border_b_1()
                .border_color(p.border)
                .child(bar)
                .when_some(timeline, |el, points| {
                    el.child(self.loss_timeline(points, viewport_height, p, cx))
                }),
        )
    }

    fn loss_timeline(
        &mut self,
        queue: Vec<Rc<ErrorPoint>>,
        viewport_height: f32,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        use table::ColumnWidth::{Fill, Fixed};

        let locale = current_locale(cx);
        let t = move |key| label(locale, key);
        if queue.is_empty() {
            let status = self
                .errors_unknown(locale)
                .unwrap_or_else(|| t("emptyQueue"));
            return div()
                .id("error-timeline")
                .test_support()
                .aria_label(status)
                .p(px(10.))
                .text_body()
                .text_color(p.muted)
                .child(status)
                .into_any_element();
        }

        let players = self.player_names(cx);
        let crawford = self.games.iter().find(|g| g.crawford).map(|g| g.game_no);
        let selected = queue.iter().position(|row| row.selected(self));
        if self.session.timeline_selection != selected
            && let Some(index) = selected
        {
            self.session
                .timeline_scroll
                .scroll_to_item(index, gpui_kit::ScrollStrategy::Nearest);
        }
        self.session.timeline_selection = selected;

        let columns = [
            (Fixed(148.), t("timelineDecision")),
            (Fill(120.), I18n::t(locale, "profile", "player")),
            (Fixed(116.), t("timelineRoll")),
            (Fill(160.), t("played")),
            (Fill(160.), t("best")),
            (Fixed(122.), I18n::t(locale, "profile", "severity")),
            (Fixed(220.), t("loss")),
        ];
        let header = table::header("timeline-headings", p).text_label().children(
            columns
                .iter()
                .enumerate()
                .map(|(i, (width, title))| width.apply(table::head(i + 1)).child(*title)),
        );

        const ROW_HEIGHT: f32 = 36.;
        let visible = if viewport_height < 900. { 3 } else { 5 };
        let count = queue.len();
        let workspace = cx.entity();
        let list = gpui_kit::uniform_list("timeline-decisions", count, move |range, _, _| {
            let cell = table::cells(&columns);
            range
                .map(|index| {
                    let row = &queue[index];
                    let player = players[row.player as usize].clone();
                    let game = format!(
                        "{} {}{} · #{}",
                        t("recordedGame"),
                        row.game,
                        if Some(row.game) == crawford { " C" } else { "" },
                        row.number
                    );
                    let kind = match row.target {
                        AnalysisTarget::Checker(_) => row.dice.map_or_else(
                            || I18n::t(locale, "profile", "checker").to_owned(),
                            |[a, b]| format!("{a}–{b}"),
                        ),
                        _ => I18n::t(locale, "app", "common.cube").to_owned(),
                    };
                    let played = localize_decision(locale, &row.played);
                    let best = if row.best.is_empty() {
                        "—".into()
                    } else {
                        localize_decision(locale, &row.best)
                    };
                    let loss = format!("{} EMG", format_decimal(locale, row.loss, 3, 6));
                    let style = SeverityStyle::resolve(row.severity, &p);
                    let grade = style.label(locale);
                    let description = format!(
                        "{game} · {player} · {kind} · {} {played} · {} {best} · {grade} · {loss}",
                        t("played"),
                        t("best")
                    );
                    let active = Some(index) == selected;
                    let target = row.clone();
                    let workspace = workspace.clone();
                    table::activatable(
                        table::row(SharedString::from(format!("loss-{}", row.id)), index + 2, p),
                        p,
                    )
                    .h(px(ROW_HEIGHT))
                    .text_body()
                    .tabular_nums()
                    .text_color(p.text)
                    .bg(if active { p.selected } else { p.surface })
                    .when(!active, |row| row.hover(move |el| el.bg(p.surface_alt)))
                    .aria_selected(active)
                    .aria_label(description.clone())
                    .tooltip(move |window, cx| Tooltip::new(description.clone()).build(window, cx))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| {
                        workspace.update(cx, |ws, cx| {
                            // Keep Analysis shortcuts active when this row scrolls out of view.
                            ws.focus_handle.focus(window, cx);
                            ws.go_to_error(&target, window, cx);
                        })
                    })
                    .child(
                        cell(1)
                            .text_color(if active { p.accent } else { p.text })
                            .child(game),
                    )
                    .child(cell(2).truncate().child(player))
                    .child(cell(3).child(format!("{}  {kind}", row.glyph())))
                    .child(cell(4).truncate().child(played))
                    .child(cell(5).truncate().child(best))
                    .child(cell(6).text_color(style.fg).child(grade))
                    .child(
                        cell(7)
                            .h_flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .w(px(100.))
                                    .h(px(8.))
                                    .rounded(px(4.))
                                    .bg(p.border)
                                    .child(div().h_full().rounded(px(4.)).bg(style.fg).w(
                                        gpui_kit::relative((row.loss / 0.200).clamp(0., 1.) as f32),
                                    )),
                            )
                            .child(div().flex_1().text_right().child(loss)),
                    )
                    .into_any_element()
                })
                .collect()
        })
        .w_full()
        .h(px(ROW_HEIGHT * count.min(visible) as f32))
        .track_scroll(&self.session.timeline_scroll);

        let table = table::sized("loss-table", p, columns.map(|(width, _)| width), 6.)
            .accessibility_label(t("timeline"))
            .row_count(count + 1)
            .column_count(columns.len())
            .child(header)
            .child(list);
        table::scroll("error-timeline", table).into_any_element()
    }

    pub(super) fn compact_history(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows = self.interleaved_rows();
        div()
            .id("analysis-compact-history")
            .v_flex()
            .h_full()
            .w(px(182.))
            .flex_shrink_0()
            .overflow_y_scroll()
            .child(
                div()
                    .text_micro()
                    .text_color(p.muted)
                    .child(label(current_locale(cx), "marks")),
            )
            .children(rows.iter().enumerate().map(|(index, row)| {
                let mut title = match row {
                    state::InterleavedMoveRow::Checker {
                        position,
                        assessment,
                    } => {
                        let mark = assessment
                            .as_ref()
                            .map(|a| SeverityStyle::resolve(a.severity, &p).symbol)
                            .unwrap_or_default();
                        format!("{}  {} {}", position.ply, position.notation, mark)
                    }
                    state::InterleavedMoveRow::CubeAction {
                        notation, severity, ..
                    } => {
                        let mark = severity
                            .map(|s| SeverityStyle::resolve(s, &p).symbol)
                            .unwrap_or_default();
                        format!(
                            "◆ {} {}",
                            localize_decision(current_locale(cx), notation),
                            mark
                        )
                    }
                };
                let occurrence = match row {
                    state::InterleavedMoveRow::Checker { position, .. } => Some(position.id),
                    state::InterleavedMoveRow::CubeAction { move_id, .. } => *move_id,
                };
                if let Some(mark) = occurrence.and_then(|id| self.session.marks.get(&id)) {
                    for (show, symbol) in [
                        (mark.note, " ✎"),
                        (mark.bookmark, " ★"),
                        (mark.card, " ▣"),
                        (mark.rollout, " ↻"),
                    ] {
                        if show {
                            title.push_str(symbol);
                        }
                    }
                }
                let target = row.board_target();
                ActionButton::new(SharedString::from(format!("compact-{index}")))
                    .label(title)
                    .active(row.is_selected(self.active_target.as_ref()))
                    .palette(p)
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        if let Some(target) = target.clone() {
                            ws.select_history_target(target, w, cx);
                        }
                    }))
                    .into_any_element()
            }))
    }
}

pub(super) fn legal_plays(pos: &Position) -> Vec<(String, [i32; 26])> {
    let (Ok(board), Ok(dice)) = (
        pos.board.as_slice().try_into(),
        pos.dice.as_slice().try_into(),
    ) else {
        return vec![];
    };
    let Ok(paths) = neondojo_rules::backgammon::checker_paths(board, pos.player, dice) else {
        return vec![];
    };
    if paths.is_empty() {
        return vec![("pass".into(), *board)];
    }
    let mut seen = HashSet::new();
    let mut plays = Vec::new();
    for path in paths {
        if seen.insert(path.board) {
            let route = path
                .steps
                .iter()
                .map(|&(from, to, _)| {
                    let from = if from == 25 {
                        "bar".to_string()
                    } else {
                        from.to_string()
                    };
                    let to = if to == 0 {
                        "off".to_string()
                    } else {
                        to.to_string()
                    };
                    format!("{from}/{to}")
                })
                .collect::<Vec<_>>()
                .join(" ");
            plays.push((route, path.board));
        }
    }
    plays.sort_by(|a, b| a.0.cmp(&b.0));
    plays
}

impl AnalysisWorkspace {
    fn test_id(&self) -> Option<String> {
        self.active_cube_decision()
            .map(|d| d.id.clone())
            .or_else(|| self.selected_checker_decision().map(|id| id.to_string()))
    }

    fn start_test(&mut self, cx: &mut Context<Self>) {
        self.session.choices = if let Some(row) = self.active_cube_decision() {
            if matches!(row.decision.played.as_str(), "take" | "pass" | "drop") {
                vec!["take".into(), "drop".into()]
            } else {
                vec!["double".into(), "no double".into()]
            }
        } else if let Some(pos) = self.active_position() {
            legal_plays(pos).into_iter().map(|(play, _)| play).collect()
        } else {
            return;
        };
        self.session.testing = true;
        self.session.answer = None;
        self.preview.reset();
        self.sync_board(cx);
        cx.notify();
    }

    fn reveal_choice(&mut self, choice: Option<&str>, cx: &mut Context<Self>) {
        self.session.testing = false;
        self.review_current(false);
        let locale = current_locale(cx);
        if self.active_cube_decision().is_some() {
            self.active_tab = AnalysisDetailTab::Cube;
        } else {
            self.active_tab = AnalysisDetailTab::Overview;
            self.checker_subtab = CheckerSubTab::Candidates;
        }
        if let (Some(id), Some(route)) = (self.test_id(), choice) {
            let feedback = if let Some(row) = self.active_cube_decision() {
                format!(
                    "{} · {} {} · {} {}",
                    localize_decision(locale, route),
                    label(locale, "played"),
                    localize_decision(locale, &row.decision.played),
                    label(locale, "best"),
                    localize_decision(locale, &row.decision.best)
                )
            } else {
                let grade = self.active_position().and_then(|pos| {
                    let result = self.active_position_result()?;
                    let key = candidate_data::board_key(pos, route);
                    let candidates = extract_candidates(result, pos.player, None);
                    let cand = candidates
                        .iter()
                        .find(|c| candidate_data::board_key(pos, c.preview()) == key)?;
                    let best = candidates.iter().find(|c| c.rank() == 1);
                    Some(format!(
                        "#{} · {} {}",
                        cand.rank(),
                        label(locale, "loss"),
                        cand.difference_text(locale, cand.loss(best), 3, false)
                    ))
                });
                self.preview_candidate(CandidatePreview::move_only(route.to_owned()), cx);
                format!(
                    "{} · {}",
                    route,
                    grade.unwrap_or_else(|| label(locale, "noGrade").to_owned())
                )
            };
            self.session.answer = Some((id, feedback));
        }
        cx.notify();
    }

    pub(super) fn test_view(&self, p: NeonPalette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let locale = current_locale(cx);
        let cube = self.active_cube_decision().is_some();
        let options = self.session.choices.clone();
        let entity = cx.entity();
        div()
            .id("analysis-blind")
            .test_support()
            .size_full()
            .h_flex()
            .p(px(12.))
            .gap(px(12.))
            .bg(p.bg)
            .child(div().flex_1().h_full().child(self.board_view.clone()))
            .child(
                div()
                    .w(px(340.))
                    .h_full()
                    .v_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(p.text)
                            .child(label(locale, if cube { "cubeChoice" } else { "choose" })),
                    )
                    .child(
                        gpui_kit::uniform_list(
                            "blind-choices",
                            options.len(),
                            move |range, _, _| {
                                range
                                    .map(|index| {
                                        let route = options[index].clone();
                                        let entity = entity.clone();
                                        div()
                                            .h(px(32.))
                                            .child(
                                                ActionButton::new(SharedString::from(format!(
                                                    "attempt-{index}"
                                                )))
                                                .label(localize_decision(locale, &route))
                                                .palette(p)
                                                .on_click(move |_, _, cx| {
                                                    entity.update(cx, |ws, cx| {
                                                        ws.reveal_choice(Some(&route), cx)
                                                    })
                                                }),
                                            )
                                            .into_any_element()
                                    })
                                    .collect()
                            },
                        )
                        .flex_1(),
                    )
                    .child(
                        ActionButton::new("analysis-reveal")
                            .label(label(locale, "reveal"))
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| ws.reveal_choice(None, cx))),
                    )
                    .child(
                        ActionButton::new("analysis-test-exit")
                            .label(label(locale, "endTest"))
                            .palette(p)
                            .on_click(cx.listener(|ws, _, _, cx| {
                                ws.session.testing = false;
                                ws.preview.mode = ws.preferred_mode;
                                ws.sync_board(cx);
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}
