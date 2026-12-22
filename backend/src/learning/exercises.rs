use super::*;
use crate::{backgammon::ids, play::require_review_available_in, practice};

mod sqlite;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipAnswer {
    pub card_id: Uuid,
    pub counts: [i32; 2],
}

#[derive(Debug, Serialize)]
pub struct PipResult {
    pub counts: [i32; 2],
    pub bar_pips: [i32; 2],
    pub correct: [bool; 2],
}

#[derive(Debug, Serialize)]
pub struct ScoreQuestion {
    pub index: usize,
    pub card: CardQuestion,
}

#[derive(Debug, Serialize)]
pub struct ScorePractice {
    pub id: Uuid,
    pub questions: Vec<ScoreQuestion>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreAnswer {
    pub index: usize,
    pub practice_id: Uuid,
    pub answer: PracticeAnswer,
}

pub(crate) async fn check_pips_service(
    state: &AppState,
    body: PipAnswer,
) -> DomainResult<PipResult> {
    if body.counts.iter().any(|count| !(0..=375).contains(count)) {
        return Err(DomainError::invalid("Pip counts must be between 0 and 375"));
    }
    let row = card(state, body.card_id).await?;
    let Some(content) = row.decision() else {
        return Err(DomainError::invalid("This Anki card has no practice board"));
    };
    require_review_available_in(state, content.source.match_id).await?;
    let board: [i32; 26] = content
        .position
        .board
        .as_slice()
        .try_into()
        .map_err(|_| DomainError::invalid("Invalid board"))?;
    let (counts, bar_pips) = crate::game_plan::absolute_pip_counts(&board);
    Ok(PipResult {
        counts,
        bar_pips,
        correct: std::array::from_fn(|i| counts[i] == body.counts[i]),
    })
}

pub(crate) async fn score_questions_service(
    state: &AppState,
    id: Uuid,
) -> DomainResult<ScorePractice> {
    let row = card(state, id).await?;
    let content = cube_content(&row)?;
    evaluation::require_cube_game(state, &content.position).await?;
    require_review_available_in(state, content.source.match_id).await?;
    let question = row.question();
    let questions = score_positions(content)?
        .into_iter()
        .enumerate()
        .map(|(index, mut position)| {
            position.id = row.id;
            ScoreQuestion {
                index,
                card: CardQuestion {
                    position: Some(position),
                    ..question.clone()
                },
            }
        })
        .collect();
    let (plies, engine) = crate::settings::snapshot_for_practice(state).await?;
    let practice_id = Uuid::new_v4();
    let library = state.library();
    sqlite::save_profile(library, practice_id, id, row.version, plies, engine).await?;
    Ok(ScorePractice {
        id: practice_id,
        questions,
    })
}

pub(crate) async fn score_answer_service(
    state: &AppState,
    id: Uuid,
    body: ScoreAnswer,
) -> DomainResult<PracticeEvaluation> {
    let row = card(state, id).await?;
    let (version, plies, engine) = sqlite::profile(state.library(), body.practice_id, id).await?;
    if row.version != version {
        return Err(conflict("Card changed; reload its score variants"));
    }
    let content = cube_content(&row)?;
    evaluation::require_cube_game(state, &content.position).await?;
    require_review_available_in(state, content.source.match_id).await?;
    let position = score_positions(content)?
        .into_iter()
        .nth(body.index)
        .ok_or_else(|| DomainError::invalid("Invalid score variant"))?;
    let result = evaluation::evaluate_with_snapshot(
        state,
        &content.kind,
        &position,
        &body.answer,
        (plies, engine),
    )
    .await?;
    require_review_available_in(state, content.source.match_id).await?;
    Ok(result)
}

pub(crate) async fn preview_card_service(state: &AppState, id: Uuid) -> DomainResult<CardAnswer> {
    super::reviews::sqlite::preview(state.library(), id).await
}

async fn card(state: &AppState, id: Uuid) -> DomainResult<CardRow> {
    state
        .library()
        .read(move |db| search::sqlite::read_card(db, id))
        .await?
        .ok_or_else(DomainError::missing)
}

fn cube_content(row: &CardRow) -> DomainResult<&CardContent> {
    row.decision()
        .ok_or_else(|| DomainError::invalid("This Anki card has no cube practice board"))
}

fn score_positions(content: &CardContent) -> DomainResult<Vec<Position>> {
    let response = content.kind == "cube_response";
    if !response && content.kind != "cube_offer" {
        return Err(DomainError::invalid(
            "Select a cube card to practice score variants",
        ));
    }
    let base = &content.position;
    let context = practice::cube_context(base, response)
        .map_err(|_| DomainError::invalid("This card has no valid cube context"))?;
    let match_id = ids::MatchId::decode(&context.match_id)
        .ok_or_else(|| DomainError::invalid("Invalid cube context"))?;
    let cube = 1 << match_id.get(ids::Field::CUBE_LOG2);
    let owner = match_id.get(ids::Field::CUBE_OWNER);
    let away = (cube + 1).max(3);
    let length = away + 3;
    let mut positions = Vec::new();
    for (length, scores) in [(0, [0, 0]), (length, [3, 1]), (length, [1, 3])] {
        let mut position = base.clone();
        // The responder-oriented representation keeps the pre-offer cube and
        // the original decision-maker's checker orientation.
        position.gnubg_match_id = ids::match_id(
            length,
            scores,
            cube,
            owner,
            false,
            match_id.get(ids::Field::NO_JACOBY) == 0,
            base.player,
            [0, 0],
        );
        position.dice = vec![0, 0];
        position.notation.clear();
        if crate::cube_context::is_cube_practice_eligible(&position, response) {
            positions.push(position);
        }
    }
    if positions.is_empty() {
        return Err(DomainError::invalid(
            "No legal score variants are available",
        ));
    }
    Ok(positions)
}
