//! Virtual player profiles group real profiles without changing them. Each
//! real profile belongs to at most one virtual profile; removing a member or
//! deleting the virtual profile leaves every real profile as it was.
mod sqlite;

use super::{PlayerAlias, PlayerRating, PlayerRatingPoint, clean_name};
use crate::domain_error::DomainError;
use crate::{
    api::{ApiError, ApiResult, AppState},
    databases::conflict,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Bounds the overview; one person rarely needs more than a few.
const MAX_VIRTUAL_PROFILES: i64 = 500;

/// The virtual profile a real profile belongs to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VirtualPlayerRef {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VirtualPlayerProfile {
    pub id: Uuid,
    pub name: String,
    /// Chosen as My player profile in Settings.
    pub is_me: bool,
    pub version: i64,
    pub member_count: i64,
    /// Distinct matches of all members.
    pub match_count: i64,
    /// The matches that can enter the PR once analyzed: all but bot matches
    /// played with learning aids or still running in Competition mode.
    pub rateable_match_count: i64,
    pub game_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct VirtualPlayerMember {
    pub id: Uuid,
    pub display_name: String,
    pub aliases: Vec<PlayerAlias>,
    pub match_count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct VirtualPlayerDetails {
    #[serde(flatten)]
    pub profile: VirtualPlayerProfile,
    /// Members in name order.
    pub members: Vec<VirtualPlayerMember>,
    pub ratings: Vec<PlayerRating>,
    /// Per-match ratings, oldest first. Bot matches count only when played
    /// in Competition mode without learning aids.
    pub rating_history: Vec<PlayerRatingPoint>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VirtualPlayerList {
    pub items: Vec<VirtualPlayerProfile>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualPlayerCreate {
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualPlayerRename {
    pub name: String,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualPlayerMemberWrite {
    pub profile_id: Uuid,
    pub version: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MyPlayerProfile {
    /// The virtual profile that counts as "me", if any.
    pub profile: Option<VirtualPlayerRef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MyPlayerProfileWrite {
    /// Null makes no virtual profile "me".
    pub id: Option<Uuid>,
}

const MEMBER_COUNT: &str =
    "(SELECT count(*) FROM virtual_player_members v WHERE v.virtual_id=vp.id)";
const MATCH_COUNT: &str =
    "(SELECT count(DISTINCT s.match_id) FROM virtual_player_sides s WHERE s.virtual_id=vp.id)";
const RATEABLE_MATCH_COUNT: &str = "(SELECT count(DISTINCT s.match_id) FROM virtual_player_sides s
     WHERE s.virtual_id=vp.id AND s.rated)";
const GAME_COUNT: &str = "(SELECT count(*) FROM match_games g WHERE g.match_uuid IN (
        SELECT s.match_id FROM virtual_player_sides s WHERE s.virtual_id=vp.id))";

pub(crate) async fn list_virtual_service(
    state: &AppState,
) -> Result<VirtualPlayerList, DomainError> {
    state.library().read(sqlite::list).await
}

pub(crate) async fn create_virtual_service(
    state: &AppState,
    name: &str,
) -> Result<VirtualPlayerDetails, DomainError> {
    let name = virtual_name(name)?;
    sqlite::create(state.library(), name.to_owned()).await
}

pub(crate) async fn get_virtual_service(
    state: &AppState,
    id: Uuid,
) -> Result<VirtualPlayerDetails, DomainError> {
    state
        .library()
        .read(move |db| sqlite::details(db, id))
        .await
}

pub(crate) async fn list_virtual_members_service(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<VirtualPlayerMember>, DomainError> {
    state
        .library()
        .read(move |db| sqlite::list_members(db, id))
        .await
}

pub(crate) async fn rename_virtual_service(
    state: &AppState,
    id: Uuid,
    name: &str,
    version: i64,
) -> Result<VirtualPlayerDetails, DomainError> {
    let name = virtual_name(name)?;
    sqlite::rename(state.library(), id, name.to_owned(), version).await
}

pub(crate) async fn delete_virtual_service(
    state: &AppState,
    id: Uuid,
    version: i64,
) -> Result<(), DomainError> {
    sqlite::delete(state.library(), id, version).await
}

pub(crate) async fn add_virtual_member_service(
    state: &AppState,
    id: Uuid,
    profile_id: Uuid,
    version: i64,
) -> Result<VirtualPlayerDetails, DomainError> {
    sqlite::add_member(state.library(), id, profile_id, version).await
}

pub(crate) async fn remove_virtual_member_service(
    state: &AppState,
    id: Uuid,
    profile_id: Uuid,
    version: i64,
) -> Result<VirtualPlayerDetails, DomainError> {
    sqlite::remove_member(state.library(), id, profile_id, version).await
}

pub(crate) async fn get_my_profile_service(
    state: &AppState,
) -> Result<MyPlayerProfile, DomainError> {
    state.library().read(sqlite::me).await
}

pub(crate) async fn set_my_profile_service(
    state: &AppState,
    id: Option<Uuid>,
) -> Result<MyPlayerProfile, DomainError> {
    sqlite::set_me(state.library(), id).await
}

fn virtual_name(value: &str) -> ApiResult<&str> {
    let name = clean_name(value, 120)?;
    if name.is_empty() {
        return Err(ApiError::invalid(
            "Enter a name for the virtual player profile",
        ));
    }
    Ok(name)
}

fn taken() -> ApiError {
    conflict("A virtual player profile with this name already exists")
}

fn changed() -> ApiError {
    conflict("Virtual player profile changed; reload before saving")
}

fn already_member() -> ApiError {
    conflict("Player profile already belongs to another virtual profile; remove it there first")
}
