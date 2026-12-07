use super::*;


pub(super) fn configuration(value: Value) -> Result<ProfileConfiguration> {
    let mut config: ProfileConfiguration = serde_json::from_value(value)
        .map_err(|e| ConfigurationError::invalid("configuration", e.to_string()))?;
    if config.opening_book.path.is_empty() {
        config.opening_book.path = crate::opening_book::default_path();
    }
    if config.opening_book.xg_path.is_empty() {
        config.opening_book.xg_path = crate::opening_book::xg_book::default_path();
    }
    Ok(config)
}
pub(crate) fn value(config: &ProfileConfiguration) -> Value {
    serde_json::to_value(config).expect("serializable configuration")
}
pub(crate) async fn read(app: &AppState) -> Result<ConfigurationState> {
    super::sqlite::read(app.library()).await
}
pub(crate) fn revision(expected: i64, actual: i64) -> Result<()> {
    if expected == actual {
        Ok(())
    } else {
        Err(ConfigurationError::conflict())
    }
}
/// The profile settings that `app_settings` repeats for engine and job code.
/// The other columns of that table belong to the installation.
pub(super) struct ProfileSettings {
    pub(super) player_name: String,
    pub(super) analysis_engine: ConfigurationEngine,
    pub(super) analysis_plies: i32,
    pub(super) play_engine: ConfigurationEngine,
    pub(super) play_plies: i32,
    pub(super) play_top_two: bool,
    pub(super) bearoff_direction: ConfigurationDirection,
    pub(super) default_play_mode: crate::play::PlayMode,
    pub(super) tutor_threshold: f64,
    pub(super) training_auto_analysis: bool,
}
impl From<&crate::settings::AppSettings> for ProfileSettings {
    fn from(app: &crate::settings::AppSettings) -> Self {
        // Saved settings hold verified engine IDs; an unknown one reads as GNUbg.
        let engine = |id: &str| {
            ConfigurationEngine::from(
                crate::engines::EngineId::parse(id).unwrap_or(crate::engines::EngineId::Gnubg),
            )
        };
        Self {
            player_name: app.player_name.clone(),
            analysis_engine: engine(&app.analysis_engine),
            analysis_plies: app.analysis_plies,
            play_engine: engine(&app.play_engine),
            play_plies: app.play_plies,
            play_top_two: app.play_top_two,
            bearoff_direction: if app.bearoff_direction == "left" {
                ConfigurationDirection::Left
            } else {
                ConfigurationDirection::Right
            },
            default_play_mode: app.default_play_mode,
            tutor_threshold: app.tutor_threshold,
            training_auto_analysis: app.training_auto_analysis,
        }
    }
}
impl From<&ProfileConfiguration> for ProfileSettings {
    fn from(config: &ProfileConfiguration) -> Self {
        Self {
            player_name: config.general.player_name.clone(),
            analysis_engine: config.analysis.engine.clone(),
            analysis_plies: config.analysis.plies,
            play_engine: config.play.engine.clone(),
            play_plies: config.play.plies,
            play_top_two: config.play.top_two,
            bearoff_direction: config.appearance.bearoff_direction.clone(),
            default_play_mode: config.play.default_mode,
            tutor_threshold: config.play.tutor_threshold,
            training_auto_analysis: config.play.training_auto_analysis,
        }
    }
}
impl ProfileSettings {
    pub(super) fn apply(self, config: &mut ProfileConfiguration) {
        config.general.player_name = self.player_name;
        config.analysis.engine = self.analysis_engine;
        config.analysis.plies = self.analysis_plies;
        config.play.engine = self.play_engine;
        config.play.plies = self.play_plies;
        config.play.top_two = self.play_top_two;
        config.play.default_mode = self.default_play_mode;
        config.play.tutor_threshold = self.tutor_threshold;
        config.play.training_auto_analysis = self.training_auto_analysis;
        config.appearance.bearoff_direction = self.bearoff_direction;
    }

}
impl From<&crate::opening_book::BookConfig> for ConfigurationBook {
    fn from(book: &crate::opening_book::BookConfig) -> Self {
        Self {
            provider: match book.provider.as_str() {
                "off" => ConfigurationBookProvider::Off,
                "xg" => ConfigurationBookProvider::Xg,
                "backgammondb" => ConfigurationBookProvider::Backgammondb,
                _ => ConfigurationBookProvider::Automatic,
            },
            path: book.path.clone(),
            xg_path: book.xg_path.clone(),
        }
    }
}
impl ConfigurationBook {
}

pub(crate) async fn update(
    state_ref: &AppState,
    input: UpdateConfiguration,
) -> Result<ConfigurationState> {
    {
            super::sqlite::update(state_ref, state_ref.library(), input).await
        }
}
pub(crate) async fn restore(
    state_ref: &AppState,
    input: RestoreConfiguration,
) -> Result<ConfigurationState> {
    {
            super::sqlite::restore(state_ref, state_ref.library(), input).await
        }
}
