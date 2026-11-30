//! Status banners, empty/error states, and engine status dot indicators.

use crate::i18n::t;
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::{ActionIconName, action_icon};
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, RenderOnce, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    Window,
    base::StyledExt,
    component::empty::{
        Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant,
        EmptyTitle,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use std::rc::Rc;
use std::sync::Arc;

type BannerActionHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Semantic tone for [`StatusBanner`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Error,
    Success,
    Warning,
    #[default]
    Info,
}

/// Inline status banner supporting optional Retry and Dismiss actions.
#[derive(IntoElement)]
pub struct StatusBanner {
    id: ElementId,
    kind: BannerKind,
    title: Option<SharedString>,
    message: SharedString,
    retry_label: Option<SharedString>,
    palette: Option<NeonPalette>,
    on_retry: Option<BannerActionHandler>,
    on_dismiss: Option<BannerActionHandler>,
}

impl StatusBanner {
    pub fn new(
        id: impl Into<ElementId>,
        kind: BannerKind,
        message: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            title: None,
            message: message.into(),
            retry_label: None,
            palette: None,
            on_retry: None,
            on_dismiss: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_retry(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.retry_label = Some(label.into());
        self.on_retry = Some(Rc::new(handler));
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for StatusBanner {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));

        let (bg, fg, border, icon) = match self.kind {
            BannerKind::Error => (
                p.danger_bg,
                p.danger_text,
                p.danger_border,
                ActionIconName::Warning,
            ),
            BannerKind::Success => (
                p.success_bg,
                p.success_text,
                p.border,
                ActionIconName::Confirm,
            ),
            BannerKind::Warning => (
                p.warning_bg,
                p.warning_text,
                p.border,
                ActionIconName::Warning,
            ),
            BannerKind::Info => (p.selected, p.text, p.border, ActionIconName::Help),
        };

        let scope = Arc::new(self.id.clone());
        let dismiss_label = if self.kind == BannerKind::Error {
            t(cx, "app", "app.closeError")
        } else {
            t(cx, "app", "app.closeNotice")
        };

        div()
            .id(self.id)
            .test_support()
            .role(if self.kind == BannerKind::Error {
                gpui_kit::accesskit::Role::Alert
            } else {
                gpui_kit::accesskit::Role::Status
            })
            .aria_label(self.message.clone())
            .h_flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .text_color(fg)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_1()
                    .min_w(px(0.0))
                    .child(action_icon(icon, 16.0, fg))
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .when_some(self.title, |this, title| {
                                this.child(
                                    div()
                                        .text_label()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                            })
                            .child(div().text_body().child(self.message)),
                    ),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .when_some(self.on_retry, |this, handler| {
                        let label = self
                            .retry_label
                            .unwrap_or_else(|| t(cx, "workspace", "retry").into());
                        this.child(
                            ActionButton::new(ElementId::NamedChild(
                                Arc::clone(&scope),
                                "banner-retry".into(),
                            ))
                            .label(label)
                            .icon(ActionIconName::Refresh)
                            .palette(p)
                            .on_click(move |event, window, cx| handler(event, window, cx)),
                        )
                    })
                    .when_some(self.on_dismiss, |this, handler| {
                        this.child(
                            ActionButton::new(ElementId::NamedChild(
                                Arc::clone(&scope),
                                "banner-dismiss".into(),
                            ))
                            .icon(ActionIconName::Close)
                            .tooltip(dismiss_label)
                            .variant(ActionButtonVariant::Ghost)
                            .dense_nav()
                            .palette(p)
                            .on_click(move |event, window, cx| handler(event, window, cx)),
                        )
                    }),
            )
    }
}

/// Centered empty or placeholder panel with optional icon and action slot.
#[derive(IntoElement)]
pub struct EmptyState {
    id: ElementId,
    icon: Option<ActionIconName>,
    title: SharedString,
    description: SharedString,
    action: Option<AnyElement>,
    palette: Option<NeonPalette>,
}

impl EmptyState {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            icon: None,
            title: title.into(),
            description: description.into(),
            action: None,
            palette: None,
        }
    }

    pub fn icon(mut self, icon: ActionIconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));

        let mut header = EmptyHeader::new()
            .max_w(px(480.0))
            .gap(px(10.0))
            .title(
                EmptyTitle::new()
                    .text_subject()
                    .text_color(p.text)
                    .child(self.title),
            )
            .description(
                EmptyDescription::new()
                    .text_body()
                    .text_color(p.muted)
                    .child(self.description),
            );
        if let Some(icon) = self.icon {
            header = header.media(
                EmptyMedia::new()
                    .with_variant(EmptyMediaVariant::Icon)
                    .w(px(44.0))
                    .h(px(44.0))
                    .rounded(px(10.0))
                    .bg(p.surface_alt)
                    .mb(px(0.0))
                    .child(action_icon(icon, 20.0, p.muted)),
            );
        }

        let mut empty = Empty::new()
            .gap(px(10.0))
            .p(px(32.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .header(header);
        if let Some(action) = self.action {
            empty = empty.content(EmptyContent::new().pt(px(6.0)).child(action));
        }

        div().id(self.id).test_support().w_full().child(empty)
    }
}

/// Health status of a local analysis/play engine shown in the shell footer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum EngineHealth {
    #[default]
    Ready,
    Busy,
    Warning,
    Unavailable,
}

/// Compact 6px status dot + engine status label for the footer bar.
#[derive(IntoElement)]
pub struct EngineStatusDot {
    id: ElementId,
    health: EngineHealth,
    label: SharedString,
    palette: Option<NeonPalette>,
}

impl EngineStatusDot {
    pub fn new(
        id: impl Into<ElementId>,
        health: EngineHealth,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            health,
            label: label.into(),
            palette: None,
        }
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }
}

impl RenderOnce for EngineStatusDot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));
        let dot_color = match self.health {
            EngineHealth::Ready => p.success_text,
            EngineHealth::Busy => p.accent,
            EngineHealth::Warning => p.warning_text,
            EngineHealth::Unavailable => p.danger_text,
        };

        div()
            .id(self.id)
            .test_support()
            .h_flex()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_color))
            .child(div().text_meta().text_color(p.muted).child(self.label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, Render, WindowOptions, test::TestWindowExt};

    #[gpui_kit::test]
    async fn stacked_banners_have_distinct_retry_and_dismiss_ids(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        struct StackedBanners;
        impl Render for StackedBanners {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                div()
                    .v_flex()
                    .gap(px(8.0))
                    .child(
                        StatusBanner::new("banner-alpha", BannerKind::Error, "Alpha failed")
                            .on_retry("Retry A", |_, _, _| {})
                            .on_dismiss(|_, _, _| {}),
                    )
                    .child(
                        StatusBanner::new("banner-beta", BannerKind::Warning, "Beta warning")
                            .on_retry("Retry B", |_, _, _| {})
                            .on_dismiss(|_, _, _| {}),
                    )
            }
        }

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| StackedBanners)
                })
            })
            .expect("open banners window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let alpha_retry =
                ElementId::NamedChild(Arc::new("banner-alpha".into()), "banner-retry".into());
            let beta_retry =
                ElementId::NamedChild(Arc::new("banner-beta".into()), "banner-retry".into());
            let alpha_dismiss =
                ElementId::NamedChild(Arc::new("banner-alpha".into()), "banner-dismiss".into());
            let beta_dismiss =
                ElementId::NamedChild(Arc::new("banner-beta".into()), "banner-dismiss".into());

            assert!(window.find(alpha_retry).visible());
            assert!(window.find(beta_retry).visible());
            assert_eq!(window.find(alpha_dismiss).label(), Some("Dismiss error"));
            assert_eq!(window.find(beta_dismiss).label(), Some("Dismiss notice"));
        })
        .expect("assert stacked banners");
    }
}
