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



#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::Engine, opening_book::BookConfig, settings::AppSettings};
    use sqlx::PgPool;

    async fn read(pool: &PgPool) -> Result<ConfigurationState> {
        let state = AppState::new(pool.clone(), Engine::new("/missing/gnubg".into()));
        super::read(&state).await
    }

    fn base() -> ProfileConfiguration {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/configuration-normalization.json"
        ))
        .unwrap();
        normalize(serde_json::from_value(fixture["base"].clone()).unwrap()).unwrap()
    }

    /// Every profile setting differs from `base` and from the table defaults.
    fn changed() -> ProfileConfiguration {
        let mut config = base();
        config.general.player_name = "Changed".into();
        config.analysis.engine = ConfigurationEngine::NeonGammonNative;
        config.analysis.plies = 2;
        config.play.engine = ConfigurationEngine::NeonGammonNative;
        config.play.plies = 2;
        config.play.top_two = true;
        config.play.default_mode = crate::play::PlayMode::Tutor;
        config.play.tutor_threshold = 0.125;
        config.play.training_auto_analysis = false;
        config.appearance.bearoff_direction = ConfigurationDirection::Left;
        config.opening_book = ConfigurationBook {
            provider: ConfigurationBookProvider::Xg,
            path: "/changed/book.sqlite".into(),
            xg_path: "/changed/XG.ob".into(),
        };
        config
    }

    async fn app(pool: &PgPool) -> AppSettings {
        sqlx::query_as("SELECT * FROM app_settings")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn book(pool: &PgPool) -> BookConfig {
        sqlx::query_as("SELECT version,provider,path,xg_path FROM opening_book_settings")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// The tables must repeat the profile settings of the configuration.
    async fn assert_projected(pool: &PgPool, expected: &ProfileConfiguration) {
        let mut projected = base();
        ProfileSettings::from(&app(pool).await).apply(&mut projected);
        projected.opening_book = ConfigurationBook::from(&book(pool).await);
        assert_eq!(value(&projected), value(expected));
        let mut tx = pool.begin().await.unwrap();
        let state = state(&mut tx).await.unwrap();
        assert_eq!(value(&state.current_configuration), value(expected));
    }

    async fn rows(pool: &PgPool) -> AppState {
        let state = AppState::new(pool.clone(), Engine::new("/missing/gnubg".into()));
        begin(&state).await.unwrap().commit().await.unwrap();
        state
    }

    async fn initialize_base(pool: &PgPool) {
        let _state = rows(pool).await;
        let mut tx = pool.begin().await.unwrap();
        let config = base();
        let active = state(&mut tx).await.unwrap().active_profile.id;
        sqlx::query("UPDATE configuration_profiles SET configuration=$1 WHERE id=$2")
            .bind(value(&config))
            .bind(active)
            .execute(&mut *tx)
            .await
            .unwrap();
        write_state(&mut tx, &config, active).await.unwrap();
        tx.commit().await.unwrap();
        assert_projected(pool, &base()).await;
    }

    fn settings(current: AppSettings, config: &ProfileConfiguration) -> AppSettings {
        AppSettings {
            player_name: config.general.player_name.clone(),
            analysis_engine: enum_string(&config.analysis.engine),
            analysis_plies: config.analysis.plies,
            play_engine: enum_string(&config.play.engine),
            play_plies: config.play.plies,
            play_top_two: config.play.top_two,
            bearoff_direction: enum_string(&config.appearance.bearoff_direction),
            default_play_mode: config.play.default_mode,
            tutor_threshold: config.play.tutor_threshold,
            training_auto_analysis: config.play.training_auto_analysis,
            ..current
        }
    }

    fn book_settings(config: &ProfileConfiguration) -> BookConfig {
        BookConfig {
            version: 0,
            provider: enum_string(&config.opening_book.provider),
            path: config.opening_book.path.clone(),
            xg_path: config.opening_book.xg_path.clone(),
        }
    }

    async fn save_all(pool: &PgPool, config: &ProfileConfiguration) {
        let app = settings(app(pool).await, config);
        let mut tx = pool.begin().await.unwrap();
        save_app(&mut tx, &app).await.unwrap();
        save_book(&mut tx, &book_settings(config)).await.unwrap();
        tx.commit().await.unwrap();
    }



}
