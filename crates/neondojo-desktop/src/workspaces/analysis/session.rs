//! Match-wide navigation and temporary review progress. The session has no FSRS state.
use super::*;
use crate::{
    i18n::current_locale,
    review::severity::SeverityStyle,
    theme::{NeonPalette, NeonTypographyExt},
    ui::{action_button::ActionButton, filter_radios},
};
use neondojo_i18n::{I18n, Locale, format_decimal, localize_decision};
use std::collections::HashSet;

#[derive(Clone)]
pub(super) struct ErrorPoint {
    id: String,
    game: i32,
    number: i32,
    player: i32,
    severity: MoveSeverity,
    loss: f64,
    target: AnalysisTarget,
    job: Option<Uuid>,
}

impl ErrorPoint {
    pub(super) fn from_review(row: &ReviewDecision) -> Option<Self> {
        let d = &row.decision;
        let target = match d.kind.as_str() {
            "checker" => AnalysisTarget::Checker(row.position_uuid?),
            "cube" => AnalysisTarget::ReviewDecision(d.decision_no),
            _ => return None,
        };
        Some(Self {
            id: row.id.clone(),
            game: row.game_no,
            number: d.decision_no,
            player: d.player,
            severity: state::parse_severity(&d.severity)?,
            loss: d.equity_loss,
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

#[derive(Default)]
pub(super) struct Session {
    pub points: Vec<ErrorPoint>,
    marks: HashMap<Uuid, neondojo::move_catalog::HistoryMarks>,
    marks_task: Option<Task<()>>,
    pub focus: bool,
    pub compact: bool,
    pub mixed: bool,
    pub timeline: bool,
    timeline_player: Option<i32>,
    pub failed: bool,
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

    fn queue(&self) -> Vec<&ErrorPoint> {
        self.filtered_errors(self.move_player_filter)
    }

    fn filtered_errors(&self, player: Option<i32>) -> Vec<&ErrorPoint> {
        let filter = self.effective_error_filter();
        self.session
            .points
            .iter()
            .filter(|point| {
                filter.matches_severity(Some(point.severity))
                    && player.is_none_or(|p| p == point.player)
            })
            .collect()
    }

    fn current_error(&self) -> Option<&ErrorPoint> {
        self.session.points.iter().find(|row| row.selected(self))
    }

    pub(super) fn queue_caption(&self) -> (Option<usize>, Option<usize>, Option<String>) {
        let queue = self.queue();
        let index = queue.iter().position(|row| row.selected(self));
        (
            index,
            Some(queue.len()),
            Some(format!("{} / {}", index.map_or(0, |i| i + 1), queue.len())),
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
        let row = (*queue[index]).clone();
        self.go_to_error(&row, window, cx);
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

    pub(super) fn session_bar(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let t = |key| label(locale, key);
        let queue = self.queue();
        let count = |set: &HashSet<String>| queue.iter().filter(|r| set.contains(&r.id)).count();
        let reviewed = count(&self.session.reviewed);
        let skipped = count(&self.session.skipped);
        let selected = self.current_error();
        let active = self
            .active_cube_decision()
            .is_some_and(|d| d.review_position.is_some())
            || self.selected_checker_decision().is_some();
        let mut bar = div()
            .id("analysis-review-bar")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.))
            .px(px(6.))
            .text_meta()
            .child(
                ActionButton::new("analysis-focus")
                    .label(t("focusMode"))
                    .active(self.session.focus)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.session.focus = !ws.session.focus;
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("analysis-compact")
                    .label(t("compactHistory"))
                    .active(self.session.compact)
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
                    .active(self.session.timeline)
                    .palette(p)
                    .on_click(cx.listener(|ws, _, _, cx| {
                        ws.session.timeline = !ws.session.timeline;
                        cx.notify();
                    })),
            )
            .child(
                ActionButton::new("analysis-mixed")
                    .label(format!("{} · {}", t("queue"), queue.len()))
                    .tooltip(t("mixedHint"))
                    .active(self.session.mixed)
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
                        .palette(p)
                        .on_click(cx.listener(|ws, _, _, cx| ws.start_test(cx))),
                )
            })
            .child(self.pin_controls(p, cx))
            .when(self.session.failed, |el| {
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
        if self.session.mixed {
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
        div()
            .v_flex()
            .bg(p.surface)
            .child(bar)
            .when(self.session.timeline, |el| {
                el.child(self.loss_timeline(p, cx))
            })
    }

    fn loss_timeline(&self, p: NeonPalette, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        const LANE_HEIGHT: f32 = 32.;
        let locale = current_locale(cx);
        let t = |key| label(locale, key);
        let players = self.player_names(cx);
        let player = self.session.timeline_player;
        let points = self.filtered_errors(player);
        let sides = (0..2).filter(|&side| player.is_none_or(|p| p == side));
        let both = player.is_none();
        let selector = filter_radios(
            "timeline-player",
            &[0, 1],
            player,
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
                cx.notify();
            }),
        );
        div()
            .h_flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .child(selector)
            .child(
                div()
                    .v_flex()
                    .text_micro()
                    .text_color(p.muted)
                    .children(sides.map(|side| {
                        let count = points.iter().filter(|r| r.player == side).count();
                        div()
                            .h(px(LANE_HEIGHT))
                            .h_flex()
                            .items_center()
                            .child(
                                div()
                                    .max_w(px(180.))
                                    .truncate()
                                    .child(players[side as usize].clone()),
                            )
                            .child(format!(" · {count}"))
                    })),
            )
            .child(
                div()
                    .id("error-timeline")
                    .h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .items_center()
                    .gap(px(5.))
                    .when(points.is_empty(), |el| el.child(t("emptyQueue")))
                    .children(self.games.iter().map(|game| {
                        let game_no = game.game_no;
                        div()
                            .h_flex()
                            .items_center()
                            .flex_shrink_0()
                            .border_l_1()
                            .border_color(p.border)
                            .gap(px(2.))
                            .child(div().text_micro().text_color(p.muted).child(format!(
                                "{}{}",
                                game_no,
                                if game.crawford { " C" } else { "" }
                            )))
                            .children(points.iter().filter(|r| r.game == game_no).map(|&row| {
                                let style = SeverityStyle::resolve(row.severity, &p);
                                let text = format!(
                                    "{} · {} {} · #{} {} · {} EMG",
                                    players[row.player as usize],
                                    t("recordedGame"),
                                    row.game,
                                    row.number,
                                    row.glyph(),
                                    format_decimal(locale, row.loss, 3, 3)
                                );
                                let target = row.clone();
                                let button = ActionButton::new(SharedString::from(format!(
                                    "loss-{}",
                                    row.id
                                )))
                                .label(row.glyph())
                                .tooltip(text)
                                .active(row.selected(self))
                                .palette(p)
                                .on_click(
                                    cx.listener(move |ws, _, w, cx| ws.go_to_error(&target, w, cx)),
                                )
                                .into_any_element();
                                div()
                                    .flex_shrink_0()
                                    .v_flex()
                                    .when(both, |column| column.h(px(2. * LANE_HEIGHT)))
                                    .when(both && row.player == 1, |column| column.justify_end())
                                    .child(
                                        div()
                                            .h(px(LANE_HEIGHT))
                                            .h_flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .w(px(4.))
                                                    .h(px(
                                                        3. + 23. * (row.loss as f32 / 0.20).min(1.)
                                                    ))
                                                    .bg(style.fg),
                                            )
                                            .child(button),
                                    )
                            }))
                    })),
            )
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
                    let result = self.position_result.as_ref()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::analysis::tests::{init_headless_test_env, sample_position};
    use gpui_kit::{TestAppContext, WindowOptions, test::TestWindowExt};

    #[gpui_kit::test]
    fn loss_timeline_filters_players_independently_of_history(cx: &mut TestAppContext) {
        init_headless_test_env(cx);
        let (window, workspace) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let group = "timeline-player";
        cx.update_window(window, |_, window, cx| {
            let mid = Uuid::new_v4();
            let position = sample_position(mid, 1, 1);
            let next = sample_position(mid, 1, 3);
            let white = ErrorPoint {
                id: "white".into(),
                game: 1,
                number: 1,
                player: 0,
                severity: MoveSeverity::Bad,
                loss: 0.05,
                target: AnalysisTarget::Checker(position.id),
                job: None,
            };
            let black = ErrorPoint {
                id: "black".into(),
                number: 2,
                player: 1,
                severity: MoveSeverity::Blunder,
                loss: 0.12,
                target: AnalysisTarget::ReviewDecision(2),
                ..white.clone()
            };
            let next_white = ErrorPoint {
                id: "next-white".into(),
                number: 3,
                target: AnalysisTarget::Checker(next.id),
                ..white.clone()
            };
            workspace.update(cx, |ws, cx| {
                ws.welcome_mode = false;
                ws.match_id = Some(mid);
                ws.current_game_no = Some(1);
                ws.games = vec![MatchGame {
                    game_no: 1,
                    cube_enabled: Some(true),
                    result: None,
                    position_count: 2,
                    white_score: 0,
                    black_score: 0,
                    crawford: false,
                }];
                ws.positions = vec![position.clone(), next.clone()];
                ws.select_checker_position(position.id, window, cx);
                ws.session.points = vec![white, black, next_white];
                ws.session.mixed = true;
                ws.move_player_filter = Some(0);
                cx.notify();
            });
            window.render_frame(cx);
            window.click("analysis-timeline", cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label("Both").checked(),
                Some(true)
            );
            let white_y = window.find("loss-white").bounds().top();
            assert!(white_y < window.find("loss-black").bounds().top());

            for (index, label, show_white, show_black) in [
                (1usize, "White", true, false),
                (2, "Black", false, true),
                (0, "Both", true, true),
            ] {
                window.within(group).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
                assert_eq!(window.try_find("loss-white").is_some(), show_white);
                assert_eq!(window.try_find("loss-black").is_some(), show_black);
                assert_eq!(
                    workspace.read(cx).selected_checker_decision(),
                    Some(position.id)
                );
                assert_eq!(workspace.read(cx).move_player_filter, Some(0));
                if !show_white {
                    assert_eq!(window.find("loss-black").bounds().top(), white_y);
                    for (key, target) in [("e", next.id), ("shift-e", position.id)] {
                        window.press(key, cx);
                        window.render_frame(cx);
                        assert_eq!(workspace.read(cx).selected_checker_decision(), Some(target));
                    }
                }
            }

            workspace.update(cx, |ws, cx| {
                ws.move_filter = MoveHistoryFilter::Blunder;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("loss-white").is_none());
            assert!(window.find("loss-black").visible());
        })
        .unwrap();
    }
}
