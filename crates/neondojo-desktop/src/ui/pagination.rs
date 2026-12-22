//! Compact `TextNav`-styled numbered pagination.
//!
//! Displays First, Previous (`‹`), up to 5 nearby page numbers with tabular
//! numerals, Next (`›`), and Last controls.

use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::choice::ChoiceGroup;
use crate::{i18n::current_locale, local_state::LocalUiState};
use gpui_kit::{
    App, CursorStyle, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window,
    base::{Pagination, PaginationState, StyledExt},
    div, hsla, px,
};
use neondojo_i18n::I18n;
use std::rc::Rc;
use std::sync::Arc;

type PageSelectHandler = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;

pub const DEFAULT_PAGE_SIZE: usize = 50;
const PAGE_SIZE_OPTIONS: [usize; 3] = [DEFAULT_PAGE_SIZE, 75, 100];

pub fn saved_page_size(table: &str, cx: &App) -> usize {
    cx.try_global::<LocalUiState>()
        .and_then(|state| state.tables.get(table))
        .and_then(|prefs| prefs.page_size)
        .filter(|size| PAGE_SIZE_OPTIONS.contains(size))
        .unwrap_or(DEFAULT_PAGE_SIZE)
}

pub fn save_page_size(table: &'static str, size: usize, cx: &mut App) {
    super::table::update_preferences(table, cx, |prefs| {
        prefs.page_size = (size != DEFAULT_PAGE_SIZE).then_some(size);
    });
}

pub fn rows_per_page(
    id: impl Into<ElementId>,
    current: usize,
    p: NeonPalette,
    cx: &App,
    on_change: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id = id.into();
    let label = I18n::t(current_locale(cx), "position-browser", "rowsPerPage");
    div()
        .id(ElementId::NamedChild(
            Arc::new(id.clone()),
            "control".into(),
        ))
        .role(gpui_kit::accesskit::Role::Group)
        .aria_label(label)
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(div().text_meta().text_color(p.muted).child(label))
        .child(
            ChoiceGroup::new(id)
                .small()
                .flex_none()
                .selected_index(PAGE_SIZE_OPTIONS.iter().position(|&size| size == current))
                .children(PAGE_SIZE_OPTIONS.map(|size| size.to_string()))
                .on_change(move |&index, window, cx| {
                    let size = PAGE_SIZE_OPTIONS[index];
                    if size != current {
                        on_change(&size, window, cx);
                    }
                }),
        )
}

/// Maximum number of individual page links displayed at once.
pub const MAX_VISIBLE_PAGES: usize = 5;

/// Computes up to 5 nearby 1-based page numbers around `current_page` within `1..=last_page`.
pub fn visible_page_window(current_page: usize, last_page: usize) -> Vec<usize> {
    if last_page == 0 {
        return Vec::new();
    }
    let page = current_page.clamp(1, last_page);
    if last_page <= MAX_VISIBLE_PAGES {
        return (1..=last_page).collect();
    }
    let half = MAX_VISIBLE_PAGES / 2;
    let mut start = page.saturating_sub(half).max(1);
    let mut end = start + MAX_VISIBLE_PAGES - 1;
    if end > last_page {
        end = last_page;
        start = end + 1 - MAX_VISIBLE_PAGES;
    }
    (start..=end).collect()
}

/// Compact underlined pagination bar.
#[derive(IntoElement)]
pub struct NumberedSearchPagination {
    id: ElementId,
    page: usize,
    last_page: usize,
    disabled: bool,
    palette: Option<NeonPalette>,
    on_select: Option<PageSelectHandler>,
}

impl NumberedSearchPagination {
    pub fn new(id: impl Into<ElementId>, page: usize, last_page: usize) -> Self {
        Self {
            id: id.into(),
            page: page.max(1),
            last_page,
            disabled: false,
            palette: None,
            on_select: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    #[allow(clippy::too_many_arguments)]
    fn render_button(
        element_id: ElementId,
        label: SharedString,
        aria_label: SharedString,
        target_page: usize,
        active: bool,
        disabled: bool,
        p: NeonPalette,
        state: PaginationState,
    ) -> impl IntoElement {
        let transparent = hsla(0.0, 0.0, 0.0, 0.0);
        let text_color = if disabled {
            p.compact_disabled
        } else if active {
            p.text
        } else {
            p.muted
        };
        let border_color = if active { p.accent } else { transparent };

        let mut btn = gpui_kit::base::Button::new(element_id)
            .disabled(disabled)
            .tab_stop(!active && !disabled)
            .accessibility_label(aria_label)
            .aria_selected(active)
            .h_flex()
            .items_center()
            .justify_center()
            .min_w(px(26.0))
            .px(px(6.0))
            .py(px(4.0))
            .text_label()
            .tabular_nums()
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(text_color)
            .border_b_2()
            .border_color(border_color)
            .child(label);

        if disabled || active {
            btn = btn.cursor(CursorStyle::Arrow);
        } else {
            let hover_text = p.text;
            let hover_border = p.border_strong;
            let focus_accent = p.accent;
            btn = btn
                .tab_index(0)
                .focus_visible(move |s| s.border_color(focus_accent))
                .cursor_pointer()
                .hover(move |s| s.text_color(hover_text).border_color(hover_border));
            if state.has_on_change() {
                btn = btn.on_click(move |_, window, cx| {
                    state.request_page(target_page, window, cx);
                });
            }
        }
        btn
    }
}

impl RenderOnce for NumberedSearchPagination {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));
        let locale = current_locale(cx);
        let last_page = self.last_page.max(1);
        let current = self.page.clamp(1, last_page);
        let pages = visible_page_window(current, last_page);

        let mut state = PaginationState::new(current, last_page).disabled(self.disabled);
        if let Some(on_select) = self.on_select {
            state = state.on_change(move |page, window, cx| on_select(page, window, cx));
        }

        let at_start = self.disabled || current <= 1;
        let at_end = self.disabled || current >= last_page;
        let scope = Arc::new(self.id.clone());

        let first_aria = SharedString::from(I18n::t(locale, "position-browser", "firstPage"));
        let prev_aria = SharedString::from(I18n::t(locale, "position-browser", "previousPage"));
        let next_aria = SharedString::from(I18n::t(locale, "position-browser", "nextPage"));
        let last_aria = SharedString::from(I18n::t(locale, "position-browser", "lastPage"));

        let mut bar = Pagination::new(self.id, state.clone())
            .h_flex()
            .items_center()
            .gap(px(6.0))
            .child(Self::render_button(
                ElementId::NamedChild(Arc::clone(&scope), "pagination-first".into()),
                "«".into(),
                first_aria,
                1,
                false,
                at_start,
                p,
                state.clone(),
            ))
            .child(Self::render_button(
                ElementId::NamedChild(Arc::clone(&scope), "pagination-prev".into()),
                "‹".into(),
                prev_aria,
                current.saturating_sub(1).max(1),
                false,
                at_start,
                p,
                state.clone(),
            ));

        for page_num in pages {
            let page_aria = SharedString::from(I18n::format(
                locale,
                "position-browser",
                "page",
                &[("number", (page_num as i64).into())],
            ));
            bar = bar.child(Self::render_button(
                ElementId::NamedChild(
                    Arc::clone(&scope),
                    SharedString::from(format!("pagination-page-{page_num}")),
                ),
                SharedString::from(page_num.to_string()),
                page_aria,
                page_num,
                page_num == current,
                self.disabled,
                p,
                state.clone(),
            ));
        }

        bar.child(Self::render_button(
            ElementId::NamedChild(Arc::clone(&scope), "pagination-next".into()),
            "›".into(),
            next_aria,
            (current + 1).min(last_page),
            false,
            at_end,
            p,
            state.clone(),
        ))
        .child(Self::render_button(
            ElementId::NamedChild(scope, "pagination-last".into()),
            "»".into(),
            last_aria,
            last_page,
            false,
            at_end,
            p,
            state,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_window_centers_and_clamps_correctly() {
        assert_eq!(visible_page_window(1, 0), Vec::<usize>::new());
        assert_eq!(visible_page_window(1, 1), vec![1]);
        assert_eq!(visible_page_window(2, 4), vec![1, 2, 3, 4]);
        assert_eq!(visible_page_window(1, 10), vec![1, 2, 3, 4, 5]);
        assert_eq!(visible_page_window(2, 10), vec![1, 2, 3, 4, 5]);
        assert_eq!(visible_page_window(5, 10), vec![3, 4, 5, 6, 7]);
        assert_eq!(visible_page_window(9, 10), vec![6, 7, 8, 9, 10]);
        assert_eq!(visible_page_window(10, 10), vec![6, 7, 8, 9, 10]);
        assert_eq!(visible_page_window(99, 10), vec![6, 7, 8, 9, 10]);
    }

    #[gpui_kit::test]
    async fn pagination_exposes_localized_aria_labels(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext, Render, WindowOptions, test::TestWindowExt};
        use neondojo_i18n::Locale;

        struct PageHost;
        impl Render for PageHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                NumberedSearchPagination::new("test-pager", 2, 5).on_select(|_, _, _| {})
            }
        }

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| PageHost))
            })
            .expect("open pagination window");

        cx.update_window(window, |_, window, cx| {
            let scope = Arc::new(ElementId::from("test-pager"));
            crate::i18n::set_locale(Locale::En, cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find(ElementId::NamedChild(
                        Arc::clone(&scope),
                        "pagination-first".into()
                    ))
                    .label(),
                Some("First")
            );
            assert_eq!(
                window
                    .find(ElementId::NamedChild(
                        Arc::clone(&scope),
                        "pagination-prev".into()
                    ))
                    .label(),
                Some("Previous page")
            );
            assert_eq!(
                window
                    .find(ElementId::NamedChild(
                        Arc::clone(&scope),
                        "pagination-next".into()
                    ))
                    .label(),
                Some("Next page")
            );
            assert_eq!(
                window
                    .find(ElementId::NamedChild(
                        Arc::clone(&scope),
                        "pagination-last".into()
                    ))
                    .label(),
                Some("Last")
            );

            crate::i18n::set_locale(Locale::De, cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .find(ElementId::NamedChild(
                        Arc::clone(&scope),
                        "pagination-prev".into()
                    ))
                    .label(),
                Some("Vorherige Seite")
            );
            assert_eq!(
                window
                    .find(ElementId::NamedChild(scope, "pagination-next".into()))
                    .label(),
                Some("Nächste Seite")
            );
        })
        .expect("assert pagination a11y");
    }
}
