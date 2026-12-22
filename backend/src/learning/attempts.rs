use super::*;

pub(super) async fn evaluate_card(
    state: &AppState,
    card: &CardContent,
    answer: &PracticeAnswer,
) -> DomainResult<PracticeEvaluation> {
    if let Some(context) = &card.source.xg2anki {
        let best = card
            .solution
            .decision
            .as_ref()
            .map(|d| d.best.as_str())
            .unwrap_or_default();
        return evaluation::evaluate_xg2anki(
            state,
            &card.kind,
            &card.position,
            context,
            best,
            answer,
        )
        .await;
    }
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
) -> DomainResult<AttemptedCard> {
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
