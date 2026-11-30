//! Settings → General section (`GeneralSettingsSection.tsx` & `MyPlayerProfileSetting.tsx`).
//!
//! Covers app language (`Deutsch` / `English`, applied on Apply), default player
//! name for future games, and the Library "My player profile" virtual profile
//! picker (Save Destination 3).

use crate::i18n::current_locale;
use crate::settings::draft_guard::{SettingsDraft, config_locale_to_locale};
use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::{
    App, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{
        input::{Input, InputState},
        radio::RadioGroup,
    },
    div, px,
};
use neondojo::player_directory::VirtualPlayerProfile;
use neondojo_i18n::{I18n, Locale, Param};
use std::rc::Rc;
use uuid::Uuid;

pub type SelectLocaleHandler = Rc<dyn Fn(Locale, &mut Window, &mut App) + 'static>;
pub type SelectMyProfileHandler = Rc<dyn Fn(Option<Uuid>, &mut Window, &mut App) + 'static>;

/// Renders Settings → General: Language, Player name, and Library "My player profile".
#[allow(clippy::too_many_arguments)]
pub fn render_general_section(
    draft: &SettingsDraft,
    apply_label: &str,
    player_name_input: &Entity<InputState>,
    virtual_profiles: &[VirtualPlayerProfile],
    disabled: bool,
    palette: NeonPalette,
    on_locale: SelectLocaleHandler,
    on_my_profile: SelectMyProfileHandler,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let selected_locale = config_locale_to_locale(&draft.draft_config.general.locale);

    let languages = Locale::LANGUAGES;
    let lang_row = RadioGroup::horizontal("settings-locale-group")
        .flex_none()
        .selected_index(languages.iter().position(|&lang| lang == selected_locale))
        .children(languages.map(Locale::display_name))
        .disabled(disabled)
        .on_change(move |&index, window, cx| on_locale(languages[index], window, cx));

    let profile_label = I18n::t(locale, "virtual-player", "myProfile");
    let profile_ids: Vec<_> = std::iter::once(None)
        .chain(virtual_profiles.iter().map(|profile| Some(profile.id)))
        .collect();
    let my_profile_row = div()
        .id("settings-my-profile")
        .test_support()
        .role(gpui_kit::accesskit::Role::Group)
        .aria_label(profile_label)
        .child(
            RadioGroup::horizontal("settings-my-profile-group")
                .flex_none()
                .selected_index(
                    profile_ids
                        .iter()
                        .position(|&id| id == draft.draft_my_player_profile),
                )
                .child(I18n::t(locale, "virtual-player", "myProfileNone"))
                .children(virtual_profiles.iter().map(|profile| profile.name.clone()))
                .disabled(disabled)
                .on_change(move |&index, window, cx| on_my_profile(profile_ids[index], window, cx)),
        );

    div()
        .id("settings-section-general")
        .v_flex()
        .gap(px(18.0))
        .child(
            div()
                .v_flex()
                .gap(px(6.0))
                .child(
                    div()
                        .text_panel()
                        .text_color(palette.text)
                        .child(I18n::t(locale, "settings", "language")),
                )
                .child(lang_row)
                .child(
                    div()
                        .text_meta()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "settings",
                            "languageHelp",
                            &[("action", Param::from(apply_label))],
                        )),
                ),
        )
        .child(
            div()
                .v_flex()
                .gap(px(6.0))
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "settings",
                    "playerName",
                )))
                .child(
                    div()
                        .w(px(300.0))
                        .child(Input::new(player_name_input).id("settings-player-name-input")),
                )
                .child(div().text_meta().text_color(palette.muted).child(I18n::t(
                    locale,
                    "settings",
                    "playerHelp",
                ))),
        )
        .child(
            div()
                .v_flex()
                .gap(px(6.0))
                .pt(px(10.0))
                .border_t_1()
                .border_color(palette.border)
                .child(
                    div()
                        .text_panel()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette.text)
                        .child(profile_label),
                )
                .child(my_profile_row)
                .child(div().text_meta().text_color(palette.muted).child(I18n::t(
                    locale,
                    "virtual-player",
                    "myProfileHelp",
                ))),
        )
}
