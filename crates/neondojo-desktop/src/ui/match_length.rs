use gpui_kit::{
    App, FontWeight, Styled, Window,
    component::radio::{Radio, RadioGroup},
};
use neondojo_i18n::{I18n, Locale};

pub(crate) fn match_length_radios(
    id: &'static str,
    presets: &[i32],
    emphasized: &[i32],
    saved: Option<i32>,
    selected: Option<i32>,
    locale: Locale,
    on_change: impl Fn(i32, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    let mut lengths = presets.to_vec();
    // Profiles can contain any supported point count, including one outside this preset list.
    if let Some(length) = saved
        && let Err(index) = lengths.binary_search(&length)
    {
        lengths.insert(index, length);
    }
    RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(lengths.iter().position(|&length| Some(length) == selected))
        .children(lengths.iter().map(|&length| {
            let label = if length == 0 {
                I18n::t(locale, "app", "common.moneyGame").to_owned()
            } else {
                I18n::format_points(locale, i64::from(length))
            };
            let radio = Radio::from(label);
            if emphasized.contains(&length) {
                radio.font_weight(FontWeight::SEMIBOLD)
            } else {
                radio
            }
        }))
        .on_change(move |&index, window, cx| on_change(lengths[index], window, cx))
}
