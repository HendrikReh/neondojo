use crate::domain_error::{DomainError, DomainResult};
use crate::{
    api::AppState,
    databases::conflict,
    match_analysis::{match_performance_rating, performance_rating_value},
    search::literal_pattern,
};
use chrono::{Datelike, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

mod common;
mod comparison;
mod xg;
pub use common::CommonDecisions;
use common::DecisionSource;
pub use comparison::{RatingComparison, compare_ratings};
pub use xg::XgReference;
pub(crate) use xg::xg_reference;
mod countries;
pub(crate) mod sqlite;
pub use countries::{Country, countries, country_for_code};
mod virtual_profiles;
pub use virtual_profiles::{
    MyPlayerProfile, MyPlayerProfileWrite, VirtualPlayerCreate, VirtualPlayerDetails,
    VirtualPlayerList, VirtualPlayerMember, VirtualPlayerMemberWrite, VirtualPlayerProfile,
    VirtualPlayerRef, VirtualPlayerRename,
};
pub(crate) use virtual_profiles::{
    add_virtual_member_service, create_virtual_service, delete_virtual_service,
    get_my_profile_service, get_virtual_service, list_virtual_members_service,
    list_virtual_service, remove_virtual_member_service, rename_virtual_service,
    set_my_profile_service,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerProfile {
    pub id: Uuid,
    pub display_name: String,
    pub first_name: String,
    pub last_name: String,
    pub version: i64,
    pub match_count: i64,
    pub game_count: i64,
    pub country_code: Option<String>,
    /// The virtual profile this profile belongs to, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub virtual_profile: Option<VirtualPlayerRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerAlias {
    pub platform: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerSearchHit {
    #[serde(flatten)]
    pub profile: PlayerProfile,
    /// Alias responsible for the hit when the visible name does not match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matching_alias: Option<PlayerAlias>,
    /// Platforms of the profile's aliases, sorted. Listed only when another
    /// listed profile has the same display name, so the rows can be told apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub name_platforms: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerRating {
    pub profile: String,
    pub value: f64,
    /// Saved checker losses over the contributing unforced checker plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checker_value: Option<f64>,
    /// Remaining losses over the contributing close cube decisions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cube_value: Option<f64>,
    pub match_count: i64,
    pub decisions: i64,
}

/// Unrounded losses in rating units, including any one-point multiplier.
/// Kept in process so comparisons use exactly the same inputs as the full profile.
#[derive(Debug, Clone, Default)]
pub struct RatingContribution {
    side: i16,
    loss: f64,
    checker_loss: Option<f64>,
    checker_decisions: i64,
    source: Option<DecisionSource>,
    multiplier: f64,
}

/// One fully analyzed match of the player, for a rating trend.
#[derive(Debug, Clone, Serialize)]
pub struct PlayerRatingPoint {
    #[serde(skip)]
    pub contribution: RatingContribution,
    pub match_id: Uuid,
    /// Date or year played, or the import date when the match records neither.
    pub date: crate::databases::MatchDate,
    pub profile: String,
    pub value: f64,
    /// Unforced checker plays and close cube decisions behind the value.
    pub decisions: i64,
    /// The same rating for checker play alone: saved checker losses over
    /// unforced checker plays. Absent without such plays.
    pub checker_value: Option<f64>,
    /// The remaining loss over close cube decisions. Absent without them.
    pub cube_value: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerDetails {
    #[serde(flatten)]
    pub profile: PlayerProfile,
    pub birth_year: Option<i32>,
    /// Manually entered PR, independent of the ratings calculated from matches.
    pub profile_pr: Option<f64>,
    pub comment: String,
    pub tags: Vec<String>,
    /// The matches that can enter the PR once analyzed: all but bot matches
    /// played with learning aids or still running in Competition mode.
    pub rateable_match_count: i64,
    pub aliases: Vec<PlayerAlias>,
    pub ratings: Vec<PlayerRating>,
    /// Per-match ratings, oldest first.
    pub rating_history: Vec<PlayerRatingPoint>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlayerNameWrite {
    pub first_name: String,
    pub last_name: String,
    pub version: i64,
}

#[derive(Debug, Clone)]
pub struct PlayerProfileWrite {
    pub name: PlayerNameWrite,
    pub country_code: Option<String>,
    pub birth_year: Option<i32>,
    pub profile_pr: Option<f64>,
    pub comment: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlayerMerge {
    pub source_id: Uuid,
    pub source_version: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlayerAliasWrite {
    pub platform: String,
    pub name: String,
    pub version: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerSort {
    #[default]
    Name,
    Matches,
    Games,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerSortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PlayerQuery {
    pub q: Option<String>,
    /// Continues the default order (name ascending) after this profile.
    pub after: Option<Uuid>,
    /// Omitted: name. Players with equal counts follow in name order.
    #[serde(default)]
    pub sort: PlayerSort,
    /// Omitted: name ascending; match and game counts descending.
    pub direction: Option<PlayerSortDirection>,
    /// Exclude the destination profile when choosing a profile to merge.
    pub exclude_id: Option<Uuid>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
    /// Maximum profiles to return. Omitted: 50.
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerPage {
    pub items: Vec<PlayerSearchHit>,
    pub next_cursor: Option<Uuid>,
    /// Total matching players when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

/// Lightweight directory information for compact rows and pinned shortcuts.
#[derive(Debug, Clone)]
pub struct DirectoryEntry {
    pub id: Uuid,
    pub name: String,
    pub platforms: Vec<String>,
    pub profile_pr: Option<f64>,
    pub last_active: Option<crate::databases::MatchDate>,
}

/// Identity and metadata only. Inspecting a merge should never load analysis history.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeProfile {
    pub profile: PlayerProfile,
    pub birth_year: Option<i32>,
    pub profile_pr: Option<f64>,
    pub comment: String,
    pub tags: Vec<String>,
    pub aliases: Vec<PlayerAlias>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerMergePreview {
    pub target: MergeProfile,
    pub source: MergeProfile,
    pub distinct_matches: i64,
    pub combined_tags: Vec<String>,
}

/// A validated directory request, shared by both stores.
struct ListPlan {
    search: String,
    /// The `LIKE` pattern of the lowercase search.
    pattern: String,
    /// Rows to skip on a numbered page; `None` without one.
    offset: Option<i64>,
    limit: i64,
    descending: bool,
}

impl ListPlan {
    fn new(params: &PlayerQuery) -> Result<Self, DomainError> {
        let search = params.q.as_deref().unwrap_or("").trim();
        if search.chars().count() > 240 {
            return Err(DomainError::invalid("Player search is too long"));
        }
        let limit = params.limit.unwrap_or(50);
        if !(1..=100).contains(&limit) {
            return Err(DomainError::invalid("limit must be between 1 and 100"));
        }
        let offset = crate::search::page_offset(params.page, params.after.is_some(), limit)?;
        let descending = match params.direction {
            Some(direction) => direction == PlayerSortDirection::Desc,
            None => params.sort != PlayerSort::Name,
        };
        if params.after.is_some() && (params.sort != PlayerSort::Name || descending) {
            return Err(DomainError::invalid(
                "A cursor continues the name order only; use page with another sort",
            ));
        }
        Ok(Self {
            search: search.to_owned(),
            pattern: literal_pattern(search),
            offset,
            limit,
            descending,
        })
    }

    /// One more row than a page: the page and whether another follows.
    fn page(&self, items: Vec<PlayerSearchHit>, total: Option<i64>) -> PlayerPage {
        let mut items = items;
        let next_cursor = if items.len() > self.limit as usize {
            items.pop();
            items.last().map(|item| item.profile.id)
        } else {
            None
        };
        PlayerPage {
            items,
            next_cursor,
            total,
        }
    }
}

pub(crate) async fn list_players_service(
    state: &AppState,
    params: PlayerQuery,
) -> Result<PlayerPage, DomainError> {
    let plan = ListPlan::new(&params)?;
    sqlite::list(state.library(), params, plan).await
}

pub(crate) async fn get_player_details_service(
    state: &AppState,
    id: Uuid,
) -> Result<PlayerDetails, DomainError> {
    state
        .library()
        .read(move |db| sqlite::details(db, id))
        .await
}

#[derive(Default)]
struct RatingTotals {
    overall: RatingLoss,
    checker: RatingLoss,
    cube: RatingLoss,
    matches: i64,
    last_match: Option<Uuid>,
}

#[derive(Default)]
struct RatingLoss {
    loss: f64,
    decisions: i64,
}

impl RatingLoss {
    fn include(&mut self, loss: f64, decisions: i64) {
        if decisions > 0 {
            self.loss += loss;
            self.decisions += decisions;
        }
    }

    fn value(&self) -> Option<f64> {
        performance_rating_value(self.loss, self.decisions)
    }
}

impl RatingTotals {
    // Both the history builder and the comparison feed sides grouped by match.
    fn include(&mut self, point: &PlayerRatingPoint) {
        self.add(point.match_id, point.decisions, &point.contribution);
    }

    fn add(&mut self, id: Uuid, decisions: i64, c: &RatingContribution) {
        self.overall.include(c.loss, decisions);
        if self.last_match != Some(id) {
            self.matches += 1;
            self.last_match = Some(id);
        }
        if let Some(checker) = c.checker_loss {
            self.checker.include(checker, c.checker_decisions);
            self.cube
                .include(c.loss - checker, decisions - c.checker_decisions);
        }
    }

    fn rating(self, profile: String) -> Option<PlayerRating> {
        Some(PlayerRating {
            profile,
            value: self.overall.value()?,
            match_count: self.matches,
            decisions: self.overall.decisions,
            checker_value: self.checker.value(),
            cube_value: self.cube.value(),
        })
    }
}

/// The ratings of one player scope, built from its rated sides of the
/// candidate analyses. Both stores feed it the rows of each match together.
#[derive(Default)]
pub(super) struct RatingHistory {
    totals: BTreeMap<String, RatingTotals>,
    history: Vec<PlayerRatingPoint>,
}

impl RatingHistory {
    /// Add the side `side` of the analysis `result` of `match_id`.
    /// `checker_loss` is the sum of its saved checker losses, `None` when the
    /// job saved none; older jobs keep only totals and cannot be split.
    pub(super) fn add(
        &mut self,
        job: Uuid,
        match_id: Uuid,
        side: i16,
        result: &serde_json::Value,
        date: crate::databases::MatchDate,
        checker_loss: Option<f64>,
    ) {
        let Some(rating) = match_performance_rating(result) else {
            return;
        };
        let player = &rating.players[side as usize];
        let Some(value) = player.value else {
            return;
        };
        let checker_count = i64::from(player.unforced_checker_moves);
        let cube_count = i64::from(player.close_cube_decisions);
        let decisions = checker_count + cube_count;
        let loss = player.normalized_equity_loss * rating.multiplier;
        let checker_loss =
            checker_loss.map(|saved| saved.min(player.normalized_equity_loss) * rating.multiplier);
        let raw = &result["players"][side as usize];
        let source = raw["checker_decisions"]
            .as_u64()
            .zip(raw["cube_decisions"].as_u64())
            .and_then(|(checker, cube)| checker.checked_add(cube))
            .map(|expected| DecisionSource::Local { job, expected });
        let point = PlayerRatingPoint {
            match_id,
            date,
            profile: rating.profile,
            value,
            decisions,
            checker_value: checker_loss
                .and_then(|checker| performance_rating_value(checker, checker_count)),
            cube_value: checker_loss
                .and_then(|checker| performance_rating_value(loss - checker, cube_count)),
            contribution: RatingContribution {
                side,
                loss,
                checker_loss,
                checker_decisions: checker_count,
                source,
                multiplier: rating.multiplier,
            },
        };
        self.totals
            .entry(point.profile.clone())
            .or_default()
            .include(&point);
        self.history.push(point);
    }

    /// The ratings by profile and the points, oldest first. Points of one
    /// match follow by profile and side.
    pub(super) fn finish(mut self) -> (Vec<PlayerRating>, Vec<PlayerRatingPoint>) {
        self.history.sort_by(|a, b| {
            (a.date, a.match_id, &a.profile, a.contribution.side).cmp(&(
                b.date,
                b.match_id,
                &b.profile,
                b.contribution.side,
            ))
        });
        let ratings = self
            .totals
            .into_iter()
            .filter_map(|(profile, total)| total.rating(profile))
            .collect();
        (ratings, self.history)
    }
}

pub(crate) async fn update_player_service(
    state: &AppState,
    id: Uuid,
    body: PlayerNameWrite,
) -> Result<PlayerDetails, DomainError> {
    let name = clean_profile_name(body)?;
    sqlite::update(state.library(), id, name, None).await
}

pub(crate) async fn update_player_profile_service(
    state: &AppState,
    id: Uuid,
    mut body: PlayerProfileWrite,
) -> Result<PlayerDetails, DomainError> {
    body.country_code = body
        .country_code
        .map(|code| code.trim().to_ascii_uppercase())
        .filter(|code| !code.is_empty());
    if let Some(code) = &body.country_code
        && country_for_code(code).is_none()
    {
        return Err(DomainError::invalid("Choose a country from the list"));
    }
    if let Some(year) = body.birth_year
        && !(1000..=Utc::now().year()).contains(&year)
    {
        return Err(DomainError::invalid("Enter a valid year of birth"));
    }
    if let Some(pr) = body.profile_pr
        && (!pr.is_finite() || pr < 0.0)
    {
        return Err(DomainError::invalid(
            "Profile PR must be a nonnegative number",
        ));
    }
    crate::annotations::validate_comment(&body.comment)?;
    body.tags = crate::annotations::normalize_tag_list(body.tags)?;
    let name = clean_profile_name(body.name.clone())?;
    sqlite::update(state.library(), id, name, Some(body)).await
}

fn clean_profile_name(mut name: PlayerNameWrite) -> DomainResult<PlayerNameWrite> {
    name.first_name = clean_name(&name.first_name, 120)?.to_owned();
    name.last_name = clean_name(&name.last_name, 120)?.to_owned();
    Ok(name)
}

fn stale() -> DomainError {
    conflict("Player profile changed; reload before saving")
}

fn alias_taken() -> DomainError {
    conflict("Alias already belongs to a profile")
}

fn clean_name(value: &str, max: usize) -> DomainResult<&str> {
    let value = value.trim();
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(DomainError::invalid("Invalid player name"));
    }
    Ok(value)
}

pub(crate) async fn merge_players_service(
    state: &AppState,
    id: Uuid,
    body: PlayerMerge,
) -> Result<PlayerDetails, DomainError> {
    if id == body.source_id {
        return Err(DomainError::invalid("Choose a different player"));
    }
    sqlite::merge(state.library(), id, body, None).await
}

/// Source identifiers accepted when adding an alias. An empty identifier covers other sources.
pub const PLAYER_ALIAS_PLATFORMS: &[&str] =
    &["", "backgammongalaxy.com", "opengammon.com", "neondojo"];

pub(crate) async fn add_player_alias_service(
    state: &AppState,
    id: Uuid,
    body: PlayerAliasWrite,
) -> Result<PlayerDetails, DomainError> {
    let name = clean_name(&body.name, 1024)?;
    if name.is_empty() || !PLAYER_ALIAS_PLATFORMS.contains(&body.platform.as_str()) {
        return Err(DomainError::invalid("Invalid player alias"));
    }
    {
        let name = name.to_owned();
        sqlite::add_alias(state.library(), id, body.platform, name, body.version).await
    }
}
