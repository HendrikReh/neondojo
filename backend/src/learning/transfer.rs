use super::*;
use crate::{game_plan::GamePlan, recurring_mistakes::source};
use std::collections::{HashMap, HashSet};

mod sqlite;

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct TransferRequest {
    pub player: String,
    pub database_id: Option<Uuid>,
    pub game_plan: GamePlan,
    pub kind: CardKind,
    #[serde(default)]
    pub follow_up: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct TransferSummary {
    pub id: Uuid,
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json))]
    pub scope: TransferRequest,
    pub completed_at: DateTime<Utc>,
    pub scored: i64,
    pub correct: i64,
    pub revealed: i64,
    pub mean_loss: Option<f64>,
    pub duration_seconds: i64,
    pub unsure: i64,
    pub lessons: Vec<String>,
}

pub(crate) async fn start_transfer_service(
    state: &AppState,
    body: TransferRequest,
) -> Result<rounds::PracticeRound, crate::domain_error::DomainError> {
    let (_, Json(round)) = start(State(state.clone()), Json(body)).await?;
    Ok(round)
}

pub(crate) async fn transfer_history_service(
    state: &AppState,
) -> Result<Vec<TransferSummary>, crate::domain_error::DomainError> {
    let Json(rows) = history(State(state.clone())).await?;
    Ok(rows)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/api/study/transfer-rounds", get(history).post(start))
}

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(post,path="/api/study/transfer-rounds",operation_id="start_transfer_round",request_body=TransferRequest,responses((status=201,body=rounds::PracticeRound),(status=422,body=ErrorBody)),tag="Learning"))]
pub(super) async fn start(
    State(state): State<AppState>,
    Json(mut body): Json<TransferRequest>,
) -> ApiResult<(StatusCode, Json<rounds::PracticeRound>)> {
    body.player = body.player.trim().to_owned();
    if body.player.is_empty()
        || body.player.chars().count() > 240
        || body.player.chars().any(char::is_control)
    {
        return Err(ApiError::invalid("Choose a valid exact player name"));
    }
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let (player, candidates, trained) =
                sqlite::candidates(library, body.player.clone(), body.database_id).await?;
            let questions = questions(candidates, &player, &body, &trained);
            let round = sqlite::start(library, body, questions).await?;
            Ok((StatusCode::CREATED, Json(round)))
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let player = crate::player_scope::names(pool, &body.player).await?;
            let candidates = source::load(pool, body.database_id, None, Some(&player)).await?;
            // Filtering and validating candidates reads no seen list, so it runs
            // outside the transaction that holds the selection lock.
            let candidate_matches: Vec<_> = candidates
                .iter()
                .map(|row| row.question.position.match_uuid)
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let trained_matches: HashSet<Uuid> = sqlx::query_scalar::<_, Uuid>(
                "SELECT DISTINCT (payload#>>'{source,match_id}')::uuid FROM learning_cards
         WHERE (payload#>>'{source,match_id}')::uuid=ANY($1)",
            )
            .bind(candidate_matches)
            .fetch_all(pool)
            .await
            .map_err(anyhow::Error::from)?
            .into_iter()
            .collect();
            let questions = questions(candidates, &player, &body, &trained_matches);
            let signatures: Vec<_> = questions.iter().map(card_signature).collect();
            let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
            // Concurrent starts must not pick the same unseen positions: hold the
            // lock from reading the seen list until this round's positions are
            // recorded. Only transfer starts write that list.
            crate::advisory_locks::xact_lock(
                &mut tx,
                crate::advisory_locks::TRANSFER_PRACTICE_SELECTION,
            )
            .await
            .map_err(anyhow::Error::from)?;
            let seen: HashSet<String> = sqlx::query_scalar(
                "SELECT signature FROM transfer_practice_seen WHERE signature=ANY($1)
         UNION SELECT signature FROM learning_cards WHERE signature=ANY($1)",
            )
            .bind(signatures)
            .fetch_all(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?
            .into_iter()
            .collect();
            let selected = choose(questions, seen, body.kind)?;
            let selected_signatures: Vec<_> = selected.iter().map(card_signature).collect();
            sqlx::query("INSERT INTO transfer_practice_seen(signature) SELECT unnest($1::text[])")
                .bind(selected_signatures)
                .execute(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
            let metadata = serde_json::to_value(body).map_err(anyhow::Error::from)?;
            Ok((
                StatusCode::CREATED,
                rounds::start_transfer(tx, metadata, selected).await?,
            ))
        }
    }
}

/// The questions of the candidates `candidates` in the request's scope,
/// leaving out matches with cards (`trained`), in random order.
fn questions(
    candidates: Vec<source::SourceDecision>,
    player: &[String],
    body: &TransferRequest,
    trained: &HashSet<Uuid>,
) -> Vec<CardContent> {
    let mut questions = Vec::new();
    for row in candidates
        .into_iter()
        .filter(|row| row.in_scope(player, Some(body.game_plan)))
    {
        let q = row.question;
        if q.kind != body.kind.as_str() || trained.contains(&q.position.match_uuid) {
            continue;
        }
        let (Some(job), Some(plies), Some(original)) =
            (q.reference.job_id, q.plies, row.original_match_state)
        else {
            continue;
        };
        let mut position = q.position;
        position.gnubg_match_id = original;
        let valid = if q.kind == "checker" {
            crate::practice::validate_checker_context(&position).is_ok()
        } else {
            crate::cube_context::is_cube_practice_eligible(&position, q.kind == "cube_response")
        };
        if valid {
            questions.push(content::match_card(
                &q.kind,
                position,
                q.players,
                job,
                q.engine,
                plies,
                row.decision,
            ));
        }
    }
    questions.sort_by_cached_key(|_| Uuid::new_v4());
    questions
}

/// The round's questions: up to ten unseen checker plays, or up to five of
/// each cube answer, in random order. `seen` holds the signatures already
/// practised or in a deck.
fn choose(
    questions: Vec<CardContent>,
    mut seen: HashSet<String>,
    kind: CardKind,
) -> ApiResult<Vec<CardContent>> {
    let mut groups: HashMap<String, Vec<CardContent>> = HashMap::new();
    for card in questions {
        let decision = card
            .solution
            .decision
            .as_ref()
            .ok_or_else(|| ApiError::invalid("Missing transfer analysis"))?;
        let key = if card.kind == "checker" {
            "checker"
        } else {
            &decision.best
        };
        if seen.insert(card_signature(&card)) {
            let group = groups.entry(key.to_owned()).or_default();
            if group.len() < 10 {
                group.push(card);
            }
        }
    }
    let mut selected = if matches!(kind, CardKind::Checker) {
        groups.remove("checker").unwrap_or_default()
    } else {
        let (left, right) = if matches!(kind, CardKind::CubeOffer) {
            ("double", "no double")
        } else {
            ("take", "drop")
        };
        let mut left = groups.remove(left).unwrap_or_default();
        let mut right = groups.remove(right).unwrap_or_default();
        let count = left.len().min(right.len()).min(5);
        left.truncate(count);
        right.truncate(count);
        left.extend(right);
        left
    };
    if selected.is_empty() {
        return Err(ApiError::invalid(
            "There are not enough unseen comparable positions with saved analysis",
        ));
    }
    selected.sort_by_cached_key(|_| Uuid::new_v4());
    Ok(selected)
}

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(get,path="/api/study/transfer-rounds",operation_id="list_transfer_rounds",responses((status=200,body=Vec<TransferSummary>)),tag="Learning"))]
pub(super) async fn history(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<TransferSummary>>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => Ok(Json(sqlite::history(library).await?)),
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let rows = sqlx::query_as("SELECT r.id,r.transfer AS scope,r.completed_at,
        greatest(0,extract(epoch FROM r.completed_at - r.started_at)::bigint) AS duration_seconds,
        count(*) FILTER (WHERE i.result#>>'{evaluation,verdict}' IN ('best','playable','error')) AS scored,
        count(*) FILTER (WHERE i.result#>>'{evaluation,verdict}' IN ('best','playable')) AS correct,
        count(*) FILTER (WHERE i.result->>'evaluation' IS NULL) AS revealed,
        count(*) FILTER (WHERE i.result->>'confidence'='false') AS unsure,
        coalesce(array_agg(i.lesson ORDER BY i.ordinal) FILTER (WHERE i.lesson IS NOT NULL), '{}') AS lessons,
        avg((i.result#>>'{evaluation,equity_loss}')::double precision)
            FILTER (WHERE i.result#>>'{evaluation,verdict}' IN ('best','playable','error')) AS mean_loss
        FROM card_practice_rounds r JOIN card_practice_items i ON i.round_id=r.id AND i.pass=1
        WHERE r.transfer IS NOT NULL AND r.completed_at IS NOT NULL
        GROUP BY r.id ORDER BY r.completed_at DESC LIMIT 100")
        .fetch_all(pool).await.map_err(anyhow::Error::from)?;
            Ok(Json(rows))
        }
    }
}
