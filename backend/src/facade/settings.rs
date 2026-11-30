//! Settings, personal configuration, named profiles, engine checks, and opening book facade methods.

use super::{BackendFacade, FacadeFuture};
use crate::{
    configuration::{
        self, ConfigurationAvailability, ConfigurationProfile, ConfigurationState,
        InitializeConfiguration, ProfileConfiguration, RestoreConfiguration, UpdateConfiguration,
    },
    opening_book::{self, BookConfigWrite, BookSettings, BookStatus, xg_book::XgBookStatus},
    profiles::{
        self, ActivateConfigurationProfile, ConfigurationValidation, CreateConfigurationProfile,
        DeleteConfigurationProfile, RenameConfigurationProfile, SaveConfigurationProfile,
        ValidateConfigurationProfile,
    },
    settings::{self, AppSettings, EngineCheckResponse, EngineInfo, OpenSageInstallation},
};
use uuid::Uuid;

impl BackendFacade {
    pub fn get_configuration(&self) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(configuration::store::read(&self.state.pool).await?)
        })
    }

    /// Read the active profile, adopting installation settings only on first launch.
    pub fn configuration_for_startup(
        &self,
        desktop_defaults: ProfileConfiguration,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            match configuration::store::read(&self.state.pool).await {
                Err(error)
                    if error.0 == axum::http::StatusCode::CONFLICT
                        && error.1.code.as_deref() == Some("configuration_not_initialized") =>
                {
                    Ok(configuration::store::initialize_from_legacy(
                        &self.state,
                        desktop_defaults,
                        None,
                    )
                    .await?)
                }
                result => Ok(result?),
            }
        })
    }

    pub fn save_configuration(
        &self,
        input: UpdateConfiguration,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(configuration::store::update(&self.state, input).await?)
        })
    }

    pub fn initialize_configuration(
        &self,
        input: InitializeConfiguration,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(configuration::store::initialize(&self.state, input).await?)
        })
    }

    pub fn restore_configuration(
        &self,
        input: RestoreConfiguration,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(configuration::store::restore(&self.state, input).await?)
        })
    }

    pub fn configuration_availability(&self) -> FacadeFuture<'_, ConfigurationAvailability> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(configuration::availability(&self.state).await?)
        })
    }

    pub fn get_settings(&self) -> FacadeFuture<'_, AppSettings> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(settings::load(&self.state).await?)
        })
    }

    pub fn save_settings(&self, settings: AppSettings) -> FacadeFuture<'_, AppSettings> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            settings::save_settings(&self.state, settings).await
        })
    }

    pub fn list_engines(&self) -> FacadeFuture<'_, Vec<EngineInfo>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            settings::list_engines(&self.state).await
        })
    }

    pub fn check_gnubg(
        &self,
        path: String,
        threads: Option<i32>,
    ) -> FacadeFuture<'_, EngineCheckResponse> {
        Box::pin(async move { settings::check_gnubg_installation(path, threads).await })
    }

    pub fn get_open_sage(&self) -> FacadeFuture<'_, OpenSageInstallation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(settings::open_sage::load(&self.state.pool).await?)
        })
    }

    pub fn verify_open_sage(
        &self,
        version: i64,
        path: String,
    ) -> FacadeFuture<'_, OpenSageInstallation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            settings::open_sage::verify_installation(&self.state, version, path).await
        })
    }

    pub fn list_profiles(&self) -> FacadeFuture<'_, Vec<ConfigurationProfile>> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::list(&self.state).await?)
        })
    }

    pub fn get_profile(&self, id: Uuid) -> FacadeFuture<'_, ConfigurationProfile> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::get_by_id(&self.state, id).await?)
        })
    }

    pub fn create_profile(
        &self,
        input: CreateConfigurationProfile,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::create(&self.state, input).await?)
        })
    }

    pub fn update_profile(
        &self,
        id: Uuid,
        input: RenameConfigurationProfile,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::rename(&self.state, id, input).await?)
        })
    }

    pub fn save_profile_snapshot(
        &self,
        id: Uuid,
        input: SaveConfigurationProfile,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::save_snapshot(&self.state, id, input).await?)
        })
    }

    pub fn delete_profile(
        &self,
        id: Uuid,
        input: DeleteConfigurationProfile,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::delete(&self.state, id, input).await?)
        })
    }

    pub fn validate_profile(
        &self,
        id: Uuid,
        input: ValidateConfigurationProfile,
    ) -> FacadeFuture<'_, ConfigurationValidation> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::validate(&self.state, id, input).await?)
        })
    }

    pub fn activate_profile(
        &self,
        id: Uuid,
        input: ActivateConfigurationProfile,
    ) -> FacadeFuture<'_, ConfigurationState> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(profiles::activate(&self.state, id, input).await?)
        })
    }

    pub fn get_opening_book(&self) -> FacadeFuture<'_, BookSettings> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            opening_book::read_settings(&self.state).await
        })
    }

    pub fn save_opening_book(&self, config: BookConfigWrite) -> FacadeFuture<'_, BookSettings> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            opening_book::write_settings(&self.state, config).await
        })
    }

    pub fn check_opening_book(&self, path: String) -> FacadeFuture<'_, BookStatus> {
        Box::pin(async move { opening_book::check_book_path(path).await })
    }

    pub fn install_opening_book(&self, path: String) -> FacadeFuture<'_, BookStatus> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            opening_book::install_book_path(&self.state, path).await
        })
    }

    pub fn check_xg_opening_book(&self, path: String) -> FacadeFuture<'_, XgBookStatus> {
        Box::pin(async move { opening_book::check_xg_book_path(&self.state, path).await })
    }

    pub fn install_xg_opening_book(&self, path: String) -> FacadeFuture<'_, XgBookStatus> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            opening_book::install_xg_book_path(&self.state, path).await
        })
    }
}
