//! Read-only browsing of shared cards. Filtering happens before cursor pagination.
use super::*;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::search::literal_pattern;

use anyhow::Context;

pub(super) mod sqlite;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{Postgres, QueryBuilder};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    Anki,
    Checker,
    CubeOffer,
    CubeResponse,
}
impl CardKind {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "anki" => Some(Self::Anki),
            "checker" => Some(Self::Checker),
            "cube_offer" => Some(Self::CubeOffer),
            "cube_response" => Some(Self::CubeResponse),
            _ => None,
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Anki => "anki",
            Self::Checker => "checker",
            Self::CubeOffer => "cube_offer",
            Self::CubeResponse => "cube_response",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CardReviewState {
    New,
    Due,
    Reviewed,
}
impl CardReviewState {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "new" => Some(Self::New),
            "due" => Some(Self::Due),
            "reviewed" => Some(Self::Reviewed),
            _ => None,
        }
    }
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[cfg_attr(
    any(test, feature = "postgres-reference"),
    derive(IntoParams, ToSchema)
)]
#[serde(deny_unknown_fields)]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub struct CardQuery {
    pub after: Option<Uuid>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        param(minimum = 1, maximum = 100)
    )]
    pub limit: Option<i64>,
    pub deck_id: Option<Uuid>,
    /// Include only cards without a deck membership.
    pub without_deck: Option<bool>,
    /// Literal substring of players, question, IDs, deck names, tags or comments.
    pub q: Option<String>,
    /// Literal substring of the name of the player on roll.
    pub player: Option<String>,
    pub tag: Option<String>,
    /// Comma-separated card tags. Each term includes its descendants.
    pub topics: Option<String>,
    pub game_plan: Option<crate::game_plan::GamePlan>,
    pub comment: Option<String>,
    /// Exact 14-character GNUbg checker position ID.
    pub position_id: Option<String>,
    pub kind: Option<CardKind>,
    /// New and due may overlap. Reviewed means at least one completed review.
    pub status: Option<CardReviewState>,
}
/// Sort order for page-based native card browsing.
#[derive(Clone, Copy)]
pub enum CardTableSort {
    Question,
    Tags,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct CardDeck {
    pub id: Uuid,
    pub name: String,
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct CardBrowseContext {
    pub decks: Vec<CardDeck>,
    pub tags: Vec<String>,
    pub card_tags: Vec<String>,
    pub tags_version: i64,
    pub comment_excerpt: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct CardBrowseItem {
    #[serde(flatten)]
    pub card: CardQuestion,
    /// Library metadata only; engine answers remain behind explicit reveal.
    pub browse: CardBrowseContext,
}
impl CardQuery {
    pub(super) fn validate(mut self) -> ApiResult<Self> {
        if !(1..=100).contains(&self.limit.unwrap_or(50)) {
            return Err(ApiError::invalid("limit must be 1..100"));
        }
        for (value, max) in [
            (&mut self.q, 200),
            (&mut self.player, 240),
            (&mut self.topics, 650),
            (&mut self.comment, 200),
            (&mut self.position_id, 14),
        ] {
            if let Some(text) = value {
                *text = text.trim().to_owned();
                if text.chars().count() > max || text.chars().any(char::is_control) {
                    return Err(ApiError::invalid(
                        "Card filter text is too long or contains control characters",
                    ));
                }
                if text.is_empty() {
                    *value = None;
                }
            }
        }
        if let Some(tag) = self.tag.take() {
            let normalized = crate::annotations::normalize_tag(&tag)?;
            if !normalized.is_empty() {
                self.tag = Some(normalized);
            }
        }
        if let Some(topics) = &mut self.topics {
            let tags = super::topics::tags(topics.split(',').map(str::to_owned).collect())?;
            if tags.len() > 10 {
                return Err(ApiError::invalid("Choose at most 10 topic tags"));
            }
            *topics = tags.into_iter().collect::<Vec<_>>().join(",");
        }
        if self
            .position_id
            .as_deref()
            .is_some_and(|id| !crate::engine::valid_id(id, 14))
        {
            return Err(ApiError::invalid(
                "position_id must be a 14-character GNUbg checker ID",
            ));
        }
        Ok(self)
    }
}
// Include all note scopes. A retained position can now belong to its private source
// container, while the snapshot still points to the original source match.
// Each game lookup names one game by its key. A single subquery joining both
// lookups with OR made PostgreSQL scan every game for each card and note pair.
// Resolve move IDs as an array so the planner can combine the annotation indexes.
#[cfg(any(test, feature = "postgres-reference"))]
pub(super) const NOTE_SCOPE: &str = r#"(
    a.match_uuid=(c.payload#>>'{source,match_id}')::uuid
    OR a.position_uuid=(c.payload#>>'{source,position_id}')::uuid
    OR a.match_uuid=(SELECT p.match_uuid FROM positions p WHERE p.id=(c.payload#>>'{source,position_id}')::uuid)
    OR a.game_uuid=(
        SELECT g.id FROM match_games g
        WHERE g.match_uuid=(c.payload#>>'{source,match_id}')::uuid AND g.game_no=(c.payload#>>'{source,game_no}')::int
    )
    OR a.game_uuid=(
        SELECT g.id FROM positions p JOIN match_games g ON g.match_uuid=p.match_uuid AND g.game_no=p.game_no
        WHERE p.id=(c.payload#>>'{source,position_id}')::uuid
    )
    OR a.move_uuid = ANY(ARRAY(
        SELECT mv.id FROM match_moves mv
        WHERE mv.position_uuid=(c.payload#>>'{source,position_id}')::uuid
        OR (mv.match_uuid=(c.payload#>>'{source,match_id}')::uuid
            AND mv.game_no=(c.payload#>>'{source,game_no}')::int
            AND c.payload->>'played'<>'no double'
            AND mv.player=(c.payload#>>'{position,player}')::int
            AND mv.kind=CASE WHEN c.payload->>'kind'='checker' THEN 'checker' ELSE 'cube' END
            AND mv.move_no=(
                SELECT count(*) FROM move_analyses ma
                WHERE ma.job_id=(c.payload#>>'{source,job_id}')::uuid
                AND ma.game_no=(c.payload#>>'{source,game_no}')::int
                AND ma.decision_no<=(c.payload#>>'{source,decision_no}')::int
                AND ma.data->>'played'<>'no double'
            )
        )
    ))
)"#;
#[cfg(any(test, feature = "postgres-reference"))]
pub(super) fn filters(sql: &mut QueryBuilder<'_, Postgres>, q: &CardQuery, deck: Option<Uuid>) {
    sql.push(" WHERE true");
    if let Some(id) = deck {
        sql.push(" AND EXISTS(SELECT 1 FROM deck_cards dc WHERE dc.card_id=c.id AND dc.deck_id=")
            .push_bind(id)
            .push(")");
    }
    if q.without_deck == Some(true) {
        sql.push(" AND NOT EXISTS(SELECT 1 FROM deck_cards dc WHERE dc.card_id=c.id)");
    }
    if let Some(kind) = q.kind {
        sql.push(" AND c.payload->>'kind'=")
            .push_bind(kind.as_str());
    }
    if let Some(plan) = q.game_plan {
        sql.push(" AND EXISTS(SELECT 1 FROM learning_card_game_plans gp WHERE gp.card_id=c.id AND gp.classifier=")
            .push_bind(crate::game_plan::CLASSIFIER).push(" AND gp.game_plan=")
            .push_bind(crate::position_game_plans::label(plan)).push(")");
    }
    if let Some(status) = q.status {
        sql.push(match status {
            CardReviewState::New => " AND c.review_count+c.anki_review_count=0",
            CardReviewState::Due => " AND c.due_at<=now()",
            CardReviewState::Reviewed => " AND c.review_count+c.anki_review_count>0",
        });
    }
    if let Some(id) = &q.position_id {
        sql.push(" AND c.payload#>>'{position,position_id}'=")
            .push_bind(id.clone());
    }
    if let Some(player) = &q.player {
        sql.push(
            " AND lower(c.payload->'players'->>((c.payload#>>'{position,player}')::int)) LIKE ",
        )
        .push_bind(literal_pattern(player))
        .push(" ESCAPE '\\'");
    }
    if let Some(topics) = &q.topics {
        for tag in topics.split(',') {
            let prefix = format!("{}::", tag);
            sql.push(" AND (c.tags @> ARRAY[")
                .push_bind(tag.to_owned())
                .push("] OR EXISTS (SELECT 1 FROM unnest(c.tags) tag WHERE starts_with(tag,")
                .push_bind(prefix)
                .push(")))");
        }
    }
    for (value, column) in [(&q.comment, "lower(a.comment)"), (&q.tag, "")] {
        if let Some(value) = value {
            sql.push(" AND (");
            if column.is_empty() {
                sql.push("c.tags @> ARRAY[")
                    .push_bind(value.clone())
                    .push("] OR ");
            }
            sql.push("EXISTS(SELECT 1 FROM annotations a WHERE ")
                .push(NOTE_SCOPE)
                .push(" AND ");
            if column.is_empty() {
                sql.push_bind(value.clone()).push("=ANY(a.tags)");
            } else {
                sql.push(column)
                    .push(" LIKE ")
                    .push_bind(literal_pattern(value))
                    .push(" ESCAPE '\\'");
            }
            sql.push("))");
        }
    }
    if let Some(text) = &q.q {
        let value = literal_pattern(text);
        sql.push(" AND (lower(coalesce(c.payload->'players'->>0,'')||' '||coalesce(c.payload->'players'->>1,'')||' '||coalesce(c.payload->>'prompt','')||' '||coalesce(c.payload#>>'{position,position_id}','')||' '||coalesce(c.payload#>>'{position,gnubg_match_id}','')||' '||array_to_string(c.tags,' ')) LIKE ").push_bind(value.clone()).push(" ESCAPE '\\' OR EXISTS(SELECT 1 FROM annotations a WHERE ").push(NOTE_SCOPE).push(" AND a.search_text LIKE ").push_bind(value.clone()).push(" ESCAPE '\\') OR EXISTS(SELECT 1 FROM deck_cards dc JOIN decks d ON d.id=dc.deck_id WHERE dc.card_id=c.id AND lower(d.name) LIKE ").push_bind(value).push(" ESCAPE '\\'))");
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn prepare_game_plans(pool: &PgPool, query: &CardQuery) -> ApiResult<()> {
    if query.game_plan.is_none() {
        return Ok(());
    }
    let classifier = crate::game_plan::CLASSIFIER;
    for batch in 0..=8 {
        let rows: Vec<(Uuid, serde_json::Value)> = sqlx::query_as(
            "SELECT c.id,COALESCE(c.payload->'position', 'null'::jsonb) FROM learning_cards c
             WHERE NOT EXISTS(SELECT 1 FROM learning_card_game_plans g WHERE g.card_id=c.id AND g.classifier=$1)
             ORDER BY c.id LIMIT $2",
        ).bind(classifier).bind(if batch == 8 { 1_i64 } else { 512 }).fetch_all(pool).await.map_err(anyhow::Error::from)?;
        if rows.is_empty() {
            return Ok(());
        }
        if batch == 8 {
            return Err(ApiError::invalid(
                "Game plan filtering is preparing this collection. Retry to continue.",
            ));
        }
        let mut sql = QueryBuilder::<Postgres>::new(
            "INSERT INTO learning_card_game_plans(card_id,classifier,game_plan) ",
        );
        sql.push_values(rows, |mut row, (id, position)| {
            let plan = serde_json::from_value::<Position>(position)
                .ok()
                .and_then(|position| {
                    crate::game_plan::classify_for_player(&position.board, position.player)
                })
                .map(crate::position_game_plans::label);
            row.push_bind(id).push_bind(classifier).push_bind(plan);
        });
        sql.push(" ON CONFLICT DO NOTHING");
        // The selected card can be deleted before its cached classification is inserted.
        if let Err(error) = sql.build().execute(pool).await
            && !error
                .as_database_error()
                .is_some_and(|error| error.is_foreign_key_violation())
        {
            return Err(anyhow::Error::from(error).into());
        }
    }
    Ok(())
}
pub(crate) async fn search_cards_service(
    state: &AppState,
    deck_id: Option<Uuid>,
    query: CardQuery,
    sort: Option<(CardTableSort, bool)>,
) -> Result<CardPage, crate::domain_error::DomainError> {
    let Json(page) = load_sorted(state, deck_id, query, sort).await?;
    Ok(page)
}

pub(crate) async fn get_card_service(
    state: &AppState,
    id: Uuid,
) -> Result<CardBrowseItem, crate::domain_error::DomainError> {
    let card = match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::card(library, id).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => card(pool, id).await?,
    };
    Ok(card
        .ok_or_else(crate::domain_error::DomainError::missing)?
        .assemble())
}

/// A card with its decks and the tags and comments of its notes.
pub(super) struct CardRows {
    row: CardRow,
    decks: Vec<(Uuid, String)>,
    notes: Vec<(Vec<String>, String)>,
}

impl CardRows {
    fn assemble(self) -> CardBrowseItem {
        let mut context = CardBrowseContext {
            card_tags: self.row.tags.clone(),
            tags_version: self.row.tags_version,
            decks: self
                .decks
                .into_iter()
                .map(|(id, name)| CardDeck { id, name })
                .collect(),
            ..CardBrowseContext::default()
        };
        let mut tags = BTreeSet::new();
        for (values, comment) in self.notes {
            tags.extend(values);
            extend_excerpt(&mut context.comment_excerpt, &comment);
        }
        context.tags = tags.into_iter().collect();
        CardBrowseItem {
            card: self.row.question(),
            browse: context,
        }
    }
}

/// Append a note's comment to a card's excerpt of at most 280 characters.
fn extend_excerpt(excerpt: &mut String, comment: &str) {
    if !comment.trim().is_empty() && excerpt.chars().count() < 280 {
        let separator = if excerpt.is_empty() { "" } else { "\n\n" };
        let remaining = 280 - excerpt.chars().count();
        excerpt.extend(separator.chars().chain(comment.chars()).take(remaining));
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn card(pool: &PgPool, id: Uuid) -> ApiResult<Option<CardRows>> {
    let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
    let Some(row): Option<CardRow> = sqlx::query_as("SELECT * FROM learning_cards WHERE id=$1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?
    else {
        return Ok(None);
    };
    let decks = sqlx::query_as(
        "SELECT d.id,d.name FROM deck_cards dc JOIN decks d ON d.id=dc.deck_id WHERE dc.card_id=$1 ORDER BY lower(d.name),d.id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    let notes = sqlx::query_as(&format!(
        "SELECT a.tags,a.comment FROM learning_cards c JOIN annotations a ON {NOTE_SCOPE} WHERE c.id=$1 ORDER BY a.target_kind,a.id"
    ))
    .bind(id)
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Some(CardRows { row, decks, notes }))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/cards",params(CardQuery),responses((status=200,body=CardPage),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Learning")]
pub(super) async fn all_cards(
    State(state): State<AppState>,
    Query(query): Query<CardQuery>,
) -> ApiResult<Json<CardPage>> {
    load(&state, None, query).await
}
#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn load(
    state: &AppState,
    path: Option<Uuid>,
    query: CardQuery,
) -> ApiResult<Json<CardPage>> {
    load_sorted(state, path, query, None).await
}

async fn load_sorted(
    state: &AppState,
    path: Option<Uuid>,
    query: CardQuery,
    sort: Option<(CardTableSort, bool)>,
) -> ApiResult<Json<CardPage>> {
    let q = query.validate()?;
    if sort.is_some() && q.after.is_some() {
        return Err(ApiError::invalid(
            "Card sorting requires page-based pagination",
        ));
    }
    if path.zip(q.deck_id).is_some_and(|(a, b)| a != b) {
        return Err(ApiError::invalid(
            "deck_id does not match the requested deck",
        ));
    }
    let deck = path.or(q.deck_id);
    let limit = q.limit.unwrap_or(50);
    let offset = crate::search::page_offset(q.page, q.after.is_some(), limit)?;
    let page = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::prepare_game_plans(library, &q).await?;
            sqlite::page(library, q, deck, limit, offset, sort).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            prepare_game_plans(pool, &q).await?;
            page(pool, &q, deck, limit, offset, sort).await?
        }
    };
    Ok(Json(page.assemble(sort)?))
}

/// A page of cards, at most one more than its limit, with the decks and
/// notes of the cards within the limit.
pub(super) struct PageRows {
    total: i64,
    rows: Vec<CardRow>,
    /// Whether a card followed the page.
    more: bool,
    memberships: Vec<(Uuid, Uuid, String)>,
    notes: Vec<(Uuid, Vec<String>, String)>,
}

impl PageRows {
    /// Cut `rows`, read with one more than `limit`, to the page, and say
    /// whether another page follows.
    fn cut(rows: &mut Vec<CardRow>, limit: i64) -> bool {
        let more = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        more
    }

    fn assemble(self, sort: Option<(CardTableSort, bool)>) -> ApiResult<CardPage> {
        let next_cursor = (self.more && sort.is_none())
            .then(|| self.rows.last().map(|row| row.id))
            .flatten();
        let mut contexts: BTreeMap<Uuid, CardBrowseContext> = self
            .rows
            .iter()
            .map(|row| {
                (
                    row.id,
                    CardBrowseContext {
                        card_tags: row.tags.clone(),
                        tags_version: row.tags_version,
                        ..CardBrowseContext::default()
                    },
                )
            })
            .collect();
        for (card_id, id, name) in self.memberships {
            contexts
                .get_mut(&card_id)
                .context("Deck membership returned for a card outside the page")?
                .decks
                .push(CardDeck { id, name });
        }
        let mut tags: BTreeMap<Uuid, BTreeSet<String>> = BTreeMap::new();
        for (id, values, comment) in self.notes {
            let context = contexts
                .get_mut(&id)
                .context("Note returned for a card outside the page")?;
            tags.entry(id).or_default().extend(values);
            extend_excerpt(&mut context.comment_excerpt, &comment);
        }
        for (id, values) in tags {
            contexts
                .get_mut(&id)
                .context("Note tags returned for a card outside the page")?
                .tags = values.into_iter().collect();
        }
        let items = self
            .rows
            .iter()
            .map(|row| CardBrowseItem {
                card: row.question(),
                browse: contexts.remove(&row.id).unwrap_or_default(),
            })
            .collect();
        Ok(CardPage {
            items,
            next_cursor,
            total: self.total,
        })
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn page(
    pool: &PgPool,
    q: &CardQuery,
    deck: Option<Uuid>,
    limit: i64,
    offset: Option<i64>,
    sort: Option<(CardTableSort, bool)>,
) -> ApiResult<PageRows> {
    let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
    if let Some(id) = deck {
        require_deck(&mut *tx, id).await?;
    }
    let mut count = QueryBuilder::new("SELECT count(*) FROM learning_cards c");
    filters(&mut count, q, deck);
    let total: i64 = count
        .build_query_scalar()
        .fetch_one(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    let mut sql = QueryBuilder::new("SELECT c.* FROM learning_cards c");
    filters(&mut sql, q, deck);
    if let Some(after) = q.after {
        sql.push(" AND c.id>").push_bind(after);
    }
    sql.push(" ORDER BY ");
    if let Some((sort, descending)) = sort {
        match sort {
            CardTableSort::Question => {
                sql.push("lower(COALESCE(NULLIF(btrim(c.payload->>'prompt'),''),
                    COALESCE(c.payload#>>'{players,0}','') || ' vs ' || COALESCE(c.payload#>>'{players,1}',''))) ");
            }
            CardTableSort::Tags => {
                sql.push(format!(
                    "(SELECT lower(string_agg(DISTINCT tag, ', ' ORDER BY tag))
                    FROM annotations a CROSS JOIN unnest(a.tags) AS tag WHERE {NOTE_SCOPE}) "
                ));
            }
        }
        sql.push(if descending {
            "DESC NULLS LAST, "
        } else {
            "ASC NULLS LAST, "
        });
    }
    sql.push("c.id LIMIT ").push_bind(limit + 1);
    if let Some(offset) = offset {
        sql.push(" OFFSET ").push_bind(offset);
    }
    let mut rows: Vec<CardRow> = sql
        .build_query_as()
        .fetch_all(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    let more = PageRows::cut(&mut rows, limit);
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let (memberships, notes) = if ids.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let memberships = sqlx::query_as(
            "SELECT dc.card_id,d.id,d.name FROM deck_cards dc JOIN decks d ON d.id=dc.deck_id WHERE dc.card_id=ANY($1) ORDER BY lower(d.name),d.id",
        )
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
        let notes = sqlx::query_as(&format!(
            "SELECT c.id,a.tags,a.comment FROM learning_cards c JOIN annotations a ON {NOTE_SCOPE} WHERE c.id=ANY($1) ORDER BY a.target_kind,a.id"
        ))
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
        (memberships, notes)
    };
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(PageRows {
        total,
        rows,
        more,
        memberships,
        notes,
    })
}
