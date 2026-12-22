//! Unified NeonDojo action button.
//!
//! Preserves exact hit-target sizes (`32×32` compact icon buttons, `26×26` dense
//! Analysis navigation buttons), outlined vs solid danger variants, inline
//! monospace keycap badges, automatic `(Shortcut)` tooltip suffixes, and
//! high-legibility disabled compact icon tinting.

use crate::theme::{
    CONTROL_HEIGHT, DENSE_BOARD_NAV_BUTTON_SIZE, FONT_MONO_FAMILY, FONT_SIZE_META, NeonPalette,
    NeonTheme, NeonTypographyExt, ResolvedMode,
};
use crate::ui::icons::{ActionIconName, DEFAULT_ACTION_ICON_SIZE, action_icon};
use gpui_kit::{
    App, ClickEvent, CursorStyle, ElementId, Focusable, FontWeight, InteractiveElement,
    IntoElement, Keystroke, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, accesskit,
    base::{Button as BaseButton, StyledExt},
    component::{WindowExt, kbd::Kbd, tooltip::Tooltip},
    div,
    prelude::FluentBuilder,
    px,
};
use std::rc::Rc;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Visual emphasis variants for [`ActionButton`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ActionButtonVariant {
    #[default]
    Default,
    Primary,
    /// Outlined danger button (`danger_text` + `danger_border` on `surface`).
    Danger,
    /// High-emphasis filled destructive confirmation (`danger_button` bg + white text).
    DangerSolid,
    /// Borderless quiet toolbar trigger.
    Ghost,
}

/// Density & hit-target presets.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ActionButtonSize {
    /// Standard button with text label and optional icon / keycap badge.
    #[default]
    Regular,
    /// Icon-only action button, as high as a labelled one (`docs/design/action-icons-proposal.md`).
    Compact,
    /// Dense `26×26` board navigation control in desktop Analysis.
    DenseNav,
}

/// Parses a NeonDojo `+`-delimited shortcut string (e.g. `"Cmd+Shift+C"`,
/// `"Escape"`, `"ArrowLeft"`) into a GPUI [`Keystroke`] for [`Kbd`].
fn parse_shortcut_keystroke(shortcut: &str) -> Option<Keystroke> {
    let trimmed = shortcut.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut modifiers = gpui_kit::Modifiers::default();
    let mut key: Option<String> = None;
    for part in trimmed.split('+') {
        let token = part.trim().to_ascii_lowercase();
        match token.as_str() {
            "cmd" | "meta" | "super" => modifiers.platform = true,
            "ctrl" | "control" => modifiers.control = true,
            "alt" | "option" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "return" => key = Some("enter".to_owned()),
            "esc" => key = Some("escape".to_owned()),
            "arrowleft" => key = Some("left".to_owned()),
            "arrowright" => key = Some("right".to_owned()),
            "arrowup" => key = Some("up".to_owned()),
            "arrowdown" => key = Some("down".to_owned()),
            "" => {}
            other => key = Some(other.to_owned()),
        }
    }
    Some(Keystroke {
        modifiers,
        key: key?,
        key_char: None,
    })
}

/// Formats a shortcut label into compact macOS-friendly keycap glyphs.
pub fn format_shortcut_keycap(shortcut: &str) -> String {
    let trimmed = shortcut.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    let mut out = String::new();
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "enter" | "return" => out.push('↵'),
            "escape" | "esc" => out.push_str("Esc"),
            "shift" => out.push('⇧'),
            "cmd" | "meta" | "super" => out.push('⌘'),
            "alt" | "option" => out.push('⌥'),
            "ctrl" | "control" => out.push('⌃'),
            "arrowleft" | "left" => out.push('←'),
            "arrowright" | "right" => out.push('→'),
            "arrowup" | "up" => out.push('↑'),
            "arrowdown" | "down" => out.push('↓'),
            "space" => out.push_str("Space"),
            _ => out.push_str(part),
        }
    }
    out
}

/// Appends `(Shortcut)` to a tooltip/label when a shortcut is configured and
/// not already mentioned inside the tooltip text.
pub fn compose_action_tooltip(
    label: Option<&str>,
    tooltip: Option<&str>,
    shortcut: Option<&str>,
) -> Option<String> {
    let base = tooltip
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| label.map(str::trim).filter(|s| !s.is_empty()))?;
    let Some(shortcut) = shortcut.map(str::trim).filter(|s| !s.is_empty()) else {
        return Some(base.to_string());
    };
    let keycap = format_shortcut_keycap(shortcut);
    if base.contains(shortcut) || (!keycap.is_empty() && base.contains(&keycap)) {
        Some(base.to_string())
    } else {
        Some(format!("{base} ({keycap})"))
    }
}

/// Styled NeonDojo action button supporting regular, compact (`32×32`), and
/// dense (`26×26`) presentations.
#[derive(IntoElement)]
pub struct ActionButton {
    id: ElementId,
    label: Option<SharedString>,
    wrap_label: bool,
    max_label_width: Option<f32>,
    icon: Option<ActionIconName>,
    tooltip: Option<SharedString>,
    shortcut: Option<SharedString>,
    variant: ActionButtonVariant,
    size: ActionButtonSize,
    tab_stop: bool,
    active: bool,
    toggle: bool,
    disabled: bool,
    palette: Option<NeonPalette>,
    on_click: Option<ClickHandler>,
}

impl ActionButton {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            wrap_label: false,
            max_label_width: None,
            icon: None,
            tooltip: None,
            shortcut: None,
            variant: ActionButtonVariant::Default,
            size: ActionButtonSize::Regular,
            tab_stop: true,
            active: false,
            toggle: false,
            disabled: false,
            palette: None,
            on_click: None,
        }
    }

    pub fn tab_stop(mut self) -> Self {
        self.tab_stop = true;
        self
    }

    pub fn no_tab_stop(mut self) -> Self {
        self.tab_stop = false;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: ActionIconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn wrap_label(mut self) -> Self {
        self.wrap_label = true;
        self
    }

    /// Cuts off labels of unpredictable length, so a loaded name cannot push the
    /// neighbors onto another row. Give the full text as the tooltip.
    pub fn max_label_width(mut self, width: f32) -> Self {
        self.max_label_width = Some(width);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn variant(mut self, variant: ActionButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(mut self) -> Self {
        self.variant = ActionButtonVariant::Primary;
        self
    }

    pub fn danger(mut self) -> Self {
        self.variant = ActionButtonVariant::Danger;
        self
    }

    pub fn danger_solid(mut self) -> Self {
        self.variant = ActionButtonVariant::DangerSolid;
        self
    }

    pub fn ghost(mut self) -> Self {
        self.variant = ActionButtonVariant::Ghost;
        self
    }

    pub fn size(mut self, size: ActionButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn compact(mut self) -> Self {
        self.size = ActionButtonSize::Compact;
        self
    }

    pub fn dense_nav(mut self) -> Self {
        self.size = ActionButtonSize::DenseNav;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Shows or hides something, or switches a mode, and stays on until clicked
    /// again. Reads as quiet text while off, so it is not taken for an action.
    pub fn toggle(mut self, on: bool) -> Self {
        self.toggle = true;
        self.active = on;
        self.variant = ActionButtonVariant::Ghost;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn palette(mut self, palette: NeonPalette) -> Self {
        self.palette = Some(palette);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl gpui_kit::base::Selectable for ActionButton {
    fn selected(mut self, selected: bool) -> Self {
        self.active = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.active
    }
}

impl RenderOnce for ActionButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self
            .palette
            .unwrap_or_else(|| NeonTheme::current_palette(cx));
        let is_icon_only = matches!(
            self.size,
            ActionButtonSize::Compact | ActionButtonSize::DenseNav
        );
        debug_assert!(
            !is_icon_only || self.icon.is_some(),
            "icon-only ActionButton ({:?}) requires .icon(...)",
            self.id
        );

        let (bg, fg, border_color, hover_bg, hover_border): (
            gpui_kit::Background,
            gpui_kit::Hsla,
            gpui_kit::Hsla,
            gpui_kit::Background,
            gpui_kit::Hsla,
        ) = match self.variant {
            ActionButtonVariant::Default => {
                if self.active {
                    (
                        p.selected.into(),
                        p.accent,
                        p.accent,
                        p.selected.into(),
                        p.accent,
                    )
                } else {
                    (
                        p.surface_alt.into(),
                        p.text,
                        p.border_strong,
                        p.selected.into(),
                        p.control_border,
                    )
                }
            }
            ActionButtonVariant::Primary => (
                p.primary_button_bg(),
                p.accent_text,
                p.accent,
                p.primary_button_hover_bg(),
                p.accent_hover,
            ),
            ActionButtonVariant::Danger => (
                p.surface.into(),
                p.danger_text,
                p.danger_border,
                p.danger_bg.into(),
                p.danger_text,
            ),
            ActionButtonVariant::DangerSolid => (
                p.danger_button.into(),
                p.danger_button_text,
                p.danger_button,
                p.danger_button_hover.into(),
                p.danger_button_hover,
            ),
            ActionButtonVariant::Ghost => {
                if self.active {
                    (
                        p.selected.into(),
                        p.accent,
                        p.accent,
                        p.selected.into(),
                        p.accent,
                    )
                } else {
                    (
                        gpui_kit::hsla(0.0, 0.0, 0.0, 0.0).into(),
                        p.muted,
                        gpui_kit::hsla(0.0, 0.0, 0.0, 0.0),
                        p.surface_alt.into(),
                        p.control_border,
                    )
                }
            }
        };

        let effective_fg = if self.disabled {
            if is_icon_only {
                // Keep disabled compact icons legible rather than washed-out opacity.
                p.compact_disabled
            } else {
                p.muted
            }
        } else {
            fg
        };

        let effective_bg = if self.disabled && !matches!(self.variant, ActionButtonVariant::Ghost) {
            p.surface_alt.into()
        } else {
            bg
        };

        let effective_border = if self.disabled {
            // A quiet button must not gain a frame by becoming unavailable.
            if matches!(self.variant, ActionButtonVariant::Ghost) && !self.active {
                border_color
            } else {
                p.border
            }
        } else {
            border_color
        };

        let icon_px = match self.size {
            ActionButtonSize::Regular => 16.0,
            ActionButtonSize::Compact => DEFAULT_ACTION_ICON_SIZE,
            ActionButtonSize::DenseNav => 16.0,
        };

        let tooltip_text = compose_action_tooltip(
            self.label.as_deref(),
            self.tooltip.as_deref(),
            self.shortcut.as_deref(),
        );

        let keycap_text = if !is_icon_only {
            self.shortcut
                .as_deref()
                .map(format_shortcut_keycap)
                .filter(|k| !k.is_empty())
        } else {
            None
        };

        let aria_label = self.label.clone().or_else(|| self.tooltip.clone());
        // Avoid repeating the accessible label as a description (prevents double VoiceOver speech).
        let aria_description = match (&self.label, &self.tooltip) {
            (Some(label), Some(tip)) if label != tip => Some(tip.clone()),
            _ => None,
        };
        let aria_shortcuts = self
            .shortcut
            .as_deref()
            .map(format_shortcut_keycap)
            .filter(|k| !k.is_empty());

        let button_focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();

        let mut el = BaseButton::new(self.id)
            .key_context(crate::keybindings::CTX_ACTION_BUTTON)
            .disabled(self.disabled)
            .selected(self.active)
            .tab_stop(self.tab_stop)
            .track_focus(&button_focus)
            .when_some(aria_label, |el, label| el.accessibility_label(label))
            .when_some(aria_description, |el, desc| el.aria_description(desc))
            .when_some(aria_shortcuts, |el, keys| el.aria_keyshortcuts(keys))
            .when(self.active || self.toggle, |el| {
                el.aria_toggled(if self.active {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                })
            })
            .h_flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(effective_border)
            .bg(effective_bg)
            .text_color(effective_fg)
            .text_control()
            .font_weight(FontWeight::MEDIUM)
            .flex_shrink_0()
            .when(self.wrap_label, |el| el.flex_1().min_w_0());

        el = match self.size {
            ActionButtonSize::Regular => el.min_h(px(CONTROL_HEIGHT)).px(px(10.0)).py(px(5.0)),
            ActionButtonSize::Compact => el.w(px(CONTROL_HEIGHT)).h(px(CONTROL_HEIGHT)),
            ActionButtonSize::DenseNav => el
                .w(px(DENSE_BOARD_NAV_BUTTON_SIZE))
                .h(px(DENSE_BOARD_NAV_BUTTON_SIZE)),
        };

        if self.disabled {
            el = el.cursor(CursorStyle::Arrow);
            if !is_icon_only {
                el = el.opacity(0.62);
            }
        } else {
            let high_contrast_ring = matches!(
                self.variant,
                ActionButtonVariant::Primary | ActionButtonVariant::DangerSolid
            );
            el = el
                .focus_visible(move |style| {
                    if high_contrast_ring {
                        style
                            .border_2()
                            .border_color(p.surface)
                            .shadow(vec![gpui_kit::BoxShadow {
                                color: p.text,
                                offset: gpui_kit::point(px(0.0), px(0.0)),
                                blur_radius: px(0.0),
                                spread_radius: px(2.0),
                                inset: false,
                            }])
                    } else {
                        style.border_2().border_color(p.accent)
                    }
                })
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg).border_color(hover_border));
            if let Some(handler) = self.on_click {
                let focus_after_click = button_focus.clone();
                el = el.on_click(move |event, window, cx| {
                    handler(event, window, cx);
                    // On mouse clicks, if the handler did not intentionally move focus
                    // (e.g. into a dialog or text input) and no modal is open, restore
                    // focus to the active workspace (or AppShell when the workspace has
                    // no dedicated shortcut handle) without triggering parent notify().
                    if !event.is_keyboard()
                        && !window.has_active_dialog(cx)
                        && (focus_after_click.is_focused(window) || window.focused(cx).is_none())
                        && let Some(root) = window.root::<gpui_kit::base::Root>().flatten()
                        && let Ok(shell) = root
                            .read(cx)
                            .view()
                            .clone()
                            .downcast::<crate::shell::AppShell>()
                    {
                        let target = {
                            let shell_ref = shell.read(cx);
                            shell_ref
                                .active_workspace_focus_handle(cx)
                                .unwrap_or_else(|| shell_ref.focus_handle(cx))
                        };
                        window.focus(&target, cx);
                    }
                });
            }
        }

        if let Some(icon_name) = self.icon {
            el = el.child(action_icon(icon_name, icon_px, effective_fg));
        }

        if !is_icon_only {
            if let Some(label) = self.label {
                el = if self.wrap_label {
                    el.child(div().flex_1().min_w_0().whitespace_normal().child(label))
                } else if let Some(width) = self.max_label_width {
                    el.child(div().max_w(px(width)).truncate().child(label))
                } else {
                    el.child(label)
                };
            }
            if let Some(keycap) = keycap_text {
                let (kbd_bg, kbd_border, kbd_fg) =
                    if matches!(self.variant, ActionButtonVariant::Primary) && !self.disabled {
                        match p.mode {
                            ResolvedMode::Light => (
                                // Darkened wash keeps white 11px keycap text >= 4.5:1 (SC 1.4.3).
                                gpui_kit::hsla(0.0, 0.0, 0.0, 0.18),
                                gpui_kit::hsla(0.0, 0.0, 1.0, 0.30),
                                p.accent_text,
                            ),
                            ResolvedMode::Dark => (
                                gpui_kit::hsla(0.0, 0.0, 1.0, 0.16),
                                gpui_kit::hsla(0.0, 0.0, 0.0, 0.24),
                                p.accent_text,
                            ),
                        }
                    } else {
                        (p.surface_alt, p.control_border, p.muted)
                    };
                if let Some(stroke) = self.shortcut.as_deref().and_then(parse_shortcut_keystroke) {
                    el = el.child(
                        Kbd::new(stroke)
                            .font_family(FONT_MONO_FAMILY)
                            .text_size(px(FONT_SIZE_META))
                            .line_height(px(14.0))
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(kbd_border)
                            .bg(kbd_bg)
                            .text_color(kbd_fg),
                    );
                } else {
                    el = el.child(
                        div()
                            .font_family(FONT_MONO_FAMILY)
                            .text_size(px(FONT_SIZE_META))
                            .line_height(px(14.0))
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(kbd_border)
                            .bg(kbd_bg)
                            .text_color(kbd_fg)
                            .child(keycap),
                    );
                }
            }
        }

        el.when_some(tooltip_text, |this, text| {
            this.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_shortcut_keycaps_consistently() {
        assert_eq!(format_shortcut_keycap("Enter"), "↵");
        assert_eq!(format_shortcut_keycap("Escape"), "Esc");
        assert_eq!(format_shortcut_keycap("Shift+E"), "⇧E");
        assert_eq!(format_shortcut_keycap("Cmd+,"), "⌘,");
        assert_eq!(format_shortcut_keycap("ArrowLeft"), "←");
    }

    #[test]
    fn appends_shortcut_suffix_without_duplication() {
        assert_eq!(
            compose_action_tooltip(Some("Settings"), None, Some("Cmd+,")).as_deref(),
            Some("Settings (⌘,)")
        );
        assert_eq!(
            compose_action_tooltip(Some("Next Error"), Some("Next Error (E)"), Some("E"))
                .as_deref(),
            Some("Next Error (E)")
        );
        assert_eq!(
            compose_action_tooltip(Some("Close"), None, None).as_deref(),
            Some("Close")
        );
    }

    #[gpui_kit::test]
    async fn keyboard_tab_enter_and_space_activate_action_button(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext, Render, WindowOptions, test::TestWindowExt};
        use std::cell::Cell;

        let clicks = Rc::new(Cell::new(0usize));
        let disabled_clicks = Rc::new(Cell::new(0usize));

        struct ButtonHost {
            clicks: Rc<Cell<usize>>,
            disabled_clicks: Rc<Cell<usize>>,
        }
        impl Render for ButtonHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                let clicks = Rc::clone(&self.clicks);
                let disabled_clicks = Rc::clone(&self.disabled_clicks);
                div()
                    .h_flex()
                    .gap(px(8.0))
                    .child(
                        ActionButton::new("kb-enabled-btn")
                            .label("Run")
                            .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                    )
                    .child(
                        ActionButton::new("kb-disabled-btn")
                            .label("Blocked")
                            .disabled(true)
                            .on_click(move |_, _, _| {
                                disabled_clicks.set(disabled_clicks.get() + 1);
                            }),
                    )
            }
        }

        let (window, _) = cx
            .update(|cx| {
                gpui_kit::init(cx);
                crate::configure_app(Default::default(), false, cx);
                let clicks_for_host = Rc::clone(&clicks);
                let disabled_for_host = Rc::clone(&disabled_clicks);
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| ButtonHost {
                        clicks: clicks_for_host,
                        disabled_clicks: disabled_for_host,
                    })
                })
            })
            .expect("open button test window");

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.focus_next(cx);
            window.render_frame(cx);
            window.press("enter", cx);
            window.press("space", cx);
            window.render_frame(cx);
        })
        .expect("keyboard activate ActionButton");

        assert_eq!(
            clicks.get(),
            2,
            "Enter and Space must activate focused ActionButton"
        );
        assert_eq!(disabled_clicks.get(), 0);
    }
}
