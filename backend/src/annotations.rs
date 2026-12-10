//! Personal plaintext Markdown notes and tags, addressed by imported target UUIDs.
use crate::api::{ApiError, ApiResult, AppState};
use crate::domain_error::DomainError;
use crate::search::literal_pattern;
use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

pub(crate) mod sqlite;

/// Built-in tag names seeded when a library first gains a shared catalog.
pub const SUGGESTED_ANNOTATION_TAGS: &[&str] = &[
    "anchor",
    "backgame",
    "bearoff",
    "blitz",
    "blunder",
    "checker play",
    "contact",
    "cube",
    "double",
    "endgame",
    "error",
    "holding game",
    "opening",
    "pass",
    "prime",
    "race",
    "redouble",
    "rollout",
    "study",
    "take",
    "timing",
    "too good",
    "volatility",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationTagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Pink,
}

impl AnnotationTagColor {
    pub const ALL: [Self; 8] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Cyan,
        Self::Blue,
        Self::Purple,
        Self::Pink,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Cyan => "cyan",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|color| color.as_str() == value)
    }
}

/// The display properties of a catalog entry, without aggregating its usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationTagStyle {
    pub name: String,
    pub color: Option<AnnotationTagColor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationTag {
    pub name: String,
    /// Number of saved annotations using this tag across the main library.
    pub uses: i64,
    pub color: Option<AnnotationTagColor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnotationKind {
    Match,
    Position,
    Game,
    Move,
}

impl AnnotationKind {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "match" => Ok(Self::Match),
            "position" => Ok(Self::Position),
            "game" => Ok(Self::Game),
            "move" => Ok(Self::Move),
            _ => bail!("kind must be match, position, game or move"),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Match => "match",
            Self::Position => "position",
            Self::Game => "game",
            Self::Move => "move",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    /// Null for an existing target without a saved annotation.
    pub id: Option<Uuid>,
    pub target_kind: AnnotationKind,
    pub target_id: Uuid,
    pub tags: Vec<String>,
    /// Plaintext Markdown; never interpreted as trusted HTML.
    pub comment: String,
    /// Zero until first save. Supply this value as expected_version when saving.
    pub version: i64,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
pub struct AnnotationUpdate {
    pub tags: Vec<String>,
    pub comment: String,
    pub expected_version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotationHit {
    pub id: Uuid,
    pub target_kind: AnnotationKind,
    pub target_id: Uuid,
    pub match_uuid: Uuid,
    pub filename: String,
    pub white: String,
    pub black: String,
    pub game_no: Option<i32>,
    pub ply: Option<i32>,
    pub tags: Vec<String>,
    pub comment_excerpt: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AnnotationPage {
    pub items: Vec<AnnotationHit>,
    pub next_cursor: Option<Uuid>,
    /// Total matching rows when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct SearchQuery {
    /// Literal substring, 3–200 characters. Omit only when supplying an exact tag.
    pub q: Option<String>,
    /// Exact normalized tag; can be combined with the text and kind filters.
    pub tag: Option<String>,
    pub kind: Option<AnnotationKind>,
    pub after: Option<Uuid>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
    pub limit: Option<i64>,
    /// Restrict all note scopes to one logical database.
    pub database_id: Option<Uuid>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TagQuery {
    /// Optional literal tag substring, at most 64 characters.
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub database_id: Option<Uuid>,
}

pub(crate) const MAX_TAGS: usize = 30;
/// Joins an `annotations` row (`a`) to every target table that resolves back to
/// its owning `match_uuid`.
pub(crate) const ANNOTATION_MATCH_JOIN_SQL: &str = "annotations a LEFT JOIN positions p ON p.id=a.position_uuid LEFT JOIN match_games g ON g.id=a.game_uuid LEFT JOIN match_moves mv ON mv.id=a.move_uuid";
/// Owning `match_uuid` expression for [`ANNOTATION_MATCH_JOIN_SQL`].
pub(crate) const ANNOTATION_MATCH_UUID_EXPR: &str =
    "coalesce(a.match_uuid,p.match_uuid,g.match_uuid,mv.match_uuid)";
/// Subquery `FROM … WHERE` joining `annotations` (`n`) to an outer `matches m`.
pub(crate) const MATCH_ANNOTATION_EXISTS_FROM: &str = "FROM annotations n LEFT JOIN positions np ON np.id=n.position_uuid LEFT JOIN match_games ng ON ng.id=n.game_uuid LEFT JOIN match_moves nm ON nm.id=n.move_uuid WHERE coalesce(n.match_uuid,np.match_uuid,ng.match_uuid,nm.match_uuid)=m.id";

pub(crate) async fn load_target_annotation(
    state: &AppState,
    kind: AnnotationKind,
    id: Uuid,
) -> Result<Annotation, DomainError> {
    sqlite::load(state.library(), kind, id).await
}

/// Fetch all saved position and move annotations belonging to one source game.
pub(crate) async fn load_game_move_annotations(
    state: &AppState,
    match_id: Uuid,
    game_no: i32,
) -> Result<Vec<Annotation>, DomainError> {
    if game_no <= 0 {
        return Err(DomainError::invalid("game_no must be positive"));
    }
    sqlite::game_moves(state.library(), match_id, game_no).await
}

pub(crate) fn normalize_tag(tag: &str) -> ApiResult<String> {
    if tag.chars().any(char::is_control) {
        return Err(ApiError::invalid("Tags cannot contain control characters"));
    }
    let tag = tag_spelling(tag);
    if tag.chars().count() > 64 {
        return Err(ApiError::invalid("Tags must be at most 64 characters"));
    }
    Ok(tag)
}

/// Canonical spelling, also used by the main library's annotation tag schema.
pub(crate) fn tag_spelling(tag: &str) -> String {
    tag.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn validate_update(mut update: AnnotationUpdate) -> ApiResult<AnnotationUpdate> {
    if update.expected_version < 0 {
        return Err(ApiError::invalid("expected_version must be nonnegative"));
    }
    validate_comment(&update.comment)?;
    update.tags = normalize_tag_list(update.tags)?;
    Ok(update)
}

pub(crate) fn validate_comment(comment: &str) -> ApiResult<()> {
    if comment.chars().count() > 20_000
        || comment
            .chars()
            .any(|c| c.is_control() && !['\n', '\r', '\t'].contains(&c))
    {
        return Err(ApiError::invalid(
            "Comments must be at most 20000 characters and cannot contain control characters other than line breaks and tabs",
        ));
    }
    Ok(())
}

pub(crate) fn normalize_tag_list(input: Vec<String>) -> ApiResult<Vec<String>> {
    let mut tags = BTreeSet::new();
    for tag in input {
        let normalized = normalize_tag(&tag)?;
        if !normalized.is_empty() {
            tags.insert(normalized);
        }
    }
    if tags.len() > MAX_TAGS {
        return Err(ApiError::invalid("At most 30 tags are allowed"));
    }
    Ok(tags.into_iter().collect())
}

pub(crate) async fn save_target_annotation(
    state: &AppState,
    kind: AnnotationKind,
    id: Uuid,
    update: AnnotationUpdate,
) -> Result<Annotation, DomainError> {
    sqlite::save(state.library(), kind, id, validate_update(update)?).await
}

fn limit(value: Option<i64>) -> ApiResult<i64> {
    let limit = value.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid("limit must be between 1 and 100"));
    }
    Ok(limit)
}

pub(crate) async fn run_search_annotations(
    state: &AppState,
    query: SearchQuery,
) -> Result<AnnotationPage, DomainError> {
    let raw_q = query.q.as_deref().unwrap_or("");
    let q = raw_q.trim();
    if raw_q.chars().any(char::is_control)
        || (!q.is_empty() && !(3..=200).contains(&q.chars().count()))
    {
        return Err(DomainError::invalid(
            "Search needs 3–200 characters without control characters",
        ));
    }
    let tag = query
        .tag
        .as_deref()
        .map(normalize_tag)
        .transpose()?
        .filter(|s| !s.is_empty());
    if q.is_empty() && tag.is_none() {
        return Err(DomainError::invalid("Supply search text or an exact tag"));
    }
    let limit = limit(query.limit)?;
    let offset = crate::search::page_offset(query.page, query.after.is_some(), limit)?;
    {
        let library = state.library();
        let search = sqlite::Search {
            pattern: (!q.is_empty()).then(|| literal_pattern(q)),
            tag,
            kind: query.kind,
            database_id: query.database_id,
            after: query.after,
            offset,
            limit,
        };
        sqlite::search(library, search).await
    }
}

pub(crate) async fn list_annotation_tags(
    state: &AppState,
    query: TagQuery,
) -> Result<Vec<String>, DomainError> {
    let q = normalize_tag(query.q.as_deref().unwrap_or(""))?;
    let limit = limit(query.limit)?;
    {
        sqlite::tags(
            state.library(),
            literal_pattern(&q),
            limit,
            query.database_id,
        )
        .await
    }
}
