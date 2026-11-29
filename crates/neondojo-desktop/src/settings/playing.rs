//! Settings → Playing section (`PlaySettingsSection.tsx`).
//!
//! Covers Play engine, strength/ply (plus NeonGammon 2-ply top-2 re-evaluation),
//! default play mode (Competition / Training / Coach / Tutor), Tutor threshold
//! `DecimalInput`, automatic training analysis, checker color, match length,
//! game sounds, and bear-off direction.

use crate::i18n::current_locale;
use crate::settings::draft_guard::SettingsDraft;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::checker_color::checker_color_radios;
use crate::ui::decimal_input::DecimalInput;
use crate::ui::engine_choices::{
    EnginePurpose, PlyStrength, analysis_engine, engine_radios, strength_radios,
};
use crate::ui::match_length::match_length_radios;
use crate::ui::play_mode::{ModeDescriptions, play_mode_radios};
use gpui_kit::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, Styled, Window, base::StyledExt,
    div, px,
};
use neondojo::api::MatchAnalysisEngine;
use neondojo::configuration::ConfigurationDirection;
use neondojo::play::PlayMode;
use neondojo::settings::EngineInfo;
use neondojo_i18n::I18n;
use std::rc::Rc;

pub type PlayEngineHandler = Rc<dyn Fn(MatchAnalysisEngine, &mut Window, &mut App) + 'static>;
pub type PlayStrengthHandler = Rc<dyn Fn(i32, bool, &mut Window, &mut App) + 'static>;
pub type PlayIntHandler = Rc<dyn Fn(i32, &mut Window, &mut App) + 'static>;
pub type PlayBoolHandler = Rc<dyn Fn(bool, &mut Window, &mut App) + 'static>;
pub type PlayModeHandler = Rc<dyn Fn(PlayMode, &mut Window, &mut App) + 'static>;
pub type PlayDirectionHandler = Rc<dyn Fn(ConfigurationDirection, &mut Window, &mut App) + 'static>;

/// Callbacks mutating the Play portion of [`SettingsDraft`].
#[derive(Clone)]
pub struct PlaySectionCallbacks {
    pub on_engine: PlayEngineHandler,
    pub on_strength: PlayStrengthHandler,
    pub on_mode: PlayModeHandler,
    pub on_auto_analysis: PlayBoolHandler,
    pub on_human_player: PlayIntHandler,
    pub on_match_length: PlayIntHandler,
    pub on_sounds: PlayBoolHandler,
    pub on_direction: PlayDirectionHandler,
}

/// Renders Settings → Playing.
#[allow(clippy::too_many_arguments)]
pub fn render_playing_section(
    draft: &SettingsDraft,
    engines: &[EngineInfo],
    tutor_threshold_input: &Entity<DecimalInput>,
    disabled: bool,
    palette: NeonPalette,
    cb: PlaySectionCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let play = &draft.draft_config.play;
    let engine = analysis_engine(&play.engine);
    let engine_row = engine_radios(
        "settings-play-engine-group",
        EnginePurpose::Play,
        engines,
        engine,
        locale,
        move |&engine, window, cx| (cb.on_engine)(engine, window, cx),
    )
    .disabled(disabled);

    let strengths = PlyStrength::choices(engines, engine);
    let selected = strengths
        .iter()
        .position(|s| s.profile_values() == (play.plies, play.top_two));
    let strength_row = strength_radios(
        "settings-play-strength-group",
        strengths,
        selected,
        |strength| strength.label(locale),
        move |strength, window, cx| {
            let (plies, top_two) = strength.profile_values();
            (cb.on_strength)(plies, top_two, window, cx);
        },
    )
    .disabled(disabled || !EnginePurpose::Play.engine_available(engines, engine));

    let mode_row = play_mode_radios(
        "settings-play-mode-group",
        play.default_mode,
        ModeDescriptions::Selected,
        locale,
        palette,
        disabled,
        move |mode, window, cx| (cb.on_mode)(mode, window, cx),
    );

    let length_row = match_length_radios(
        "settings-play-length-group",
        &[0, 3, 5, 7, 9, 11],
        Some(draft.saved_config.play.match_length),
        Some(play.match_length),
        locale,
        move |length, window, cx| (cb.on_match_length)(length, window, cx),
    )
    .disabled(disabled);

    div()
        .id("settings-section-play")
        .v_flex()
        .gap(px(16.0))
        .child(
            div()
                .v_flex()
                .gap(px(6.0))
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "settings",
                    "playEngine",
                )))
                .child(engine_row)
                .child(div().text_label().text_color(palette.muted).child(I18n::t(
                    locale,
                    "settings",
                    "playStrength",
                )))
                .child(strength_row),
        )
        .child(
            div()
                .v_flex()
                .gap(px(8.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(palette.border)
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "settings",
                    "playFeedbackGroup",
                )))
                .child(mode_row)
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(14.0))
                        .child(
                            div()
                                .v_flex()
                                .gap(px(4.0))
                                .child(div().text_label().text_color(palette.muted).child(I18n::t(
                                    locale,
                                    "play-mode",
                                    "threshold",
                                )))
                                .child(tutor_threshold_input.clone()),
                        )
                        .child({
                            let on_auto = cb.on_auto_analysis.clone();
                            let next = !play.training_auto_analysis;
                            ActionButton::new("settings-play-auto-analysis")
                                .label(I18n::t(locale, "play-mode", "automatic"))
                                .active(play.training_auto_analysis)
                                .disabled(disabled)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_auto(next, window, cx))
                        }),
                ),
        )
        .child(
            div()
                .v_flex()
                .gap(px(8.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(palette.border)
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "settings",
                    "playPreferencesGroup",
                )))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            checker_color_radios(
                                "settings-play-color-group",
                                Some(play.human_player),
                                locale,
                                move |side, window, cx| (cb.on_human_player)(side, window, cx),
                            )
                            .disabled(disabled),
                        )
                        .child({
                            let on_sounds = cb.on_sounds.clone();
                            let next = !draft.draft_config.general.play_sounds;
                            ActionButton::new("settings-play-sounds")
                                .label(I18n::t(locale, "profile", "play_sounds"))
                                .active(draft.draft_config.general.play_sounds)
                                .disabled(disabled)
                                .palette(palette)
                                .on_click(move |_, window, cx| on_sounds(next, window, cx))
                        }),
                )
                .child(length_row)
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(div().text_label().text_color(palette.muted).child(I18n::t(
                            locale,
                            "profile",
                            "bearoff_direction",
                        )))
                        .child({
                            let on_dir = cb.on_direction.clone();
                            ActionButton::new("settings-bearoff-left")
                                .label("← Left")
                                .active(
                                    draft.draft_config.appearance.bearoff_direction
                                        == ConfigurationDirection::Left,
                                )
                                .disabled(disabled)
                                .palette(palette)
                                .on_click(move |_, window, cx| {
                                    on_dir(ConfigurationDirection::Left, window, cx);
                                })
                        })
                        .child(
                            ActionButton::new("settings-bearoff-right")
                                .label("Right →")
                                .active(
                                    draft.draft_config.appearance.bearoff_direction
                                        == ConfigurationDirection::Right,
                                )
                                .disabled(disabled)
                                .palette(palette)
                                .on_click(move |_, window, cx| {
                                    (cb.on_direction)(ConfigurationDirection::Right, window, cx);
                                }),
                        ),
                ),
        )
}
