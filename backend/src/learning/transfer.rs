use super::*;
use crate::{game_plan::GamePlan, recurring_mistakes::source};
use std::collections::{HashMap, HashSet};

mod sqlite;

#[derive(Debug, Serialize, Deserialize)]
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
pub struct TransferSummary {
    pub id: Uuid,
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
    {
            let (player, candidates, trained) =
                sqlite::candidates(state.library(), body.player.clone(), body.database_id).await?;
            let questions = questions(candidates, &player, &body, &trained);
            let round = sqlite::start(state.library(), body, questions).await?;
            Ok((StatusCode::CREATED, Json(round)))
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

pub(super) async fn history(
    State(state): State<AppState>,
) -> ApiResult<Json<Vec<TransferSummary>>> {
    Ok(Json(sqlite::history(state.library()).await?))
}
