//! Explicit named snapshots of the shared current configuration.
use crate::{api::AppState, configuration::*};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateConfigurationProfile {
    pub name: String,
    pub expected_state_revision: i64,
    pub configuration: ProfileConfiguration,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateDefaultConfigurationProfile {
    pub name: String,
    pub expected_state_revision: i64,
    pub expected_source_revision: i64,
    pub source_action: ProfileSourceAction,
    pub current_configuration: ProfileConfiguration,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameConfigurationProfile {
    pub name: String,
    pub expected_state_revision: i64,
    pub expected_profile_revision: i64,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveConfigurationProfile {
    pub expected_state_revision: i64,
    pub expected_profile_revision: i64,
    pub configuration: ProfileConfiguration,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteConfigurationProfile {
    pub expected_state_revision: i64,
    pub expected_profile_revision: i64,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidateConfigurationProfile {
    pub expected_profile_revision: i64,
}
#[derive(Debug, Serialize)]
pub struct ConfigurationValidation {
    pub valid: bool,
    pub issues: Vec<ConfigurationIssue>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileSourceAction {
    Keep,
    SaveCurrent,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivateConfigurationProfile {
    pub expected_state_revision: i64,
    pub expected_target_revision: i64,
    pub expected_source_revision: i64,
    pub source_action: ProfileSourceAction,
    pub current_configuration: ProfileConfiguration,
}

pub(crate) async fn list(app: &AppState) -> Result<Vec<ConfigurationProfile>> {
    sqlite::list_profiles(app.library()).await
}

pub(crate) async fn get_by_id(app: &AppState, id: Uuid) -> Result<ConfigurationProfile> {
    sqlite::get_profile(app.library(), id).await
}

pub(crate) async fn create(
    app: &AppState,
    input: CreateConfigurationProfile,
) -> Result<ConfigurationState> {
    sqlite::create_profile(app, app.library(), input).await
}

pub(crate) async fn create_from_defaults(
    app: &AppState,
    input: CreateDefaultConfigurationProfile,
) -> Result<ConfigurationState> {
    sqlite::create_default_profile(app.library(), input).await
}

pub(crate) async fn rename(
    app: &AppState,
    id: Uuid,
    input: RenameConfigurationProfile,
) -> Result<ConfigurationState> {
    sqlite::rename_profile(app.library(), id, input).await
}

pub(crate) async fn save_snapshot(
    app: &AppState,
    id: Uuid,
    input: SaveConfigurationProfile,
) -> Result<ConfigurationState> {
    sqlite::save_profile_snapshot(app, app.library(), id, input).await
}

pub(crate) async fn delete(
    app: &AppState,
    id: Uuid,
    input: DeleteConfigurationProfile,
) -> Result<ConfigurationState> {
    sqlite::delete_profile(app.library(), id, input).await
}

pub(crate) async fn validate(
    app: &AppState,
    id: Uuid,
    input: ValidateConfigurationProfile,
) -> Result<ConfigurationValidation> {
    sqlite::validate_profile(app, app.library(), id, input).await
}

pub(crate) async fn activate(
    app: &AppState,
    id: Uuid,
    input: ActivateConfigurationProfile,
) -> Result<ConfigurationState> {
    sqlite::activate_profile(app, app.library(), id, input).await
}
