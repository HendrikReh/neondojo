//! "Test yourself" on the decision on screen, in the place of its answer.
use super::*;
use crate::{
    i18n::current_locale,
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use neondojo_i18n::{I18n, Locale, localize_decision};
use std::{cmp::Reverse, collections::HashSet};

/// The legal plays are shown side by side, since a double can have hundreds.
const CHOICE_COLUMNS: usize = 2;
const CHOICES_WIDTH: f32 = 440.;

#[derive(Default)]
pub(super) struct Session {
    answer: Option<String>,
    pub testing: bool,
    /// What can be answered, and how it is written.
    pub(super) choices: Rc<Vec<(String, String)>>,
}

fn label(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "candidate", key)
}

impl AnalysisWorkspace {
    /// Hides the answer for a test. Sits in the header.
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
            .when(active && !self.session.testing, |el| {
                el.child(
                    ActionButton::new("analysis-test")
                        .label(label(locale, "test"))
                        .ghost()
                        .palette(p)
                        .on_click(cx.listener(|ws, _, _, cx| ws.start_test(cx))),
                )
            })
    }

    /// The choice made in a test, above the answer until another decision is opened.
    pub(super) fn own_choice(
        &self,
        locale: Locale,
        p: NeonPalette,
    ) -> Option<impl IntoElement + use<>> {
        let answer = self.session.answer.as_ref()?;
        let text = format!("{} · {answer}", label(locale, "yourChoice"));
        Some(
            div()
                .id("analysis-own-choice")
                .test_support()
                .aria_label(text.clone())
                .px(px(10.))
                .py(px(6.))
                .rounded(px(5.))
                .bg(p.surface_alt)
                .text_body()
                .text_color(p.text)
                .child(text),
        )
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
    fn start_test(&mut self, cx: &mut Context<Self>) {
        let locale = current_locale(cx);
        let choices = if let Some(row) = self.active_cube_decision() {
            if matches!(row.decision.played.as_str(), "take" | "pass" | "drop") {
                ["take", "drop"]
            } else {
                ["double", "no double"]
            }
            .map(|action| (action.to_owned(), localize_decision(locale, action)))
            .to_vec()
        } else if let Some(pos) = self.active_position() {
            let name = |route: String| {
                let name = candidate_data::candidate_notation(locale, pos, &route);
                (route, name)
            };
            let plays = legal_plays(pos).into_iter();
            let mut plays: Vec<_> = plays.map(|(route, _)| name(route)).collect();
            plays.sort_by_cached_key(|(_, name)| Reverse(candidate_data::points(name)));
            plays
        } else {
            return;
        };
        self.session.choices = Rc::new(choices);
        self.session.testing = true;
        self.session.answer = None;
        self.review_view = ReviewView::Reasons;
        self.preview.reset();
        self.sync_board(cx);
        cx.notify();
    }

    /// Ends a test without a choice and shows the board as before.
    pub(super) fn end_test(&mut self, cx: &mut Context<Self>) {
        if self.session.testing {
            self.session = Default::default();
            self.show_played(cx);
            cx.notify();
        }
    }

    fn reveal_choice(&mut self, choice: Option<&str>, cx: &mut Context<Self>) {
        self.end_test(cx);
        let locale = current_locale(cx);
        if let Some(route) = choice {
            let feedback = if self.active_cube_decision().is_some() {
                localize_decision(locale, route)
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
                let name = self.active_position().map_or_else(
                    || route.to_owned(),
                    |pos| candidate_data::candidate_notation(locale, pos, route),
                );
                self.preview_candidate(CandidatePreview::move_only(route.to_owned()), cx);
                format!(
                    "{name} · {}",
                    grade.unwrap_or_else(|| label(locale, "noGrade").to_owned())
                )
            };
            self.session.answer = Some(feedback);
        }
        cx.notify();
    }

    /// Asks for the decision where its answer appears afterwards.
    pub(super) fn test_panel(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let locale = current_locale(cx);
        let cube = self.active_cube_decision().is_some();
        let options = self.session.choices.clone();
        let entity = cx.entity();
        div()
            .id("analysis-blind")
            .test_support()
            .size_full()
            .v_flex()
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.))
                    .v_flex()
                    .gap(px(10.))
                    .p(px(14.))
                    .child(
                        div()
                            .text_dialog()
                            .text_color(p.text)
                            .child(label(locale, if cube { "cubeChoice" } else { "choose" })),
                    )
                    .child(
                        gpui_kit::uniform_list(
                            "blind-choices",
                            options.len().div_ceil(CHOICE_COLUMNS),
                            move |range, _, _| {
                                range
                                    .map(|row| {
                                        let first = row * CHOICE_COLUMNS;
                                        let choices = options.iter().enumerate();
                                        let choices = choices.skip(first).take(CHOICE_COLUMNS);
                                        div()
                                            .h(px(34.))
                                            .w_full()
                                            .max_w(px(CHOICES_WIDTH))
                                            .h_flex()
                                            .items_start()
                                            .children(choices.map(|(index, (route, name))| {
                                                let route = route.clone();
                                                let entity = entity.clone();
                                                let id = format!("attempt-{index}");
                                                let button =
                                                    ActionButton::new(SharedString::from(id))
                                                        .label(name.clone())
                                                        .palette(p)
                                                        .on_click(move |_, _, cx| {
                                                            entity.update(cx, |ws, cx| {
                                                                ws.reveal_choice(Some(&route), cx)
                                                            })
                                                        });
                                                div()
                                                    .w(gpui_kit::relative(
                                                        1. / CHOICE_COLUMNS as f32,
                                                    ))
                                                    .pr(px(6.))
                                                    .child(button)
                                            }))
                                            .into_any_element()
                                    })
                                    .collect()
                            },
                        )
                        .flex_1(),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .h_flex()
                    .gap(px(6.))
                    .px(px(14.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(p.border)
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
                            .on_click(cx.listener(|ws, _, _, cx| ws.end_test(cx))),
                    ),
            )
            .into_any_element()
    }
}
