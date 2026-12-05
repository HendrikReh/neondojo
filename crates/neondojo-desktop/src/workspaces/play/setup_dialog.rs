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
use crate::settings::SavedPlayDefaults;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::checker_color::checker_color_radios;
use crate::ui::engine_choices::{
    EnginePurpose, PlyStrength, analysis_engine, engine_id, engine_info, engine_radios,
    strength_radios,
};
use crate::ui::icons::ActionIconName;
use crate::ui::match_length::match_length_radios;
pub use crate::ui::play_mode::PLAY_MODES;
use crate::ui::play_mode::{ModeDescriptions, play_mode_radios};
use crate::workspaces::play::dialogs::{PlayArgCallback, PlayVoidCallback};
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, TestSupportExt,
    base::StyledExt,
    component::{
        Disableable,
        input::{Input, InputState},
        radio::{Radio, RadioGroup},
        switch::Switch,
    },
    div,
    prelude::FluentBuilder,
    px,
};
use neondojo::api::MatchAnalysisEngine;
use neondojo::configuration::ProfileConfiguration;
use neondojo::engines::SageDifficulty;
use neondojo::play::{CreatePlaySession, PlayMode, PlayOpponent, PlaySession};
use neondojo::settings::EngineInfo;
use neondojo_i18n::{I18n, Locale, format_decimal, format_list, format_ply};
use std::collections::BTreeMap;

/// Supported point match lengths plus `0` for Money game (`PlaySetupForm.tsx:228`).
pub const SETUP_MATCH_LENGTHS: &[i32] = &[0, 1, 3, 5, 7, 9, 11, 15, 21, 25];

/// New Match adds calibrated opponent presets to the strengths available in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MatchStrength {
    Depth(PlyStrength),
    Preset(SageDifficulty),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PresetUnavailable {
    EngineUnavailable,
    UnsupportedPresets,
    UnverifiedDepth(i32),
    UnverifiedCubeDepth,
}

impl PresetUnavailable {
    fn for_preset(info: &EngineInfo, preset: SageDifficulty) -> Option<Self> {
        if !info.available {
            Some(Self::EngineUnavailable)
        } else if info.difficulty_presets == Some(false) {
            Some(Self::UnsupportedPresets)
        } else if !info.plies.contains(&preset.checker_plies()) {
            Some(Self::UnverifiedDepth(preset.checker_plies()))
        } else if preset == SageDifficulty::FullStrength && !info.plies.contains(&2) {
            Some(Self::UnverifiedCubeDepth)
        } else {
            None
        }
    }

    fn message(self, locale: Locale, presets: &[&str]) -> String {
        match self {
            Self::EngineUnavailable => I18n::t(locale, "play", "presetEngineUnavailable").into(),
            Self::UnsupportedPresets => I18n::t(locale, "play", "presetUnsupported").into(),
            Self::UnverifiedCubeDepth => {
                I18n::t(locale, "play", "fullStrengthRequiresCubeDepth").into()
            }
            Self::UnverifiedDepth(depth) => I18n::format(
                locale,
                "play",
                "presetUnverifiedDepth",
                &[
                    ("presets", format_list(locale, presets).into()),
                    ("depth", format_ply(locale, depth as u32).into()),
                ],
            ),
        }
    }
}

const MATCH_PRESETS: [SageDifficulty; 4] = [
    SageDifficulty::Beginner,
    SageDifficulty::Casual,
    SageDifficulty::Intermediate,
    SageDifficulty::FullStrength,
];

fn preset_label_and_pr(preset: SageDifficulty) -> (&'static str, f64) {
    match preset {
        SageDifficulty::Beginner => ("beginner", 20.3),
        SageDifficulty::Casual => ("casual", 15.8),
        SageDifficulty::Intermediate => ("intermediate", 9.3),
        SageDifficulty::FullStrength => ("full_strength", 1.0),
    }
}

fn unavailable_preset_message(info: &EngineInfo, locale: Locale) -> Option<String> {
    let mut reasons = BTreeMap::new();
    for preset in MATCH_PRESETS {
        if let Some(reason) = PresetUnavailable::for_preset(info, preset) {
            reasons.entry(reason).or_insert_with(Vec::new).push(I18n::t(
                locale,
                "play",
                preset_label_and_pr(preset).0,
            ));
        }
    }
    (!reasons.is_empty()).then(|| {
        reasons
            .into_iter()
            .map(|(reason, names)| reason.message(locale, &names))
            .collect::<Vec<_>>()
            .join(" ")
    })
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
        if engine == MatchAnalysisEngine::NeonGammonNative
            && let Some(info) = engine_info(engines, engine)
        {
            choices.extend(
                MATCH_PRESETS
                    .into_iter()
                    .filter(|&preset| PresetUnavailable::for_preset(info, preset).is_none())
                    .map(Self::Preset),
            );
        }
        choices
    }

    fn label(self, locale: Locale, match_length: Option<i32>) -> String {
        let preset = match self {
            Self::Depth(strength) => return strength.label(locale),
            Self::Preset(preset) => preset,
        };
        let (key, five_point_pr) = preset_label_and_pr(preset);
        let mut label = I18n::t(locale, "play", key).to_string();
        if preset == SageDifficulty::FullStrength {
            label.push_str(" · ");
            label.push_str(I18n::t(locale, "play", "fullStrengthDepth"));
        }
        if match_length == Some(5) {
            label.push_str(&format!(
                " · ≈ {} PR",
                format_decimal(locale, five_point_pr, 1, 1)
            ));
        }
        label
    }
}

/// Local form choices for starting a new match (mutually exclusive presets vs top-2).
#[derive(Debug, Clone, PartialEq)]
pub struct PlaySetupChoices {
    pub(super) saved: Option<SavedPlayDefaults>,
    pub opponent: PlayOpponent,
    pub manual_dice: bool,
    pub(super) human_player_override: Option<i32>,
    pub(super) match_length_override: Option<i32>,
    pub(super) mode_override: Option<PlayMode>,
    pub tutor_threshold: f64,
    pub(super) training_auto_analysis_override: Option<bool>,
    pub player_name: String,
    pub name_edited: bool,
    pub opponent_name: String,
    pub opponent_name_edited: bool,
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
            saved: Some(SavedPlayDefaults::default()),
            opponent: PlayOpponent::Bot,
            manual_dice: false,
            human_player_override: None,
            match_length_override: None,
            mode_override: None,
            tutor_threshold: 0.04,
            training_auto_analysis_override: None,
            player_name: String::new(),
            name_edited: false,
            opponent_name: String::new(),
            opponent_name_edited: false,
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
    pub(super) fn restore_bot_default(&mut self, saved: SavedPlayDefaults, engines: &[EngineInfo]) {
        self.bot_edited = false;
        self.bot_engine = saved.engine;
        self.strength = MatchStrength::Depth(saved.strength);
        self.reconcile_strength(engines);
    }

    pub(super) fn refresh_profile(&mut self, cfg: &ProfileConfiguration) {
        if !self.name_edited {
            self.player_name.clone_from(&cfg.general.player_name);
        }
        self.tutor_threshold = cfg.analysis.error_thresholds.error;
        self.analysis_engine = engine_id(analysis_engine(&cfg.analysis.engine)).to_owned();
        self.analysis_plies = cfg.analysis.plies;
        self.bearoff_direction = match cfg.appearance.bearoff_direction {
            neondojo::configuration::ConfigurationDirection::Left => "left",
            neondojo::configuration::ConfigurationDirection::Right => "right",
        }
        .to_owned();
    }

    pub fn mode(&self) -> PlayMode {
        if let Some(mode) = self.mode_override {
            return mode;
        }
        if self.opponent == PlayOpponent::Human {
            return PlayMode::Competition;
        }
        self.saved.map(|s| s.mode).unwrap_or(PlayMode::Coach)
    }

    pub fn human_player(&self) -> Option<i32> {
        if self.opponent == PlayOpponent::Human {
            return Some(0);
        }
        self.human_player_override
            .or(self.saved.map(|s| s.human_player))
    }

    pub fn match_length(&self) -> Option<i32> {
        self.match_length_override
            .or(self.saved.map(|s| s.match_length))
    }

    fn preferred_strength(&self) -> MatchStrength {
        MatchStrength::Depth(PlyStrength::Ply(match self.bot_engine {
            MatchAnalysisEngine::Gnubg => 1,
            MatchAnalysisEngine::NeonGammonNative
            | MatchAnalysisEngine::Tachiai
            | MatchAnalysisEngine::Puretd => 2,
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
        let human_name = self.name_edited.then(|| self.player_name.clone());
        let match_length = self.match_length()?;
        if self.opponent == PlayOpponent::Human {
            let opponent_name = self
                .opponent_name_edited
                .then(|| self.opponent_name.clone());
            return Some(CreatePlaySession {
                opponent: PlayOpponent::Human,
                manual_dice: self.manual_dice,
                play_mode: self.mode_override,
                tutor_threshold: None,
                training_auto_analysis: self.training_auto_analysis_override,
                human_player: 0,
                match_length,
                human_name,
                opponent_name,
                play_engine: None,
                play_plies: None,
                play_top_two: None,
                play_difficulty: None,
            });
        }
        if !MatchStrength::choices(engines, self.bot_engine).contains(&self.strength) {
            return None;
        }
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
            opponent: PlayOpponent::Bot,
            manual_dice: self.manual_dice,
            play_mode: self.mode_override,
            tutor_threshold: None,
            training_auto_analysis: self.training_auto_analysis_override,
            human_player: self.human_player()?,
            match_length,
            human_name,
            opponent_name: None,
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
    pub on_opponent: PlayArgCallback<PlayOpponent>,
    pub on_manual_dice: PlayArgCallback<bool>,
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
    opponent_name_input: &Entity<InputState>,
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
    let is_human = choices.opponent == PlayOpponent::Human;
    let opponent_row = RadioGroup::horizontal("play-setup-opponent-group")
        .flex_none()
        .selected_index(Some(usize::from(is_human)))
        .child(Radio::new("bot").label(I18n::t(locale, "play", "opponentBot")))
        .child(Radio::new("human").label(I18n::t(locale, "play", "opponentHuman")))
        .disabled(busy)
        .on_change(move |&index, window, cx| {
            let opponent = if index == 1 {
                PlayOpponent::Human
            } else {
                PlayOpponent::Bot
            };
            (cb.on_opponent)(opponent, window, cx);
        });
    let dice_row = RadioGroup::horizontal("play-setup-dice-group")
        .flex_none()
        .selected_index(Some(usize::from(choices.manual_dice)))
        .child(Radio::new("auto").label(I18n::t(locale, "play", "diceAutomatic")))
        .child(Radio::new("manual").label(I18n::t(locale, "play", "diceManual")))
        .disabled(busy)
        .on_change(move |&index, window, cx| {
            (cb.on_manual_dice)(index == 1, window, cx);
        });
    let engine_row = engine_radios(
        "play-setup-engine-group",
        EnginePurpose::Play,
        engines,
        choices.bot_engine,
        locale,
        move |&engine, window, cx| (cb.on_engine)(engine, window, cx),
    )
    .disabled(busy);
    let preset_explanation =
        if !is_human && choices.bot_engine == MatchAnalysisEngine::NeonGammonNative {
            engine_info(engines, choices.bot_engine)
                .and_then(|info| unavailable_preset_message(info, locale))
        } else {
            None
        };
    let strengths = MatchStrength::choices(engines, choices.bot_engine);
    let selected = strengths
        .iter()
        .position(|strength| *strength == choices.strength);
    let strength_row = strength_radios(
        "play-setup-strength-group",
        strengths,
        selected,
        |strength| strength.label(locale, choices.match_length()),
        move |strength, window, cx| (cb.on_strength)(strength, window, cx),
    )
    .disabled(busy);

    let color_row = checker_color_radios(
        "play-setup-color-group",
        choices.human_player(),
        locale,
        move |side, window, cx| (cb.on_human_player)(side, window, cx),
    )
    .disabled(busy);

    let length_row = match_length_radios(
        "play-setup-length-group",
        SETUP_MATCH_LENGTHS,
        choices.saved.map(|s| s.match_length),
        choices.match_length(),
        locale,
        move |length, window, cx| (cb.on_match_length)(length, window, cx),
    )
    .disabled(busy);

    let mode_group = play_mode_radios(
        "play-setup-mode-group",
        choices.mode(),
        ModeDescriptions::All,
        locale,
        palette,
        busy,
        move |mode, window, cx| (cb.on_mode)(mode, window, cx),
    );

    let analysis_engine_name = crate::review::engine_display_name(&choices.analysis_engine);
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
                .gap(px(6.0))
                .child(
                    div()
                        .text_label()
                        .text_color(p.muted)
                        .child(I18n::t(locale, "play", "matchup")),
                )
                .child(opponent_row),
        )
        .child(
            div()
                .v_flex()
                .gap(px(4.0))
                .child(div().text_label().text_color(p.muted).child(I18n::t(
                    locale,
                    "play",
                    if is_human {
                        "whitePlayer"
                    } else {
                        "playerName"
                    },
                )))
                .child(Input::new(name_input).id("play-setup-player-name")),
        )
        .when(is_human, |this| {
            this.child(
                div()
                    .v_flex()
                    .gap(px(4.0))
                    .child(div().text_label().text_color(p.muted).child(I18n::t(
                        locale,
                        "play",
                        "blackPlayer",
                    )))
                    .child(Input::new(opponent_name_input).id("play-setup-opponent-name")),
            )
            .child(div().text_meta().text_color(p.muted).child(I18n::t(
                locale,
                "play",
                "humanMatchHelp",
            )))
        })
        .when(!is_human, |this| {
            this.child(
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
                    .when_some(preset_explanation, |el, explanation| {
                        el.child(
                            div()
                                .id("play-setup-preset-explanation")
                                .test_support()
                                .role(gpui_kit::accesskit::Role::Note)
                                .aria_label(explanation.clone())
                                .w_full()
                                .text_meta()
                                .text_color(p.muted)
                                .child(explanation),
                        )
                    })
                    .child(div().text_meta().text_color(p.muted).child(I18n::t(
                        locale,
                        "play",
                        "matchChoicesHelp",
                    ))),
            )
        })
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
            .when(!is_human, |this| {
                this.child(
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
            })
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
                        "play",
                        "diceInput",
                    )))
                    .child(dice_row)
                    .when(choices.manual_dice, |this| {
                        this.child(div().text_meta().text_color(p.muted).child(I18n::t(
                            locale,
                            "play",
                            "manualDiceHelp",
                        )))
                    }),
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
                    .child(mode_group)
                    .when(choices.mode() == PlayMode::Tutor, |this| {
                        this.child(div().text_meta().tabular_nums().text_color(p.muted).child(
                            format!(
                                "{} · {}",
                                I18n::t(locale, "play-mode", "threshold"),
                                format_decimal(locale, choices.tutor_threshold, 3, 6)
                            ),
                        ))
                    })
                    .when(choices.mode() == PlayMode::Training, |this| {
                        let automatic = choices
                            .training_auto_analysis_override
                            .or(choices.saved.map(|s| s.training_auto_analysis));
                        this.child(
                            Switch::new("play-setup-training-auto")
                                .label(I18n::t(locale, "play-mode", "automatic"))
                                .checked(automatic.unwrap_or_default())
                                .disabled(busy || automatic.is_none())
                                .on_change(move |&checked, window, cx| {
                                    (cb.on_auto_analysis)(checked, window, cx)
                                }),
                        )
                    }),
            );
    let can_start = !busy
        && choices.match_length().is_some()
        && (is_human || (selected.is_some() && choices.human_player().is_some()));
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
                .disabled(!can_start)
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
