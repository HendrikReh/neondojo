//! Active filter chip strip (`AppliedFilterChips.tsx`).
//!
//! Renders removable chips with `28px` minimum height, `300px` maximum width
//! with text truncation, and a `12px` close icon.

use crate::i18n::{current_locale, t};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::icons::{ActionIconName, action_icon};
use gpui_kit::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window, accesskit,
    base::StyledExt, component::tag::Tag, div, prelude::FluentBuilder, px,
};
use neondojo_i18n::I18n;
use std::rc::Rc;
use std::sync::Arc;

type RemoveChipHandler = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;
type ClearAllHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

/// Single applied filter pill shown above a filtered table or workspace.
#[derive(Debug, Clone)]
pub struct AppliedFilterChip {
    pub id: SharedString,
    pub label: SharedString,
    pub value: Option<SharedString>,
    pub removable: bool,
}

impl AppliedFilterChip {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value: None,
            removable: true,
        }
    }

    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn removable(mut self, removable: bool) -> Self {
        self.removable = removable;
        self
    }
}

/// Wrapping strip of removable filter chips with optional "Clear all" trigger.
#[derive(IntoElement)]
pub struct AppliedFilterChips {
    id: ElementId,
    chips: Vec<AppliedFilterChip>,
    clear_all_label: Option<SharedString>,
    palette: Option<NeonPalette>,
    on_remove: Option<RemoveChipHandler>,
    on_clear_all: Option<ClearAllHandler>,
}

impl AppliedFilterChips {
    pub fn new(id: impl Into<ElementId>, chips: Vec<AppliedFilterChip>) -> Self {
        Self {
            id: id.into(),
            chips,
            clear_all_label: None,
            palette: None,
            on_remove: None,
            on_clear_all: None,
        }
    }

    pub fn clear_all_label(mut self, label: impl Into<SharedString>) -> Self {
        self.clear_all_label = Some(label.into());
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_remove(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_remove = Some(Rc::new(handler));
        self
    }

    pub fn on_clear_all(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_clear_all = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for AppliedFilterChips {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.chips.is_empty() {
            return div().id(self.id).test_support();
        }

        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));
        let locale = current_locale(cx);
        let removable_count = self.chips.iter().filter(|c| c.removable).count();
        let scope = Arc::new(self.id.clone());

        let mut strip = div()
            .id(self.id)
            .test_support()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));

        for chip in self.chips {
            let text_content = match chip.value {
                Some(val) if !val.is_empty() => {
                    SharedString::from(format!("{}: {}", chip.label, val))
                }
                _ => chip.label,
            };
            let chip_id = chip.id.clone();

            let mut pill = Tag::custom(p.surface_alt, p.text, p.control_border)
                .rounded(px(6.0))
                .gap(px(4.0))
                .min_h(px(28.0))
                .max_w(px(300.0))
                .pl(px(8.0))
                .pr(if chip.removable { px(2.0) } else { px(8.0) })
                .py(px(2.0))
                .text_label()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(text_content.clone()),
                );

            if chip.removable {
                let remove_handler = self.on_remove.clone();
                let hover_bg = p.selected;
                let focus_accent = p.accent;
                let remove_label = SharedString::from(I18n::format(
                    locale,
                    "position-browser",
                    "removeFilter",
                    &[("filter", text_content.to_string().into())],
                ));
                pill = pill.child(
                    div()
                        .id(SharedString::from(format!("filter-chip-remove-{chip_id}")))
                        .test_support()
                        .role(accesskit::Role::Button)
                        .aria_label(remove_label)
                        .tab_index(0)
                        .focus_visible(move |s| s.border_1().border_color(focus_accent))
                        .h_flex()
                        .items_center()
                        .justify_center()
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .child(action_icon(ActionIconName::Close, 12.0, p.muted))
                        .when_some(remove_handler, |this, cb| {
                            this.on_click(move |_, window, cx| cb(chip_id.as_ref(), window, cx))
                        }),
                );
            }

            strip = strip.child(pill);
        }

        if removable_count > 1
            && let Some(on_clear) = self.on_clear_all
        {
            let label = self
                .clear_all_label
                .unwrap_or_else(|| t(cx, "app", "filter.clearAll").into());
            let hover_color = p.text;
            let focus_accent = p.accent;
            strip = strip.child(
                div()
                    .id(ElementId::NamedChild(
                        scope,
                        "filter-chips-clear-all".into(),
                    ))
                    .test_support()
                    .role(accesskit::Role::Button)
                    .aria_label(label.clone())
                    .tab_index(0)
                    .focus_visible(move |s| s.border_1().border_color(focus_accent))
                    .px(px(6.0))
                    .py(px(4.0))
                    .text_label()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(hover_color))
                    .on_click(move |_, window, cx| on_clear(window, cx))
                    .child(label),
            );
        }

        strip
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, Render, WindowOptions, test::TestWindowExt};
    use neondojo_i18n::Locale;

    #[gpui_kit::test]
    async fn filter_chips_expose_localized_remove_aria_label_and_24px_target(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        struct ChipHost;
        impl Render for ChipHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                AppliedFilterChips::new(
                    "test-chip-strip",
                    vec![
                        AppliedFilterChip::new("raw_status_id", "Status").value("Due"),
                        AppliedFilterChip::new("raw_plan_id", "Plan").value("Blitz"),
                    ],
                )
                .on_remove(|_, _, _| {})
                .on_clear_all(|_, _| {})
            }
        }

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| ChipHost))
            })
            .expect("open filter chips window");

        cx.update_window(window, |_, window, cx| {
            crate::i18n::set_locale(Locale::En, cx);
            window.render_frame(cx);
            let remove = window.find("filter-chip-remove-raw_status_id");
            assert_eq!(remove.label(), Some("Remove filter: Status: Due"));
            let bounds = remove.bounds();
            assert!(bounds.size.width >= px(24.0) && bounds.size.height >= px(24.0));

            crate::i18n::set_locale(Locale::De, cx);
            window.render_frame(cx);
            let remove_de = window.find("filter-chip-remove-raw_status_id");
            assert_eq!(remove_de.label(), Some("Filter entfernen: Status: Due"));
        })
        .expect("assert filter chips a11y");
    }
}
