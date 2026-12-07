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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::Type))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    any(test, feature = "postgres-reference"),
    sqlx(type_name = "text", rename_all = "snake_case")
)]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(skip))]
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

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(get, path="/api/study/anki-auto-sync",
    responses((status=200,body=Vec<LinkedAnkiDeck>)),tag="Learning"))]
pub(in crate::learning) async fn overview(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<LinkedAnkiDeck>>> {
    let mut decks: Vec<LinkedAnkiDeck> = match state.storage() {
crate::api::StorageRef::Library(library) => {
sqlite::linked_decks(library).await?
},
#[cfg(any(test, feature = "postgres-reference"))]
crate::api::StorageRef::Postgres(pool) => {
sqlx::query_as(
        "SELECT d.id AS deck_id,d.name AS deck_name,s.profile,s.last_synced_at,
                s.received_reviews,s.sent_reviews,s.paused,s.collection_key,s.last_outcome,s.last_problem,
                (SELECT count(*) FROM anki_sync_history h
                 WHERE h.deck_id=s.deck_id AND h.outcome='failed' AND h.resolved_at IS NULL) AS open_errors
         FROM anki_auto_sync s JOIN decks d ON d.id=s.deck_id ORDER BY lower(d.name),d.id",
    )
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?
}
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(get, path="/api/decks/{id}/anki-auto-sync/history", operation_id="anki_auto_sync_history", params(("id"=Uuid,Path)),
    responses((status=200,body=Vec<AnkiSyncHistoryEntry>),(status=404,body=ErrorBody)),tag="Learning"))]
pub(in crate::learning) async fn history(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Vec<AnkiSyncHistoryEntry>>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            Ok(Json(sqlite::history(library, id, HISTORY_LIMIT).await?))
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let rows: Vec<AnkiSyncHistoryEntry> = sqlx::query_as(
        "SELECT h.id,h.profile,h.finished_at,h.received_reviews,h.sent_reviews,h.outcome,h.problem,h.error_detail,h.resolved_at
         FROM anki_sync_history h JOIN anki_auto_sync s USING (deck_id)
         WHERE h.deck_id=$1 ORDER BY h.finished_at DESC,h.id DESC LIMIT $2",
    )
    .bind(id)
    .bind(HISTORY_LIMIT)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;
            if rows.is_empty() {
                let linked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM anki_auto_sync WHERE deck_id=$1)",
                )
                .bind(id)
                .fetch_one(pool)
                .await
                .map_err(anyhow::Error::from)?;
                if !linked {
                    return Err(ApiError::missing());
                }
            }
            Ok(Json(rows))
        }
    }
}

#[derive(Debug, Serialize, Default)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct AutoSyncSettings {
    pub profile: Option<String>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub last_received_at: Option<DateTime<Utc>>,
    pub last_outcome: Option<SyncOutcome>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::Type))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    any(test, feature = "postgres-reference"),
    sqlx(type_name = "text", rename_all = "snake_case")
)]
pub enum SyncOutcome {
    Synced,
    NoMatches,
    Failed,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SetAutoSync {
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SyncActionRequest {
    pub action: SyncAction,
    pub retry_of: Option<Uuid>,
    #[serde(default)]
    pub include_result: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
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

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/decks/{id}/anki-auto-sync/action", operation_id="anki_auto_sync_action", params(("id"=Uuid,Path)),
    request_body=SyncActionRequest,
    responses((status=200,body=SyncAttemptResult),(status=204),(status=404,body=ErrorBody),(status=409,body=ErrorBody),
    (status=422,body=ErrorBody),(status=429,body=ErrorBody),(status=502,body=ErrorBody),
    (status=503,body=ErrorBody),(status=504,body=ErrorBody)),tag="Learning")]
pub(in crate::learning) async fn act(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<SyncActionRequest>,
) -> ApiResult<axum::response::Response> {
    if let Some(result) = act_service(&state, id, input).await? {
        return Ok(Json(result).into_response());
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// [`set_paused`] on the store `state` opens.
async fn pause(state: &AppState, id: Uuid, paused: bool) -> ApiResult<()> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::set_paused(library, id, paused).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => set_paused(pool, id, paused).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn set_paused(pool: &PgPool, id: Uuid, paused: bool) -> ApiResult<()> {
    let result = sqlx::query(
        "UPDATE anki_auto_sync SET paused=$2,
            next_attempt_at=CASE WHEN paused AND NOT $2 THEN now() ELSE next_attempt_at END
         WHERE deck_id=$1",
    )
    .bind(id)
    .bind(paused)
    .execute(pool)
    .await
    .map_err(anyhow::Error::from)?;
    if result.rows_affected() == 0 {
        return Err(ApiError::missing());
    }
    Ok(())
}

async fn sync_now(state: &AppState, id: Uuid, retry: Retry) -> ApiResult<FinishedSync> {
    let _permit = connect::reserve(state)?;
    let key: String = match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::collection_key(library, id).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            sqlx::query_scalar("SELECT collection_key FROM anki_auto_sync WHERE deck_id=$1")
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(anyhow::Error::from)?
        }
    }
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

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(get, path="/api/decks/{id}/anki-auto-sync", params(("id"=Uuid,Path)),
    responses((status=200,body=AutoSyncSettings),(status=404,body=ErrorBody)),tag="Learning"))]
pub(in crate::learning) async fn settings(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<AutoSyncSettings>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => Ok(Json(
            sqlite::settings(library, id)
                .await?
                .ok_or_else(ApiError::missing)?,
        )),
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let settings = sqlx::query_as(
                "SELECT s.profile,s.last_synced_at,s.last_received_at,s.last_outcome
         FROM decks d LEFT JOIN anki_auto_sync s ON s.deck_id=d.id WHERE d.id=$1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(anyhow::Error::from)?
            .ok_or_else(ApiError::missing)?;
            Ok(Json(settings))
        }
    }
}

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(put, path="/api/decks/{id}/anki-auto-sync", params(("id"=Uuid,Path)),request_body=SetAutoSync,
    responses((status=200,body=AutoSyncSettings),(status=404,body=ErrorBody),(status=409,body=ErrorBody),
    (status=422,body=ErrorBody),(status=429,body=ErrorBody),(status=502,body=ErrorBody),
    (status=503,body=ErrorBody),(status=504,body=ErrorBody)),tag="Learning"))]
pub(in crate::learning) async fn set_settings(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<SetAutoSync>,
) -> ApiResult<Json<AutoSyncSettings>> {
    if !input.enabled {
        require_deck_in(&state, id).await?;
        match state.storage() {
            crate::api::StorageRef::Library(library) => sqlite::unlink(library, id).await?,
            #[cfg(any(test, feature = "postgres-reference"))]
            crate::api::StorageRef::Postgres(pool) => {
                sqlx::query("DELETE FROM anki_auto_sync WHERE deck_id=$1")
                    .bind(id)
                    .execute(pool)
                    .await
                    .map_err(anyhow::Error::from)?;
            }
        }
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
    match state.storage() {
crate::api::StorageRef::Library(library) => {
sqlite::link(library, id, profile, key).await
},
#[cfg(any(test, feature = "postgres-reference"))]
crate::api::StorageRef::Postgres(pool) => {
Ok(sqlx::query_as(
        "INSERT INTO anki_auto_sync(deck_id,link_id,profile,collection_key)
         SELECT id,$2,$3,$4 FROM decks WHERE id=$1
         ON CONFLICT(deck_id) DO UPDATE SET
             link_id=EXCLUDED.link_id,profile=EXCLUDED.profile,collection_key=EXCLUDED.collection_key,
             next_attempt_at=now(),last_synced_at=NULL,last_received_at=NULL,last_outcome=NULL,
             last_problem=NULL,received_reviews=0,sent_reviews=0,paused=false,running_until=NULL
         WHERE anki_auto_sync.collection_key <> EXCLUDED.collection_key
         RETURNING profile,last_synced_at,last_received_at,last_outcome",
    )
    .bind(id)
    .bind(Uuid::new_v4())
    .bind(profile)
    .bind(key)
    .fetch_optional(pool)
    .await
    .map_err(anyhow::Error::from)?)
}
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
    let linked: bool = match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::any_linked(library).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM anki_auto_sync)")
                .fetch_one(pool)
                .await
                .map_err(anyhow::Error::from)?
        }
    };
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
#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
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
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::finish(
                library,
                claimed,
                outcome,
                problem,
                detail(error),
                HISTORY_LIMIT,
            )
            .await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            finish(pool, claimed, outcome, problem, error).await
        }
    }
}

/// [`claim`] on the store `state` opens.
async fn claim_in(
    state: &AppState,
    key: &str,
    requested: Option<Uuid>,
    retry: Retry,
) -> ApiResult<Option<ClaimedSync>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::claim(library, key.to_owned(), requested, retry).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => claim(pool, key, requested, retry).await,
    }
}

// The claim excludes other tracked runs for this link. Subtracting its starting
// totals includes every confirmed batch even when a later operation fails.
#[cfg(any(test, feature = "postgres-reference"))]
async fn finish(
    pool: &PgPool,
    claimed: ClaimedSync,
    outcome: SyncOutcome,
    problem: Option<SyncProblem>,
    error: Option<&ApiError>,
) -> ApiResult<SyncAttemptResult> {
    let detail = detail(error);
    let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
    let attempt: Option<(DateTime<Utc>, i64, i64)> = sqlx::query_as(
        "WITH finished AS (
            UPDATE anki_auto_sync SET last_outcome=$4,
                last_synced_at=CASE WHEN $4='synced' THEN now() ELSE last_synced_at END,
                next_attempt_at=now()+make_interval(secs=>$5),last_problem=$6,running_until=NULL
             WHERE deck_id=$1 AND link_id=$2 AND running_until=$3
             RETURNING profile,received_reviews,sent_reviews
         )
         INSERT INTO anki_sync_history(deck_id,profile,received_reviews,sent_reviews,outcome,problem,error_detail)
         SELECT $1,profile,received_reviews-$7,sent_reviews-$8,$4,$6,$9 FROM finished
         RETURNING finished_at,received_reviews,sent_reviews",
    )
    .bind(claimed.deck_id)
    .bind(claimed.link_id)
    .bind(claimed.running_until)
    .bind(outcome)
    .bind(f64::from(SYNC_INTERVAL_SECONDS))
    .bind(problem)
    .bind(claimed.received_reviews)
    .bind(claimed.sent_reviews)
    .bind(&detail)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    let Some((finished_at, received_reviews, sent_reviews)) = attempt else {
        return Err(conflict("The Anki link changed during synchronization"));
    };
    if matches!(outcome, SyncOutcome::Synced)
        && (claimed.retry_open_errors || claimed.retry_of.is_some())
    {
        sqlx::query(
            "UPDATE anki_sync_history SET resolved_at=$2
             WHERE deck_id=$1 AND outcome='failed' AND resolved_at IS NULL
             AND ($3 OR id=$4)",
        )
        .bind(claimed.deck_id)
        .bind(finished_at)
        .bind(claimed.retry_open_errors)
        .bind(claimed.retry_of)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }
    sqlx::query(
        "DELETE FROM anki_sync_history WHERE deck_id=$1 AND id IN (
            SELECT id FROM anki_sync_history WHERE deck_id=$1
            ORDER BY finished_at DESC,id DESC OFFSET $2
         )",
    )
    .bind(claimed.deck_id)
    .bind(HISTORY_LIMIT)
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    let open_errors = sqlx::query_scalar(
        "SELECT count(*) FROM anki_sync_history
         WHERE deck_id=$1 AND outcome='failed' AND resolved_at IS NULL",
    )
    .bind(claimed.deck_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(SyncAttemptResult {
        outcome,
        received_reviews,
        sent_reviews,
        open_errors,
        error_detail: detail,
    })
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn claim(
    pool: &PgPool,
    key: &str,
    requested: Option<Uuid>,
    retry: Retry,
) -> ApiResult<Option<ClaimedSync>> {
    let retry_of = match retry {
        Retry::Entry(id) => Some(id),
        _ => None,
    };
    Ok(sqlx::query_as(
        "WITH due AS (
            SELECT deck_id FROM anki_auto_sync s WHERE collection_key=$1
            AND (running_until IS NULL OR running_until<=now())
            AND CASE WHEN $3::uuid IS NULL THEN NOT paused AND next_attempt_at<=now()
                     ELSE deck_id=$3 END
            AND (($4::uuid IS NULL AND NOT $5::boolean) OR EXISTS (
                SELECT 1 FROM anki_sync_history h WHERE h.deck_id=s.deck_id
                AND ($5 OR h.id=$4) AND h.outcome='failed' AND h.resolved_at IS NULL
            ))
            ORDER BY next_attempt_at,deck_id FOR UPDATE SKIP LOCKED LIMIT 1
         )
         UPDATE anki_auto_sync s SET running_until=now()+make_interval(secs=>$2)
         FROM due WHERE s.deck_id=due.deck_id
         RETURNING s.deck_id,s.link_id,s.running_until,s.received_reviews,s.sent_reviews,
                   $4 AS retry_of,$5 AS retry_open_errors",
    )
    .bind(key)
    .bind(f64::from(CLAIM_SECONDS))
    .bind(requested)
    .bind(retry_of)
    .bind(matches!(retry, Retry::OpenErrors))
    .fetch_optional(pool)
    .await
    .map_err(anyhow::Error::from)?)
}

#[cfg(test)]
mod tests;
