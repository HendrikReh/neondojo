//! Localized play mode choices for Settings, New Match, and the live match bar.

use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::choice::{Choice, ChoiceGroup};
use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, TestSupportExt, Window,
    base::StyledExt,
    component::radio::{Radio, RadioGroup},
    div, px,
};
use neondojo::play::PlayMode;
use neondojo_i18n::{I18n, Locale};

pub const PLAY_MODES: &[(PlayMode, &str, &str)] = &[
    (PlayMode::Competition, "competition", "competitionHelp"),
    (PlayMode::Training, "training", "trainingHelp"),
    (PlayMode::Coach, "coach", "coachHelp"),
    (PlayMode::Tutor, "tutor", "tutorHelp"),
];

#[derive(Clone, Copy)]
pub(crate) enum ModeDescriptions {
    LabelsOnly,
    Selected,
    All,
}

pub(crate) fn play_mode_radios(
    id: &'static str,
    selected: PlayMode,
    descriptions: ModeDescriptions,
    locale: Locale,
    palette: NeonPalette,
    disabled: bool,
    on_change: impl Fn(PlayMode, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let selected_index = PLAY_MODES.iter().position(|&(mode, _, _)| mode == selected);
    let help = |key: &'static str| {
        div()
            .id(key)
            .test_support()
            .text_meta()
            .text_color(palette.muted)
            .child(I18n::t(locale, "play-mode", key))
    };
    let on_index = move |&index: &usize, window: &mut Window, cx: &mut App| {
        on_change(PLAY_MODES[index].0, window, cx)
    };
    if matches!(descriptions, ModeDescriptions::All) {
        return RadioGroup::vertical(id)
            .flex_none()
            .selected_index(selected_index)
            .children(PLAY_MODES.iter().map(|&(_, key, help_key)| {
                // Kit gives the label column the full row width. Reserve the indicator and gap
                // so long descriptions wrap inside the clickable row.
                Radio::new(key)
                    .label(I18n::t(locale, "play-mode", key))
                    .aria_description(I18n::t(locale, "play-mode", help_key))
                    .w_full()
                    .child(help(help_key).mr_6())
            }))
            .disabled(disabled)
            .on_change(on_index)
            .into_any_element();
    }
    let group = ChoiceGroup::new(id)
        .selected_index(selected_index)
        .children(PLAY_MODES.iter().map(|&(_, key, help_key)| {
            let help = I18n::t(locale, "play-mode", help_key);
            Choice::new(I18n::t(locale, "play-mode", key))
                .aria_description(help)
                .tooltip(help)
        }))
        .disabled(disabled)
        .on_change(on_index);
    match descriptions {
        ModeDescriptions::Selected => div()
            .v_flex()
            .gap(px(8.0))
            .child(group)
            .children(selected_index.map(|index| help(PLAY_MODES[index].2)))
            .into_any_element(),
        _ => group.into_any_element(),
    }
}
