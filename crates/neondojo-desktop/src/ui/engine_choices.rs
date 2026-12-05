//! Engine capabilities and one-click choices for analysis and playing.

use crate::ui::radio_navigation::navigable_radio;
use gpui_kit::{
    App, Styled, Window,
    component::radio::{Radio, RadioGroup},
};
use neondojo::{
    api::MatchAnalysisEngine,
    configuration::ConfigurationEngine,
    settings::{EngineInfo, supports_top_two},
};
use neondojo_i18n::{I18n, Locale, format_ply};
use neondojo_rules::options::engine_depths;
use std::rc::Rc;

fn engine_choice_group(
    id: &'static str,
    choices: Vec<(String, bool)>,
    selected: Option<usize>,
    on_change: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    let enabled: Rc<[usize]> = choices
        .iter()
        .enumerate()
        .filter_map(|(index, (_, available))| available.then_some(index))
        .collect();
    let on_change = Rc::new(on_change);
    let mut group = RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(selected);
    for (index, (label, available)) in choices.into_iter().enumerate() {
        let mut radio = Radio::new(index).label(label).disabled(!available);
        if let Some(position) = enabled.iter().position(|&i| i == index) {
            let enabled = enabled.clone();
            let select = on_change.clone();
            radio = navigable_radio(radio, position, enabled.len(), move |next, window, cx| {
                select(enabled[next], window, cx)
            });
        }
        group = group.child(radio);
    }
    group.on_change(move |&index, window, cx| on_change(index, window, cx))
}

pub(crate) fn analysis_engine(engine: &ConfigurationEngine) -> MatchAnalysisEngine {
    match engine {
        ConfigurationEngine::Gnubg => MatchAnalysisEngine::Gnubg,
        ConfigurationEngine::OpenSage => MatchAnalysisEngine::Bgsage,
        ConfigurationEngine::NeonGammonNative => MatchAnalysisEngine::NeonGammonNative,
        ConfigurationEngine::TachiAi => MatchAnalysisEngine::Tachiai,
        ConfigurationEngine::PureTd => MatchAnalysisEngine::Puretd,
    }
}

pub(crate) fn engine_id(engine: MatchAnalysisEngine) -> &'static str {
    match engine {
        MatchAnalysisEngine::Gnubg => "gnubg",
        MatchAnalysisEngine::Bgsage => "bgsage",
        MatchAnalysisEngine::NeonGammonNative => "neongammon",
        MatchAnalysisEngine::Tachiai => "tachiai",
        MatchAnalysisEngine::Puretd => "puretd",
    }
}

pub(crate) fn engine_info(
    engines: &[EngineInfo],
    engine: MatchAnalysisEngine,
) -> Option<&EngineInfo> {
    engines.iter().find(|info| info.id == engine_id(engine))
}

pub(crate) fn configuration_engine(engine: MatchAnalysisEngine) -> ConfigurationEngine {
    match engine {
        MatchAnalysisEngine::Gnubg => ConfigurationEngine::Gnubg,
        MatchAnalysisEngine::Bgsage => ConfigurationEngine::OpenSage,
        MatchAnalysisEngine::NeonGammonNative => ConfigurationEngine::NeonGammonNative,
        MatchAnalysisEngine::Tachiai => ConfigurationEngine::TachiAi,
        MatchAnalysisEngine::Puretd => ConfigurationEngine::PureTd,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum EnginePurpose {
    Analysis,
    Play,
}

impl EnginePurpose {
    /// The engines offered for this purpose, with their default names.
    pub(crate) fn engines(self) -> &'static [(MatchAnalysisEngine, &'static str)] {
        match self {
            Self::Analysis => &[
                (MatchAnalysisEngine::Gnubg, "GNUbg"),
                (MatchAnalysisEngine::Bgsage, "NeonGammon"),
                (MatchAnalysisEngine::NeonGammonNative, "NeonGammon (native)"),
                (MatchAnalysisEngine::Tachiai, "TachiAI"),
                (MatchAnalysisEngine::Puretd, "PureTD"),
            ],
            Self::Play => &[
                (MatchAnalysisEngine::Gnubg, "GNUbg"),
                (MatchAnalysisEngine::Bgsage, "NeonGammon"),
                (MatchAnalysisEngine::NeonGammonNative, "NeonGammon (native)"),
                (MatchAnalysisEngine::Tachiai, "TachiAI"),
            ],
        }
    }

    pub(crate) fn supported_depths(
        self,
        engines: &[EngineInfo],
        engine: MatchAnalysisEngine,
    ) -> Vec<i32> {
        let info = engine_info(engines, engine);
        match self {
            Self::Analysis => info.map_or_else(
                || engine_depths(engine_id(engine), "analysis"),
                |info| info.plies.clone(),
            ),
            Self::Play => info.map_or_else(
                || engine_depths(engine_id(engine), "play"),
                EngineInfo::play_depths,
            ),
        }
    }

    pub(crate) fn engine_available(
        self,
        engines: &[EngineInfo],
        engine: MatchAnalysisEngine,
    ) -> bool {
        engine_info(engines, engine).is_none_or(|info| {
            info.available
                && match self {
                    Self::Analysis => !info.plies.is_empty(),
                    Self::Play => !info.play_depths().is_empty(),
                }
        })
    }
}

pub(crate) fn engine_radios(
    id: &'static str,
    purpose: EnginePurpose,
    engines: &[EngineInfo],
    selected: MatchAnalysisEngine,
    locale: Locale,
    on_change: impl Fn(&MatchAnalysisEngine, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    radios_of(
        id,
        purpose.engines(),
        |engine| purpose.engine_available(engines, engine),
        engines,
        Some(selected),
        locale,
        on_change,
    )
}

/// The engines that roll out positions.
pub(crate) const ROLLOUT_ENGINES: &[(MatchAnalysisEngine, &str)] = &[
    (MatchAnalysisEngine::Bgsage, "NeonGammon"),
    (MatchAnalysisEngine::Tachiai, "TachiAI"),
];

/// The engine a rollout on `engine` runs on. A NeonGammon rollout runs on
/// NeonGammon (native) when that is the analysis engine (`native`), else on
/// the Python NeonGammon.
pub(crate) fn rollout_runtime(engine: MatchAnalysisEngine, native: bool) -> MatchAnalysisEngine {
    match engine {
        MatchAnalysisEngine::Bgsage if native => MatchAnalysisEngine::NeonGammonNative,
        engine => engine,
    }
}

/// Whether the engine a rollout on `engine` runs on is installed, as far as
/// `engines` knows.
pub(crate) fn rollout_engine_available(
    engines: &[EngineInfo],
    engine: MatchAnalysisEngine,
    native: bool,
) -> bool {
    engine_info(engines, rollout_runtime(engine, native)).is_none_or(|info| info.available)
}

/// `selected` is `None` while no engine has been chosen yet.
pub(crate) fn rollout_engine_radios(
    id: &'static str,
    engines: &[EngineInfo],
    native: bool,
    selected: Option<MatchAnalysisEngine>,
    locale: Locale,
    on_change: impl Fn(&MatchAnalysisEngine, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    radios_of(
        id,
        ROLLOUT_ENGINES,
        |engine| rollout_engine_available(engines, engine, native),
        engines,
        selected,
        locale,
        on_change,
    )
}

fn radios_of(
    id: &'static str,
    options: &'static [(MatchAnalysisEngine, &'static str)],
    available: impl Fn(MatchAnalysisEngine) -> bool,
    engines: &[EngineInfo],
    selected: Option<MatchAnalysisEngine>,
    locale: Locale,
    on_change: impl Fn(&MatchAnalysisEngine, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    let choices: Vec<(String, bool)> = options
        .iter()
        .map(|&(engine, default_name)| {
            let info = engine_info(engines, engine);
            let name = info.map_or(default_name, |info| info.name.as_str());
            let available = available(engine);
            let label = if available {
                name.to_owned()
            } else {
                format!(
                    "{name} ({})",
                    I18n::t(locale, "app", "versions.unavailable")
                )
            };
            (label, available)
        })
        .collect();
    engine_choice_group(
        id,
        choices,
        options
            .iter()
            .position(|(engine, _)| Some(*engine) == selected),
        move |index, window, cx| on_change(&options[index].0, window, cx),
    )
}

pub(crate) fn supported_depth_or_first(depths: &[i32], selected: i32) -> Option<i32> {
    if depths.contains(&selected) {
        Some(selected)
    } else {
        depths.first().copied()
    }
}

pub(crate) fn depth_radios(
    id: &'static str,
    depths: Vec<i32>,
    selected: i32,
    on_change: impl Fn(&i32, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    engine_choice_group(
        id,
        depths
            .iter()
            .map(|depth| (format!("{depth}-ply"), true))
            .collect(),
        depths.iter().position(|&depth| depth == selected),
        move |index, window, cx| on_change(&depths[index], window, cx),
    )
}

/// A playing strength that can also be saved as a profile default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlyStrength {
    Ply(i32),
    TopTwo,
}

impl PlyStrength {
    pub(crate) fn choices(engines: &[EngineInfo], engine: MatchAnalysisEngine) -> Vec<Self> {
        let mut choices = Vec::new();
        for ply in EnginePurpose::Play.supported_depths(engines, engine) {
            choices.push(Self::Ply(ply));
            if supports_top_two(engine_id(engine), ply) {
                choices.push(Self::TopTwo);
            }
        }
        choices
    }

    pub(crate) fn profile_values(self) -> (i32, bool) {
        match self {
            Self::Ply(plies) => (plies, false),
            Self::TopTwo => (2, true),
        }
    }

    pub(crate) fn label(self, locale: Locale) -> String {
        let (plies, top_two) = self.profile_values();
        let label = format_ply(locale, plies as u32);
        if top_two {
            format!("{label} + {}", I18n::t(locale, "profile", "top_two"))
        } else {
            label
        }
    }
}

pub(crate) fn strength_radios<T: Copy + 'static>(
    id: &'static str,
    strengths: Vec<T>,
    selected: Option<usize>,
    label: impl Fn(T) -> String,
    on_change: impl Fn(T, &mut Window, &mut App) + 'static,
) -> RadioGroup {
    engine_choice_group(
        id,
        strengths
            .iter()
            .copied()
            .map(|strength| (label(strength), true))
            .collect(),
        selected,
        move |index, window, cx| on_change(strengths[index], window, cx),
    )
}
