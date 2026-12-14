//! Read-only browsing of shared cards. Filtering happens before cursor pagination.
use super::*;

use anyhow::Context;

pub(super) mod sqlite;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[serde(rename_all = "snake_case")]
pub enum CardReviewState {
    New,
    Due,
    Reviewed,
    Difficult,
}
impl CardReviewState {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "new" => Some(Self::New),
            "due" => Some(Self::Due),
            "reviewed" => Some(Self::Reviewed),
            "difficult" => Some(Self::Difficult),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardQuery {
    pub after: Option<Uuid>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardTableSort {
    Question,
    Tags,
    DueAt,
    ReviewCount,
    CreatedAt,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CardDeck {
    pub id: Uuid,
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum StudyHold {
    Suspended,
    BuriedUntil(DateTime<Utc>),
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CardBrowseContext {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<StudyHold>,
    pub decks: Vec<CardDeck>,
    pub tags: Vec<String>,
    pub card_tags: Vec<String>,
    pub tags_version: i64,
    pub comment_excerpt: String,
}
#[derive(Debug, Serialize, Deserialize)]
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

pub(crate) async fn search_cards_service(
    state: &AppState,
    deck_id: Option<Uuid>,
    query: CardQuery,
    sort: Option<(CardTableSort, bool)>,
) -> Result<CardPage, crate::domain_error::DomainError> {
    let Json(page) = load_sorted(state, deck_id, query, sort, true).await?;
    Ok(page)
}

/// Numbered browser page. The total is a lower bound until the last page.
pub(crate) async fn search_window(
    state: &AppState,
    query: CardQuery,
    sort: Option<(CardTableSort, bool)>,
) -> ApiResult<CardPage> {
    if query.after.is_some() {
        return Err(ApiError::invalid("Use a numbered page for card windows"));
    }
    Ok(load_sorted(state, None, query, sort, false).await?.0)
}

pub(crate) async fn search_count(state: &AppState, query: CardQuery) -> ApiResult<i64> {
    sqlite::count(state.library(), query.validate()?).await
}

pub(crate) async fn get_card_service(
    state: &AppState,
    id: Uuid,
) -> Result<CardBrowseItem, crate::domain_error::DomainError> {
    let card = sqlite::card(state.library(), id).await?;
    Ok(card
        .ok_or_else(crate::domain_error::DomainError::missing)?
        .assemble())
}

/// A card with its decks and the tags and comments of its notes.
pub(super) struct CardRows {
    hold: Option<StudyHold>,
    row: CardRow,
    decks: Vec<(Uuid, String)>,
    notes: Vec<(Vec<String>, String)>,
}

impl CardRows {
    fn assemble(self) -> CardBrowseItem {
        let mut context = CardBrowseContext {
            hold: self.hold,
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

async fn load_sorted(
    state: &AppState,
    path: Option<Uuid>,
    query: CardQuery,
    sort: Option<(CardTableSort, bool)>,
    exact: bool,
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
    let page = {
        sqlite::prepare_game_plans(state.library(), &q).await?;
        sqlite::page(state.library(), q, deck, limit, offset, sort, exact).await?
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
    holds: Vec<(Uuid, StudyHold)>,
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
        for (card_id, hold) in self.holds {
            contexts
                .get_mut(&card_id)
                .context("Hold outside the page")?
                .hold = Some(hold);
        }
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
