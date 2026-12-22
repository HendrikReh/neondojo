//! Deck membership changes and deliberate resolution of duplicate cards.
use super::*;
use std::collections::{BTreeSet, HashMap};

const MAX_SELECTION: usize = 200;

/// The duplicates page size.
pub(super) const DUPLICATES: usize = 50;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveCards {
    pub source_version: i64,
    pub target_id: Uuid,
    pub target_version: i64,
    pub card_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct MoveCardsResult {
    pub moved: usize,
    pub already_in_target: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveCards {
    pub expected_version: i64,
    pub card_ids: Vec<Uuid>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddDeckCards {
    pub expected_version: i64,
    pub card_ids: Vec<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct AddDeckCardsResult {
    pub added: usize,
    pub already_in_target: usize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteCards {
    pub cards: Vec<DeleteCard>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteCard {
    pub id: Uuid,
    pub version: i64,
    pub deck_ids: Vec<Uuid>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DuplicateQuery {
    pub after: Option<Uuid>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct DuplicateCard {
    pub card: CardQuestion,
    pub decks: Vec<DuplicateDeck>,
    pub duplicate_key: Option<String>,
    pub copies: i64,
}

#[derive(Debug, Serialize)]
pub struct DuplicateDeck {
    pub id: Uuid,
    pub name: String,
    pub version: i64,
}

#[derive(Debug, Serialize)]
pub struct DuplicatePeer {
    pub id: Uuid,
    pub version: i64,
    pub review_count: i32,
}

#[derive(Debug, Serialize)]
pub struct DuplicatePage {
    pub items: Vec<DuplicateCard>,
    pub next_cursor: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub peers: HashMap<String, Vec<DuplicatePeer>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveDuplicate {
    pub keep_id: Uuid,
    pub keep_version: i64,
    pub delete_id: Uuid,
    pub delete_version: i64,
}

/// The identity two cards share when one may replace the other.
pub(super) fn duplicate_identity(keep: &CardPayload, delete: &CardPayload) -> DomainResult<String> {
    let identity = |payload: &CardPayload| payload.decision().map(card_signature);
    let (identity, removed_identity) = identity(keep)
        .zip(identity(delete))
        .ok_or_else(|| DomainError::invalid("Anki cards are not compared for duplicates"))?;
    if identity != removed_identity {
        return Err(DomainError::invalid(
            "These cards have different match contexts or question types",
        ));
    }
    Ok(identity)
}

fn validate_selection(ids: &[Uuid]) -> DomainResult<()> {
    if ids.is_empty()
        || ids.len() > MAX_SELECTION
        || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
    {
        return Err(DomainError::invalid("Select one to 200 distinct cards"));
    }
    Ok(())
}

pub(crate) async fn add_deck_cards_service(
    state: &AppState,
    id: Uuid,
    body: AddDeckCards,
) -> DomainResult<AddDeckCardsResult> {
    validate_selection(&body.card_ids)?;
    super::sqlite::add_deck_cards(state.library(), id, body).await
}

pub(crate) async fn move_cards_service(
    state: &AppState,
    source_id: Uuid,
    body: MoveCards,
) -> DomainResult<MoveCardsResult> {
    validate_selection(&body.card_ids)?;
    if source_id == body.target_id {
        return Err(DomainError::invalid("Choose a different target deck"));
    }
    super::sqlite::move_cards(state.library(), source_id, body).await
}

pub(crate) async fn remove_cards_service(
    state: &AppState,
    id: Uuid,
    body: RemoveCards,
) -> DomainResult<()> {
    validate_selection(&body.card_ids)?;
    super::sqlite::remove_cards(state.library(), id, body).await?;
    Ok(())
}

pub(crate) async fn delete_cards_service(state: &AppState, body: DeleteCards) -> DomainResult<()> {
    let ids: Vec<_> = body.cards.iter().map(|card| card.id).collect();
    validate_selection(&ids)?;
    if body.cards.iter().any(|card| card.version < 0) {
        return Err(DomainError::invalid("Expected nonnegative card versions"));
    }
    let expected_memberships: BTreeSet<_> = body
        .cards
        .iter()
        .flat_map(|card| card.deck_ids.iter().map(move |&deck_id| (card.id, deck_id)))
        .collect();
    let decks: Vec<_> = expected_memberships
        .iter()
        .map(|&(_, deck_id)| deck_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    super::sqlite::delete_cards(state.library(), body, expected_memberships, decks).await?;
    Ok(())
}

pub(crate) async fn list_duplicates_service(
    state: &AppState,
    query: DuplicateQuery,
) -> DomainResult<DuplicatePage> {
    const LIMIT: usize = DUPLICATES;
    let offset = crate::search::page_offset(query.page, query.after.is_some(), LIMIT as i64)?;
    super::sqlite::duplicates(state.library(), query.after, offset).await
}

pub(crate) async fn resolve_duplicate_service(
    state: &AppState,
    body: ResolveDuplicate,
) -> DomainResult<()> {
    if body.keep_id == body.delete_id || body.keep_version < 0 || body.delete_version < 0 {
        return Err(DomainError::invalid(
            "Select two different cards with current versions",
        ));
    }
    super::sqlite::resolve_duplicate(state.library(), body).await?;
    Ok(())
}
