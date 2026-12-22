//! Shared NeonDojo UI primitives and component wrappers.

pub mod action_button;
pub mod banners;
pub mod chart;
pub(crate) mod checker_color;
pub(crate) mod choice;
pub mod decimal_input;
pub(crate) mod deck_picker;
pub(crate) mod destination_picker;
pub mod drop_zone;
pub(crate) mod engine_choices;
pub mod filter_chips;
pub mod icons;
pub(crate) mod match_export;
pub(crate) mod match_length;
pub mod modal;
pub(crate) mod modal_task;
pub mod pagination;
pub(crate) mod play_mode;
pub(crate) mod player_aliases;
pub(crate) mod radio_navigation;
pub(crate) mod searchable_select;
pub mod splitter;
pub mod table;
pub(crate) mod tags;
pub mod text_nav;
pub(crate) mod wire;

use crate::theme::{CONTROL_HEIGHT, NeonTypographyExt, TABLE_CHECKBOX_TARGET_SIZE};
use crate::ui::choice::{Choice, ChoiceGroup};
use gpui_kit::{
    App, Context, ElementId, SharedString, Styled, Window,
    component::{
        Sizable,
        button::{Toggle, ToggleVariants},
        checkbox::Checkbox,
    },
    px,
};
use uuid::Uuid;

pub(crate) fn table_checkbox(id: impl Into<ElementId>) -> Checkbox {
    Checkbox::new(id)
        .large()
        .size(px(TABLE_CHECKBOX_TARGET_SIZE))
        .items_center()
        .justify_center()
}

/// A missing filter value is the explicit first choice ("Any") in each group.
pub(crate) fn filter_radios<T: Copy + PartialEq + 'static>(
    id: &'static str,
    values: &[T],
    selected: Option<T>,
    any_label: &'static str,
    label: impl Fn(T) -> SharedString,
    on_change: impl Fn(&Option<T>, &mut Window, &mut App) + 'static,
) -> ChoiceGroup {
    let choices: Vec<_> = std::iter::once(None)
        .chain(values.iter().copied().map(Some))
        .collect();
    ChoiceGroup::new(id)
        .flex_none()
        .selected_index(choices.iter().position(|&choice| choice == selected))
        .children(
            choices
                .iter()
                .map(|choice| choice.map_or_else(|| any_label.into(), &label)),
        )
        .on_change(move |&index, window, cx| on_change(&choices[index], window, cx))
}

pub(crate) fn radios_by_id<V: 'static, R: Into<Choice>>(
    id: &'static str,
    choices: impl IntoIterator<Item = (Uuid, R)>,
    selected: Option<Uuid>,
    on_select: fn(&mut V, Uuid, &mut Window, &mut Context<V>),
    cx: &Context<V>,
) -> ChoiceGroup {
    let (ids, radios): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    ChoiceGroup::new(id)
        .flex_none()
        .max_w_full()
        .selected_index(ids.iter().position(|&id| Some(id) == selected))
        .children(radios)
        .on_change(cx.listener(move |view, &index: &usize, window, cx| {
            on_select(view, ids[index], window, cx);
            cx.notify();
        }))
}

pub(crate) fn disclosure_toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    open: bool,
) -> Toggle {
    use icons::ActionIconName::{Collapse, Expand};
    panel_toggle(id, label, Some(if open { Collapse } else { Expand }), open)
}

pub(crate) fn panel_toggle(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<icons::ActionIconName>,
    open: bool,
) -> Toggle {
    let label = label.into();
    let mut toggle = Toggle::new(id)
        .outline()
        .checked(open)
        .h(px(CONTROL_HEIGHT))
        .text_control()
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .tooltip(label.clone());
    if let Some(icon) = icon {
        toggle = toggle.icon(icon).gap_1();
    }
    toggle.label(label)
}
