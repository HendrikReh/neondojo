use super::{Operation, Review, list::review_row_label};
use crate::{
    i18n::{current_locale, localized_input},
    theme::NeonTheme,
    ui::action_button::ActionButton,
};
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window,
    component::input::{Input, InputEvent, InputState},
    div,
};
use neondojo::decision_library::{ErrorSearchCursor, ErrorSearchPage, ReviewKind, ReviewTarget};
use neondojo_i18n::{I18n, Param};

pub(super) struct ErrorSearchView {
    pub(super) visible: bool,
    pub(super) selected: Option<ReviewTarget>,
    input: Entity<InputState>,
    player: String,
    kind: Option<ReviewKind>,
    cursors: Vec<Option<ErrorSearchCursor>>,
    page: Option<ErrorSearchPage>,
}

impl ErrorSearchView {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Review>) -> Self {
        let input = localized_input("decisionReview", "errorSearchPlayer", window, cx);
        cx.subscribe_in(&input, window, |view, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.submit_error_search(view.errors.kind, window, cx);
            }
        })
        .detach();
        Self {
            visible: false,
            selected: None,
            input,
            player: String::new(),
            kind: None,
            cursors: vec![None],
            page: None,
        }
    }

    pub(super) fn show(
        &mut self,
        player: String,
        kind: Option<ReviewKind>,
        cursors: Vec<Option<ErrorSearchCursor>>,
        page: ErrorSearchPage,
    ) {
        if self.player != player || self.kind != kind {
            self.selected = None;
        }
        self.visible = true;
        self.player = player;
        self.kind = kind;
        self.cursors = cursors;
        self.page = Some(page);
    }

    pub(super) fn render(
        &self,
        busy: bool,
        can_return: bool,
        standalone: bool,
        cx: &mut Context<Review>,
    ) -> impl IntoElement {
        let locale = current_locale(cx);
        let label = |key| I18n::t(locale, "decisionReview", key);
        let source = |key| I18n::t(locale, "analysis-source", key);
        let palette = NeonTheme::current_palette(cx);
        let next = self.page.as_ref().and_then(|page| page.next);
        let page_index = self.cursors.len();
        let items = self
            .page
            .as_ref()
            .map_or(&[][..], |page| page.items.as_slice());
        let practice = items.iter().map(|hit| hit.row.target).collect::<Vec<_>>();
        let toolbar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(
                ActionButton::new("errors-back")
                    .label(label("backToMatch"))
                    .disabled(busy || !can_return)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.errors.visible = false;
                        view.error = None;
                        cx.notify();
                    })),
            )
            .child(
                div().w_64().child(
                    Input::new(&self.input)
                        .id("errors-player")
                        .aria_label(label("errorSearchPlayer"))
                        .disabled(busy),
                ),
            )
            .child(
                ActionButton::new("errors-search")
                    .label(label("search"))
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.submit_error_search(view.errors.kind, window, cx)
                    })),
            )
            .children(
                [
                    ("errors-kind-all", label("allDecisions"), None),
                    (
                        "errors-kind-checker",
                        source("checker"),
                        Some(ReviewKind::Checker),
                    ),
                    ("errors-kind-cube", source("cube"), Some(ReviewKind::Cube)),
                ]
                .map(|(id, title, kind)| {
                    ActionButton::new(id)
                        .label(title)
                        .active(self.kind == kind)
                        .disabled(busy)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.submit_error_search(kind, window, cx)
                        }))
                }),
            )
            .child(
                ActionButton::new("errors-practice-results")
                    .label(I18n::t(locale, "decision-search", "practice"))
                    .disabled(busy || practice.is_empty())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.perform(Operation::PracticeResults(practice.clone()), window, cx);
                    })),
            )
            .children(standalone.then(|| {
                ActionButton::new("errors-practice-history")
                    .label(I18n::t(locale, "position-browser", "practiceHistory"))
                    .disabled(busy)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.perform(Operation::PracticeHistory, window, cx);
                    }))
            }));
        let rows = div()
            .id(("errors-rows", page_index))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(
                self.player
                    .trim()
                    .is_empty()
                    .then(|| label("errorSearchPrompt")),
            )
            .children(
                (!self.player.trim().is_empty() && items.is_empty())
                    .then(|| label("noSearchErrors")),
            )
            .children(items.iter().enumerate().map(|(index, hit)| {
                let title = format!(
                    "{} · {}",
                    hit.match_name,
                    review_row_label(locale, &hit.player, &hit.row)
                );
                let target = hit.row.target;
                div()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(palette.border)
                    .child(
                        ActionButton::new(format!("error-row-{index}"))
                            .label(title)
                            .active(self.selected == Some(target))
                            .disabled(busy)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.perform(Operation::OpenError(target), window, cx)
                            })),
                    )
            }));
        let paging = div()
            .flex()
            .gap_2()
            .items_center()
            .child(
                ActionButton::new("errors-page-previous")
                    .label(label("previousPage"))
                    .disabled(busy || page_index == 1)
                    .on_click(cx.listener(|view, _, window, cx| {
                        let mut cursors = view.errors.cursors.clone();
                        cursors.pop();
                        view.load_error_page(cursors, window, cx);
                    })),
            )
            .child(I18n::format(
                locale,
                "decisionReview",
                "page",
                &[("page", Param::from(page_index as i64))],
            ))
            .child(
                ActionButton::new("errors-page-next")
                    .label(label("nextPage"))
                    .disabled(busy || next.is_none())
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(next) = next {
                            let mut cursors = view.errors.cursors.clone();
                            cursors.push(Some(next));
                            view.load_error_page(cursors, window, cx);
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

impl Review {
    pub(super) fn open_error_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library.visible = false;
        self.decisions.visible = false;
        self.errors.visible = true;
        if self.errors.page.is_some() {
            self.load_error_page(self.errors.cursors.clone(), window, cx);
        } else {
            cx.notify();
        }
    }

    fn load_error_page(
        &mut self,
        cursors: Vec<Option<ErrorSearchCursor>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.perform(
            Operation::ErrorSearch(self.errors.player.clone(), self.errors.kind, cursors),
            window,
            cx,
        );
    }

    fn submit_error_search(
        &mut self,
        kind: Option<ReviewKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.errors.input.read(cx).value().trim().to_owned();
        self.perform(Operation::ErrorSearch(query, kind, vec![None]), window, cx);
    }
}
