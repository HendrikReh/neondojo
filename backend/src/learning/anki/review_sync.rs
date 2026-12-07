//! Exchange review records for cards exported using NeonDojo's decision model.
use super::{
    super::*,
    apkg,
    connect::{self, Client, upstream_error},
};
use anyhow::ensure;
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};

mod cards;
pub(super) use cards::deck_cards;
mod sqlite;
#[cfg(test)]
pub(crate) mod testing;

const PAGE_SIZE: usize = 100;
const MAX_REVIEWS: usize = 100_000;

#[derive(Debug, Serialize)]
pub struct SyncResult {
    pub profile: String,
    pub matched_cards: usize,
    pub unmatched_cards: usize,
    pub received_reviews: usize,
    pub sent_reviews: usize,
}

#[derive(Deserialize)]
pub(super) struct Collection {
    pub(super) profile: String,
    session: String,
}

impl Collection {
    pub(super) async fn open(client: &Client) -> ApiResult<Self> {
        client.rpc("collection.get", json!({})).await
    }

    pub(super) async fn collection_key(&self, client: &Client) -> ApiResult<String> {
        use sha2::{Digest, Sha256};
        #[derive(Deserialize)]
        struct MediaDirectory {
            path: String,
        }
        let directory: MediaDirectory = client
            .rpc("media.getDirectory", json!({"session":self.session}))
            .await?;
        let mut hash = Sha256::new();
        hash.update(self.profile.as_bytes());
        hash.update([0]);
        hash.update(directory.path.as_bytes());
        Ok(format!("{:x}", hash.finalize()))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page<T> {
    #[serde(flatten)]
    values: T,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Ids {
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
struct NoteItem {
    result: Note,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Note {
    fields: HashMap<String, String>,
    card_ids: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Interval {
    value: u32,
    unit: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Unit {
    Days,
    Seconds,
}

impl Interval {
    fn from_seconds(seconds: i64) -> anyhow::Result<Self> {
        ensure!(seconds >= 0, "Invalid NeonDojo review interval");
        let (unit, value) = if seconds % 86400 == 0 {
            (Unit::Days, seconds / 86400)
        } else {
            (Unit::Seconds, seconds)
        };
        Ok(Self {
            value: value.try_into()?,
            unit,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Learning,
    Review,
    Relearning,
    Filtered,
    Manual,
    Rescheduled,
}

#[derive(Clone, Deserialize)]
struct Factor {
    value: u32,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteReview {
    id: String,
    card_id: String,
    rating: Option<Rating>,
    interval: Interval,
    previous_interval: Interval,
    factor: Factor,
    elapsed_ms: u32,
    kind: Kind,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutgoingReview {
    id: String,
    card_id: String,
    rating: Rating,
    interval: Interval,
    previous_interval: Interval,
    factor: Value,
    elapsed_ms: u32,
    kind: Kind,
}

impl OutgoingReview {
    fn matches(&self, remote: &RemoteReview) -> bool {
        self.card_id == remote.card_id
            && Some(self.rating) == remote.rating
            && self.interval == remote.interval
            && self.previous_interval == remote.previous_interval
            && self.factor["value"] == remote.factor.value
            && self.elapsed_ms == remote.elapsed_ms
            && self.kind == remote.kind
    }
}

struct LocalReview {
    card_id: Uuid,
    request_id: Uuid,
    rating: String,
    reviewed_at: DateTime<Utc>,
    interval: i64,
    previous_interval: i64,
    difficulty: f64,
    export_id: Option<i64>,
}

pub(crate) async fn sync_deck_service(
    state: &AppState,
    id: Uuid,
) -> Result<SyncResult, crate::domain_error::DomainError> {
    let _permit = connect::reserve(state)?;
    let cards = deck_cards(state, id).await?;
    let client = Client::from_state(state);
    let collection = Collection::open(&client).await?;
    Ok(sync_deck(state, id, &client, &collection, &cards, None).await?)
}


pub(super) async fn sync_deck(
    state: &AppState,
    id: Uuid,
    client: &Client,
    collection: &Collection,
    cards: &HashMap<String, Uuid>,
    auto_link: Option<Uuid>,
) -> ApiResult<SyncResult> {
    let matched = collection.matches(client, cards).await?;
    let remote = read_reviews(client, &collection.session, &matched).await?;
    let (received, outgoing) = reconcile_in(state, id, &matched, &remote, auto_link).await?;
    let sent = outgoing.len();
    for batch in outgoing.chunks(PAGE_SIZE) {
        if let Some(link) = auto_link
            && !linked(state, id, link).await?
        {
            return Err(conflict(
                "The automatic Anki link changed during synchronization",
            ));
        }
        write_reviews(client, &collection.session, batch).await?;
        if let Some(link) = auto_link {
            count_sent(state, id, link, batch.len() as i64).await?;
        }
    }
    Ok(SyncResult {
        profile: collection.profile.clone(),
        matched_cards: matched.len(),
        unmatched_cards: cards.len() - matched.len(),
        received_reviews: received,
        sent_reviews: sent,
    })
}

/// Whether `link` still links the deck `id` to Anki.
async fn linked(state: &AppState, id: Uuid, link: Uuid) -> ApiResult<bool> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::linked(library, id, link).await,
    }
}

/// Count `sent` reviews towards the link `link` of the deck `id`.
async fn count_sent(state: &AppState, id: Uuid, link: Uuid, sent: i64) -> ApiResult<()> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::count_sent(library, id, link, sent).await
        }
    }
}

impl Collection {
    pub(super) async fn matches(
        &self,
        client: &Client,
        cards: &HashMap<String, Uuid>,
    ) -> ApiResult<HashMap<Uuid, String>> {
        match_cards(client, &self.session, cards).await
    }
}



async fn match_cards(
    client: &Client,
    session: &str,
    cards: &HashMap<String, Uuid>,
) -> ApiResult<HashMap<Uuid, String>> {
    let mut matched = HashMap::new();
    let identities = cards.keys().collect::<Vec<_>>();
    for batch in identities.chunks(50) {
        let filters = batch
            .iter()
            .map(|key| format!("\"Identity:{key}\""))
            .collect::<Vec<_>>();
        let query = format!("\"note:{}\" ({})", apkg::MODEL_NAME, filters.join(" OR "));
        let page: Page<Ids> = client
            .rpc(
                "notes.search",
                json!({"query":query,"limit":PAGE_SIZE,"session":session}),
            )
            .await?;
        if page.next_cursor.is_some() {
            return Err(conflict(
                "Resolve duplicate NeonDojo notes in Anki before synchronizing",
            ));
        }
        if page.values.ids.is_empty() {
            continue;
        }
        let notes: Items<NoteItem> = client
            .rpc(
                "notes.getMany",
                json!({"ids":page.values.ids,"session":session}),
            )
            .await?;
        for note in notes.items {
            let note = note.result;
            let Some(card) = note.fields.get("Identity").and_then(|key| cards.get(key)) else {
                continue;
            };
            let [remote] = note.card_ids.as_slice() else {
                return Err(conflict(
                    "An exported NeonDojo note must have exactly one Anki card",
                ));
            };
            if matched.insert(*card, remote.clone()).is_some() {
                return Err(conflict(
                    "Resolve duplicate NeonDojo notes in Anki before synchronizing",
                ));
            }
        }
    }
    Ok(matched)
}

async fn read_reviews(
    client: &Client,
    session: &str,
    matched: &HashMap<Uuid, String>,
) -> ApiResult<HashMap<i64, RemoteReview>> {
    if matched.is_empty() {
        return Ok(HashMap::new());
    }
    let mut reviews = HashMap::new();
    let mut cursor = None::<String>;
    let ids = matched.values().collect::<Vec<_>>();
    loop {
        let mut params = json!({"cardIds":ids,"limit":1000,"session":session});
        if let Some(cursor) = &cursor {
            params["cursor"] = json!(cursor);
        }
        let page: Page<Items<RemoteReview>> = client.rpc("reviews.list", params).await?;
        for row in page.values.items {
            let id = row
                .id
                .parse()
                .ok()
                .filter(|&id| id > 0)
                .ok_or_else(|| upstream_error("AnkiConnect returned an invalid review ID"))?;
            if reviews.insert(id, row).is_some() {
                return Err(upstream_error("AnkiConnect returned duplicate review IDs"));
            }
        }
        if reviews.len() > MAX_REVIEWS {
            return Err(ApiError::invalid(
                "The selected deck has more than 100000 Anki review records",
            ));
        }
        if page.next_cursor.is_none() {
            return Ok(reviews);
        }
        if page.next_cursor == cursor || reviews.is_empty() {
            return Err(upstream_error(
                "AnkiConnect did not advance the review history",
            ));
        }
        cursor = page.next_cursor;
    }
}

/// [`reconcile`] on the store `state` opens.
async fn reconcile_in(
    state: &AppState,
    deck_id: Uuid,
    matched: &HashMap<Uuid, String>,
    remote: &HashMap<i64, RemoteReview>,
    auto_link: Option<Uuid>,
) -> ApiResult<(usize, Vec<OutgoingReview>)> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::reconcile(library, deck_id, matched.clone(), remote.clone(), auto_link).await
        }
    }
}


/// Where a sync's review ids may fall: from the first local review's time
/// to well past the last's.
fn export_range(local: &[LocalReview]) -> Option<(i64, i64)> {
    let (first, last) = (local.first()?, local.last()?);
    Some((
        first.reviewed_at.timestamp_millis(),
        last.reviewed_at
            .timestamp_millis()
            .saturating_add((MAX_REVIEWS * 3) as i64),
    ))
}

/// What a sync sends and receives.
struct Plan {
    outgoing: Vec<OutgoingReview>,
    /// The Anki ids given to local reviews exported for the first time.
    reserved: Vec<(Uuid, Uuid, i64)>,
    incoming: Vec<(Uuid, i64, Rating)>,
}

/// Give each `local` review an Anki id, a new one outside `occupied` if it
/// has none, and decide which reviews go to Anki and which `remote` ones
/// arrive.
fn plan(
    local: &[LocalReview],
    mut occupied: BTreeSet<i64>,
    matched: &HashMap<Uuid, String>,
    remote: &HashMap<i64, RemoteReview>,
) -> ApiResult<Plan> {
    let mut echoed = BTreeSet::new();
    let mut outgoing = Vec::new();
    let mut reserved = Vec::new();
    let mut last_candidate = 0;
    for row in local {
        let id = match row.export_id {
            Some(id) => id,
            None => {
                let mut id = row.reviewed_at.timestamp_millis().max(last_candidate + 1);
                while !occupied.insert(id) {
                    id += 1;
                }
                last_candidate = id;
                reserved.push((row.card_id, row.request_id, id));
                id
            }
        };
        let entry = outgoing_review(id, &matched[&row.card_id], row)?;
        match remote.get(&id) {
            Some(other) if entry.matches(other) => {
                echoed.insert(id);
            }
            Some(_) => {
                return Err(conflict(
                    "An Anki review ID is already used for a different review",
                ));
            }
            None => outgoing.push(entry),
        }
    }

    let by_remote = matched
        .iter()
        .map(|(id, anki)| (anki.as_str(), *id))
        .collect::<HashMap<_, _>>();
    let mut incoming = Vec::new();
    for (&id, row) in remote {
        let card = by_remote.get(row.card_id.as_str()).ok_or_else(|| {
            upstream_error("AnkiConnect returned a review for an unrequested card")
        })?;
        if let Some(rating) = incoming_rating(row).filter(|_| !echoed.contains(&id)) {
            incoming.push((*card, id, rating));
        }
    }
    Ok(Plan {
        outgoing,
        reserved,
        incoming,
    })
}

fn outgoing_review(id: i64, card: &str, row: &LocalReview) -> anyhow::Result<OutgoingReview> {
    let rating = Rating::parse(&row.rating)
        .ok_or_else(|| anyhow::anyhow!("Invalid NeonDojo review rating"))?;
    let kind = if row.previous_interval == 0 {
        Kind::Learning
    } else if row.interval >= 86400 {
        Kind::Review
    } else if row.previous_interval >= 86400 {
        Kind::Relearning
    } else {
        Kind::Learning
    };
    let difficulty = (((row.difficulty - 1.0) / 9.0 + 0.1) * 1000.0).round() as u32;
    Ok(OutgoingReview {
        id: id.to_string(),
        card_id: card.to_owned(),
        rating,
        interval: Interval::from_seconds(row.interval)?,
        previous_interval: Interval::from_seconds(row.previous_interval)?,
        factor: json!({"encoding":"fsrsNormalizedDifficulty","value":difficulty}),
        elapsed_ms: 0,
        kind,
    })
}

fn incoming_rating(review: &RemoteReview) -> Option<Rating> {
    match review.kind {
        Kind::Manual | Kind::Rescheduled => None,
        Kind::Filtered if review.factor.value == 0 => None,
        _ => review.rating,
    }
}


/// The FSRS memory replayed for a card NeonDojo has not rated yet.
struct Seed {
    card: Uuid,
    stability: f64,
    difficulty: f64,
    last_review: DateTime<Utc>,
}

/// The FSRS memory of each card in `reviews` (card, Anki review id, rating),
/// received from Anki and ordered by card and review id.
fn anki_seeds(reviews: Vec<(Uuid, i64, String)>) -> anyhow::Result<Vec<Seed>> {
    let mut seeds = Vec::new();
    let mut reviews = reviews.into_iter().peekable();
    while let Some((card, id, rating)) = reviews.next() {
        let mut history = vec![(id, parse_received(&rating)?)];
        while let Some((_, id, rating)) = reviews.next_if(|(next, _, _)| *next == card) {
            history.push((id, parse_received(&rating)?));
        }
        if let Some((memory, last_review)) = scheduler::replay_anki(&history)? {
            seeds.push(Seed {
                card,
                stability: f64::from(memory.stability),
                difficulty: f64::from(memory.difficulty),
                last_review,
            });
        }
    }
    Ok(seeds)
}

fn parse_received(rating: &str) -> anyhow::Result<Rating> {
    Rating::parse(rating).ok_or_else(|| anyhow::anyhow!("Invalid received Anki review rating"))
}


#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OperationHandle {
    operation_id: String,
}

#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum Operation {
    Queued,
    Running,
    WaitingForUser,
    Succeeded { result: Changed },
    Failed { error: OperationError },
    Cancelled { error: OperationError },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Changed {
    changed_count: usize,
}

#[derive(Deserialize)]
struct OperationError {
    message: String,
}

async fn write_reviews(client: &Client, session: &str, batch: &[OutgoingReview]) -> ApiResult<()> {
    let handle: OperationHandle = client
        .rpc(
            "advanced.reviews.import",
            json!({"session":session,"reviews":batch}),
        )
        .await?;
    for _ in 0..80 {
        let operation = client
            .rpc("operations.get", json!({"operationId":handle.operation_id}))
            .await?;
        match operation {
            Operation::Succeeded { result } if result.changed_count == batch.len() => return Ok(()),
            Operation::Succeeded { .. } => {
                return Err(upstream_error(
                    "AnkiConnect imported an unexpected number of reviews",
                ));
            }
            Operation::Failed { error } | Operation::Cancelled { error } => {
                return Err(client.error(&error.message));
            }
            Operation::WaitingForUser => {
                return Err(conflict(
                    "Complete the pending operation in Anki Desktop and synchronize again",
                ));
            }
            Operation::Queued | Operation::Running => {
                tokio::time::sleep(Duration::from_millis(250)).await
            }
        }
    }
    Err(ApiError(
        StatusCode::GATEWAY_TIMEOUT,
        "AnkiConnect did not confirm the review import in time".into(),
    ))
}

#[cfg(test)]
mod tests;
