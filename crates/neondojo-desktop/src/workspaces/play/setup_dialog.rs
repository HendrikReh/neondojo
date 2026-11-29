//! Non-modal board-anchored New Match setup dialog (`PlaySetupDialog`).
//!
//! Mirrors `PlaySetupForm.tsx` and `usePlaySetupOptions.ts`:
//! - Preserves the **Play empty-state focus exception** (`modal: false`,
//!   `focus_on_open: false` on empty Play state so header tab focus is kept).
//! - Engine selector (`GNUbg` vs `NeonGammon`).
//! - NeonGammon named difficulty presets (`Beginner` / `Casual` / `Intermediate` /
//!   `Full Strength`) mutually exclusive with `2-ply + Top-2 (10 mEq)`.
//! - Checker color (`White` / `Black`), Money + 1..=25 pt match lengths.
//! - 4 play modes (`Competition`, `Training`, `Coach`, `Tutor`) + Training
//!   auto-analysis toggle + jump-to-Settings button (`SettingsCategory::Playing`).

use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::engine_choices::{
    EnginePurpose, PlyStrength, analysis_engine, engine_id, engine_info, engine_radios,
    strength_radios,
};
use crate::ui::icons::ActionIconName;
use crate::workspaces::play::dialogs::{PlayArgCallback, PlayVoidCallback};
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    base::StyledExt,
    component::input::{Input, InputState},
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::api::MatchAnalysisEngine;
use neondojo::configuration::ProfileConfiguration;
use neondojo::engines::SageDifficulty;
use neondojo::play::{CreatePlaySession, PlayMode, PlaySession};
use neondojo::settings::{EngineInfo, supports_top_two};
use neondojo_i18n::{I18n, Locale, Param, format_decimal, format_ply};

/// Supported point match lengths plus `0` for Money game (`PlaySetupForm.tsx:228`).
pub const SETUP_MATCH_LENGTHS: &[i32] = &[0, 1, 3, 5, 7, 9, 11, 15, 21, 25];

/// New Match adds calibrated opponent presets to the strengths available in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MatchStrength {
    Depth(PlyStrength),
    Preset(SageDifficulty),
}

impl MatchStrength {
    fn choices(engines: &[EngineInfo], engine: MatchAnalysisEngine) -> Vec<Self> {
        if !EnginePurpose::Play.engine_available(engines, engine) {
            return vec![];
        }
        let mut choices: Vec<_> = PlyStrength::choices(engines, engine)
            .into_iter()
            .map(Self::Depth)
            .collect();
        if engine == MatchAnalysisEngine::Bgsage
            && let Some(info) = engine_info(engines, engine)
            && info.difficulty_presets == Some(true)
        {
            use SageDifficulty::{Beginner, Casual, FullStrength, Intermediate};
            choices.extend(
                [Beginner, Casual, Intermediate, FullStrength]
                    .into_iter()
                    .filter(|preset| {
                        info.plies.contains(&preset.checker_plies())
                            && (*preset != FullStrength || info.plies.contains(&2))
                    })
                    .map(Self::Preset),
            );
        }
        choices
    }

    fn label(self, locale: Locale, match_length: i32) -> String {
        let preset = match self {
            Self::Depth(strength) => return strength.label(locale),
            Self::Preset(preset) => preset,
        };
        let (key, five_point_pr) = match preset {
            SageDifficulty::Beginner => ("beginner", 20.3),
            SageDifficulty::Casual => ("casual", 15.8),
            SageDifficulty::Intermediate => ("intermediate", 9.3),
            SageDifficulty::FullStrength => ("full_strength", 1.0),
        };
        let mut label = I18n::t(locale, "play", key).to_string();
        if preset == SageDifficulty::FullStrength {
            label.push_str(" · ");
            label.push_str(I18n::t(locale, "play", "fullStrengthDepth"));
        }
        if match_length == 5 {
            label.push_str(&format!(
                " · ≈ {} PR",
                format_decimal(locale, five_point_pr, 1, 1)
            ));
        }
        label
    }
}

/// Localized play mode metadata.
pub const PLAY_MODES: &[(PlayMode, &str, &str)] = &[
    (PlayMode::Competition, "competition", "competitionHelp"),
    (PlayMode::Training, "training", "trainingHelp"),
    (PlayMode::Coach, "coach", "coachHelp"),
    (PlayMode::Tutor, "tutor", "tutorHelp"),
];

/// Local form choices for starting a new match (mutually exclusive presets vs top-2).
#[derive(Debug, Clone, PartialEq)]
pub struct PlaySetupChoices {
    pub human_player: i32,
    pub match_length: i32,
    pub mode: PlayMode,
    pub tutor_threshold: f64,
    pub training_auto_analysis: bool,
    pub player_name: String,
    pub name_edited: bool,
    pub(super) bot_engine: MatchAnalysisEngine,
    pub(super) strength: MatchStrength,
    pub(super) bot_edited: bool,
    pub analysis_engine: String,
    pub analysis_plies: i32,
    pub bearoff_direction: String,
}

impl Default for PlaySetupChoices {
    fn default() -> Self {
        Self {
            human_player: 0,
            match_length: 5,
            mode: PlayMode::Coach,
            tutor_threshold: 0.04,
            training_auto_analysis: true,
            player_name: String::new(),
            name_edited: false,
            bot_engine: MatchAnalysisEngine::Gnubg,
            strength: MatchStrength::Depth(PlyStrength::Ply(1)),
            bot_edited: false,
            analysis_engine: "gnubg".to_string(),
            analysis_plies: 3,
            bearoff_direction: "right".to_string(),
        }
    }
}

impl PlaySetupChoices {
    /// Seeds defaults from the confirmed [`ProfileConfiguration`].
    pub fn from_configuration(cfg: &ProfileConfiguration) -> Self {
        let bot_engine = analysis_engine(&cfg.play.engine);
        let strength =
            if cfg.play.top_two && supports_top_two(engine_id(bot_engine), cfg.play.plies) {
                PlyStrength::TopTwo
            } else {
                PlyStrength::Ply(cfg.play.plies)
            };
        Self {
            human_player: cfg.play.human_player.clamp(0, 1),
            match_length: cfg.play.match_length.clamp(0, 25),
            mode: cfg.play.default_mode,
            tutor_threshold: cfg.analysis.error_thresholds.error,
            training_auto_analysis: cfg.play.training_auto_analysis,
            player_name: cfg.general.player_name.clone(),
            name_edited: false,
            bot_engine,
            strength: MatchStrength::Depth(strength),
            bot_edited: false,
            analysis_engine: engine_id(analysis_engine(&cfg.analysis.engine)).to_owned(),
            analysis_plies: cfg.analysis.plies,
            bearoff_direction: match cfg.appearance.bearoff_direction {
                neondojo::configuration::ConfigurationDirection::Left => "left".to_string(),
                neondojo::configuration::ConfigurationDirection::Right => "right".to_string(),
            },
        }
    }

    fn preferred_strength(&self) -> MatchStrength {
        MatchStrength::Depth(PlyStrength::Ply(match self.bot_engine {
            MatchAnalysisEngine::Gnubg => 1,
            MatchAnalysisEngine::Bgsage => 2,
        }))
    }

    pub(super) fn select_engine(&mut self, engine: MatchAnalysisEngine, engines: &[EngineInfo]) {
        if self.bot_engine != engine && EnginePurpose::Play.engine_available(engines, engine) {
            self.bot_engine = engine;
            self.bot_edited = true;
            self.strength = self.preferred_strength();
            self.reconcile_strength(engines);
        }
    }

    /// Keep a valid draft choice when the engine catalog arrives or changes.
    pub(super) fn reconcile_strength(&mut self, engines: &[EngineInfo]) {
        let strengths = MatchStrength::choices(engines, self.bot_engine);
        if let Some(&first) = strengths.first()
            && !strengths.contains(&self.strength)
        {
            let preferred = self.preferred_strength();
            self.strength = if strengths.contains(&preferred) {
                preferred
            } else {
                first
            };
            // An override lets this match use a supported alternative to a stale profile default.
            self.bot_edited = true;
        }
    }

    pub(super) fn select_strength(&mut self, strength: MatchStrength, engines: &[EngineInfo]) {
        if MatchStrength::choices(engines, self.bot_engine).contains(&strength) {
            self.strength = strength;
            self.bot_edited = true;
        }
    }

    pub(super) fn to_create_request(&self, engines: &[EngineInfo]) -> Option<CreatePlaySession> {
        if !MatchStrength::choices(engines, self.bot_engine).contains(&self.strength) {
            return None;
        }
        let human_name = self.name_edited.then(|| self.player_name.clone());
        let bot_id = engine_id(self.bot_engine);
        let (play_engine, play_plies, play_top_two, play_difficulty) = match self.strength {
            MatchStrength::Preset(preset) => (Some(bot_id.to_owned()), None, None, Some(preset)),
            MatchStrength::Depth(strength)
                if self.bot_edited || strength == PlyStrength::TopTwo =>
            {
                let (plies, top_two) = strength.profile_values();
                (Some(bot_id.to_owned()), Some(plies), Some(top_two), None)
            }
            MatchStrength::Depth(_) => (None, None, None, None),
        };

        Some(CreatePlaySession {
            play_mode: Some(self.mode),
            tutor_threshold: None,
            training_auto_analysis: Some(self.training_auto_analysis),
            human_player: self.human_player.clamp(0, 1),
            match_length: self.match_length.clamp(0, 25),
            human_name,
            play_engine,
            play_plies,
            play_top_two,
            play_difficulty,
        })
    }
}

/// Callbacks for [`render_play_setup_form`].
#[derive(Clone)]
pub struct PlaySetupCallbacks {
    pub on_engine: PlayArgCallback<MatchAnalysisEngine>,
    pub(super) on_strength: PlayArgCallback<MatchStrength>,
    pub on_human_player: PlayArgCallback<i32>,
    pub on_match_length: PlayArgCallback<i32>,
    pub on_mode: PlayArgCallback<PlayMode>,
    pub on_auto_analysis: PlayArgCallback<bool>,
    pub on_open_settings: PlayVoidCallback,
    pub on_submit: PlayVoidCallback,
    pub on_resume: PlayVoidCallback,
    pub on_open_paused_matches: PlayVoidCallback,
}

/// Renders the complete New Match setup form inside `PlayBoardDialog`.
#[allow(clippy::too_many_arguments)]
pub fn render_play_setup_form(
    choices: &PlaySetupChoices,
    name_input: &Entity<InputState>,
    engines: &[EngineInfo],
    session: Option<&PlaySession>,
    error_banner: Option<AnyElement>,
    busy: bool,
    palette: NeonPalette,
    cb: PlaySetupCallbacks,
    wide: bool,
    cx: &App,
) -> (AnyElement, AnyElement) {
    let locale = current_locale(cx);
    let p = palette;
    let engine_row = engine_radios(
        "play-setup-engine-group",
        EnginePurpose::Play,
        engines,
        choices.bot_engine,
        locale,
        move |&engine, window, cx| (cb.on_engine)(engine, window, cx),
    )
    .disabled(busy);
    let strengths = MatchStrength::choices(engines, choices.bot_engine);
    let selected = strengths
        .iter()
        .position(|strength| *strength == choices.strength);
    let strength_row = strength_radios(
        "play-setup-strength-group",
        strengths,
        selected,
        |strength| strength.label(locale, choices.match_length),
        move |strength, window, cx| (cb.on_strength)(strength, window, cx),
    )
    .disabled(busy);

    let color_row = div()
        .h_flex()
        .gap(px(8.0))
        .child({
            let on_human = cb.on_human_player.clone();
            ActionButton::new("play-setup-color-white")
                .tab_stop()
                .label(I18n::t(locale, "play", "white"))
                .active(choices.human_player == 0)
                .disabled(busy)
                .palette(p)
                .on_click(move |_: &ClickEvent, window, cx| on_human(0, window, cx))
        })
        .child({
            let on_human = cb.on_human_player.clone();
            ActionButton::new("play-setup-color-black")
                .tab_stop()
                .label(I18n::t(locale, "play", "black"))
                .active(choices.human_player == 1)
                .disabled(busy)
                .palette(p)
                .on_click(move |_: &ClickEvent, window, cx| on_human(1, window, cx))
        });

    let mut length_row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for &len in SETUP_MATCH_LENGTHS {
        let on_len = cb.on_match_length.clone();
        let label = if len == 0 {
            I18n::t(locale, "app", "common.moneyGame").to_string()
        } else {
            I18n::format(
                locale,
                "app",
                "board.points",
                &[("count", Param::from(len))],
            )
        };
        length_row = length_row.child(
            ActionButton::new(SharedString::from(format!("play-setup-length-{len}")))
                .tab_stop()
                .label(label)
                .active(choices.match_length == len)
                .disabled(busy)
                .palette(p)
                .on_click(move |_: &ClickEvent, window, cx| on_len(len, window, cx)),
        );
    }

    let mut mode_col = div().v_flex().gap(px(6.0));
    for &(mode, key, help_key) in PLAY_MODES {
        let on_mode = cb.on_mode.clone();
        let active = choices.mode == mode;
        mode_col = mode_col.child(
            div()
                .id(SharedString::from(format!("play-setup-mode-{key}")))
                .test_support()
                .h_flex()
                .items_start()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if active { p.accent } else { p.border })
                .bg(if active { p.selected } else { p.surface_alt })
                .when(!busy, |this| {
                    this.cursor_pointer()
                        .tab_index(0)
                        .focus_visible(move |style| style.border_color(p.accent).border_2())
                        .on_click(move |_: &ClickEvent, window, cx| on_mode(mode, window, cx))
                })
                .child(
                    div()
                        .mt(px(3.0))
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded_full()
                        .border_1()
                        .border_color(if active { p.accent } else { p.control_border })
                        .bg(if active { p.accent } else { p.surface })
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .v_flex()
                        .gap(px(2.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            div()
                                .text_label()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(I18n::t(locale, "play-mode", key)),
                        )
                        .child(
                            div()
                                .w_full()
                                .text_meta()
                                .text_color(p.muted)
                                .child(I18n::t(locale, "play-mode", help_key)),
                        ),
                ),
        );
    }

    let analysis_engine_name = if choices.analysis_engine == "bgsage" {
        "NeonGammon"
    } else {
        "GNUbg"
    };
    let engine_footer_line = format!(
        "{} · {} · {} / {} · GNUbg",
        I18n::t(locale, "settings", "analysisEngine"),
        analysis_engine_name,
        format_ply(locale, choices.analysis_plies.max(1) as u32),
        I18n::t(locale, "play", "rulesEngine"),
    );

    let on_settings = cb.on_open_settings.clone();
    let on_submit = cb.on_submit.clone();
    let on_resume = cb.on_resume.clone();
    let on_open_paused_matches = cb.on_open_paused_matches;

    let column = || {
        div()
            .v_flex()
            .min_w(px(0.0))
            .gap(px(10.0))
            .when(wide, |el| el.flex_1())
    };
    let players_and_engines = column()
        .child(
            div()
                .v_flex()
                .gap(px(4.0))
                .child(div().text_label().text_color(p.muted).child(I18n::t(
                    locale,
                    "play",
                    "playerName",
                )))
                .child(Input::new(name_input).id("play-setup-player-name")),
        )
        .child(
            div()
                .v_flex()
                .gap(px(6.0))
                .child(div().text_label().text_color(p.muted).child(I18n::t(
                    locale,
                    "play",
                    "botEngine",
                )))
                .child(engine_row)
                .child(
                    div()
                        .text_label()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "play", "strength")),
                )
                .child(strength_row)
                .child(div().text_meta().text_color(p.muted).child(I18n::t(
                    locale,
                    "play",
                    "matchChoicesHelp",
                ))),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_meta()
                        .text_color(p.muted)
                        .flex_1()
                        .child(engine_footer_line),
                )
                .child(
                    ActionButton::new("play-setup-open-settings")
                        .tab_stop()
                        .icon(ActionIconName::Settings)
                        .tooltip(I18n::t(locale, "play", "changeEngine"))
                        .compact()
                        .disabled(busy)
                        .palette(p)
                        .on_click(move |_: &ClickEvent, window, cx| on_settings(window, cx)),
                ),
        );
    let match_options =
        column()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "play",
                        "humanColor",
                    )))
                    .child(color_row),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_label()
                            .text_color(p.muted)
                            .child(I18n::t(locale, "play", "length")),
                    )
                    .child(length_row),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(6.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "play-mode",
                        "mode",
                    )))
                    .child(mode_col)
                    .when(choices.mode == PlayMode::Tutor, |this| {
                        this.child(div().text_meta().tabular_nums().text_color(p.muted).child(
                            format!(
                                "{} · {}",
                                I18n::t(locale, "play-mode", "threshold"),
                                format_decimal(locale, choices.tutor_threshold, 3, 6)
                            ),
                        ))
                    })
                    .when(choices.mode == PlayMode::Training, |this| {
                        let on_auto = cb.on_auto_analysis.clone();
                        let next = !choices.training_auto_analysis;
                        this.child(
                            ActionButton::new("play-setup-training-auto")
                                .tab_stop()
                                .label(I18n::t(locale, "play-mode", "automatic"))
                                .active(choices.training_auto_analysis)
                                .disabled(busy)
                                .palette(p)
                                .on_click(move |_: &ClickEvent, window, cx| {
                                    on_auto(next, window, cx)
                                }),
                        )
                    }),
            );
    let body = div()
        .id("play-setup-form")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .when_some(error_banner, |this, err| this.child(err))
        .when(busy, |this| {
            this.child(
                div()
                    .text_meta()
                    .text_color(p.accent)
                    .child(I18n::t(locale, "play", "thinking")),
            )
        })
        .child(
            div()
                .flex()
                .gap(px(16.0))
                .when(!wide, |el| el.flex_col())
                .when(wide, |el| el.flex_row().items_start())
                .child(players_and_engines)
                .child(match_options),
        )
        .into_any_element();
    let footer = div()
        .h_flex()
        .items_center()
        .gap(px(8.0))
        .flex_wrap()
        .justify_end()
        .pt(px(8.0))
        .border_t_1()
        .border_color(p.border)
        .child(
            ActionButton::new("play-setup-start")
                .icon(ActionIconName::Play)
                .tab_stop()
                .label(I18n::t(locale, "play", "start"))
                .primary()
                .shortcut("Cmd+Enter")
                .disabled(busy || selected.is_none())
                .palette(p)
                .on_click(move |_: &ClickEvent, window, cx| on_submit(window, cx)),
        )
        .when_some(session, |this, s| {
            let key = if s.paused {
                "resumeMatch"
            } else {
                "backToMatch"
            };
            let icon = if s.paused {
                ActionIconName::Resume
            } else {
                ActionIconName::Back
            };
            this.child(
                ActionButton::new("play-setup-resume-or-back")
                    .icon(icon)
                    .tab_stop()
                    .label(I18n::t(locale, "play", key))
                    .disabled(busy)
                    .palette(p)
                    .on_click(move |_: &ClickEvent, window, cx| on_resume(window, cx)),
            )
        })
        .child(
            ActionButton::new("play-setup-paused-matches")
                .icon(ActionIconName::Open)
                .tab_stop()
                .label(I18n::t(locale, "library", "pausedMatches"))
                .disabled(busy)
                .palette(p)
                .on_click(move |_: &ClickEvent, window, cx| on_open_paused_matches(window, cx)),
        )
        .into_any_element();
    (body, footer)
}
