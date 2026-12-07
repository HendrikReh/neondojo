#[cfg(any(test, feature = "postgres-reference"))]
use super::validation::resources;
#[cfg(any(test, feature = "postgres-reference"))]
use super::validation::{changed_resources, enum_string, normalize};
use super::*;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{Postgres, Row, Transaction};

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn error_thresholds<'e>(
    executor: impl sqlx::PgExecutor<'e>,
) -> anyhow::Result<ErrorThresholds> {
    let saved: Option<sqlx::types::Json<Value>> = sqlx::query_scalar(
        "SELECT current_configuration #> '{analysis,error_thresholds}' FROM configuration_state WHERE singleton",
    )
    .fetch_optional(executor)
    .await?
    .flatten();
    if let Some(sqlx::types::Json(value)) = saved {
        match serde_json::from_value::<ErrorThresholds>(value) {
            Ok(thresholds) if thresholds.valid() => return Ok(thresholds),
            _ => tracing::warn!("Invalid saved error thresholds; using defaults"),
        }
    }
    Ok(ErrorThresholds::default())
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn lock(
    tx: &mut Transaction<'_, Postgres>,
) -> std::result::Result<(), sqlx::Error> {
    crate::advisory_locks::xact_lock(tx, crate::advisory_locks::CONFIGURATION_PROFILES).await
}
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn begin(state: &AppState) -> Result<Transaction<'_, Postgres>> {
    crate::settings::load(state).await?;
    crate::opening_book::load(state).await?;
    let mut tx = state.reference_pool().begin().await?;
    lock(&mut tx).await?;
    Ok(tx)
}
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
#[cfg(any(test, feature = "postgres-reference"))]
const PROFILE_SELECT: &str =
    "SELECT id,name,revision,configuration,created_at,updated_at FROM configuration_profiles";
#[cfg(any(test, feature = "postgres-reference"))]
fn profile_row(row: sqlx::postgres::PgRow) -> Result<ConfigurationProfile> {
    Ok(ConfigurationProfile {
        id: row.get("id"),
        name: row.get("name"),
        revision: row.get("revision"),
        configuration: configuration(row.get("configuration"))?,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn profile(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> Result<ConfigurationProfile> {
    let row = sqlx::query(&format!("{PROFILE_SELECT} WHERE id=$1"))
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| {
            ConfigurationError::new(
                StatusCode::NOT_FOUND,
                "profile_not_found",
                "Profile not found",
            )
        })?;
    profile_row(row)
}
#[cfg(any(test, feature = "postgres-reference"))]
/// All profiles in display order, read with one query.
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn profiles(
    tx: &mut Transaction<'_, Postgres>,
) -> Result<Vec<ConfigurationProfile>> {
    sqlx::query(&format!("{PROFILE_SELECT} ORDER BY name_key,id"))
        .fetch_all(&mut **tx)
        .await?
        .into_iter()
        .map(profile_row)
        .collect()
}
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn state(tx: &mut Transaction<'_, Postgres>) -> Result<ConfigurationState> {
    let row = sqlx::query("SELECT revision,active_profile_id,current_configuration FROM configuration_state WHERE singleton=true FOR UPDATE")
        .fetch_one(&mut **tx)
        .await?;
    let active_profile = profile(tx, row.get("active_profile_id")).await?;
    let current_configuration = configuration(row.get("current_configuration"))?;
    let differences = super::differences(&active_profile.configuration, &current_configuration);
    Ok(ConfigurationState {
        revision: row.get("revision"),
        active_profile,
        current_configuration,
        dirty: !differences.is_empty(),
        differences,
        profile: None,
    })
}
pub(crate) async fn read(app: &AppState) -> Result<ConfigurationState> {
    match app.storage() {
        crate::api::StorageRef::Library(library) => super::sqlite::read(library).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await?;
            lock(&mut tx).await?;
            let result = state(&mut tx).await?;
            tx.commit().await?;
            Ok(result)
        }
    }
}
pub(crate) fn revision(expected: i64, actual: i64) -> Result<()> {
    if expected == actual {
        Ok(())
    } else {
        Err(ConfigurationError::conflict())
    }
}
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn name(
    tx: &mut Transaction<'_, Postgres>,
    name: &str,
) -> Result<(String, String)> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(ConfigurationError::invalid(
            "name",
            "Profile name must contain 1–80 characters and no control characters",
        ));
    }
    let (display, key): (String, String) =
        sqlx::query_as("SELECT normalize($1, NFC),lower(normalize($1, NFC))")
            .bind(trimmed)
            .fetch_one(&mut **tx)
            .await?;
    if display.chars().count() > 80 {
        return Err(ConfigurationError::invalid(
            "name",
            "Profile name must contain at most 80 characters",
        ));
    }
    Ok((display, key))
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

    #[cfg(any(test, feature = "postgres-reference"))]
    /// The only statement that changes profile settings in `app_settings`.
    async fn project(&self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        sqlx::query("UPDATE app_settings SET version=version+1,player_name=$1,analysis_engine=$2,analysis_plies=$3,play_engine=$4,play_plies=$5,bearoff_direction=$6,default_play_mode=$7,tutor_threshold=$8,training_auto_analysis=$9,play_top_two=$10 WHERE singleton=true AND (player_name,analysis_engine,analysis_plies,play_engine,play_plies,bearoff_direction,default_play_mode,tutor_threshold,training_auto_analysis,play_top_two) IS DISTINCT FROM ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)")
            .bind(&self.player_name)
            .bind(enum_string(&self.analysis_engine))
            .bind(self.analysis_plies)
            .bind(enum_string(&self.play_engine))
            .bind(self.play_plies)
            .bind(enum_string(&self.bearoff_direction))
            .bind(self.default_play_mode)
            .bind(self.tutor_threshold)
            .bind(self.training_auto_analysis)
            .bind(self.play_top_two)
            .execute(&mut **tx)
            .await?;
        Ok(())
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
    #[cfg(any(test, feature = "postgres-reference"))]
    /// The only statement that changes a saved book choice. Only the defaults of
    /// a new or older installation are filled in elsewhere, by `opening_book::load`.
    async fn project(&self, tx: &mut Transaction<'_, Postgres>) -> Result<()> {
        sqlx::query("UPDATE opening_book_settings SET version=version+1,provider=$1,path=$2,xg_path=$3 WHERE singleton=true AND (provider,path,xg_path) IS DISTINCT FROM ($1,$2,$3)")
            .bind(enum_string(&self.provider))
            .bind(&self.path)
            .bind(&self.xg_path)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
}
#[cfg(any(test, feature = "postgres-reference"))]
async fn project_settings(
    tx: &mut Transaction<'_, Postgres>,
    config: &ProfileConfiguration,
) -> Result<()> {
    ProfileSettings::from(config).project(tx).await?;
    config.opening_book.project(tx).await
}

#[cfg(any(test, feature = "postgres-reference"))]
/// The one way to change the current configuration. The profile settings that
/// engine, job and book code read from their own tables follow it.
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn write_state(
    tx: &mut Transaction<'_, Postgres>,
    config: &ProfileConfiguration,
    active: Uuid,
) -> Result<()> {
    project_settings(tx, config).await?;
    sqlx::query("UPDATE configuration_state SET revision=revision+1,current_configuration=$1,active_profile_id=$2,updated_at=now() WHERE singleton=true").bind(value(config)).bind(active).execute(&mut **tx).await?;
    Ok(())
}
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn bump(tx: &mut Transaction<'_, Postgres>) -> Result<()> {
    sqlx::query(
        "UPDATE configuration_state SET revision=revision+1,updated_at=now() WHERE singleton=true",
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
pub(crate) async fn update(
    state_ref: &AppState,
    input: UpdateConfiguration,
) -> Result<ConfigurationState> {
    match state_ref.storage() {
        crate::api::StorageRef::Library(library) => {
            super::sqlite::update(state_ref, library, input).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(_) => {
            let config = normalize(input.configuration)?;
            let mut tx = begin(state_ref).await?;
            let before = state(&mut tx).await?;
            revision(input.expected_revision, before.revision)?;
            if value(&config) != value(&before.current_configuration) {
                let issues =
                    changed_resources(state_ref, &mut tx, &before.current_configuration, &config)
                        .await?;
                if !issues.is_empty() {
                    return Err(ConfigurationError::resources(issues));
                }
                write_state(&mut tx, &config, before.active_profile.id).await?;
            }
            let result = state(&mut tx).await?;
            tx.commit().await?;
            Ok(result)
        }
    }
}
pub(crate) async fn restore(
    state_ref: &AppState,
    input: RestoreConfiguration,
) -> Result<ConfigurationState> {
    match state_ref.storage() {
        crate::api::StorageRef::Library(library) => {
            super::sqlite::restore(state_ref, library, input).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(_) => {
            let mut tx = begin(state_ref).await?;
            let before = state(&mut tx).await?;
            revision(input.expected_state_revision, before.revision)?;
            revision(
                input.expected_profile_revision,
                before.active_profile.revision,
            )?;
            let config = normalize(before.active_profile.configuration.clone())?;
            let issues = resources(state_ref, &mut tx, &config, true, true).await?;
            if !issues.is_empty() {
                return Err(ConfigurationError::resources(issues));
            }
            if before.dirty {
                write_state(&mut tx, &config, before.active_profile.id).await?;
            }
            let result = state(&mut tx).await?;
            tx.commit().await?;
            Ok(result)
        }
    }
}

/// Compare the effective configuration so an unchanged write keeps its
/// revision. Refresh the derived settings tables in either case.
#[cfg(any(test, feature = "postgres-reference"))]
async fn edit_current_settings(
    tx: &mut Transaction<'_, Postgres>,
    edit: impl FnOnce(&mut ProfileConfiguration),
) -> Result<()> {
    let state = state(tx).await?;
    let mut config = state.current_configuration;
    let before = value(&config);
    edit(&mut config);
    if value(&config) == before {
        return project_settings(tx, &config).await;
    }
    write_state(tx, &config, state.active_profile.id).await
}

/// Saves the profile settings of `PUT /api/settings`.
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn save_app(
    tx: &mut Transaction<'_, Postgres>,
    app: &crate::settings::AppSettings,
) -> Result<()> {
    let settings = ProfileSettings::from(app);
    edit_current_settings(tx, |config| settings.apply(config)).await
}
/// Saves the book choice of `PUT /api/opening-book`, like [`save_app`].
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn save_book(
    tx: &mut Transaction<'_, Postgres>,
    book: &crate::opening_book::BookConfig,
) -> Result<()> {
    let book = ConfigurationBook::from(book);
    edit_current_settings(tx, |config| config.opening_book = book).await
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

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn every_write_changes_the_configuration_and_its_projection(pool: PgPool) {
        initialize_base(&pool).await;
        for (config, through_settings) in [
            (changed(), false),
            (base(), true),
            (changed(), true),
            (base(), false),
        ] {
            let revision = read(&pool).await.unwrap().revision;
            if through_settings {
                save_all(&pool, &config).await;
            } else {
                let mut tx = pool.begin().await.unwrap();
                let active = state(&mut tx).await.unwrap().active_profile.id;
                write_state(&mut tx, &config, active).await.unwrap();
                tx.commit().await.unwrap();
            }
            assert_projected(&pool, &config).await;
            assert!(read(&pool).await.unwrap().revision > revision);
        }
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn unchanged_book_repairs_projections_without_revising_the_profile(pool: PgPool) {
        initialize_base(&pool).await;
        sqlx::query("UPDATE app_settings SET player_name='Drifted'")
            .execute(&pool)
            .await
            .unwrap();
        let before = read(&pool).await.unwrap();
        let mut tx = pool.begin().await.unwrap();
        save_book(&mut tx, &book_settings(&before.current_configuration))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_projected(&pool, &before.current_configuration).await;
        assert_eq!(read(&pool).await.unwrap().revision, before.revision);
    }

    /// A changed table value cannot outlive the next write.
    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn a_write_repairs_a_projection_that_drifted(pool: PgPool) {
        initialize_base(&pool).await;
        sqlx::query("UPDATE app_settings SET player_name='Drifted',play_plies=3")
            .execute(&pool)
            .await
            .unwrap();
        let mut config = base();
        config.opening_book.path = "/another/book.sqlite".into();
        let mut tx = pool.begin().await.unwrap();
        save_book(&mut tx, &book_settings(&config)).await.unwrap();
        tx.commit().await.unwrap();
        assert_projected(&pool, &config).await;
    }
}
