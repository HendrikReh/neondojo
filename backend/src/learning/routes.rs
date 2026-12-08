use super::{anki, *};

pub(crate) async fn list_decks_service(
    state: &AppState,
) -> Result<Vec<Deck>, crate::domain_error::DomainError> {
    Ok(super::sqlite::list_decks(state.library()).await?)
}

pub(crate) async fn create_deck_service(
    state: &AppState,
    body: CreateDeck,
) -> Result<Deck, crate::domain_error::DomainError> {
    let name = deck_name(&body.name)?;
    Ok(super::sqlite::insert_deck(state.library(), name.to_owned()).await?)
}

pub(crate) async fn rename_deck_service(
    state: &AppState,
    id: Uuid,
    body: RenameDeck,
) -> Result<Deck, crate::domain_error::DomainError> {
    let name = deck_name(&body.name)?;
    {
        Ok(
            super::sqlite::update_deck(state.library(), id, body.expected_version, name.to_owned())
                .await?,
        )
    }
}

pub(crate) async fn delete_deck_service(
    state: &AppState,
    id: Uuid,
    expected_version: i64,
) -> Result<(), crate::domain_error::DomainError> {
    super::sqlite::remove_deck(state.library(), id, expected_version).await?;
    Ok(())
}

pub(crate) async fn add_cards_to_deck_service(
    state: &AppState,
    id: Uuid,
    body: AddCards,
) -> Result<AddCardsResult, crate::domain_error::DomainError> {
    require_deck_in(state, id).await?;
    if body.position_id.is_none() && body.match_id.is_none() {
        return Err(crate::domain_error::DomainError::invalid(
            "Supply position_id or match_id",
        ));
    }
    if body.min_loss.is_some_and(|n| !n.is_finite() || n < 0.0)
        || body.player.is_some_and(|p| !(0..=1).contains(&p))
    {
        return Err(crate::domain_error::DomainError::invalid(
            "min_loss must be finite and nonnegative; player must be 0 or 1",
        ));
    }
    if body.game_no.is_some_and(|n| n < 1) {
        return Err(crate::domain_error::DomainError::invalid(
            "game_no must be positive",
        ));
    }
    let contents = content::from_source(state, &body).await?;
    if contents.len() > MAX_CARDS as usize {
        return Err(crate::domain_error::DomainError::invalid(
            "Batch exceeds 1000 cards; narrow the player or minimum-loss filter",
        ));
    }
    // Keep the legacy last-payload-wins behavior for repeated source decisions.
    let mut unique = BTreeMap::new();
    for c in contents {
        unique.insert(card_signature(&c), c);
    }
    let tags = topics::tags(body.tags)?;
    Ok(write_match_cards(state, id, unique, &tags).await?)
}

enum BatchAddSource<'a> {
    Ready(&'a CardContent),
    Rejected { missing: bool, message: String },
}

struct BatchAddOutcome<I> {
    added: i64,
    updated: i64,
    total: i64,
    items: Vec<I>,
}

async fn batch_add_cards<'a, K, S, I>(
    state: &AppState,
    deck_id: Uuid,
    keys: Vec<K>,
    mut resolve: impl FnMut(&K) -> BatchAddSource<'a>,
    statuses: (S, S, S, S, S),
    mut build_item: impl FnMut(K, S, Option<Uuid>, Option<String>) -> I,
) -> ApiResult<BatchAddOutcome<I>>
where
    S: Copy,
{
    let (added_status, updated_status, duplicate_status, unavailable_status, not_found_status) =
        statuses;
    let mut unique = BTreeMap::new();
    let mut pending = Vec::with_capacity(keys.len());
    for key in keys {
        match resolve(&key) {
            BatchAddSource::Ready(content) => {
                let signature = card_signature(content);
                let first = !unique.contains_key(&signature);
                unique
                    .entry(signature.clone())
                    .or_insert_with(|| content.clone());
                pending.push((key, duplicate_status, None, Some((signature, first))));
            }
            BatchAddSource::Rejected { missing, message } => {
                let status = if missing {
                    not_found_status
                } else {
                    unavailable_status
                };
                pending.push((key, status, Some(message), None));
            }
        }
    }
    let written = write_cards(state, deck_id, unique, &BTreeSet::new()).await?;
    let mut added = 0;
    let mut updated = 0;
    let mut items = Vec::with_capacity(pending.len());
    for (key, mut status, message, source) in pending {
        let mut card_id = None;
        if let Some((signature, first)) = source {
            let card = &written.cards[&signature];
            card_id = Some(card.id);
            if first && card.added {
                status = added_status;
                added += 1;
            } else if first && card.changed {
                status = updated_status;
                updated += 1;
            }
        }
        items.push(build_item(key, status, card_id, message));
    }
    Ok(BatchAddOutcome {
        added,
        updated,
        total: written.total,
        items,
    })
}

pub(crate) async fn add_positions_to_deck_service(
    state: &AppState,
    id: Uuid,
    body: AddPositions,
) -> Result<AddPositionsResult, crate::domain_error::DomainError> {
    require_deck_in(state, id).await?;
    let ids = body.validated_ids()?;
    let sources = { content::sqlite::saved_position_cards(state.library(), &ids).await? };
    let outcome = batch_add_cards(
        state,
        id,
        ids,
        |position_id| match sources.get(position_id) {
            Some(Some(content)) => BatchAddSource::Ready(content),
            Some(None) => BatchAddSource::Rejected {
                missing: false,
                message:
                    "Analyze this position or complete its game or match analysis before adding it"
                        .into(),
            },
            None => BatchAddSource::Rejected {
                missing: true,
                message: "Not found".into(),
            },
        },
        (
            PositionAddStatus::Added,
            PositionAddStatus::Updated,
            PositionAddStatus::Duplicate,
            PositionAddStatus::AnalysisRequired,
            PositionAddStatus::NotFound,
        ),
        |position_id, status, card_id, message| PositionAddItem {
            position_id,
            status,
            card_id,
            message,
        },
    )
    .await?;
    Ok(AddPositionsResult {
        added: outcome.added,
        updated: outcome.updated,
        total: outcome.total,
        items: outcome.items,
    })
}

pub(crate) async fn add_decisions_to_deck_service(
    state: &AppState,
    id: Uuid,
    body: AddDecisions,
) -> Result<AddDecisionsResult, crate::domain_error::DomainError> {
    require_deck_in(state, id).await?;
    let references = body.validated()?;
    let sources = content::decision_cards(state, &references).await?;
    let outcome = batch_add_cards(
        state,
        id,
        references,
        |reference| match sources.get(reference) {
            Some(Ok(content)) => BatchAddSource::Ready(content),
            Some(Err(message)) => BatchAddSource::Rejected {
                missing: false,
                message: message.clone(),
            },
            None => BatchAddSource::Rejected {
                missing: true,
                message: "Not found".into(),
            },
        },
        (
            DecisionAddStatus::Added,
            DecisionAddStatus::Updated,
            DecisionAddStatus::Duplicate,
            DecisionAddStatus::Unavailable,
            DecisionAddStatus::NotFound,
        ),
        |reference, status, card_id, message| DecisionAddItem {
            reference,
            status,
            card_id,
            message,
        },
    )
    .await?;
    Ok(AddDecisionsResult {
        added: outcome.added,
        updated: outcome.updated,
        total: outcome.total,
        items: outcome.items,
    })
}

pub(crate) async fn learning_summary_service(
    state: &AppState,
) -> Result<LearningSummary, crate::domain_error::DomainError> {
    Ok(reviews::sqlite::summary(state.library()).await?)
}

pub(crate) async fn next_card_service(
    state: &AppState,
    id: Uuid,
) -> Result<NextCard, crate::domain_error::DomainError> {
    Ok(reviews::sqlite::next(state.library(), id).await?)
}

pub(crate) async fn reveal_card_service(
    state: &AppState,
    id: Uuid,
    expected_version: i64,
) -> Result<RevealedCard, crate::domain_error::DomainError> {
    Ok(reviews::sqlite::reveal(state.library(), id, expected_version).await?)
}

pub(crate) async fn submit_card_attempt_service(
    state: &AppState,
    id: Uuid,
    body: CardAttemptRequest,
) -> Result<AttemptedCard, crate::domain_error::DomainError> {
    Ok(submit_card_attempt(state, id, body).await?)
}

pub(crate) async fn review_card_service(
    state: &AppState,
    id: Uuid,
    body: ReviewCard,
) -> Result<ReviewResult, crate::domain_error::DomainError> {
    Ok(reviews::sqlite::rate(state.library(), id, body).await?)
}

pub(crate) async fn export_deck_apkg_to_path_service(
    state: &AppState,
    id: Uuid,
    locale: Option<ConfigurationLocale>,
    destination: &std::path::Path,
    compatible_copy: bool,
) -> Result<std::path::PathBuf, crate::domain_error::DomainError> {
    if !destination
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("apkg"))
    {
        return Err(crate::domain_error::DomainError::invalid(
            "Choose an .apkg destination for the Anki-compatible copy",
        ));
    }
    let bytes =
        anki::build_deck_package(state, id, ExportQuery { locale }, compatible_copy).await?;
    crate::export_file::write(destination, std::io::Cursor::new(bytes), "Anki package").await?;
    Ok(destination.to_path_buf())
}
