use super::{Operation, Review};
use crate::{i18n::current_locale, theme::NeonTheme, ui::action_button::ActionButton};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div,
};
use neondojo::decision_library::{ReviewCursor, ReviewFilter, ReviewKind, ReviewPage};
use neondojo_i18n::{I18n, Param, format_decimal};
use uuid::Uuid;

pub(super) struct DecisionList {
    pub(super) visible: bool,
    match_id: Option<Uuid>,
    filter: ReviewFilter,
    cursors: Vec<Option<ReviewCursor>>,
    page: Option<ReviewPage>,
}

impl Default for DecisionList {
    fn default() -> Self {
        Self {
            visible: false,
            match_id: None,
            filter: ReviewFilter::default(),
            cursors: vec![None],
            page: None,
        }
    }
}

impl Review {
    pub(super) fn open_decision_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(decision) = self
            .decision
            .as_ref()
            .filter(|decision| decision.source_available)
        else {
            return;
        };
        if self.busy || self.dirty(cx) {
            return;
        }
        let id = decision.played.match_uuid;
        if self.decisions.match_id == Some(id) && self.decisions.page.is_some() {
            self.library.visible = false;
            self.decisions.visible = true;
            cx.notify();
        } else {
            self.decisions = DecisionList {
                match_id: Some(id),
                ..DecisionList::default()
            };
            self.perform(
                Operation::ReviewList(ReviewFilter::default(), vec![None]),
                window,
                cx,
            );
        }
    }
}

impl DecisionList {
    pub(super) fn show(
        &mut self,
        page: ReviewPage,
        filter: ReviewFilter,
        cursors: Vec<Option<ReviewCursor>>,
    ) {
        self.visible = true;
        self.page = Some(page);
        self.filter = filter;
        self.cursors = cursors;
    }

    pub(super) fn render(
        &self,
        players: &[String; 2],
        busy: bool,
        cx: &mut Context<Review>,
    ) -> impl IntoElement {
        let locale = current_locale(cx);
        let app = |key| I18n::t(locale, "app", key);
        let label = |key| I18n::t(locale, "decisionReview", key);
        let source = |key| I18n::t(locale, "analysis-source", key);
        let palette = NeonTheme::current_palette(cx);
        let filter = self.filter;
        let filter_button = |id, title: &str, active, replacement, cx: &mut Context<Review>| {
            ActionButton::new(id)
                .label(title.to_owned())
                .active(active)
                .disabled(busy)
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.perform(Operation::ReviewList(replacement, vec![None]), window, cx);
                }))
        };

        let toolbar = div()
            .flex()
            .flex_wrap()
            .gap_3()
            .items_center()
            .child(
                ActionButton::new("decision-list-back")
                    .label(label("backToMatch"))
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.decisions.visible = false;
                        view.error = None;
                        cx.notify();
                    })),
            )
            .child(
                div().flex().gap_1().children(
                    [
                        ("decision-kind-all", label("allDecisions"), None),
                        (
                            "decision-kind-checker",
                            source("checker"),
                            Some(ReviewKind::Checker),
                        ),
                        ("decision-kind-cube", source("cube"), Some(ReviewKind::Cube)),
                    ]
                    .map(|(id, title, kind)| {
                        filter_button(
                            id,
                            title,
                            filter.kind == kind,
                            ReviewFilter { kind, ..filter },
                            cx,
                        )
                    }),
                ),
            )
            .child(
                div().flex().flex_wrap().gap_1().children(
                    [
                        (
                            "decision-player-all",
                            app("matchAnalysis.bothPlayers"),
                            None,
                        ),
                        ("decision-player-white", players[0].as_str(), Some(0)),
                        ("decision-player-black", players[1].as_str(), Some(1)),
                    ]
                    .map(|(id, title, player)| {
                        filter_button(
                            id,
                            title,
                            filter.player == player,
                            ReviewFilter { player, ..filter },
                            cx,
                        )
                    }),
                ),
            )
            .child(filter_button(
                "decision-errors",
                app("moveHistory.errors"),
                filter.errors_only,
                ReviewFilter {
                    errors_only: !filter.errors_only,
                    ..filter
                },
                cx,
            ));

        let page_index = self.cursors.len();
        let next = self.page.as_ref().and_then(|page| page.next);
        let items = self
            .page
            .as_ref()
            .map_or(&[][..], |page| page.items.as_slice());
        let rows = div()
            .id(("decision-list-rows", page_index))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(items.is_empty().then(|| app("matchAnalysis.noDecisions")))
            .children(items.iter().enumerate().map(|(index, row)| {
                let player = players.get(row.player as usize).map_or("", String::as_str);
                let (kind, number) = match row.kind {
                    ReviewKind::Checker => (label("ply"), row.checker_ply.unwrap_or(row.move_no)),
                    ReviewKind::Cube => (label("cubeAction"), row.move_no),
                };
                let notation = if row.target.is_before_roll() {
                    source("noDouble")
                } else {
                    row.notation.as_str()
                };
                let grade = row.severity.map_or_else(
                    || app("matchAnalysis.unavailable").to_owned(),
                    |grade| {
                        I18n::t(locale, "app", &format!("severity.{}", grade.as_str())).to_owned()
                    },
                );
                let evaluation = match row.equity_loss {
                    Some(value) => {
                        format!(
                            "{} {} · {grade}",
                            app("matchAnalysis.equityLoss"),
                            format_decimal(locale, value, 3, 3)
                        )
                    }
                    None => grade,
                };
                let title = format!(
                    "{} {} · {kind} {number} · {player} · {notation} · {evaluation}",
                    label("game"),
                    row.game_no
                );
                let target = row.target;
                div()
                    .flex()
                    .items_start()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(palette.border)
                    .child(
                        ActionButton::new(format!("decision-row-{index}"))
                            .label(title)
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.perform(Operation::ReviewTarget(target), window, cx);
                            })),
                    )
            }));

        let paging = div()
            .flex()
            .gap_2()
            .items_center()
            .child(
                ActionButton::new("decision-page-previous")
                    .label(label("previousPage"))
                    .disabled(busy || page_index == 1)
                    .on_click(cx.listener(|view, _, window, cx| {
                        let mut cursors = view.decisions.cursors.clone();
                        cursors.pop();
                        view.perform(
                            Operation::ReviewList(view.decisions.filter, cursors),
                            window,
                            cx,
                        );
                    })),
            )
            .child(I18n::format(
                locale,
                "decisionReview",
                "page",
                &[("page", Param::from(page_index as i64))],
            ))
            .child(
                ActionButton::new("decision-page-next")
                    .label(label("nextPage"))
                    .disabled(busy || next.is_none())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(next) = next {
                            let mut cursors = view.decisions.cursors.clone();
                            cursors.push(Some(next));
                            view.perform(
                                Operation::ReviewList(view.decisions.filter, cursors),
                                window,
                                cx,
                            );
                        }
                    })),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(toolbar)
            .child(rows)
            .child(paging)
    }
}
