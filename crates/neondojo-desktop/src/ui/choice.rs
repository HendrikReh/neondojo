//! Single-choice control for filters and options.
//!
//! The options of one question sit on a shared track, so two groups in the same
//! row stay apart and a choice never looks like an action. Navigation between
//! views belongs to [`TextNavBar`](super::text_nav::TextNavBar). Options that need
//! a description each stay a vertical radio list.

use crate::theme::{CONTROL_HEIGHT, CONTROL_HEIGHT_SMALL, NeonTheme, NeonTypographyExt};
use crate::ui::icons::{ActionIconName, action_icon};
use gpui_kit::{
    App, BoxShadow, CursorStyle, ElementId, FontWeight, InteractiveElement, Interactivity,
    IntoElement, MouseButton, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, Window,
    base::{Radio as BaseRadio, RadioGroup as BaseRadioGroup, StyledExt},
    component::tooltip::Tooltip,
    div, hsla, point,
    prelude::FluentBuilder,
    px,
};
use std::rc::Rc;

type ChangeHandler = Rc<dyn Fn(&usize, &mut Window, &mut App) + 'static>;

/// Padding and border of the track around the segments.
const TRACK_INSET: f32 = 6.0;
/// Longer labels, such as player or database names, end in an ellipsis.
const MAX_LABEL_WIDTH: f32 = 240.0;

/// One option of a [`ChoiceGroup`].
pub(crate) struct Choice {
    base: BaseRadio,
    label: SharedString,
    icon: Option<ActionIconName>,
    accessibility_label: Option<SharedString>,
    tooltip: Option<SharedString>,
    disabled: bool,
    emphasized: bool,
}

impl Choice {
    pub(crate) fn new(label: impl Into<SharedString>) -> Self {
        Self {
            base: BaseRadio::new("choice"),
            label: label.into(),
            icon: None,
            accessibility_label: None,
            tooltip: None,
            disabled: false,
            emphasized: false,
        }
    }

    pub(crate) fn icon(mut self, icon: ActionIconName) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The announced name, when the visible label is a symbol or an abbreviation.
    pub(crate) fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub(crate) fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn emphasized(mut self, emphasized: bool) -> Self {
        self.emphasized = emphasized;
        self
    }
}

impl InteractiveElement for Choice {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Choice {}

impl FluentBuilder for Choice {}

impl From<&'static str> for Choice {
    fn from(label: &'static str) -> Self {
        Self::new(label)
    }
}

impl From<SharedString> for Choice {
    fn from(label: SharedString) -> Self {
        Self::new(label)
    }
}

impl From<String> for Choice {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

/// A row of mutually exclusive [`Choice`]s.
#[derive(IntoElement)]
pub(crate) struct ChoiceGroup {
    id: ElementId,
    label: Option<SharedString>,
    choices: Vec<Choice>,
    selected_index: Option<usize>,
    disabled: bool,
    small: bool,
    style: StyleRefinement,
    on_change: Option<ChangeHandler>,
}

impl ChoiceGroup {
    pub(crate) fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            choices: Vec::new(),
            selected_index: None,
            disabled: false,
            small: false,
            style: StyleRefinement::default(),
            on_change: None,
        }
    }

    /// Names the question the options answer, in front of the track and to
    /// assistive technology.
    pub(crate) fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// For dense panes such as the move history.
    pub(crate) fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub(crate) fn selected_index(mut self, index: Option<usize>) -> Self {
        self.selected_index = index;
        self
    }

    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub(crate) fn child(mut self, choice: impl Into<Choice>) -> Self {
        self.choices.push(choice.into());
        self
    }

    pub(crate) fn children(mut self, choices: impl IntoIterator<Item = impl Into<Choice>>) -> Self {
        self.choices.extend(choices.into_iter().map(Into::into));
        self
    }

    /// The owner must store the requested index and notify.
    pub(crate) fn on_change(
        mut self,
        handler: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl Styled for ChoiceGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ChoiceGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = NeonTheme::current_palette(cx);
        let total = self.choices.len();
        let clear = hsla(0.0, 0.0, 0.0, 0.0);
        let small = self.small;
        let segment_height = if small {
            CONTROL_HEIGHT_SMALL
        } else {
            CONTROL_HEIGHT
        } - TRACK_INSET;

        let segments = self.choices.into_iter().enumerate().map(|(index, choice)| {
            let selected = self.selected_index == Some(index);
            let disabled = self.disabled || choice.disabled;
            let fg = match (disabled, selected) {
                (true, _) => p.compact_disabled,
                (false, true) => p.text,
                (false, false) => p.muted,
            };
            let name = choice
                .accessibility_label
                .unwrap_or_else(|| choice.label.clone());
            choice
                .base
                .id(index)
                .checked(selected)
                .disabled(disabled)
                .accessibility_label(name)
                .set_position(index + 1, total)
                .h_flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .max_w_full()
                .min_h(px(segment_height))
                .px(px(if small { 6.0 } else { 10.0 }))
                .rounded(px(4.0))
                .border_1()
                .border_color(if !selected {
                    clear
                } else if disabled {
                    p.control_border
                } else {
                    p.accent
                })
                .bg(if selected { p.selected } else { clear })
                .text_color(fg)
                .map(|el| {
                    if small {
                        el.text_meta()
                    } else {
                        el.text_control()
                    }
                })
                // One weight for both states: selecting must not move the neighbors.
                .font_weight(if choice.emphasized {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .map(|el| {
                    if disabled {
                        el.cursor(CursorStyle::Arrow)
                    } else {
                        el.cursor_pointer()
                            .when(!selected, |el| {
                                el.hover(move |s| s.bg(p.surface).text_color(p.text))
                            })
                            .focus_visible(move |s| {
                                // The ring is drawn below the label and needs a filled face.
                                let face = if selected { p.selected } else { p.surface };
                                s.bg(face).border_color(p.accent).shadow(vec![BoxShadow {
                                    color: p.accent,
                                    offset: point(px(0.0), px(0.0)),
                                    blur_radius: px(0.0),
                                    spread_radius: px(1.0),
                                    inset: false,
                                }])
                            })
                    }
                })
                // A click must leave the workspace focused, so its shortcuts keep working.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .when_some(self.on_change.clone(), |el, on_change| {
                    el.on_change(move |_, _, window, cx| {
                        window.prevent_default();
                        on_change(&index, window, cx);
                    })
                })
                .when_some(choice.tooltip, |el, tip| {
                    el.aria_description(tip.clone())
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .when_some(choice.icon, |el, icon| {
                    el.gap(px(4.0)).child(action_icon(icon, 14.0, fg))
                })
                .child(
                    div()
                        .max_w(px(MAX_LABEL_WIDTH))
                        .truncate()
                        .child(choice.label),
                )
        });

        BaseRadioGroup::new(self.id)
            .axis(gpui_kit::Axis::Horizontal)
            .h_flex()
            .items_center()
            .flex_none()
            .max_w_full()
            .gap(px(6.0))
            .when_some(self.label, |el, label| {
                el.aria_label(label.clone()).child(
                    div()
                        .flex_none()
                        .text_label()
                        .text_color(p.muted)
                        .child(label),
                )
            })
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .min_w_0()
                    .p(px(TRACK_INSET / 2.0 - 1.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.surface_alt)
                    .children(segments),
            )
            .refine_style(&self.style)
    }
}
