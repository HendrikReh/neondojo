use super::*;

pub(super) mod sqlite;

#[derive(Debug, Serialize)]
pub struct PracticeRound {
    pub id: Uuid,
    pub version: i64,
    pub pass: i16,
    pub index: i64,
    pub total: i64,
    pub card: Option<CardQuestion>,
    pub missing: bool,
    pub marked: bool,
    pub result: Option<RoundResult>,
    pub summary: RoundSummary,
    pub transfer: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RoundResult {
    pub answer: CardAnswer,
    pub evaluation: Option<PracticeEvaluation>,
    pub submitted: Option<PracticeAnswer>,
    #[serde(default)]
    pub confidence: Option<bool>,
}

#[derive(Debug, Serialize)]
pub struct RoundSummary {
    pub errors: i64,
    pub correct: i64,
    pub revealed: i64,
    pub skipped: i64,
    pub retry_count: i64,
    /// Correct and total evaluated answers for each self-reported confidence.
    pub sure: [i64; 2],
    pub unsure: [i64; 2],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundVersion {
    pub version: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundAnswer {
    pub version: i64,
    pub card_version: i64,
    pub request_id: Uuid,
    pub answer: Option<PracticeAnswer>,
    pub confidence: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundAdvance {
    pub version: i64,
    pub marked: bool,
    pub diagnosis: Option<String>,
    pub lesson: Option<String>,
}

pub(crate) async fn start_round_service(
    state: &AppState,
    query: CardQuery,
) -> Result<PracticeRound, crate::domain_error::DomainError> {
    let (_, Json(round)) = start(State(state.clone()), Query(query)).await?;
    Ok(round)
}

pub(crate) async fn read_round_service(
    state: &AppState,
    id: Uuid,
) -> Result<PracticeRound, crate::domain_error::DomainError> {
    let Json(round) = read(State(state.clone()), Path(id)).await?;
    Ok(round)
}

pub(crate) async fn answer_round_service(
    state: &AppState,
    id: Uuid,
    body: RoundAnswer,
) -> Result<PracticeRound, crate::domain_error::DomainError> {
    let Json(round) = answer(State(state.clone()), Path(id), Json(body)).await?;
    Ok(round)
}

pub(crate) async fn advance_round_service(
    state: &AppState,
    id: Uuid,
    body: RoundAdvance,
) -> Result<PracticeRound, crate::domain_error::DomainError> {
    let Json(round) = advance(State(state.clone()), Path(id), Json(body)).await?;
    Ok(round)
}

pub(crate) async fn mark_round_service(
    state: &AppState,
    id: Uuid,
    body: RoundAdvance,
) -> Result<PracticeRound, crate::domain_error::DomainError> {
    let Json(round) = mark(State(state.clone()), Path(id), Json(body)).await?;
    Ok(round)
}

pub(crate) async fn retry_round_service(
    state: &AppState,
    id: Uuid,
    version: i64,
) -> Result<PracticeRound, crate::domain_error::DomainError> {
    let Json(round) = retry(
        State(state.clone()),
        Path(id),
        Json(RoundVersion { version }),
    )
    .await?;
    Ok(round)
}

struct Round {
    id: Uuid,
    version: i64,
    pass: i16,
    transfer: Option<serde_json::Value>,
    completed_at: Option<DateTime<Utc>>,
}

struct Item {
    ordinal: i32,
    card_id: Uuid,
    answered_by: Option<Uuid>,
    submitted: Option<serde_json::Value>,
    result: Option<RoundResult>,
    question: Option<CardContent>,
    marked: bool,
}

pub(super) async fn start(
    State(state): State<AppState>,
    Query(query): Query<CardQuery>,
) -> ApiResult<(StatusCode, Json<PracticeRound>)> {
    let filters = query.validate()?;
    let limit = filters.limit.unwrap_or(10);
    if filters.after.is_some() || !matches!(limit, 10 | 20) {
        return Err(ApiError::invalid(
            "Practice rounds use a limit of 10 or 20 and no cursor",
        ));
    }
    {
        let round = sqlite::start(state.library(), filters, limit).await?;
        Ok((StatusCode::CREATED, Json(round)))
    }
}

/// The card of a transfer item, which keeps its question instead of a card.
fn question_card(id: Uuid, question: &CardContent) -> CardRow {
    CardRow {
        id,
        version: 0,
        payload: CardPayload::Decision(Box::new(question.clone())),
        due_at: DateTime::UNIX_EPOCH,
        review_count: 0,
        anki_review_count: 0,
        stability: None,
        difficulty: None,
        last_review: None,
        tags: Vec::new(),
        tags_version: 0,
    }
}

/// The round `round` at its current item `item`, whose card is `card`, with
/// `total` items in its pass and `index` of them advanced.
fn practice_round(
    round: &Round,
    item: Option<Item>,
    card: Option<CardRow>,
    (total, index): (i64, i64),
    summary: RoundSummary,
) -> PracticeRound {
    PracticeRound {
        id: round.id,
        version: round.version,
        pass: round.pass,
        index,
        total,
        missing: item.is_some() && card.is_none(),
        marked: item.as_ref().is_some_and(|item| item.marked),
        card: card.as_ref().map(CardRow::question),
        result: item.and_then(|item| item.result),
        summary,
        transfer: round.transfer.is_some(),
    }
}

/// The answer to a transfer item: its saved solution.
fn question_answer(content: CardContent) -> CardAnswer {
    CardAnswer {
        solution: Some(content.solution),
        notes: String::new(),
        tags: Vec::new(),
        played: content.played,
    }
}

/// An advance's diagnosis and lesson, as they are saved.
fn advance_notes(
    diagnosis: Option<String>,
    lesson: Option<String>,
) -> ApiResult<(Option<String>, Option<String>)> {
    let diagnosis = diagnosis.filter(|value| !value.is_empty());
    if diagnosis
        .as_deref()
        .is_some_and(|value| !matches!(value, "pattern" | "principle" | "calculation"))
        || lesson
            .as_ref()
            .is_some_and(|value| value.chars().count() > 500)
    {
        return Err(ApiError::invalid("Invalid practice diagnosis or lesson"));
    }
    Ok((diagnosis, lesson.filter(|value| !value.trim().is_empty())))
}

fn check_version(round: &Round, version: i64) -> ApiResult<()> {
    if round.version != version {
        return Err(conflict("Practice round changed; reload it"));
    }
    Ok(())
}

pub(super) async fn read(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<PracticeRound>> {
    Ok(Json(sqlite::read(state.library(), id).await?))
}

pub(super) async fn answer(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<RoundAnswer>,
) -> ApiResult<Json<PracticeRound>> {
    let submitted = body
        .answer
        .as_ref()
        .map(serde_json::to_value)
        .transpose()
        .map_err(anyhow::Error::from)?;
    Ok(Json(
        sqlite::answer(&state, state.library(), id, body, submitted).await?,
    ))
}

pub(super) async fn advance(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<RoundAdvance>,
) -> ApiResult<Json<PracticeRound>> {
    Ok(Json(sqlite::advance(state.library(), id, body).await?))
}

pub(super) async fn mark(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<RoundAdvance>,
) -> ApiResult<Json<PracticeRound>> {
    Ok(Json(sqlite::mark(state.library(), id, body).await?))
}

pub(super) async fn retry(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<RoundVersion>,
) -> ApiResult<Json<PracticeRound>> {
    Ok(Json(
        sqlite::retry(state.library(), id, body.version).await?,
    ))
}
