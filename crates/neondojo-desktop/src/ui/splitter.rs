//! Accessible vertical pane splitter wrapping `gpui_kit::component::resizable::resize_handle`.
//!
//! Preserves keyboard accessibility (`tab_stop(true)`, `Role::Splitter`,
//! `CTX_SPLITTER`, keyboard resize actions, double-click reset) while using
//! `gpui-kit`'s `resize_handle` directly (so mouse events land on the handle)
//! and painting the divider with WCAG 2.1 `control_border` contrast.

use crate::keybindings::CTX_SPLITTER;
use crate::theme::NeonPalette;
use gpui_kit::{
    Axis, ElementId, EmptyView, FocusHandle, InteractiveElement, IntoElement, SharedString,
    StatefulInteractiveElement, Styled, accesskit,
    component::resizable::{ResizeHandle, resize_handle},
    div, px,
};
use std::rc::Rc;

/// Creates a focusable vertical pane splitter backed directly by `gpui-kit`'s
/// `resize_handle` painted with `p.control_border` (or `p.accent` while active).
pub fn vertical_splitter(
    id: impl Into<ElementId>,
    focus: &FocusHandle,
    aria_label: impl Into<SharedString>,
    _width_px: f32,
    active: bool,
    p: NeonPalette,
) -> ResizeHandle<(), EmptyView> {
    let line_color = if active { p.accent } else { p.control_border };
    resize_handle::<(), EmptyView>(id, Axis::Horizontal)
        .with_appearance(Rc::new(move |handle_ctx, _window, _cx| {
            let color = if handle_ctx.is_active() {
                p.accent
            } else {
                line_color
            };
            Some(
                div()
                    .flex_none()
                    .w(px(2.0))
                    .h_full()
                    .rounded(px(1.0))
                    .bg(color)
                    .into_any_element(),
            )
        }))
        .role(accesskit::Role::Splitter)
        .aria_orientation(accesskit::Orientation::Vertical)
        .aria_label(aria_label.into())
        .key_context(CTX_SPLITTER)
        .track_focus(&focus.clone().tab_stop(true))
        .tab_index(0)
}
