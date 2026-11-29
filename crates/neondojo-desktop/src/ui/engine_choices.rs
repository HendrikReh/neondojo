//! Engine capabilities and one-click choices for analysis and playing.

use gpui_kit::{
    App, Styled, Window,
    component::radio::{Radio, RadioGroup},
};
use neondojo::{
    api::MatchAnalysisEngine, configuration::ConfigurationEngine, settings::EngineInfo,
};
use neondojo_i18n::{I18n, Locale};
use neondojo_rules::options::engine_depths;

pub(crate) fn analysis_engine(engine: &ConfigurationEngine) -> MatchAnalysisEngine {
    match engine {
        ConfigurationEngine::Gnubg => MatchAnalysisEngine::Gnubg,
        ConfigurationEngine::OpenSage => MatchAnalysisEngine::Bgsage,
    }
}

pub(crate) fn engine_id(engine: MatchAnalysisEngine) -> &'static str {
    match engine {
        MatchAnalysisEngine::Gnubg => "gnubg",
        MatchAnalysisEngine::Bgsage => "bgsage",
    }
}

fn engine_info(engines: &[EngineInfo], engine: MatchAnalysisEngine) -> Option<&EngineInfo> {
    engines.iter().find(|info| info.id == engine_id(engine))
}

pub(crate) fn configuration_engine(engine: MatchAnalysisEngine) -> ConfigurationEngine {
    match engine {
        MatchAnalysisEngine::Gnubg => ConfigurationEngine::Gnubg,
        MatchAnalysisEngine::Bgsage => ConfigurationEngine::OpenSage,
    }
}

#[derive(Clone, Copy)]
pub(crate) enum EnginePurpose {
    Analysis,
    Play,
}

impl EnginePurpose {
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
    let options = [
        (MatchAnalysisEngine::Gnubg, "GNUbg"),
        (MatchAnalysisEngine::Bgsage, "NeonGammon"),
    ];
    RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(options.iter().position(|(engine, _)| *engine == selected))
        .children(options.map(|(engine, default_name)| {
            let info = engine_info(engines, engine);
            let name = info.map_or(default_name, |info| info.name.as_str());
            let available = purpose.engine_available(engines, engine);
            let label = if available {
                name.to_owned()
            } else {
                format!(
                    "{name} ({})",
                    I18n::t(locale, "app", "versions.unavailable")
                )
            };
            Radio::new(engine_id(engine))
                .label(label)
                .disabled(!available)
        }))
        .on_change(move |index, window, cx| on_change(&options[*index].0, window, cx))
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
    RadioGroup::horizontal(id)
        .flex_none()
        .selected_index(depths.iter().position(|&depth| depth == selected))
        .children(depths.iter().map(|depth| format!("{depth}-ply")))
        .on_change(move |index, window, cx| on_change(&depths[*index], window, cx))
}
