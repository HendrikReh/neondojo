//! Opt-in background synchronization for a specific local Anki collection.
use super::{
    super::*,
    connect::{self, Client},
    review_sync::{self, Collection},
};
use std::time::Duration;

mod sqlite;
#[cfg(test)]
pub(crate) mod testing;

const CHECK_INTERVAL: Duration = Duration::from_secs(10);
const SYNC_INTERVAL_SECONDS: i32 = 60;
const SYNC_TIMEOUT: Duration = Duration::from_secs(90);
const CLAIM_SECONDS: i32 = 120;
const HISTORY_LIMIT: i64 = 100;

#[derive(Default)]
pub(crate) struct AnkiConnection(tokio::sync::RwLock<ConnectionState>);

#[derive(Default)]
enum ConnectionState {
    #[default]
    Checking,
    Unreachable,
    Timeout,
    AnkiError,
    Open(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct AnkiConnectStatus {
    pub reachable: bool,
    pub profile: Option<String>,
    pub error: Option<String>,
}

pub(crate) async fn probe_connect_status(state: &AppState) -> AnkiConnectStatus {
    let client = Client::from_state(state);
    match Collection::open(&client).await {
        Ok(collection) => AnkiConnectStatus {
            reachable: true,
            profile: Some(collection.profile),
            error: None,
        },
        Err(ApiError(_, body)) => AnkiConnectStatus {
            reachable: false,
            profile: None,
            error: Some(body.error),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncProblem {
    Unreachable,
    InvalidDeck,
    Conflict,
    Timeout,
    AnkiError,
    InternalError,
}

impl From<StatusCode> for SyncProblem {
    fn from(status: StatusCode) -> Self {
        match status {
            StatusCode::SERVICE_UNAVAILABLE => Self::Unreachable,
            StatusCode::NOT_FOUND | StatusCode::UNPROCESSABLE_ENTITY => Self::InvalidDeck,
            StatusCode::CONFLICT => Self::Conflict,
            StatusCode::GATEWAY_TIMEOUT => Self::Timeout,
            StatusCode::BAD_GATEWAY => Self::AnkiError,
            _ => Self::InternalError,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverviewStatus {
    #[default]
    Checking,
    Paused,
    Unreachable,
    OtherProfile,
    Waiting,
    Synced,
    NoMatches,
    InvalidDeck,
    Conflict,
    Timeout,
    AnkiError,
    InternalError,
    Failed,
}

#[derive(Debug, Serialize)]
pub struct LinkedAnkiDeck {
    pub deck_id: Uuid,
    pub deck_name: String,
    pub profile: String,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub received_reviews: i64,
    pub sent_reviews: i64,
    pub open_errors: i64,
    pub paused: bool,
    #[serde(skip)]
    collection_key: String,
    #[serde(skip)]
    last_outcome: Option<SyncOutcome>,
    #[serde(skip)]
    last_problem: Option<SyncProblem>,
    pub status: OverviewStatus,
}

impl LinkedAnkiDeck {
    fn status(&self, connection: &ConnectionState) -> OverviewStatus {
        if self.paused {
            return OverviewStatus::Paused;
        }
        match connection {
            ConnectionState::Checking => OverviewStatus::Checking,
            ConnectionState::Unreachable => OverviewStatus::Unreachable,
            ConnectionState::Timeout => OverviewStatus::Timeout,
            ConnectionState::AnkiError => OverviewStatus::AnkiError,
            ConnectionState::Open(key) if key != &self.collection_key => {
                OverviewStatus::OtherProfile
            }
            ConnectionState::Open(_) => match self.last_outcome {
                None => OverviewStatus::Waiting,
                Some(SyncOutcome::Synced) => OverviewStatus::Synced,
                Some(SyncOutcome::NoMatches) => OverviewStatus::NoMatches,
                Some(SyncOutcome::Failed) => match self.last_problem {
                    Some(SyncProblem::Unreachable) => OverviewStatus::Unreachable,
                    Some(SyncProblem::InvalidDeck) => OverviewStatus::InvalidDeck,
                    Some(SyncProblem::Conflict) => OverviewStatus::Conflict,
                    Some(SyncProblem::Timeout) => OverviewStatus::Timeout,
                    Some(SyncProblem::AnkiError) => OverviewStatus::AnkiError,
                    Some(SyncProblem::InternalError) => OverviewStatus::InternalError,
                    None => OverviewStatus::Failed,
                },
            },
        }
    }
}

pub(in crate::learning) async fn overview(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<LinkedAnkiDeck>>> {
    let mut decks: Vec<LinkedAnkiDeck> = {
sqlite::linked_decks(state.library()).await?
}
;
    let connection = state.anki_connection.0.read().await;
    for deck in &mut decks {
        deck.status = deck.status(&connection);
    }
    Ok(Json(decks))
}

pub(crate) async fn overview_service(
    state: &AppState,
) -> Result<Vec<LinkedAnkiDeck>, crate::domain_error::DomainError> {
    let Json(decks) = overview(State(state.clone())).await?;
    Ok(decks)
}

pub(crate) async fn history_service(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<AnkiSyncHistoryEntry>, crate::domain_error::DomainError> {
    let Json(rows) = history(State(state.clone()), Path(id)).await?;
    Ok(rows)
}

pub(crate) async fn settings_service(
    state: &AppState,
    id: Uuid,
) -> Result<AutoSyncSettings, crate::domain_error::DomainError> {
    let Json(s) = settings(State(state.clone()), Path(id)).await?;
    Ok(s)
}

pub(crate) async fn set_settings_service(
    state: &AppState,
    id: Uuid,
    enabled: bool,
) -> Result<AutoSyncSettings, crate::domain_error::DomainError> {
    let Json(s) = set_settings(
        State(state.clone()),
        Path(id),
        Json(SetAutoSync { enabled }),
    )
    .await?;
    Ok(s)
}

pub(crate) async fn act_service(
    state: &AppState,
    id: Uuid,
    input: SyncActionRequest,
) -> Result<Option<SyncAttemptResult>, crate::domain_error::DomainError> {
    if input.include_result && !matches!(input.action, SyncAction::RetryOpenErrors) {
        return Err(crate::domain_error::DomainError::invalid(
            "A result can be requested when retrying open errors",
        ));
    }
    match input.action {
        SyncAction::SyncNow => {
            sync_now(state, id, input.retry_of.map_or(Retry::None, Retry::Entry))
                .await?
                .into_status()?;
        }
        _ if input.retry_of.is_some() => {
            return Err(crate::domain_error::DomainError::invalid(
                "Retry requires a review sync",
            ));
        }
        SyncAction::RetryOpenErrors => {
            let finished = sync_now(state, id, Retry::OpenErrors).await?;
            if input.include_result {
                return Ok(Some(finished.result));
            }
            finished.into_status()?;
        }
        SyncAction::Pause => {
            pause(state, id, true).await?;
            state.notify_anki_sync_update(Some(id));
        }
        SyncAction::Resume => {
            pause(state, id, false).await?;
            state.notify_anki_sync_update(Some(id));
        }
    }
    Ok(None)
}

#[derive(Debug, Serialize)]
pub struct AnkiSyncHistoryEntry {
    pub id: Uuid,
    pub profile: String,
    pub finished_at: DateTime<Utc>,
    pub received_reviews: i64,
    pub sent_reviews: i64,
    pub outcome: SyncOutcome,
    pub problem: Option<SyncProblem>,
    pub error_detail: Option<String>,
    pub resolved_at: Option<DateTime<Utc>>,
}

pub(in crate::learning) async fn history(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<AnkiSyncHistoryEntry>>> {
    {
            Ok(Json(sqlite::history(state.library(), id, HISTORY_LIMIT).await?))
        }
}

#[derive(Debug, Serialize, Default)]
pub struct AutoSyncSettings {
    pub profile: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub last_received_at: Option<DateTime<Utc>>,
    pub last_outcome: Option<SyncOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOutcome {
    Synced,
    NoMatches,
    Failed,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetAutoSync {
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncAction {
    SyncNow,
    RetryOpenErrors,
    Pause,
    Resume,
}

#[derive(Clone, Copy)]
enum Retry {
    None,
    Entry(Uuid),
    OpenErrors,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncActionRequest {
    pub action: SyncAction,
    pub retry_of: Option<Uuid>,
    #[serde(default)]
    pub include_result: bool,
}

#[derive(Debug, Serialize)]
pub struct SyncAttemptResult {
    pub outcome: SyncOutcome,
    pub received_reviews: i64,
    pub sent_reviews: i64,
    pub open_errors: i64,
    pub error_detail: Option<String>,
}

struct FinishedSync {
    result: SyncAttemptResult,
    error: Option<ApiError>,
}

impl FinishedSync {
    fn into_status(self) -> ApiResult<()> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}


/// [`set_paused`] on the store `state` opens.
async fn pause(state: &AppState, id: Uuid, paused: bool) -> ApiResult<()> {
    sqlite::set_paused(state.library(), id, paused).await
}


async fn sync_now(state: &AppState, id: Uuid, retry: Retry) -> ApiResult<FinishedSync> {
    let _permit = connect::reserve(state)?;
    let key: String = sqlite::collection_key(state.library(), id).await?
    .ok_or_else(ApiError::missing)?;
    let Some(claimed) = claim_in(state, &key, Some(id), retry).await? else {
        if !matches!(retry, Retry::None) {
            return Err(conflict(
                "The error is no longer open for this deck or a sync is already running",
            ));
        }
        return Err(conflict(
            "The link changed or this deck is already synchronizing",
        ));
    };
    let client = Client::from_state(state);
    let collection = probe_collection(state, &client)
        .await
        .and_then(|(collection, open_key)| {
            if open_key == key {
                Ok(collection)
            } else {
                Err(conflict("Open the linked Anki profile"))
            }
        });
    let finished = run_claimed(state, claimed, &client, collection).await;
    state.notify_anki_sync_update(Some(id));
    finished
}

pub(in crate::learning) async fn settings(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AutoSyncSettings>> {
    Ok(Json(
            sqlite::settings(state.library(), id)
                .await?
                .ok_or_else(ApiError::missing)?,
        ))
}

pub(in crate::learning) async fn set_settings(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<SetAutoSync>,
) -> ApiResult<Json<AutoSyncSettings>> {
    if !input.enabled {
        require_deck_in(&state, id).await?;
        sqlite::unlink(state.library(), id).await?;
        state.notify_anki_sync_update(Some(id));
        return Ok(Json(AutoSyncSettings::default()));
    }

    let _permit = connect::reserve(&state)?;
    let cards = review_sync::deck_cards(&state, id).await?;
    let client = Client::from_state(&state);
    let collection = Collection::open(&client).await?;
    let key = collection.collection_key(&client).await?;
    if collection.matches(&client, &cards).await?.is_empty() {
        return Err(conflict(
            "Send the deck to the open Anki profile before enabling automatic sync",
        ));
    }
    let updated = link(&state, id, collection.profile, key).await?;
    state.notify_anki_sync_update(Some(id));
    match updated {
        Some(updated) => Ok(Json(updated)),
        None => settings(State(state), Path(id)).await,
    }
}

/// Link the deck `id` to the Anki collection `key` open in `profile`. A
/// link to another collection starts afresh; a link to the same one is
/// kept, and answers `None`.
async fn link(
    state: &AppState,
    id: Uuid,
    profile: String,
    key: String,
) -> ApiResult<Option<AutoSyncSettings>> {
    {
sqlite::link(state.library(), id, profile, key).await
}
}

/// Checks the active Anki collection only when at least one deck is enabled.
pub async fn worker(state: AppState) {
    let mut tick = tokio::time::interval(CHECK_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = state.shutdown.cancelled() => return,
            _ = tick.tick() => {}
        }
        tokio::select! {
            biased;
            _ = state.shutdown.cancelled() => return,
            result = run_once(&state) => {
                if let Err(error) = result {
                    tracing::debug!(status=%error.0, "Automatic Anki sync check failed");
                }
            }
        }
    }
}

async fn run_once(state: &AppState) -> ApiResult<()> {
    let Some(_access) = state
        .backup
        .try_background(crate::database_backup::BackgroundWork::AnkiSync)
    else {
        return Ok(());
    };
    let linked: bool = sqlite::any_linked(state.library()).await?;
    if !linked {
        *state.anki_connection.0.write().await = ConnectionState::Checking;
        return Ok(());
    }
    let client = Client::from_state(state);
    let Ok((collection, key)) = probe_collection(state, &client).await else {
        return Ok(());
    };
    let Ok(_permit) = connect::reserve(state) else {
        return Ok(());
    };
    let Some(claimed) = claim_in(state, &key, None, Retry::None).await? else {
        return Ok(());
    };
    let deck_id = claimed.deck_id;
    let outcome = run_claimed(state, claimed, &client, Ok(collection)).await;
    state.notify_anki_sync_update(Some(deck_id));
    outcome?.into_status()
}

async fn probe_collection(state: &AppState, client: &Client) -> ApiResult<(Collection, String)> {
    let probe = async {
        let collection = Collection::open(client).await?;
        let key = collection.collection_key(client).await?;
        Ok::<_, ApiError>((collection, key))
    };
    let result = tokio::time::timeout(CHECK_INTERVAL, probe)
        .await
        .unwrap_or_else(|_| {
            Err(ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                "AnkiConnect did not respond in time".into(),
            ))
        });
    let status = match &result {
        Ok((_, key)) => ConnectionState::Open(key.clone()),
        Err(error) if error.0 == StatusCode::SERVICE_UNAVAILABLE => ConnectionState::Unreachable,
        Err(error) if error.0 == StatusCode::GATEWAY_TIMEOUT => ConnectionState::Timeout,
        Err(_) => ConnectionState::AnkiError,
    };
    *state.anki_connection.0.write().await = status;
    state.notify_anki_sync_update(None);
    result
}

async fn run_claimed(
    state: &AppState,
    claimed: ClaimedSync,
    client: &Client,
    collection: ApiResult<Collection>,
) -> ApiResult<FinishedSync> {
    let result = tokio::time::timeout(SYNC_TIMEOUT, async {
        let collection = collection?;
        let cards = review_sync::deck_cards(state, claimed.deck_id).await?;
        review_sync::sync_deck(
            state,
            claimed.deck_id,
            client,
            &collection,
            &cards,
            Some(claimed.link_id),
        )
        .await
    })
    .await
    .unwrap_or_else(|_| {
        Err(ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            "AnkiConnect did not confirm the sync in time".into(),
        ))
    });
    let (outcome, problem) = match &result {
        Ok(result) if result.matched_cards == 0 => (SyncOutcome::NoMatches, None),
        Ok(_) => (SyncOutcome::Synced, None),
        Err(error) => (SyncOutcome::Failed, Some(SyncProblem::from(error.0))),
    };
    let summary = finish_in(state, claimed, outcome, problem, result.as_ref().err()).await?;
    let error = if matches!(outcome, SyncOutcome::NoMatches) {
        Some(conflict("Send the deck to the linked Anki profile"))
    } else {
        result.err()
    };
    Ok(FinishedSync {
        result: summary,
        error,
    })
}

#[derive(Debug, Clone, PartialEq)]
struct ClaimedSync {
    deck_id: Uuid,
    link_id: Uuid,
    running_until: DateTime<Utc>,
    received_reviews: i64,
    sent_reviews: i64,
    retry_of: Option<Uuid>,
    retry_open_errors: bool,
}

/// The detail a failed attempt records of `error`.
fn detail(error: Option<&ApiError>) -> Option<String> {
    error.map(|error| {
        error
            .1
            .error
            .chars()
            .filter(|c| !c.is_control())
            .take(300)
            .collect::<String>()
    })
}

/// [`finish`] on the store `state` opens.
async fn finish_in(
    state: &AppState,
    claimed: ClaimedSync,
    outcome: SyncOutcome,
    problem: Option<SyncProblem>,
    error: Option<&ApiError>,
) -> ApiResult<SyncAttemptResult> {
    {
            sqlite::finish(
                state.library(),
                claimed,
                outcome,
                problem,
                detail(error),
                HISTORY_LIMIT,
            )
            .await
        }
}

/// [`claim`] on the store `state` opens.
async fn claim_in(
    state: &AppState,
    key: &str,
    requested: Option<Uuid>,
    retry: Retry,
) -> ApiResult<Option<ClaimedSync>> {
    {
            sqlite::claim(state.library(), key.to_owned(), requested, retry).await
        }
}

// The claim excludes other tracked runs for this link. Subtracting its starting
// totals includes every confirmed batch even when a later operation fails.


#[cfg(test)]
mod tests;
