use super::*;



/// The card `card` revealed with its `answer` in the session `session_id`,
/// with its rating intervals at `now`.
pub(super) fn revealed(
    card: &CardRow,
    answer: CardAnswer,
    session_id: Uuid,
    now: DateTime<Utc>,
) -> ApiResult<RevealedCard> {
    Ok(RevealedCard {
        card_id: card.id,
        version: card.version,
        answer,
        intervals: scheduler::previews(card, now)?,
        session_id,
    })
}


/// The card `card` with its `answer` after the first attempt `attempt`.
pub(super) fn attempted(
    card: &CardRow,
    answer: CardAnswer,
    attempt: AttemptData,
) -> ApiResult<AttemptedCard> {
    Ok(AttemptedCard {
        revealed: revealed(card, answer, attempt.session_id, Utc::now())?,
        submitted: attempt.submitted,
        evaluation: attempt.evaluation,
    })
}

pub(super) async fn evaluate_card(
    state: &AppState,
    card: &CardContent,
    answer: &PracticeAnswer,
) -> ApiResult<PracticeEvaluation> {
    evaluation::evaluate(
        state,
        &card.kind,
        &card.position,
        SavedEvaluation {
            engine: &card.solution.engine,
            plies: card.solution.plies,
            decision: card.solution.decision.as_ref(),
            candidates: &card.solution.candidates,
            native: card.solution.imported.is_none(),
        },
        answer,
    )
    .await
}


pub(super) async fn submit_card_attempt(
    state: &AppState,
    id: Uuid,
    body: CardAttemptRequest,
) -> ApiResult<AttemptedCard> {
    {
            use super::reviews::sqlite::{AttemptStart, finish_attempt, start_attempt};
            let row = match start_attempt(state.library(), id, body.clone()).await? {
                AttemptStart::Done(attempted) => return Ok(*attempted),
                AttemptStart::Evaluate(row) => row,
            };
            let card = row
                .decision()
                .expect("an attempt is evaluated for a decision");
            let evaluation = evaluate_card(state, card, &body.answer).await?;
            finish_attempt(state.library(), id, body, evaluation).await
        }
}
