//! Exercise the generated imported positions through the same review facade as GPUI.
use anyhow::{Context, Result, ensure};
use neondojo::{
    learning::{CardAttemptRequest, Rating, ReviewCard},
    play::PlayStep,
    practice::evaluation::{
        CubeOfferAction, CubeResponseAction, PracticeAnswer, PracticeProvenanceKind,
    },
    runtime::CoreRuntime,
};
use uuid::Uuid;

pub(super) async fn play(runtime: &CoreRuntime) -> Result<()> {
    let facade = runtime.facade();
    let decks = facade.list_decks().await?;
    let checker = |steps: &[(i32, i32)]| PracticeAnswer::Checker {
        steps: steps
            .iter()
            .map(|&(from, to)| PlayStep { from, to })
            .collect(),
    };
    for (name, answer, expected_stored) in [
        ("Checker best", checker(&[(6, 5), (8, 5)]), true),
        ("Checker alternative", checker(&[(13, 10), (24, 23)]), false),
        (
            "Cube response",
            PracticeAnswer::CubeResponse {
                action: CubeResponseAction::Drop,
            },
            true,
        ),
        (
            "Cube alternative",
            PracticeAnswer::CubeOffer {
                action: CubeOfferAction::Double,
            },
            false,
        ),
    ] {
        let home = decks
            .iter()
            .find(|deck| deck.name == name)
            .context("missing generated deck")?;
        let card = facade
            .next_fsrs_card(home.id)
            .await?
            .card
            .context("no imported card to answer")?;
        ensure!(
            card.position.is_some()
                && card
                    .source
                    .as_ref()
                    .and_then(|s| s.xg2anki.as_ref())
                    .is_some(),
            "{name}: missing native decision context"
        );
        let attempt = facade
            .submit_fsrs_attempt(
                card.id,
                CardAttemptRequest {
                    expected_version: card.version,
                    request_id: Uuid::new_v4(),
                    answer,
                },
            )
            .await
            .with_context(|| format!("{name}: playing the decision"))?;
        let graded = attempt.evaluation;
        if expected_stored {
            ensure!(
                matches!(graded.provenance.kind, PracticeProvenanceKind::Stored)
                    && graded.provenance.engine.as_deref() == Some("XG2Anki")
                    && graded.provenance.plies.is_none()
                    && graded.best_equity.is_none()
                    && graded.chosen_equity.is_none()
                    && graded.equity_loss == 0.0,
                "{name}: imported answer misattributed"
            );
        } else {
            ensure!(
                matches!(graded.provenance.kind, PracticeProvenanceKind::Recomputed)
                    && graded
                        .provenance
                        .engine
                        .as_deref()
                        .is_some_and(|s| s.starts_with("NeonGammon "))
                    && graded.provenance.plies.is_some_and(|p| p > 0)
                    && graded.best_equity.is_some()
                    && graded.chosen_equity.is_some(),
                "{name}: missing local evaluation"
            );
        }
        let result = facade
            .submit_fsrs_grade(
                card.id,
                ReviewCard {
                    session_id: attempt.revealed.session_id,
                    request_id: Uuid::new_v4(),
                    rating: Rating::Good,
                },
            )
            .await?;
        ensure!(
            result.review_count == 1,
            "{name}: first review count differs"
        );
    }
    Ok(())
}
