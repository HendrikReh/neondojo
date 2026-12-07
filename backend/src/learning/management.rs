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
pub(super) fn duplicate_identity(keep: &CardPayload, delete: &CardPayload) -> ApiResult<String> {
    let identity = |payload: &CardPayload| payload.decision().map(card_signature);
    let (identity, removed_identity) = identity(keep)
        .zip(identity(delete))
        .ok_or_else(|| ApiError::invalid("Anki cards are not compared for duplicates"))?;
    if identity != removed_identity {
        return Err(ApiError::invalid(
            "These cards have different match contexts or question types",
        ));
    }
    Ok(identity)
}

fn validate_selection(ids: &[Uuid]) -> ApiResult<()> {
    if ids.is_empty()
        || ids.len() > MAX_SELECTION
        || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
    {
        return Err(ApiError::invalid("Select one to 200 distinct cards"));
    }
    Ok(())
}




pub(crate) async fn add_deck_cards_service(
    state: &AppState,
    id: Uuid,
    body: AddDeckCards,
) -> Result<AddDeckCardsResult, crate::domain_error::DomainError> {
    let Json(result) = add_deck_cards(State(state.clone()), Path(id), Json(body)).await?;
    Ok(result)
}

pub(crate) async fn move_cards_service(
    state: &AppState,
    source_id: Uuid,
    body: MoveCards,
) -> Result<MoveCardsResult, crate::domain_error::DomainError> {
    let Json(result) = move_cards(State(state.clone()), Path(source_id), Json(body)).await?;
    Ok(result)
}

pub(crate) async fn remove_cards_service(
    state: &AppState,
    id: Uuid,
    body: RemoveCards,
) -> Result<(), crate::domain_error::DomainError> {
    remove_cards(State(state.clone()), Path(id), Json(body)).await?;
    Ok(())
}

pub(crate) async fn delete_cards_service(
    state: &AppState,
    body: DeleteCards,
) -> Result<(), crate::domain_error::DomainError> {
    delete_cards(State(state.clone()), Json(body)).await?;
    Ok(())
}

pub(crate) async fn list_duplicates_service(
    state: &AppState,
    query: DuplicateQuery,
) -> Result<DuplicatePage, crate::domain_error::DomainError> {
    let Json(page) = duplicates(State(state.clone()), Query(query)).await?;
    Ok(page)
}

pub(crate) async fn resolve_duplicate_service(
    state: &AppState,
    body: ResolveDuplicate,
) -> Result<(), crate::domain_error::DomainError> {
    resolve_duplicate(State(state.clone()), Json(body)).await?;
    Ok(())
}

pub(super) async fn add_deck_cards(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<AddDeckCards>,
) -> ApiResult<Json<AddDeckCardsResult>> {
    validate_selection(&body.card_ids)?;
    Ok(Json(
            super::sqlite::add_deck_cards(state.library(), id, body).await?,
        ))
}

pub(super) async fn move_cards(
    State(state): State<AppState>,
    Path(source_id): Path<Uuid>,
    Json(body): Json<MoveCards>,
) -> ApiResult<Json<MoveCardsResult>> {
    validate_selection(&body.card_ids)?;
    if source_id == body.target_id {
        return Err(ApiError::invalid("Choose a different target deck"));
    }
    Ok(Json(
            super::sqlite::move_cards(state.library(), source_id, body).await?,
        ))
}

pub(super) async fn remove_cards(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<RemoveCards>,
) -> ApiResult<StatusCode> {
    validate_selection(&body.card_ids)?;
    {
            super::sqlite::remove_cards(state.library(), id, body).await?;
            Ok(StatusCode::NO_CONTENT)
        }
}


pub(super) async fn delete_cards(
    State(state): State<AppState>,
    Json(body): Json<DeleteCards>,
) -> ApiResult<StatusCode> {
    let ids: Vec<_> = body.cards.iter().map(|card| card.id).collect();
    validate_selection(&ids)?;
    if body.cards.iter().any(|card| card.version < 0) {
        return Err(ApiError::invalid("Expected nonnegative card versions"));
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
    {
            super::sqlite::delete_cards(state.library(), body, expected_memberships, decks).await?;
            Ok(StatusCode::NO_CONTENT)
        }
}

pub(super) async fn duplicates(
    State(state): State<AppState>,
    Query(query): Query<DuplicateQuery>,
) -> ApiResult<Json<DuplicatePage>> {
    const LIMIT: usize = DUPLICATES;
    let offset = crate::search::page_offset(query.page, query.after.is_some(), LIMIT as i64)?;
    Ok(Json(
            super::sqlite::duplicates(state.library(), query.after, offset).await?,
        ))
}


pub(super) async fn resolve_duplicate(
    State(state): State<AppState>,
    Json(body): Json<ResolveDuplicate>,
) -> ApiResult<StatusCode> {
    if body.keep_id == body.delete_id || body.keep_version < 0 || body.delete_version < 0 {
        return Err(ApiError::invalid(
            "Select two different cards with current versions",
        ));
    }
    {
            super::sqlite::resolve_duplicate(state.library(), body).await?;
            Ok(StatusCode::NO_CONTENT)
        }
}
