use super::*;
use crate::annotations::normalize_tag;
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TagCard {
    pub id: Uuid,
    pub tags_version: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditCardTags {
    pub cards: Vec<TagCard>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CardTags {
    pub id: Uuid,
    pub tags: Vec<String>,
    pub tags_version: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveCardTopic {
    pub name: String,
    pub filter: CardQuery,
}

#[derive(Debug, Serialize)]
pub struct CardTopic {
    pub id: Uuid,
    pub name: String,
    pub filter: CardQuery,
}

pub(crate) async fn suggest_tags_service(
    state: &AppState,
) -> Result<Vec<String>, crate::domain_error::DomainError> {
    let Json(tags) = suggest_tags(State(state.clone())).await?;
    Ok(tags)
}

pub(crate) async fn edit_tags_service(
    state: &AppState,
    body: EditCardTags,
) -> Result<Vec<CardTags>, crate::domain_error::DomainError> {
    let Json(cards) = edit_tags(State(state.clone()), Json(body)).await?;
    Ok(cards)
}

pub(crate) async fn list_topics_service(
    state: &AppState,
) -> Result<Vec<CardTopic>, crate::domain_error::DomainError> {
    let Json(topics) = list_topics(State(state.clone())).await?;
    Ok(topics)
}

pub(crate) async fn save_topic_service(
    state: &AppState,
    body: SaveCardTopic,
) -> Result<CardTopic, crate::domain_error::DomainError> {
    let (_, Json(topic)) = save_topic(State(state.clone()), Json(body)).await?;
    Ok(topic)
}

pub(crate) async fn delete_topic_service(
    state: &AppState,
    id: Uuid,
) -> Result<(), crate::domain_error::DomainError> {
    delete_topic(State(state.clone()), Path(id)).await?;
    Ok(())
}


pub(super) fn tags(values: Vec<String>) -> ApiResult<BTreeSet<String>> {
    if values.len() > 30 {
        return Err(ApiError::invalid("At most 30 tags are allowed"));
    }
    values
        .into_iter()
        .map(|tag| {
            let tag = normalize_tag(&tag)?;
            if tag.contains(',')
                || tag
                    .split("::")
                    .any(|segment| segment.is_empty() || segment.trim() != segment)
            {
                return Err(ApiError::invalid(
                    "Use nonempty tag names separated by :: for hierarchy",
                ));
            }
            Ok(tag)
        })
        .collect()
}

pub(super) async fn suggest_tags(State(state): State<AppState>) -> ApiResult<Json<Vec<String>>> {
    {
            Ok(Json(super::sqlite::suggest_tags(state.library()).await?))
        }
}

pub(super) async fn edit_tags(
    State(state): State<AppState>,
    Json(body): Json<EditCardTags>,
) -> ApiResult<Json<Vec<CardTags>>> {
    if !(1..=200).contains(&body.cards.len()) {
        return Err(ApiError::invalid("Select between 1 and 200 cards"));
    }
    let add = tags(body.add)?;
    let remove = tags(body.remove)?;
    if !add.is_disjoint(&remove) {
        return Err(ApiError::invalid(
            "A tag cannot be added and removed together",
        ));
    }
    let mut expected = BTreeMap::new();
    for card in body.cards {
        if expected.insert(card.id, card.tags_version).is_some() || card.tags_version < 0 {
            return Err(ApiError::invalid(
                "Supply each card once with a valid tag version",
            ));
        }
    }
    Ok(Json(
            super::sqlite::edit_tags(state.library(), expected, add, remove).await?,
        ))
}

/// The tags of `card` after adding `add` and removing `remove`, sorted; none
/// when they stay the same.
pub(super) fn next_tags(
    card: &CardTags,
    add: &BTreeSet<String>,
    remove: &BTreeSet<String>,
) -> ApiResult<Option<Vec<String>>> {
    let mut next: BTreeSet<_> = card.tags.iter().cloned().collect();
    next.retain(|tag| !remove.contains(tag));
    next.extend(add.iter().cloned());
    if next.len() > 30.max(card.tags.len()) {
        return Err(ApiError::invalid("At most 30 tags are allowed per card"));
    }
    let next: Vec<_> = next.into_iter().collect();
    Ok((next != card.tags).then_some(next))
}


pub(super) async fn list_topics(State(state): State<AppState>) -> ApiResult<Json<Vec<CardTopic>>> {
    {
            Ok(Json(super::sqlite::list_topics(state.library()).await?))
        }
}

pub(super) async fn save_topic(
    State(state): State<AppState>,
    Json(body): Json<SaveCardTopic>,
) -> ApiResult<(StatusCode, Json<CardTopic>)> {
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(ApiError::invalid(
            "Topic names must contain 1 to 120 characters",
        ));
    }
    let filter = body.filter.validate()?;
    if filter.after.is_some() || filter.limit.is_some() {
        return Err(ApiError::invalid("Saved topics cannot contain pagination"));
    }
    {
            let topic = super::sqlite::save_topic(state.library(), name.to_owned(), filter).await?;
            Ok((StatusCode::CREATED, Json(topic)))
        }
}

pub(super) async fn delete_topic(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    {
            super::sqlite::delete_topic(state.library(), id).await?;
            Ok(StatusCode::NO_CONTENT)
        }
}
