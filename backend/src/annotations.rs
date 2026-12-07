//! Personal plaintext Markdown notes and tags, addressed by imported target UUIDs.
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
use crate::api::{ApiError, ApiResult, AppState};
use crate::domain_error::DomainError;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::Json;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Path, Query};
use crate::search::literal_pattern;
use anyhow::{Result, bail};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{Router, extract::State, routing::get};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder, Row};
use std::collections::BTreeSet;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;

mod sqlite;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::Type))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "lowercase")]
#[cfg_attr(
    any(test, feature = "postgres-reference"),
    sqlx(type_name = "text", rename_all = "lowercase")
)]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct AnnotationUpdate {
    pub tags: Vec<String>,
    pub comment: String,
    pub expected_version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct AnnotationPage {
    pub items: Vec<AnnotationHit>,
    pub next_cursor: Option<Uuid>,
    /// Total matching rows when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
pub struct TagQuery {
    /// Optional literal tag substring, at most 64 characters.
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub database_id: Option<Uuid>,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/matches/{id}/annotation",
            get(get_match_annotation).put(put_match_annotation),
        )
        .route(
            "/api/positions/{id}/annotation",
            get(get_position_annotation).put(put_position_annotation),
        )
        .route(
            "/api/games/{id}/annotation",
            get(get_game_annotation).put(put_game_annotation),
        )
        .route(
            "/api/moves/{id}/annotation",
            get(get_move_annotation).put(put_move_annotation),
        )
        .route("/api/annotations/search", get(search_annotations))
        .route("/api/tags", get(tags))
}

#[cfg(any(test, feature = "postgres-reference"))]
const ANNOTATION_COLUMNS: &str = "id,target_kind,target_id,tags,comment,version,updated_at";
pub(crate) const MAX_TAGS: usize = 30;
/// Joins an `annotations` row (`a`) to every target table that resolves back to
/// its owning `match_uuid`.
pub(crate) const ANNOTATION_MATCH_JOIN_SQL: &str = "annotations a LEFT JOIN positions p ON p.id=a.position_uuid LEFT JOIN match_games g ON g.id=a.game_uuid LEFT JOIN match_moves mv ON mv.id=a.move_uuid";
/// Owning `match_uuid` expression for [`ANNOTATION_MATCH_JOIN_SQL`].
pub(crate) const ANNOTATION_MATCH_UUID_EXPR: &str =
    "coalesce(a.match_uuid,p.match_uuid,g.match_uuid,mv.match_uuid)";
/// Subquery `FROM … WHERE` joining `annotations` (`n`) to an outer `matches m`.
pub(crate) const MATCH_ANNOTATION_EXISTS_FROM: &str = "FROM annotations n LEFT JOIN positions np ON np.id=n.position_uuid LEFT JOIN match_games ng ON ng.id=n.game_uuid LEFT JOIN match_moves nm ON nm.id=n.move_uuid WHERE coalesce(n.match_uuid,np.match_uuid,ng.match_uuid,nm.match_uuid)=m.id";

#[cfg(any(test, feature = "postgres-reference"))]
/// Applies normalized add/remove tag edits to a match-level annotation within
/// an open transaction, enforcing [`MAX_TAGS`].
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn update_match_tags(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    match_id: Uuid,
    add_tags: &[String],
    remove_tags: &[String],
) -> ApiResult<Result<(), &'static str>> {
    let old: Option<(Uuid, Vec<String>)> =
        sqlx::query_as("SELECT id,tags FROM annotations WHERE match_uuid=$1 FOR UPDATE")
            .bind(match_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(anyhow::Error::from)?;
    let mut tags = old
        .as_ref()
        .map(|(_, tags)| tags.iter().cloned().collect::<BTreeSet<_>>())
        .unwrap_or_default();
    for tag in remove_tags {
        tags.remove(tag);
    }
    tags.extend(add_tags.iter().cloned());
    if tags.len() > MAX_TAGS {
        return Ok(Err("At most 30 tags per match"));
    }
    let tags = tags.into_iter().collect::<Vec<_>>();
    if let Some((note_id, _)) = old {
        sqlx::query(
            "UPDATE annotations SET tags=$2,version=version+1,updated_at=now() WHERE id=$1",
        )
        .bind(note_id)
        .bind(tags)
        .execute(&mut **tx)
        .await
        .map_err(anyhow::Error::from)?;
    } else {
        sqlx::query("INSERT INTO annotations(id,match_uuid,tags,version) VALUES($1,$2,$3,1)")
            .bind(Uuid::new_v4())
            .bind(match_id)
            .bind(tags)
            .execute(&mut **tx)
            .await
            .map_err(anyhow::Error::from)?;
    }
    Ok(Ok(()))
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn target_exists(pool: &PgPool, kind: AnnotationKind, id: Uuid) -> Result<bool> {
    let sql = match kind {
        AnnotationKind::Match => "SELECT EXISTS(SELECT 1 FROM matches WHERE id=$1)",
        AnnotationKind::Position => "SELECT EXISTS(SELECT 1 FROM positions WHERE id=$1)",
        AnnotationKind::Game => "SELECT EXISTS(SELECT 1 FROM match_games WHERE id=$1)",
        AnnotationKind::Move => "SELECT EXISTS(SELECT 1 FROM match_moves WHERE id=$1)",
    };
    Ok(sqlx::query_scalar(sql).bind(id).fetch_one(pool).await?)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Checker source events share the original position occurrence's annotation.
/// Every other played event has its own independent note.
async fn canonical_target(
    pool: &PgPool,
    kind: AnnotationKind,
    id: Uuid,
) -> Result<(AnnotationKind, Uuid)> {
    if kind == AnnotationKind::Move {
        let position: Option<Uuid> = sqlx::query_scalar(
            "SELECT position_uuid FROM match_moves WHERE id=$1 AND kind='checker'",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .flatten();
        if let Some(position) = position {
            return Ok((AnnotationKind::Position, position));
        }
    }
    Ok((kind, id))
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Fetch notes for the learning/export pipeline.
/// Existing unannotated targets return empty notes and version zero.
pub async fn get_annotation(pool: &PgPool, kind: &str, id: Uuid) -> Result<Annotation> {
    let (kind, id) = canonical_target(pool, AnnotationKind::parse(kind)?, id).await?;
    if !target_exists(pool, kind, id).await? {
        bail!("Annotation target not found");
    }
    load_annotation(pool, kind, id).await
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn load_annotation(pool: &PgPool, kind: AnnotationKind, id: Uuid) -> Result<Annotation> {
    let row = sqlx::query_as::<_, Annotation>(&format!(
        "SELECT {ANNOTATION_COLUMNS} FROM annotations WHERE target_kind=$1 AND target_id=$2"
    ))
    .bind(kind.as_str())
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.unwrap_or(Annotation {
        id: None,
        target_kind: kind,
        target_id: id,
        tags: vec![],
        comment: String::new(),
        version: 0,
        updated_at: None,
    }))
}

pub(crate) async fn load_target_annotation(
    state: &AppState,
    kind: AnnotationKind,
    id: Uuid,
) -> Result<Annotation, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::load(library, kind, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let (kind, id) = canonical_target(pool, kind, id).await?;
            if !target_exists(pool, kind, id).await? {
                return Err(DomainError::missing());
            }
            Ok(load_annotation(pool, kind, id).await?)
        }
    }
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
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::game_moves(library, match_id, game_no).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
            crate::play::require_review_available_on(&mut *tx, match_id).await?;
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM match_games WHERE match_uuid=$1 AND game_no=$2)",
            )
            .bind(match_id)
            .bind(game_no)
            .fetch_one(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
            if !exists {
                return Err(DomainError::missing());
            }
            let rows = sqlx::query_as::<_, Annotation>(&format!(
                "SELECT {ANNOTATION_COLUMNS} FROM annotations
         WHERE position_uuid IN (SELECT id FROM positions WHERE match_uuid=$1 AND game_no=$2)
            OR move_uuid IN (SELECT id FROM match_moves WHERE match_uuid=$1 AND game_no=$2)
         ORDER BY target_kind, target_id"
            ))
            .bind(match_id)
            .bind(game_no)
            .fetch_all(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(rows)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn get_target_annotation(
    state: AppState,
    kind: AnnotationKind,
    id: Uuid,
) -> ApiResult<Json<Annotation>> {
    Ok(Json(load_target_annotation(&state, kind, id).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/matches/{id}/annotation", params(("id"=Uuid, Path)), responses((status=200,body=Annotation),(status=404,body=ErrorBody)), tag="Annotations")]
async fn get_match_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Annotation>> {
    get_target_annotation(state, AnnotationKind::Match, id).await
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/positions/{id}/annotation", params(("id"=Uuid, Path)), responses((status=200,body=Annotation),(status=404,body=ErrorBody)), tag="Annotations")]
async fn get_position_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Annotation>> {
    get_target_annotation(state, AnnotationKind::Position, id).await
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/games/{id}/annotation", params(("id"=Uuid, Path)), responses((status=200,body=Annotation),(status=404,body=ErrorBody)), tag="Annotations")]
async fn get_game_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Annotation>> {
    get_target_annotation(state, AnnotationKind::Game, id).await
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/moves/{id}/annotation", params(("id"=Uuid, Path)), responses((status=200,body=Annotation),(status=404,body=ErrorBody)), tag="Annotations")]
async fn get_move_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Annotation>> {
    get_target_annotation(state, AnnotationKind::Move, id).await
}

pub(crate) fn normalize_tag(tag: &str) -> ApiResult<String> {
    if tag.chars().any(char::is_control) {
        return Err(ApiError::invalid("Tags cannot contain control characters"));
    }
    let tag = tag
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if tag.chars().count() > 64 {
        return Err(ApiError::invalid("Tags must be at most 64 characters"));
    }
    Ok(tag)
}

pub(crate) fn validate_update(mut update: AnnotationUpdate) -> ApiResult<AnnotationUpdate> {
    if update.expected_version < 0 {
        return Err(ApiError::invalid("expected_version must be nonnegative"));
    }
    if update.comment.chars().count() > 20_000
        || update
            .comment
            .chars()
            .any(|c| c.is_control() && !['\n', '\r', '\t'].contains(&c))
    {
        return Err(ApiError::invalid(
            "Comments must be at most 20000 characters and cannot contain control characters other than line breaks and tabs",
        ));
    }
    let mut tags = BTreeSet::new();
    for tag in update.tags {
        let normalized = normalize_tag(&tag)?;
        if !normalized.is_empty() {
            tags.insert(normalized);
        }
    }
    if tags.len() > MAX_TAGS {
        return Err(ApiError::invalid("At most 30 tags are allowed"));
    }
    update.tags = tags.into_iter().collect();
    Ok(update)
}

pub(crate) async fn save_target_annotation(
    state: &AppState,
    kind: AnnotationKind,
    id: Uuid,
    update: AnnotationUpdate,
) -> Result<Annotation, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::save(library, kind, id, validate_update(update)?).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let (kind, id) = canonical_target(pool, kind, id).await?;
            let update = validate_update(update)?;
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            // Hold the parent alive while saving, including the first annotation insert.
            let lock_sql = match kind {
                AnnotationKind::Match => "SELECT id FROM matches WHERE id=$1 FOR KEY SHARE",
                AnnotationKind::Position => "SELECT id FROM positions WHERE id=$1 FOR KEY SHARE",
                AnnotationKind::Game => "SELECT id FROM match_games WHERE id=$1 FOR KEY SHARE",
                AnnotationKind::Move => "SELECT id FROM match_moves WHERE id=$1 FOR KEY SHARE",
            };
            let target: Option<Uuid> = sqlx::query_scalar(lock_sql)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
            if target.is_none() {
                return Err(DomainError::missing());
            }
            let saved = if update.expected_version == 0 {
                sqlx::query_as::<_, Annotation>(&format!("INSERT INTO annotations(id,match_uuid,position_uuid,game_uuid,move_uuid,tags,comment,version) VALUES($1,$2,$3,$4,$5,$6,$7,1) ON CONFLICT(target_kind,target_id) DO NOTHING RETURNING {ANNOTATION_COLUMNS}"))
            .bind(Uuid::new_v4())
            .bind(if kind == AnnotationKind::Match { Some(id) } else { None })
            .bind(if kind == AnnotationKind::Position { Some(id) } else { None })
            .bind(if kind == AnnotationKind::Game { Some(id) } else { None })
            .bind(if kind == AnnotationKind::Move { Some(id) } else { None })
            .bind(&update.tags).bind(&update.comment).fetch_optional(&mut *tx).await.map_err(anyhow::Error::from)?
            } else {
                sqlx::query_as::<_, Annotation>(&format!("UPDATE annotations SET tags=$1,comment=$2,version=version+1,updated_at=clock_timestamp() WHERE target_kind=$3 AND target_id=$4 AND version=$5 RETURNING {ANNOTATION_COLUMNS}"))
            .bind(&update.tags).bind(&update.comment).bind(kind.as_str()).bind(id).bind(update.expected_version)
            .fetch_optional(&mut *tx).await.map_err(anyhow::Error::from)?
            };
            let saved = saved
                .ok_or_else(|| DomainError::conflict("Annotation changed; reload before saving"))?;
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(saved)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn put_target_annotation(
    state: AppState,
    kind: AnnotationKind,
    id: Uuid,
    payload: Result<Json<AnnotationUpdate>, ApiError>,
) -> ApiResult<Json<Annotation>> {
    let Json(update) = payload?;
    Ok(Json(
        save_target_annotation(&state, kind, id, update).await?,
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put, path="/api/matches/{id}/annotation", params(("id"=Uuid, Path)), request_body=AnnotationUpdate, responses((status=200,body=Annotation),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)), tag="Annotations")]
async fn put_match_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    payload: Result<Json<AnnotationUpdate>, ApiError>,
) -> ApiResult<Json<Annotation>> {
    put_target_annotation(state, AnnotationKind::Match, id, payload).await
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put, path="/api/positions/{id}/annotation", params(("id"=Uuid, Path)), request_body=AnnotationUpdate, responses((status=200,body=Annotation),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)), tag="Annotations")]
async fn put_position_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    payload: Result<Json<AnnotationUpdate>, ApiError>,
) -> ApiResult<Json<Annotation>> {
    put_target_annotation(state, AnnotationKind::Position, id, payload).await
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put, path="/api/games/{id}/annotation", params(("id"=Uuid, Path)), request_body=AnnotationUpdate, responses((status=200,body=Annotation),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)), tag="Annotations")]
async fn put_game_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    payload: Result<Json<AnnotationUpdate>, ApiError>,
) -> ApiResult<Json<Annotation>> {
    put_target_annotation(state, AnnotationKind::Game, id, payload).await
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put, path="/api/moves/{id}/annotation", params(("id"=Uuid, Path)), request_body=AnnotationUpdate, responses((status=200,body=Annotation),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)), tag="Annotations")]
async fn put_move_annotation(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    payload: Result<Json<AnnotationUpdate>, ApiError>,
) -> ApiResult<Json<Annotation>> {
    put_target_annotation(state, AnnotationKind::Move, id, payload).await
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
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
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
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut sql = QueryBuilder::<Postgres>::new("");
            if offset.is_some() {
                sql.push("WITH filtered AS NOT MATERIALIZED (");
            }
            sql.push("SELECT a.id,a.target_kind,a.target_id,m.id AS match_uuid,m.filename,m.white,m.black,coalesce(p.game_no,g.game_no,mv.game_no) AS game_no,coalesce(p.ply,mv.move_no) AS ply,a.tags,left(a.comment,300) AS comment_excerpt,a.updated_at FROM ")
        .push(ANNOTATION_MATCH_JOIN_SQL)
        .push(" JOIN matches m ON m.id=")
        .push(ANNOTATION_MATCH_UUID_EXPR)
        .push(" WHERE true");
            if !q.is_empty() {
                sql.push(" AND a.search_text LIKE ")
                    .push_bind(literal_pattern(q));
            }
            if let Some(database_id) = query.database_id {
                sql.push(" AND m.database_id=").push_bind(database_id);
            }
            if let Some(tag) = tag {
                sql.push(" AND a.tags @> ").push_bind(vec![tag]);
            }
            if let Some(kind) = query.kind {
                sql.push(" AND a.target_kind=").push_bind(kind.as_str());
            }
            if let Some(after) = query.after {
                sql.push(" AND a.id>").push_bind(after);
            }
            let (mut items, total) = if let Some(offset) = offset {
                sql.push("), page AS (SELECT * FROM filtered ORDER BY id LIMIT ").push_bind(limit + 1)
            .push(" OFFSET ").push_bind(offset)
            .push(") SELECT page.*,totals.total FROM (SELECT count(*) AS total FROM filtered) totals LEFT JOIN page ON true ORDER BY page.id");
                let rows = sql
                    .build()
                    .fetch_all(pool)
                    .await
                    .map_err(anyhow::Error::from)?;
                let total = rows[0].get::<i64, _>("total");
                let items = rows
                    .iter()
                    .filter(|row| row.get::<Option<Uuid>, _>("id").is_some())
                    .map(AnnotationHit::from_row)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(anyhow::Error::from)?;
                (items, Some(total))
            } else {
                sql.push(" ORDER BY a.id LIMIT ").push_bind(limit + 1);
                (
                    sql.build_query_as::<AnnotationHit>()
                        .fetch_all(pool)
                        .await
                        .map_err(anyhow::Error::from)?,
                    None,
                )
            };
            let next_cursor = if items.len() > limit as usize {
                items.pop();
                items.last().map(|a| a.id)
            } else {
                None
            };
            Ok(AnnotationPage {
                items,
                next_cursor,
                total,
            })
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/annotations/search", params(SearchQuery), responses((status=200,body=AnnotationPage),(status=422,body=ErrorBody)), tag="Annotations")]
async fn search_annotations(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Json<AnnotationPage>> {
    Ok(Json(run_search_annotations(&state, query).await?))
}

pub(crate) async fn list_annotation_tags(
    state: &AppState,
    query: TagQuery,
) -> Result<Vec<String>, DomainError> {
    let q = normalize_tag(query.q.as_deref().unwrap_or(""))?;
    let limit = limit(query.limit)?;
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::tags(library, literal_pattern(&q), limit, query.database_id).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let tags = sqlx::query_scalar(&format!(
        "SELECT DISTINCT tag FROM {ANNOTATION_MATCH_JOIN_SQL} JOIN matches m ON m.id={ANNOTATION_MATCH_UUID_EXPR} CROSS JOIN LATERAL unnest(a.tags) AS tag WHERE tag LIKE $1 AND ($3::uuid IS NULL OR m.database_id=$3) ORDER BY tag LIMIT $2"
    ))
        .bind(literal_pattern(&q)).bind(limit).bind(query.database_id).fetch_all(pool).await.map_err(anyhow::Error::from)?;
            Ok(tags)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/tags", params(TagQuery), responses((status=200,body=Vec<String>),(status=422,body=ErrorBody)), tag="Annotations")]
async fn tags(
    State(state): State<AppState>,
    Query(query): Query<TagQuery>,
) -> ApiResult<Json<Vec<String>>> {
    Ok(Json(list_annotation_tags(&state, query).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(
        get_match_annotation,
        get_position_annotation,
        get_game_annotation,
        get_move_annotation,
        put_match_annotation,
        put_position_annotation,
        put_game_annotation,
        put_move_annotation,
        search_annotations,
        tags
    ),
    components(schemas(
        AnnotationKind,
        Annotation,
        AnnotationUpdate,
        AnnotationHit,
        AnnotationPage
    ))
)]
pub struct AnnotationDoc;
