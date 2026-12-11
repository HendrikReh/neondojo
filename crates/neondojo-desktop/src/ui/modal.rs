//! NeonDojo modal and library dialog wrappers built on `gpui_kit::component::WindowExt`.
//!
//! Enforces NeonDojo's core modal invariants:
//! - Automatic focus save & restore on close (provided by `gpui-kit` `WindowState`)
//! - Stacked dialogs (confirmation over parent modal)
//! - Dynamic `ModalBusyLock`: while busy, Escape, backdrop press, and Close button
//!   are all blocked until the operation finishes
//! - Standardized `LibraryDialog` header (20px semibold title + compact 44×44 Close button)

use crate::i18n::{UiText, current_locale};
use crate::theme::{NeonPalette, NeonTheme, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
use crate::ui::icons::ActionIconName;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext, ClickEvent, CursorStyle, ElementId, Entity,
    FontWeight, Global, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{WindowExt, dialog::DialogEntrance},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo_i18n::I18n;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_MODAL_ID: AtomicU64 = AtomicU64::new(1);

/// Callback invoked when a modal dialog closes.
pub type ModalCloseCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Callback invoked when the user confirms a modal dialog (e.g. via Enter).
/// Returns `true` to close the dialog or `false` to keep it open.
pub type ModalConfirmCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static>;

/// Callback computing a modal dialog's width in logical pixels on each render frame.
pub type ModalWidthFn = Rc<dyn Fn(&Window, &App) -> f32 + 'static>;

/// Shared handle locking modal dismissal while an async mutation (import,
/// backup restore, delete, analysis start) is in flight.
///
/// Backed directly by a reactive GPUI [`Entity<bool>`] so `Root`-owned modal
/// chrome (`modal-close-button`) tracks busy transitions automatically under
/// `gpui-fast` without manual `window.refresh()` calls.
#[derive(Debug, Clone)]
pub struct ModalBusyLock(Entity<bool>);

impl ModalBusyLock {
    /// Creates a lock backed by a reactive [`Entity<bool>`].
    pub fn new_entity(busy: bool, cx: &mut App) -> Self {
        Self(cx.new(|_| busy))
    }

    /// Reads busy state while registering the backing [`Entity<bool>`] in the
    /// active render pass's entity-access log.
    pub fn is_busy_cx(&self, cx: &App) -> bool {
        *self.0.read(cx)
    }

    /// Updates busy state and notifies the backing [`Entity<bool>`] on change so
    /// `Root`-owned modal chrome repaints on the next frame without `window.refresh()`.
    pub fn set_busy_cx(&self, busy: bool, cx: &mut App) {
        self.0.update(cx, |state, cx| {
            if *state != busy {
                *state = busy;
                cx.notify();
            }
        });
    }
}

#[derive(Default)]
struct BusyDialogs(Vec<(AnyWindowHandle, Weak<ModalBusyLock>)>);

impl Global for BusyDialogs {}

pub(crate) fn has_busy_modal(window: &Window, cx: &App) -> bool {
    let handle = window.window_handle();
    cx.try_global::<BusyDialogs>().is_some_and(|dialogs| {
        dialogs.0.iter().any(|(window, busy)| {
            *window == handle && busy.upgrade().is_some_and(|busy| busy.is_busy_cx(cx))
        })
    })
}

/// Standard modal width presets matching NeonDojo's CSS modal containers.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum ModalSize {
    Compact,
    #[default]
    Standard,
    Wide,
    ExtraWide,
    Custom(f32),
}

impl ModalSize {
    pub const fn width_px(self) -> f32 {
        match self {
            Self::Compact => 420.0,
            Self::Standard => 540.0,
            Self::Wide => 740.0,
            Self::ExtraWide => 940.0,
            Self::Custom(w) => w,
        }
    }
}

/// Configuration for [`open_modal_dialog`] and [`open_library_dialog`].
#[derive(Clone)]
pub struct ModalConfig {
    pub title: UiText,
    pub subtitle: Option<UiText>,
    pub size: ModalSize,
    dynamic_width: Option<ModalWidthFn>,
    pub centered: bool,
    pub show_close_button: bool,
    pub overlay_closable: bool,
    pub keyboard_closable: bool,
    pub busy: Option<ModalBusyLock>,
    pub palette: Option<NeonPalette>,
    on_request_close: Option<ModalCloseCallback>,
    on_confirm: Option<ModalConfirmCallback>,
}

impl ModalConfig {
    pub fn new(title: impl Into<UiText>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            size: ModalSize::Standard,
            dynamic_width: None,
            centered: true,
            show_close_button: true,
            overlay_closable: true,
            keyboard_closable: true,
            busy: None,
            palette: None,
            on_request_close: None,
            on_confirm: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<UiText>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn size(mut self, size: ModalSize) -> Self {
        self.size = size;
        self
    }

    /// Computes the modal width dynamically on each frame (e.g., for dialogs
    /// containing a user-resizable pane). Overrides [`Self::size`] when set.
    pub fn dynamic_width(mut self, width_fn: impl Fn(&Window, &App) -> f32 + 'static) -> Self {
        self.dynamic_width = Some(Rc::new(width_fn));
        self
    }

    pub fn centered(mut self, centered: bool) -> Self {
        self.centered = centered;
        self
    }

    pub fn show_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    pub fn overlay_closable(mut self, closable: bool) -> Self {
        self.overlay_closable = closable;
        self
    }

    pub fn keyboard_closable(mut self, closable: bool) -> Self {
        self.keyboard_closable = closable;
        self
    }

    pub fn busy_lock(mut self, busy: ModalBusyLock) -> Self {
        self.busy = Some(busy);
        self
    }

    /// Delegate Escape, backdrop and header close to a view with unsaved edits.
    pub fn on_request_close(mut self, callback: ModalCloseCallback) -> Self {
        self.on_request_close = Some(callback);
        self
    }

    /// Explicit submit handler for dialog confirmation (Enter).
    /// Without this callback, Enter does not dismiss the modal.
    pub fn on_confirm(mut self, callback: ModalConfirmCallback) -> Self {
        self.on_confirm = Some(callback);
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }
}

/// Opens a NeonDojo modal dialog backed by `gpui-kit`'s stacked dialog manager.
///
/// The `body` and optional `footer` closures follow `WindowExt::open_dialog`'s
/// render-closure contract: create persistent `Entity` state before calling this
/// function and capture handles inside the closures.
pub fn open_modal_dialog<B, F>(
    window: &mut Window,
    cx: &mut App,
    config: ModalConfig,
    body: B,
    footer: Option<F>,
    on_close: Option<ModalCloseCallback>,
) where
    B: Fn(&mut Window, &mut App) -> AnyElement + 'static,
    F: Fn(&mut Window, &mut App) -> AnyElement + 'static,
{
    let body = Rc::new(body);
    let footer = footer.map(Rc::new);
    let modal_busy = Rc::new(
        config
            .busy
            .clone()
            .unwrap_or_else(|| ModalBusyLock::new_entity(false, cx)),
    );
    if config.busy.is_some() {
        let handle = window.window_handle();
        let open = cx.windows();
        let dialogs = cx.default_global::<BusyDialogs>();
        dialogs.0.retain(|(window, busy)| {
            busy.strong_count() > 0 && (*window == handle || open.contains(window))
        });
        // Tie registration to the dialog's build closure, even when the caller
        // keeps the underlying lock after the dialog is dismissed.
        dialogs.0.push((handle, Rc::downgrade(&modal_busy)));
    }
    let modal_seq = NEXT_MODAL_ID.fetch_add(1, Ordering::Relaxed);
    let modal_scope = Arc::new(ElementId::from(SharedString::from(format!(
        "modal-{modal_seq}"
    ))));

    window.open_dialog(cx, move |mut dialog, window, cx| {
        let palette = config
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));
        // Reading the backing Entity<bool> registers this Root render closure
        // with gpui-fast's EntityAccessLog so set_busy_cx triggers a repaint.
        let is_busy = modal_busy.is_busy_cx(cx);
        let busy = modal_busy.as_ref().clone();
        let request_close = config.on_request_close.clone();
        let allow_close = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            if busy.is_busy_cx(cx) {
                return false;
            }
            if let Some(request) = &request_close {
                request(event, window, cx);
                return false;
            }
            true
        };
        let close_header = allow_close.clone();
        let on_confirm = config.on_confirm.clone();
        let busy_for_confirm = modal_busy.as_ref().clone();
        let confirm = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            if busy_for_confirm.is_busy_cx(cx) {
                return false;
            }
            on_confirm.as_ref().is_some_and(|cb| cb(event, window, cx))
        };

        let header = div()
            .h_flex()
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .pb(px(12.0))
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .flex_1()
                    .child(
                        div()
                            .text_dialog()
                            .text_color(palette.text)
                            .child(config.title.resolve(cx)),
                    )
                    .when_some(config.subtitle.as_ref(), |this, subtitle| {
                        this.child(
                            div()
                                .text_meta()
                                .text_color(palette.muted)
                                .child(subtitle.resolve(cx)),
                        )
                    }),
            )
            .when(config.show_close_button, |this| {
                let close_tip = I18n::t(current_locale(cx), "library", "close");
                this.child(
                    ActionButton::new(ElementId::NamedChild(
                        Arc::clone(&modal_scope),
                        "modal-close-button".into(),
                    ))
                    .icon(ActionIconName::Close)
                    .tooltip(close_tip)
                    .shortcut("Escape")
                    .variant(ActionButtonVariant::Ghost)
                    .compact()
                    .palette(palette)
                    .disabled(is_busy)
                    .on_click(move |event, window, cx| {
                        if close_header(event, window, cx) {
                            window.close_dialog(cx);
                        }
                    }),
                )
            });

        let body_el = body(window, cx);
        let footer_el = footer.as_ref().map(|f| f(window, cx));
        let dialog_width = config
            .dynamic_width
            .as_ref()
            .map_or_else(|| config.size.width_px(), |f| f(window, cx));

        dialog = dialog
            .w(px(dialog_width))
            .p(px(20.0))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.border)
            .rounded(px(10.0))
            .shadow(palette.card_shadow())
            .close_button(false)
            .entrance(DialogEntrance::None)
            .keyboard(config.keyboard_closable)
            .overlay_closable(config.overlay_closable)
            .on_ok(confirm)
            .on_cancel(allow_close)
            .child(
                div()
                    .id(ElementId::NamedChild(
                        Arc::clone(&modal_scope),
                        "modal-dialog-content".into(),
                    ))
                    .test_support()
                    .role(gpui_kit::accesskit::Role::Dialog)
                    .aria_label(config.title.resolve(cx))
                    .v_flex()
                    .gap(px(16.0))
                    .child(header)
                    .child(div().v_flex().gap(px(12.0)).child(body_el)),
            );

        if config.centered {
            dialog = dialog.centered();
        }

        if let Some(footer_content) = footer_el {
            dialog = dialog.footer(
                div()
                    .h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(palette.border)
                    .child(footer_content),
            );
        }

        if let Some(close_cb) = on_close.clone() {
            dialog = dialog.on_close(move |event, window, cx| close_cb(event, window, cx));
        }

        dialog
    });
}

/// Convenience wrapper for standard library dialogs (standard width, centered,
/// NeonDojo header + footer strip).
pub fn open_library_dialog<B, F>(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<UiText>,
    busy: ModalBusyLock,
    body: B,
    footer: Option<F>,
) where
    B: Fn(&mut Window, &mut App) -> AnyElement + 'static,
    F: Fn(&mut Window, &mut App) -> AnyElement + 'static,
{
    let config = ModalConfig::new(title).busy_lock(busy);
    open_modal_dialog(window, cx, config, body, footer, None);
}

/// Shared titled section card for grouped dialog forms (`surface_alt` + `1px` border).
pub fn dialog_section_card(
    title: impl Into<SharedString>,
    badge: Option<SharedString>,
    p: NeonPalette,
) -> gpui_kit::Div {
    div()
        .v_flex()
        .gap(px(10.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(p.surface_alt)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(title.into()),
                )
                .when_some(badge, |header, text| {
                    header.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .text_meta()
                            .tabular_nums()
                            .text_color(p.muted)
                            .child(text),
                    )
                }),
        )
}

/// Shared subtle bordered card container without a section title header.
pub fn dialog_card(p: NeonPalette) -> gpui_kit::Div {
    div()
        .v_flex()
        .gap(px(8.0))
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(p.surface_alt)
        .border_1()
        .border_color(p.border)
}

/// Shared compact preset chip button (24px tall) for quick numeric/option selection.
pub fn dialog_preset_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    disabled: bool,
    p: NeonPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg, border, fg) = if disabled {
        (p.surface_alt, p.border, p.muted)
    } else if active {
        (p.selected, p.accent, p.accent)
    } else {
        (p.surface, p.control_border, p.text)
    };
    div()
        .id(id)
        .test_support()
        .h(px(24.0))
        .px(px(8.0))
        .h_flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_meta()
        .tabular_nums()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .when(disabled, |el| el.opacity(0.6).cursor(CursorStyle::Arrow))
        .when(!disabled, |el| {
            el.cursor_pointer()
                .hover(move |s| s.bg(p.selected).border_color(p.accent))
                .on_click(on_click)
        })
        .child(label.into())
}

/// Shared right-aligned dialog footer strip matching [`open_modal_dialog`]'s footer chrome.
pub fn dialog_footer_row(p: NeonPalette) -> gpui_kit::Div {
    div()
        .h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .pt(px(12.0))
        .border_t_1()
        .border_color(p.border)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        IntoElement, Render, WindowOptions,
        base::Root,
        test::{TestQueryExt, TestWindowExt},
    };

    #[gpui_kit::test]
    async fn stacked_modals_have_distinct_close_button_ids_and_localized_label(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        struct ModalHost;
        impl Render for ModalHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                div().id("modal-host-root").size_full()
            }
        }

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                    let host = cx.new(|_| ModalHost);
                    cx.new(|cx| Root::new(host, window, cx))
                })
            })
            .expect("open modal host window");

        cx.update_window(window, |_, window, cx| {
            open_modal_dialog(
                window,
                cx,
                ModalConfig::new(UiText::Literal("Parent Modal".into())),
                |_, _| div().id("parent-body").child("Parent").into_any_element(),
                None::<fn(&mut Window, &mut App) -> AnyElement>,
                None,
            );
            open_modal_dialog(
                window,
                cx,
                ModalConfig::new(UiText::Literal("Child Modal".into())),
                |_, _| div().id("child-body").child("Child").into_any_element(),
                None::<fn(&mut Window, &mut App) -> AnyElement>,
                None,
            );
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            // Both stacked modals render cleanly with distinct close button IDs and
            // localized "Close" ARIA labels (not "Done").
            let close_buttons = window.find_all_by_label("Close");
            assert!(close_buttons.len() >= 2);
            let first_id = close_buttons[0].path().last().unwrap().clone();
            let top_id = close_buttons.last().unwrap().path().last().unwrap().clone();
            assert_ne!(
                first_id, top_id,
                "stacked modals must have distinct close button ElementIds"
            );
            window.click(top_id, cx);
            window.render_frame(cx);
            assert!(
                window.has_active_dialog(cx),
                "closing top modal should leave parent modal open"
            );
            for _ in 0..3 {
                if window.find(first_id.clone()).focused() == Some(true) {
                    break;
                }
                window.press("tab", cx);
            }
            assert_eq!(window.find(first_id).focused(), Some(true));
            window.press("enter", cx);
            assert!(!window.has_active_dialog(cx));
        })
        .expect("stacked modals");
    }
}
