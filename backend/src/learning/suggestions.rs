//! Reviewable flashcard selections from completed match analyses.
use super::*;
use crate::{
    game_plan::GamePlan,
    recurring_mistakes::{
        self, MistakeKind,
        source::{self, SourceDecision},
    },
};
use std::collections::{HashMap, HashSet};

mod sqlite;

const MAX_SUGGESTIONS: usize = 10;
const MAX_RECURRING_PICKS: usize = 3;

#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[serde(deny_unknown_fields)]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub struct SuggestionQuery {
    pub match_id: Uuid,
    pub player: Option<i32>,
    pub min_loss: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SuggestionReference {
    pub job_id: Uuid,
    pub game_no: i32,
    pub decision_no: i32,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct CardSuggestion {
    pub reference: SuggestionReference,
    pub position: Position,
    pub player_name: String,
    pub mistake_kind: MistakeKind,
    pub game_plan: GamePlan,
    pub equity_loss: f64,
    /// Includes the current match when the group occurs in multiple matches.
    pub recurring_matches: usize,
    #[cfg_attr(any(test, feature = "postgres-reference"), schema(required = true))]
    pub card_id: Option<Uuid>,
    pub in_deck: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct CardSuggestions {
    pub items: Vec<CardSuggestion>,
    /// False when no completed native analysis is available for any game.
    pub has_analysis: bool,
    /// False when the history exceeds the recurring-mistake query bounds.
    pub history_available: bool,
}

#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SaveSuggestions {
    pub match_id: Uuid,
    #[cfg_attr(
        any(test, feature = "postgres-reference"),
        schema(min_items = 1, max_items = 10)
    )]
    pub decisions: Vec<SuggestionReference>,
}

pub(crate) async fn preview_suggestions_service(
    state: &AppState,
    deck_id: Uuid,
    query: SuggestionQuery,
) -> Result<CardSuggestions, crate::domain_error::DomainError> {
    let Json(result) = preview(State(state.clone()), Path(deck_id), Query(query)).await?;
    Ok(result)
}

pub(crate) async fn save_suggestions_service(
    state: &AppState,
    deck_id: Uuid,
    body: SaveSuggestions,
) -> Result<AddCardsResult, crate::domain_error::DomainError> {
    let Json(result) = save(State(state.clone()), Path(deck_id), Json(body)).await?;
    Ok(result)
}

#[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
pub(super) struct MatchScope {
    database_id: Uuid,
    white: String,
    black: String,
}

async fn match_scope(state: &AppState, id: Uuid) -> ApiResult<MatchScope> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::match_scope(library, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => sqlx::query_as(
            "SELECT database_id,white,black FROM matches WHERE id=$1 AND NOT collection_only",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)?
        .ok_or_else(ApiError::missing),
    }
}

/// The completed native analysis of the match `id`: whether it has one,
/// and its decisions.
async fn native_match(state: &AppState, id: Uuid) -> ApiResult<(bool, Vec<SourceDecision>)> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            recurring_mistakes::sqlite::load_native_match(library, id).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => source::load_native_match(pool, id).await,
    }
}

/// The decisions of the player `name`'s matches in the database `database`.
async fn player_history(
    state: &AppState,
    database: Uuid,
    name: String,
) -> ApiResult<Vec<SourceDecision>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            recurring_mistakes::sqlite::load(library, Some(database), None, Some(vec![name])).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            source::load(
                pool,
                Some(database),
                None,
                Some(std::slice::from_ref(&name)),
            )
            .await
        }
    }
}

/// The card of each signature in `signatures`, and whether the deck
/// `deck_id` holds it.
async fn existing(
    state: &AppState,
    deck_id: Uuid,
    signatures: Vec<String>,
) -> ApiResult<HashMap<String, (Uuid, bool)>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::existing(library, deck_id, signatures).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => Ok(sqlx::query_as::<_, (String, Uuid, bool)>(
            "SELECT c.signature,c.id,dc.card_id IS NOT NULL FROM learning_cards c
         LEFT JOIN deck_cards dc ON dc.card_id=c.id AND dc.deck_id=$1
         WHERE c.signature=ANY($2)",
        )
        .bind(deck_id)
        .bind(&signatures)
        .fetch_all(pool)
        .await
        .map_err(anyhow::Error::from)?
        .into_iter()
        .map(|(signature, card, in_deck)| (signature, (card, in_deck)))
        .collect()),
    }
}

struct Eligible {
    reference: SuggestionReference,
    content: CardContent,
    preview: Position,
    plan: GamePlan,
    mistake_kind: MistakeKind,
    equity_loss: f64,
}

impl Eligible {
    fn from_decision(row: SourceDecision) -> Option<Self> {
        let question = row.question;
        let reference = SuggestionReference {
            job_id: question.reference.job_id?,
            game_no: question.reference.game_no,
            decision_no: question.reference.decision_no,
        };
        let mistake_kind = recurring_mistakes::kind(&row.decision);
        let equity_loss = row.decision.equity_loss;
        let mut position = question.position.clone();
        position.gnubg_match_id = row.original_match_state?;
        Some(Self {
            reference,
            content: content::match_card(
                &question.kind,
                position,
                question.players,
                reference.job_id,
                question.engine,
                question.plies?,
                row.decision,
            ),
            preview: question.position,
            plan: row.plan,
            mistake_kind,
            equity_loss,
        })
    }

    fn group(&self) -> (usize, Group) {
        (
            self.preview.player as usize,
            (
                crate::position_game_plans::label(self.plan),
                self.mistake_kind,
            ),
        )
    }
}

type Group = (&'static str, MistakeKind);

fn group(plan: GamePlan, decision: &Decision) -> Group {
    (
        crate::position_game_plans::label(plan),
        recurring_mistakes::kind(decision),
    )
}

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(get,path="/api/decks/{id}/card-suggestions",operation_id="preview_card_suggestions",params(("id"=Uuid,Path), SuggestionQuery),responses((status=200,body=CardSuggestions),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Learning"))]
pub(super) async fn preview(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<SuggestionQuery>,
) -> ApiResult<Json<CardSuggestions>> {
    if !query.min_loss.is_finite()
        || query.min_loss < 0.0
        || query.player.is_some_and(|p| !(0..=1).contains(&p))
    {
        return Err(ApiError::invalid(
            "min_loss must be finite and nonnegative; player must be 0 or 1",
        ));
    }

    require_deck_in(&state, id).await?;
    let scope = match_scope(&state, query.match_id).await?;
    let (has_analysis, rows) = native_match(&state, query.match_id).await?;
    let mut candidates: Vec<_> = rows
        .into_iter()
        .filter(|row| {
            query
                .player
                .is_none_or(|player| player == row.decision.player)
                && row.meets_loss_threshold(query.min_loss)
        })
        .filter_map(Eligible::from_decision)
        .collect();
    candidates.sort_by(|a, b| {
        b.equity_loss
            .total_cmp(&a.equity_loss)
            .then_with(|| a.reference.game_no.cmp(&b.reference.game_no))
            .then_with(|| a.reference.decision_no.cmp(&b.reference.decision_no))
    });
    let mut seen = HashSet::new();
    candidates.retain(|item| seen.insert(card_signature(&item.content)));

    let mut historical = BTreeMap::new();
    let mut history_available = true;
    for (side, name) in [scope.white, scope.black].iter().enumerate() {
        let name = name.trim().to_lowercase();
        if name.is_empty()
            || !candidates
                .iter()
                .any(|candidate| candidate.preview.player as usize == side)
        {
            continue;
        }
        let rows = match player_history(&state, scope.database_id, name.clone()).await {
            Ok(rows) => rows,
            Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, body))
                if body.error == source::TOO_BROAD =>
            {
                history_available = false;
                continue;
            }
            Err(error) => return Err(error),
        };
        let mut by_group: BTreeMap<Group, HashSet<Uuid>> = BTreeMap::new();
        for row in rows {
            if row.question.position.match_uuid != query.match_id
                && row.in_scope(std::slice::from_ref(&name), None)
                && row.meets_loss_threshold(query.min_loss)
            {
                by_group
                    .entry(group(row.plan, &row.decision))
                    .or_default()
                    .insert(row.question.position.match_uuid);
            }
        }
        historical.extend(
            by_group
                .into_iter()
                .map(|(group, matches)| ((side, group), matches.len() + 1)),
        );
    }

    // Reserve space for distinct recurring groups, then fill by largest loss.
    let mut groups = std::collections::BTreeSet::new();
    let mut recurring: Vec<_> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let key = candidate.group();
            let count = *historical.get(&key)?;
            if !groups.insert(key) {
                return None;
            }
            Some((index, count))
        })
        .collect();
    recurring.sort_by_key(|&(index, count)| (std::cmp::Reverse(count), index));
    let mut chosen: Vec<_> = recurring
        .into_iter()
        .take(MAX_RECURRING_PICKS)
        .map(|(index, _)| index)
        .collect();
    for index in 0..candidates.len() {
        if chosen.len() == MAX_SUGGESTIONS {
            break;
        }
        if !chosen.contains(&index) {
            chosen.push(index);
        }
    }
    let signatures: Vec<_> = chosen
        .iter()
        .map(|&index| card_signature(&candidates[index].content))
        .collect();
    let existing = existing(&state, id, signatures.clone()).await?;
    let items = chosen
        .into_iter()
        .zip(signatures)
        .map(|(index, signature)| {
            let item = &candidates[index];
            let existing = existing.get(&signature);
            CardSuggestion {
                reference: item.reference,
                position: item.preview.clone(),
                player_name: item.content.players[item.preview.player as usize].clone(),
                mistake_kind: item.mistake_kind,
                game_plan: item.plan,
                equity_loss: item.equity_loss,
                recurring_matches: historical.get(&item.group()).copied().unwrap_or(0),
                card_id: existing.map(|&(id, _)| id),
                in_deck: existing.is_some_and(|&(_, in_deck)| in_deck),
            }
        })
        .collect();
    Ok(Json(CardSuggestions {
        items,
        has_analysis,
        history_available,
    }))
}

#[cfg_attr(any(test, feature = "postgres-reference"), utoipa::path(post,path="/api/decks/{id}/card-suggestions",params(("id"=Uuid,Path)),request_body=SaveSuggestions,responses((status=200,body=AddCardsResult),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)),tag="Learning"))]
pub(super) async fn save(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(body): Json<SaveSuggestions>,
) -> ApiResult<Json<AddCardsResult>> {
    let mut requested: HashSet<_> = body.decisions.iter().copied().collect();
    if requested.is_empty()
        || requested.len() > MAX_SUGGESTIONS
        || requested.len() != body.decisions.len()
    {
        return Err(ApiError::invalid("Select one to ten distinct decisions"));
    }

    require_deck_in(&state, id).await?;
    match_scope(&state, body.match_id).await?;
    let (_, rows) = native_match(&state, body.match_id).await?;
    let mut unique = BTreeMap::new();
    for row in rows
        .into_iter()
        .filter(|row| row.meets_loss_threshold(0.0))
        .filter_map(Eligible::from_decision)
    {
        if requested.remove(&row.reference) {
            unique.insert(card_signature(&row.content), row.content);
        }
    }
    if !requested.is_empty() {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Match analysis has changed. Reload suggestions.".into(),
        ));
    }
    Ok(Json(
        write_match_cards(&state, id, unique, &BTreeSet::new()).await?,
    ))
}
