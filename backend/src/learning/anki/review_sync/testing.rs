//! Review sync's store work without AnkiConnect, for parity tests.

use super::*;
use crate::domain_error::DomainError;

/// The deck `id`'s cards by the identity field of their notes.
pub(crate) async fn deck_cards(
    state: &AppState,
    id: Uuid,
) -> Result<BTreeMap<String, Uuid>, DomainError> {
    Ok(super::deck_cards(state, id).await?.into_iter().collect())
}

/// Reconcile the deck `deck`'s reviews with `remote`, AnkiConnect's
/// `reviews.list` items, as a sync would: how many arrived, and the
/// reviews to send.
pub(crate) async fn reconcile(
    state: &AppState,
    deck: Uuid,
    matched: HashMap<Uuid, String>,
    remote: Vec<Value>,
    link: Option<Uuid>,
) -> Result<(usize, Vec<Value>), DomainError> {
    let remote = remote
        .into_iter()
        .map(|review| {
            let review: RemoteReview = serde_json::from_value(review).unwrap();
            (review.id.parse().unwrap(), review)
        })
        .collect();
    let (received, outgoing) = reconcile_in(state, deck, &matched, &remote, link).await?;
    Ok((
        received,
        outgoing
            .iter()
            .map(|review| serde_json::to_value(review).unwrap())
            .collect(),
    ))
}

/// Whether `link` still links the deck `id`.
pub(crate) async fn linked(state: &AppState, id: Uuid, link: Uuid) -> Result<bool, DomainError> {
    Ok(super::linked(state, id, link).await?)
}

/// Count `sent` reviews towards the link `link` of the deck `id`.
pub(crate) async fn count_sent(
    state: &AppState,
    id: Uuid,
    link: Uuid,
    sent: i64,
) -> Result<(), DomainError> {
    Ok(super::count_sent(state, id, link, sent).await?)
}
