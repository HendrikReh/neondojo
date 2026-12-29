//! **Review**: the answer for the decision on screen. What was better, what it cost and
//! why, with everything else one click away.

use super::*;
use super::{
    candidate_data::candidate_notation,
    candidates::{Prepared, normalized_loss, render_all_moves, render_engine_data},
    session::legal_plays,
};
use crate::{
    review::{
        cube_details::{CubeEquityUnit, too_good_to_double},
        move_explanation::{DifferenceFavor, MoveDifference, compute_move_differences},
        severity::SeverityStyle,
    },
    theme::{NeonPalette, NeonTypographyExt},
    ui::action_button::ActionButton,
};
use gpui_kit::{AnyElement, FontWeight};
use neondojo::{
    configuration::ErrorThresholds, cube_context::MatchEquityConversion, model::MoveSeverity,
};
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_percent};

/// A smaller loss is shown as 0.000, so nothing was lost.
const NO_LOSS: f64 = 0.0005;

/// Keeps the figures next to their names in a wide pane.
const ANSWER_WIDTH: f32 = 440.;

fn t(locale: Locale, key: &'static str) -> &'static str {
    I18n::t(locale, "answer", key)
}

fn text(locale: Locale, key: &'static str, params: &[(&str, Param)]) -> String {
    I18n::format(locale, "answer", key, params)
}

/// What the panel says about one decision, from top to bottom.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Answer {
    /// The better action, or the played one when it was right.
    pub headline: String,
    pub cost: Option<Cost>,
    /// Stands in for the cost: nothing was lost, or why there is no answer.
    pub note: Option<String>,
    pub numbers: Option<Numbers>,
    pub reasons: Option<Reasons>,
    /// Candidates besides the best and the played one.
    pub others: Vec<usize>,
    /// There is a better play to look at on the board.
    pub compares: bool,
    /// No evaluation was saved, but the position can be analyzed.
    pub can_analyze: bool,
}

#[derive(Debug, PartialEq)]
pub(super) struct Cost {
    /// Contains `loss`.
    pub text: String,
    pub loss: String,
    pub severity: MoveSeverity,
}

impl Cost {
    fn new(locale: Locale, key: &'static str, played: &str, loss: f64, sev: MoveSeverity) -> Self {
        let loss = format_decimal(locale, loss, 3, 3);
        let params = [
            ("move", Param::from(played)),
            ("loss", loss.as_str().into()),
        ];
        // Only the text of a play names the move.
        let params = &params[usize::from(key != "playCost")..];
        Self {
            text: text(locale, key, params),
            loss,
            severity: sev,
        }
    }
}

/// Winning chances and gammons. They appear nowhere else in the answer.
#[derive(Debug, PartialEq)]
pub(super) struct Numbers {
    pub title: &'static str,
    /// Played and better. A cube decision has one position and no columns.
    pub columns: Vec<&'static str>,
    pub rows: Vec<(&'static str, Vec<String>)>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Reasons {
    pub title: String,
    /// What speaks for the better action. Empty when only the numbers do.
    pub facts: Vec<String>,
    /// What still speaks for the played move.
    pub played: Option<String>,
}

impl Answer {
    fn says(headline: impl Into<String>, note: Option<&str>) -> Self {
        Self {
            headline: headline.into(),
            note: note.map(Into::into),
            ..Self::default()
        }
    }

    /// The answer for a checker play. The loss and the grade are the ones of its row in
    /// the list, when the analysis graded the move.
    pub(super) fn play(
        locale: Locale,
        pos: &Position,
        prepared: &Prepared,
        assessment: Option<&MoveAssessmentSnapshot>,
        thresholds: &ErrorThresholds,
    ) -> Self {
        let candidates = &prepared.candidates;
        let best = prepared.best();
        let played = prepared.played();
        let conversion = MatchEquityConversion::for_match_id(&pos.gnubg_match_id, pos.player);
        let graded = assessment
            .map(|grade| (grade.equity_loss, grade.severity))
            .or_else(|| {
                let cand = &candidates[played?];
                let best = best.map(|i| &candidates[i]);
                normalized_loss(cand, best, conversion)
                    .map(|loss| (loss, thresholds.classify(loss)))
                    .or_else(|| Some((cand.loss(best)?, MoveSeverity::None)))
            });
        // The analysis can write the same play differently. The list uses its wording.
        let played_name = played.map_or_else(
            || candidate_notation(locale, pos, &pos.notation),
            |i| prepared.labels[i].clone(),
        );
        let mv = |name: &str| [("move", Param::from(name))];

        if !pos.notation.contains('/') && legal_plays(pos).iter().all(|(play, _)| play == "pass") {
            return Self::says(t(locale, "noMove"), None);
        }
        let Some(best) = best else {
            return match graded {
                Some((loss, _)) if loss < NO_LOSS => Self::says(
                    text(locale, "wasBest", &mv(&played_name)),
                    Some(t(locale, "nothingLost")),
                ),
                Some((loss, severity)) => Self {
                    cost: Some(Cost::new(locale, "playCost", &played_name, loss, severity)),
                    ..Self::says(text(locale, "notBest", &mv(&played_name)), None)
                },
                None => Self {
                    can_analyze: true,
                    ..Self::says(
                        I18n::t(locale, "review-statistics", "notAnalyzed"),
                        Some(t(locale, "analyzeHint")),
                    )
                },
            };
        };
        let others = (0..candidates.len())
            .filter(|&i| i != best && Some(i) != played)
            .take(2)
            .collect();
        let best_name = &prepared.labels[best];
        if pos.notation.trim().is_empty() {
            return Self {
                others,
                ..Self::says(text(locale, "bestMove", &mv(best_name)), None)
            };
        }
        if played == Some(best) {
            return Self {
                others,
                ..Self::says(
                    text(locale, "wasBest", &mv(&played_name)),
                    Some(t(locale, "nothingLost")),
                )
            };
        }
        let mut answer = Self {
            numbers: played.and_then(|played| {
                play_numbers(
                    locale,
                    candidates[played].explanation_chances()?,
                    candidates[best].explanation_chances()?,
                )
            }),
            reasons: prepared
                .facts(pos, &pos.notation)
                .map(|facts| play_reasons(locale, pos, &facts.0, best_name, &played_name)),
            others,
            compares: true,
            ..Self::default()
        };
        match graded {
            Some((loss, _)) if loss < NO_LOSS => {
                answer.headline = text(
                    locale,
                    "asGood",
                    &[
                        ("move", played_name.as_str().into()),
                        ("best", best_name.as_str().into()),
                    ],
                );
                answer.note = Some(t(locale, "nothingLost").into());
            }
            graded => {
                answer.headline = text(locale, "better", &mv(best_name));
                answer.cost = graded.map(|(loss, severity)| {
                    Cost::new(locale, "playCost", &played_name, loss, severity)
                });
            }
        }
        answer
    }

    /// The answer for a double, a decision not to double, a take or a pass.
    pub(super) fn cube(
        locale: Locale,
        review: &ReviewDecision,
        chances: Option<[f64; 6]>,
        players: &[SharedString; 2],
    ) -> Self {
        let decision = &review.decision;
        let played = decision.played.as_str();
        let response = matches!(played, "take" | "drop" | "pass");
        let values = cube_stats::to_cube_evaluation_data(review, chances);
        let too_good = !response
            && decision.best != "double"
            && values
                .as_ref()
                .is_some_and(|values| too_good_to_double(values, false));
        let right = decision.equity_loss < NO_LOSS || decision.best == decision.played;
        let (headline, cost) = match (played, right) {
            ("double", true) => ("doublingRight", ""),
            ("no double", true) if too_good => ("playingOnRight", ""),
            ("no double", true) => ("waitingRight", ""),
            ("take", true) => ("takingRight", ""),
            (_, true) => ("passingRight", ""),
            ("double", false) if too_good => ("playingOnBetter", "doublingCost"),
            ("double", false) => ("waitingBetter", "doublingCost"),
            ("no double", false) => ("doublingBetter", "rollingCost"),
            ("take", false) => ("passingBetter", "takingCost"),
            (_, false) => ("takingBetter", "passingCost"),
        };
        let severity = state::parse_severity(&decision.severity).unwrap_or(MoveSeverity::None);
        Self {
            headline: t(locale, headline).into(),
            cost: (!right).then(|| Cost::new(locale, cost, "", decision.equity_loss, severity)),
            note: right.then(|| t(locale, "nothingLost").into()),
            numbers: values.as_ref().and_then(|values| {
                let chances = values.probabilities?;
                let gammon = if response {
                    ("losesGammon", chances[4])
                } else {
                    ("winsGammon", chances[1])
                };
                Some(Numbers {
                    title: t(locale, "inNumbers"),
                    columns: vec![],
                    rows: [("wins", chances[0]), gammon]
                        .map(|(key, chance)| {
                            (t(locale, key), vec![format_percent(locale, chance, 1)])
                        })
                        .into(),
                })
            }),
            reasons: values.map(|values| {
                let opponent = &players[usize::from(decision.player == 0)];
                Reasons {
                    title: t(locale, "why").into(),
                    facts: cube_reasons(
                        locale,
                        &values,
                        response,
                        too_good,
                        decision.best == "double",
                        opponent,
                    ),
                    played: None,
                }
            }),
            ..Self::default()
        }
    }
}

/// The winning chance and the gammon chance that changes more.
fn play_numbers(locale: Locale, played: [f64; 6], best: [f64; 6]) -> Option<Numbers> {
    let change = |i: usize| (best[i] - played[i]).abs();
    let gammon = if change(1) >= change(4) {
        (1, "winsGammon")
    } else {
        (4, "losesGammon")
    };
    Some(Numbers {
        title: t(locale, "changes"),
        columns: vec![
            I18n::t(locale, "candidate", "played"),
            t(locale, "betterColumn"),
        ],
        rows: [(0, "wins"), gammon]
            .map(|(i, key)| {
                (
                    t(locale, key),
                    [played[i], best[i]]
                        .map(|chance| format_percent(locale, chance, 1))
                        .into(),
                )
            })
            .into(),
    })
}

fn play_reasons(
    locale: Locale,
    pos: &Position,
    explanation: &neondojo::move_explanation::MoveExplanation,
    best: &str,
    played: &str,
) -> Reasons {
    // Checkers that were on the bar before the roll were not hit by it.
    let on_bar = match pos.player {
        0 => pos.board.first().map_or(0, |count| -count),
        _ => pos.board.get(25).copied().unwrap_or_default(),
    }
    .max(0);
    let mut facts = Vec::new();
    let mut for_played = None;
    for difference in compute_move_differences(explanation, None, None, 2, 1) {
        let fact = board_fact(locale, &difference, on_bar);
        match difference.favors() {
            DifferenceFavor::Best => facts.push(fact),
            DifferenceFavor::Played => {
                for_played = Some(text(
                    locale,
                    "forMove",
                    &[("move", played.into()), ("fact", fact.as_str().into())],
                ));
            }
        }
    }
    Reasons {
        title: text(locale, "onBoard", &[("move", best.into())]),
        facts,
        played: for_played,
    }
}

/// One sentence about the play the difference speaks for, compared to the other one.
fn board_fact(locale: Locale, difference: &MoveDifference, on_bar: i32) -> String {
    let for_best = difference.favors() == DifferenceFavor::Best;
    let sides = |best: i32, played: i32| {
        if for_best {
            (best, played)
        } else {
            (played, best)
        }
    };
    let counts = |key, (count, other): (i32, i32)| {
        text(
            locale,
            key,
            &[
                ("count", i64::from(count).into()),
                ("other", i64::from(other).into()),
            ],
        )
    };
    match difference {
        MoveDifference::Hits { best, played, .. } => {
            let (hits, other) = sides(best - on_bar, played - on_bar);
            if hits == 1 {
                t(locale, "hits").into()
            } else {
                counts("hitsMore", (hits, other.max(0)))
            }
        }
        MoveDifference::Shots {
            best,
            played,
            best_cost,
            played_cost,
            ..
        } => {
            let (rolls, other) = sides(*best, *played);
            if rolls == 0 {
                text(locale, "noShots", &[("other", i64::from(other).into())])
            } else if rolls < other {
                counts("shots", (rolls, other))
            } else {
                // As many rolls hit, but they send fewer pips back.
                let (cost, other) = if for_best {
                    (best_cost, played_cost)
                } else {
                    (played_cost, best_cost)
                };
                let [cost, other] = [cost, other].map(|pips| format_decimal(locale, *pips, 1, 1));
                text(
                    locale,
                    "shotCost",
                    &[
                        ("cost", cost.as_str().into()),
                        ("other", other.as_str().into()),
                    ],
                )
            }
        }
        MoveDifference::PointsBest { points } | MoveDifference::PointsPlayed { points } => {
            let names: Vec<_> = points.iter().map(i32::to_string).collect();
            let (key, names) = match names.as_slice() {
                [one] => ("point", one.clone()),
                [first @ .., last] => (
                    "points",
                    text(
                        locale,
                        "and",
                        &[
                            ("first", first.join(", ").as_str().into()),
                            ("last", last.as_str().into()),
                        ],
                    ),
                ),
                [] => ("points", String::new()),
            };
            text(locale, key, &[("points", names.as_str().into())])
        }
        MoveDifference::Prime { best, played, .. } => counts("prime", sides(*best, *played)),
        MoveDifference::Deep { best, played, .. } => counts("deep", sides(*best, *played)),
        MoveDifference::Stack { best, played, .. } => counts("stack", sides(*best, *played)),
        MoveDifference::Blots { best, played, .. } => counts("blots", sides(*best, *played)),
        // Winning and gammon chances only appear in the table.
        MoveDifference::Win { .. }
        | MoveDifference::Gammon { .. }
        | MoveDifference::GammonLoss { .. } => difference.describe(locale),
    }
}

fn cube_reasons(
    locale: Locale,
    values: &crate::review::cube_details::CubeEvaluationData,
    response: bool,
    too_good: bool,
    should_double: bool,
    opponent: &str,
) -> Vec<String> {
    let worth = |value: f64| match values.unit {
        CubeEquityUnit::NormalizedCubeful => format_decimal(locale, value, 3, 3),
        CubeEquityUnit::MatchWinningChance => format_percent(locale, value, 2),
    };
    let wait = worth(values.no_double);
    let take = worth(values.double_take);
    let pass = worth(values.double_pass);
    let double = worth(values.double_take.min(values.double_pass));
    let opponent = ("player", Param::from(opponent));
    let passes = values.double_take > values.double_pass;
    if response {
        vec![
            text(
                locale,
                "takeWorth",
                &[
                    ("take", take.as_str().into()),
                    ("pass", pass.as_str().into()),
                ],
            ),
            t(
                locale,
                if values.double_take < values.double_pass {
                    "worsePass"
                } else {
                    "worthPlaying"
                },
            )
            .into(),
        ]
    } else if too_good {
        vec![
            text(
                locale,
                "playOnWorth",
                &[
                    ("value", wait.as_str().into()),
                    opponent,
                    ("pass", pass.as_str().into()),
                ],
            ),
            t(locale, "gammonsCount").into(),
        ]
    } else {
        let worth = [
            ("wait", wait.as_str().into()),
            ("double", double.as_str().into()),
        ];
        let (value, reply) = match (should_double, passes) {
            (true, true) => ("doubleWorth", "shouldPass"),
            (true, false) => ("doubleWorth", "shouldTake"),
            (false, true) => ("waitWorth", "shouldPass"),
            (false, false) => ("waitWorth", "wouldTake"),
        };
        vec![
            text(locale, value, &worth),
            text(locale, reply, &[opponent]),
        ]
    }
}

impl AnalysisWorkspace {
    pub(super) fn prepared(&self, pos: &Position, locale: Locale) -> Rc<Prepared> {
        self.candidate_panel.prepare(
            pos,
            self.active_position_result(),
            self.catalog_source_revision,
            locale,
        )
    }

    /// The answer for the decision on screen.
    pub(super) fn answer(&self, cx: &App) -> Option<Answer> {
        let locale = current_locale(cx);
        if let Some(ActiveBoardTarget::Checker { position_id }) = self.active_target {
            let pos = self.active_position()?;
            let prepared = self.prepared(pos, locale);
            let assessment = self.assessments.get(&position_id);
            if prepared.candidates.is_empty() && assessment.is_none() {
                if self.position_result_loading {
                    return Some(Answer::says(I18n::t(locale, "workspace", "loading"), None));
                }
                if self.position_error.is_some() {
                    return Some(Answer::says(
                        I18n::t(locale, "candidate", "loadFailed"),
                        None,
                    ));
                }
            }
            let thresholds = cx
                .try_global::<crate::app_context::AnalysisThresholds>()
                .copied()
                .unwrap_or_default()
                .0;
            return Some(Answer::play(
                locale,
                pos,
                &prepared,
                assessment,
                &thresholds,
            ));
        }
        self.active_target.as_ref()?;
        let evaluated = self
            .active_cube_decision()
            .filter(|review| !state::review_unavailable(review));
        Some(match evaluated {
            Some(review) => {
                let chances = self
                    .calculated_chances
                    .get(review.id.as_str())
                    .map(|(chances, ..)| *chances);
                Answer::cube(locale, review, chances, &self.player_names(cx))
            }
            None => {
                let other_event = self
                    .active_recorded_move()
                    .is_some_and(|mv| mv.kind != "cube");
                Answer::says(
                    I18n::t(locale, "app", "matchAnalysis.unavailable"),
                    (!other_event).then(|| I18n::t(locale, "board-review", "cubeNotEvaluated")),
                )
            }
        })
    }

    /// The move on the board, written the way the list and the answer write it.
    pub(super) fn shown_move_name(&self, cx: &App) -> Option<String> {
        let pos = self.shown_position()?;
        let prepared = self.prepared(pos, current_locale(cx));
        let shown = self.preview.effective_candidate();
        if shown
            .as_ref()
            .is_some_and(|shown| shown.comparison.is_some())
        {
            return None;
        }
        let route = shown.as_ref().map_or(&pos.notation, |shown| &shown.route);
        Some(prepared.index_of(pos, route).map_or_else(
            || candidate_notation(current_locale(cx), pos, route),
            |i| prepared.labels[i].clone(),
        ))
    }

    /// The right pane of **Review**. The selected decision alone decides its content.
    pub(super) fn review_inspector(
        &self,
        players: [SharedString; 2],
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.session.testing {
            return self.test_panel(p, cx);
        }
        let locale = current_locale(cx);
        let Some(answer) = self.answer(cx) else {
            return div()
                .id("analysis-no-decision")
                .test_support()
                .p(px(14.))
                .text_body()
                .text_color(p.muted)
                .child(I18n::t(locale, "candidate", "selectMoveToCompare"))
                .into_any_element();
        };
        let play = self
            .selected_checker_decision()
            .and_then(|_| self.active_position())
            .map(|pos| (pos, self.prepared(pos, locale)));
        let content = match self.review_view {
            ReviewView::Reasons => self.reasons(&answer, play.as_ref(), locale, p, cx),
            ReviewView::AllMoves => {
                let pins = self.pin_controls(p, cx).map(IntoElement::into_any_element);
                let props = self.checker_props(players, p, cx);
                render_all_moves(&props, pins, window, cx).into_any_element()
            }
            ReviewView::Engine(view) => self.engine_data(view, players, p, window, cx),
        };
        div()
            .v_flex()
            .size_full()
            .child(
                div()
                    .id("analysis-review-body")
                    .test_support()
                    .track_scroll(&self.review_scroll)
                    .v_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .p(px(14.))
                    .gap(px(14.))
                    .children(self.own_choice(locale, p))
                    .child(self.verdict(&answer, play.as_ref(), locale, p, cx))
                    .child(content),
            )
            .child(self.review_footer(play.as_ref(), answer.can_analyze, locale, p, cx))
            .into_any_element()
    }

    /// The better action and what the played one cost.
    fn verdict(
        &self,
        answer: &Answer,
        play: Option<&(&Position, Rc<Prepared>)>,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cost = answer.cost.as_ref().map(|cost| {
            let grade = SeverityStyle::resolve(cost.severity, &p);
            let grade_name = grade.is_error().then(|| grade.label(locale));
            let name = match grade_name {
                Some(grade) => format!("{} · {grade}", cost.text),
                None => cost.text.clone(),
            };
            let (before, after) = cost.text.split_once(&cost.loss).unwrap_or((&cost.text, ""));
            div()
                .id("answer-cost")
                .test_support()
                .aria_label(name)
                .h_flex()
                .flex_wrap()
                .text_panel()
                .font_weight(FontWeight::NORMAL)
                .text_color(p.text)
                .child(div().whitespace_nowrap().child(format!("{before}\u{200b}")))
                .child(
                    div()
                        .tabular_nums()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(grade.fg)
                        .child(cost.loss.clone()),
                )
                .children((!after.is_empty()).then(|| div().child(after.to_owned())))
                .children(grade_name.map(|grade| div().child(format!("\u{a0}· {grade}"))))
        });
        let analyze = answer.can_analyze.then(|| {
            ActionButton::new("answer-analyze")
                .label(t(locale, "analyzePosition"))
                .palette(p)
                .on_click(cx.listener(|ws, _, window, cx| ws.open_recalculation(window, cx)))
        });
        let on_board = play
            .filter(|_| answer.compares)
            .and_then(|(pos, prepared)| Some((pos, prepared, prepared.best()?)))
            .map(|(pos, prepared, best)| {
                let shown = self.preview.effective_candidate();
                let index = shown
                    .as_ref()
                    .map(|shown| prepared.index_of(pos, &shown.route));
                let button = |id, name, route: &str, active| {
                    let route = route.to_owned();
                    ActionButton::new(id)
                        .label(I18n::t(locale, "candidate", name))
                        .tooltip(I18n::t(locale, "candidate", "switchPlay"))
                        .active(active)
                        .palette(p)
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            ws.preview_candidate(CandidatePreview::move_only(route.clone()), cx)
                        }))
                };
                div()
                    .h_flex()
                    .gap(px(4.))
                    .pt(px(4.))
                    .child(button(
                        "pin-played",
                        "played",
                        &pos.notation,
                        index.is_none_or(|index| index.is_some() && index == prepared.played()),
                    ))
                    .child(button(
                        "pin-best",
                        "best",
                        prepared.candidates[best].preview(),
                        index == Some(Some(best)),
                    ))
            });
        div()
            .v_flex()
            .items_start()
            .gap(px(4.))
            .child(
                div()
                    .id("answer-headline")
                    .test_support()
                    .aria_label(answer.headline.clone())
                    .w_full()
                    .text_dialog()
                    .text_color(p.text)
                    .child(answer.headline.clone()),
            )
            .children(cost)
            .children(answer.note.clone().map(|note| {
                div()
                    .id("answer-note")
                    .test_support()
                    .aria_label(note.clone())
                    .text_body()
                    .text_color(p.muted)
                    .child(note)
            }))
            .children(analyze)
            .children(on_board)
    }

    fn reasons(
        &self,
        answer: &Answer,
        play: Option<&(&Position, Rc<Prepared>)>,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let numbers = answer.numbers.as_ref().map(|numbers| {
            let cell = |text: String, color| {
                div()
                    .w(px(72.))
                    .flex_shrink_0()
                    .text_right()
                    .tabular_nums()
                    .text_color(color)
                    .child(text)
            };
            let head = (!numbers.columns.is_empty()).then(|| {
                div().h_flex().text_meta().child(div().flex_1()).children(
                    numbers
                        .columns
                        .iter()
                        .map(|name| cell((*name).into(), p.muted)),
                )
            });
            section(numbers.title, p)
                .max_w(px(ANSWER_WIDTH))
                .id("answer-numbers")
                .test_support()
                .children(head)
                .children(numbers.rows.iter().enumerate().map(|(i, (name, values))| {
                    div()
                        .id(("answer-number", i))
                        .test_support()
                        .aria_label(format!("{name}: {}", values.join(" → ")))
                        .h_flex()
                        .text_body()
                        .child(div().flex_1().text_color(p.text).child(*name))
                        .children(values.iter().enumerate().map(|(i, value)| {
                            let last = i + 1 == values.len();
                            cell(value.clone(), p.text)
                                .when(last, |el| el.font_weight(FontWeight::SEMIBOLD))
                        }))
                }))
        });
        let reasons = answer.reasons.as_ref().map(|reasons| {
            let muted = |text: String| div().text_body().text_color(p.muted).child(text);
            section(reasons.title.clone(), p)
                .id("answer-reasons")
                .test_support()
                .children(reasons.facts.iter().map(|fact| {
                    div()
                        .h_flex()
                        .items_start()
                        .gap(px(8.))
                        .text_body()
                        .text_color(p.text)
                        .child(div().flex_shrink_0().text_color(p.accent).child("•"))
                        .child(div().flex_1().min_w_0().child(fact.clone()))
                }))
                .when(reasons.facts.is_empty(), |el| {
                    el.child(muted(t(locale, "onlyNumbers").into()))
                })
                .children(reasons.played.clone().map(muted))
        });
        let others = play
            .filter(|_| !answer.others.is_empty())
            .map(|(pos, prepared)| {
                section(t(locale, "otherMoves"), p)
                    .max_w(px(ANSWER_WIDTH))
                    .id("answer-other-moves")
                    .test_support()
                    .children(
                        answer
                            .others
                            .iter()
                            .map(|&i| self.other_move(pos, prepared, i, locale, p, cx)),
                    )
            });
        div()
            .id("analysis-reasons")
            .test_support()
            .v_flex()
            .gap(px(14.))
            .children(numbers)
            .children(reasons)
            .children(others)
            .into_any_element()
    }

    /// Shows the move on the board, and the recorded play again on a second click.
    fn other_move(
        &self,
        pos: &Position,
        prepared: &Prepared,
        index: usize,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let cand = &prepared.candidates[index];
        let best = prepared.best().map(|i| &prepared.candidates[i]);
        let conversion = MatchEquityConversion::for_match_id(&pos.gnubg_match_id, pos.player);
        let loss = match normalized_loss(cand, best, conversion).or_else(|| cand.loss(best)) {
            Some(loss) if loss >= NO_LOSS => format!("-{}", format_decimal(locale, loss, 3, 3)),
            Some(_) => format_decimal(locale, 0.0, 3, 3),
            None => "—".into(),
        };
        let route = cand.preview().to_owned();
        let shown = self
            .preview
            .effective_candidate()
            .is_some_and(|shown| shown.route == route);
        let label = prepared.labels[index].clone();
        gpui_kit::base::Button::new(("answer-other-move", index))
            .aria_selected(shown)
            .accessibility_label(format!("{label} · {loss}"))
            .h_flex()
            .w_full()
            .justify_between()
            .gap(px(12.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(5.))
            .border_1()
            .border_color(if shown { p.accent } else { p.border })
            .bg(if shown { p.selected } else { p.surface })
            .hover(move |el| el.bg(p.selected))
            .focus_visible(move |el| el.border_2().border_color(p.accent))
            .cursor_pointer()
            .text_body()
            .on_click(cx.listener(move |ws, _, _, cx| {
                if shown {
                    ws.show_played(cx);
                    cx.notify();
                } else {
                    ws.preview_candidate(CandidatePreview::move_only(route.clone()), cx);
                }
            }))
            .child(div().text_color(p.text).child(label))
            .child(div().tabular_nums().text_color(p.muted).child(loss))
    }

    /// Everything the answer leaves out, for a play or a cube decision.
    fn engine_data(
        &self,
        view: EngineView,
        players: [SharedString; 2],
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = self.position_context(&players, p, cx);
        if self.selected_checker_decision().is_some() {
            let props = self.checker_props(players, p, cx);
            return render_engine_data(&props, view, context, window, cx).into_any_element();
        }
        let details = self.active_cube_decision().map(|review| {
            cube_stats::render_cube_details(
                CubeViewProps {
                    decision: review,
                    recorded_reply: review
                        .move_id
                        .and_then(|id| cube_stats::recorded_reply(&self.source_moves, id)),
                    players,
                    calculating_chances_for: self.calculating_chances_for.as_deref(),
                    override_chances: self.calculated_chances.get(review.id.as_str()).cloned(),
                    equity_display_mode: self.equity_display_mode,
                    cube_rollout_count: self.cube_rollout_count,
                    callbacks: callbacks::cube_callbacks(&cx.entity()),
                    palette: p,
                },
                cx,
            )
        });
        div()
            .id("analysis-engine-data")
            .test_support()
            .v_flex()
            .gap(px(10.))
            .children(details)
            .child(context)
            .into_any_element()
    }

    /// The game plans of the position on the board and the IDs other programs read.
    fn position_context(
        &self,
        players: &[SharedString; 2],
        p: NeonPalette,
        cx: &App,
    ) -> AnyElement {
        let locale = current_locale(cx);
        let position = self
            .active_cube_decision()
            .and_then(|review| review.review_position.as_ref())
            .or(self.shown_position());
        let ids = self
            .active_recorded_move()
            .map(|mv| (&mv.position_id, &mv.gnubg_match_id))
            .or_else(|| position.map(|pos| (&pos.position_id, &pos.gnubg_match_id)));
        let row = |name: &'static str, value: &String| {
            div()
                .v_flex()
                .child(div().text_micro().text_color(p.muted).child(name))
                .child(
                    div()
                        .mono_font()
                        .text_meta()
                        .text_color(p.text)
                        .child(value.clone()),
                )
        };
        div()
            .v_flex()
            .gap(px(10.))
            .children(self.game_plans(cx).map(|plans| {
                board_pane::render_game_plan_panel(&plans, players, p, locale).into_any_element()
            }))
            .children(ids.map(|(position_id, match_id)| {
                div()
                    .id("analysis-position-ids")
                    .test_support()
                    .v_flex()
                    .gap(px(6.))
                    .child(row(I18n::t(locale, "app", "app.positionId"), position_id))
                    .child(row(
                        I18n::t(locale, "position-browser", "matchId"),
                        match_id,
                    ))
            }))
            .into_any_element()
    }

    /// The ways to the other views and the next step, always at the bottom of the pane.
    fn review_footer(
        &self,
        play: Option<&(&Position, Rc<Prepared>)>,
        can_analyze: bool,
        locale: Locale,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut links = Vec::new();
        if self.review_view == ReviewView::Reasons {
            if let Some((pos, prepared)) = play {
                links.push(link(
                    "answer-all-moves",
                    moves_label(locale, prepared.candidates.len(), prepared.legal_moves(pos)),
                    p,
                    cx.listener(|ws, _, window, cx| {
                        ws.show_review(ReviewView::AllMoves, window, cx)
                    }),
                ));
            }
            links.push(link(
                "answer-engine-data",
                t(locale, "engineData").into(),
                p,
                cx.listener(|ws, _, window, cx| {
                    ws.show_review(ReviewView::Engine(EngineView::Evaluation), window, cx)
                }),
            ));
            if let Some(review) = self.cube_before_roll() {
                let (id, no) = (review.id.clone(), review.decision.decision_no);
                let play = self.selected_checker_decision();
                links.push(link(
                    "answer-cube-before-roll",
                    t(locale, "cubeBefore").into(),
                    p,
                    cx.listener(move |ws, _, window, cx| {
                        ws.select_cube_decision(id.clone(), no, play, window, cx)
                    }),
                ));
            }
        } else {
            links.push(link(
                "answer-back",
                t(locale, "back").into(),
                p,
                cx.listener(|ws, _, window, cx| ws.show_review(ReviewView::Reasons, window, cx)),
            ));
        }
        let action = self
            .review_action(can_analyze, locale)
            .map(|action| self.review_action_button(action, locale, p, cx));
        div()
            .id("analysis-review-footer")
            .test_support()
            .v_flex()
            .items_start()
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(14.))
            .py(px(10.))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_x(px(18.))
                    .gap_y(px(4.))
                    .children(links),
            )
            // The confirmation stands beside the button, so nothing moves when it appears.
            .child(
                div()
                    .h_flex()
                    .w_full()
                    .gap(px(12.))
                    .children(action)
                    .children(self.card_confirmation(locale, p, cx)),
            )
    }
}

/// Names the table after what it holds. An analysis can save fewer moves than there are.
fn moves_label(locale: Locale, saved: usize, legal: usize) -> String {
    if saved == 0 || legal == 0 {
        t(locale, "moves").into()
    } else if saved < legal {
        text(
            locale,
            "bestMoves",
            &[
                ("shown", (saved as i64).into()),
                ("count", (legal as i64).into()),
            ],
        )
    } else {
        text(locale, "allMoves", &[("count", (saved as i64).into())])
    }
}

fn section(title: impl Into<SharedString>, p: NeonPalette) -> gpui_kit::Div {
    div().v_flex().gap(px(4.)).child(
        div()
            .text_label()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.muted)
            .child(title.into()),
    )
}

pub(super) fn link(
    id: &'static str,
    label: String,
    p: NeonPalette,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui_kit::base::Button {
    gpui_kit::base::Button::new(id)
        .accessibility_label(label.clone())
        .rounded(px(3.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(move |el| el.border_color(p.accent))
        .cursor_pointer()
        .text_body()
        .text_color(p.accent)
        .underline()
        .on_click(on_click)
        .child(label)
}
