use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::{
    InteractiveElement, IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement,
    Styled, TestSupportExt, base::StyledExt, div, px,
};
use neondojo::player_directory::PlayerAlias;
use neondojo_i18n::{I18n, Locale};

pub(crate) fn alias_platform_label(locale: Locale, platform: &str) -> &str {
    match platform {
        "" => I18n::t(locale, "player-directory", "local"),
        "neondojo" => "NeonDojo",
        source => source,
    }
}

pub(crate) fn alias_chips(
    aliases: &[PlayerAlias],
    locale: Locale,
    palette: NeonPalette,
) -> impl IntoElement + use<> {
    let chips = div().h_flex().flex_wrap().gap(px(6.0));
    if aliases.is_empty() {
        return chips.child(div().text_meta().text_color(palette.muted).child(I18n::t(
            locale,
            "player-directory",
            "noAliases",
        )));
    }
    chips.children(aliases.iter().enumerate().map(|(index, alias)| {
        let label = SharedString::from(format!(
            "{} · {}",
            alias.name,
            alias_platform_label(locale, &alias.platform)
        ));
        div()
            .id(SharedString::from(format!("player-alias-{index}")))
            .test_support()
            .role(Role::Label)
            .aria_label(label.clone())
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(palette.border)
            .bg(palette.surface_alt)
            .text_meta()
            .text_color(palette.text)
            .child(label)
    }))
}
