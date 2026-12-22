use crate::ui::choice::ChoiceGroup;
use gpui_kit::{App, Styled, Window};
use neondojo_i18n::{I18n, Locale};

pub(crate) fn checker_color_radios(
    id: &'static str,
    selected: Option<i32>,
    locale: Locale,
    on_change: impl Fn(i32, &mut Window, &mut App) + 'static,
) -> ChoiceGroup {
    let colors = [(0, "white"), (1, "black")];
    ChoiceGroup::new(id)
        .flex_none()
        .selected_index(colors.iter().position(|&(side, _)| Some(side) == selected))
        .children(colors.map(|(_, key)| I18n::t(locale, "play", key)))
        .on_change(move |&index, window, cx| on_change(colors[index].0, window, cx))
}
