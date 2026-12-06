//! Automatic sync's store work without AnkiConnect, for parity tests.

use super::*;
use crate::domain_error::DomainError;

/// A deck claimed for a sync.
#[derive(Clone)]
pub(crate) struct Claim(ClaimedSync);

impl Claim {
    pub(crate) fn deck(&self) -> Uuid {
        self.0.deck_id
    }

    pub(crate) fn link(&self) -> Uuid {
        self.0.link_id
    }
}

/// Which failed attempts a claim retries.
pub(crate) enum Retried {
    None,
    Entry(Uuid),
    OpenErrors,
}

/// Claim the next due deck linked to `key`, or `requested`.
pub(crate) async fn claim(
    state: &AppState,
    key: &str,
    requested: Option<Uuid>,
    retried: Retried,
) -> Result<Option<Claim>, DomainError> {
    let retry = match retried {
        Retried::None => Retry::None,
        Retried::Entry(id) => Retry::Entry(id),
        Retried::OpenErrors => Retry::OpenErrors,
    };
    Ok(claim_in(state, key, requested, retry).await?.map(Claim))
}

/// Record how the sync of `claim` ended; `error` fails it.
pub(crate) async fn finish(
    state: &AppState,
    claim: Claim,
    outcome: SyncOutcome,
    error: Option<ApiError>,
) -> Result<SyncAttemptResult, DomainError> {
    let problem = error.as_ref().map(|error| SyncProblem::from(error.0));
    Ok(finish_in(state, claim.0, outcome, problem, error.as_ref()).await?)
}

/// Link the deck `id` to the collection `key` open in `profile`.
pub(crate) async fn link(
    state: &AppState,
    id: Uuid,
    profile: &str,
    key: &str,
) -> Result<Option<AutoSyncSettings>, DomainError> {
    Ok(super::link(state, id, profile.into(), key.into()).await?)
}

/// Take AnkiConnect to have the collection `key` open, as the worker's
/// probe would, so the overview reports each deck's last outcome.
pub(crate) async fn open_collection(state: &AppState, key: &str) {
    *state.anki_connection.0.write().await = ConnectionState::Open(key.into());
}
