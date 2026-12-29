//! "Test yourself" on the decision on screen, and the pinned positions next to it.
use super::*;
use crate::{
    i18n::current_locale,
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use neondojo_i18n::{I18n, Locale, localize_decision};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Session {
    answer: Option<(String, String)>,
    pub testing: bool,
    pub choices: Vec<String>,
}

fn label(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "candidate", key)
}

impl AnalysisWorkspace {
    /// Hides the answer for a test, and holds the pinned positions. Sits in the header.
    pub(super) fn review_tools(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let active = self
            .active_cube_decision()
            .is_some_and(|d| d.review_position.is_some())
            || self.selected_checker_decision().is_some();
        div()
            .id("analysis-review-tools")
            .test_support()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .when(active, |el| {
                el.child(
                    ActionButton::new("analysis-test")
                        .label(label(locale, "test"))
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
                    .child(div().w(px(1.)).h(px(16.)).bg(p.border))
                    .child(pins)
            }))
    }

    /// The choice made in a test, until another decision is opened.
    pub(super) fn review_panel(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let locale = current_locale(cx);
        let (id, answer) = self.session.answer.as_ref()?;
        (self.test_id().as_ref() == Some(id)).then(|| {
            div()
                .id("analysis-review-bar")
                .test_support()
                .h_flex()
                .flex_wrap()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .py(px(4.))
                .text_meta()
                .bg(p.surface)
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_color(p.text)
                        .child(format!("{} · {answer}", label(locale, "yourChoice"))),
                )
                .child(
                    ActionButton::new("analysis-review-card")
                        .label(label(locale, "makeCard"))
                        .palette(p)
                        .on_click(cx.listener(|ws, _, w, cx| {
                            ws.select_detail_tab(AnalysisDetailTab::Cards, w, cx)
                        })),
                )
        })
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
