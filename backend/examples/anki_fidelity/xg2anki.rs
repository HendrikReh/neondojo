//! Exercise the generated imported positions through the same review facade as GPUI.
use anyhow::{Context, Result, ensure};
use neondojo::{
    facade::BackendFacade,
    learning::{CardAttemptRequest, CardQuery, CardQuestion, Rating, ReviewCard},
    play::PlayStep,
    practice::evaluation::{
        CubeOfferAction, CubeResponseAction, PracticeAnswer, PracticeProvenanceKind,
    },
    runtime::CoreRuntime,
};
use uuid::Uuid;

async fn find_card(facade: &BackendFacade, id: Uuid) -> Result<CardQuestion> {
    let query = CardQuery {
        limit: Some(100),
        ..Default::default()
    };
    let page = facade.card_window(query, None).await?;
    page.items
        .into_iter()
        .map(|item| item.card)
        .find(|card| card.id == id)
        .context("card is not in the library")
}

pub(super) async fn play(runtime: &CoreRuntime) -> Result<()> {
    let facade = runtime.facade();
    let decks = facade.list_decks().await?;
    let directory = tempfile::tempdir()?;
    let restored = CoreRuntime::start(neondojo::runtime::CoreConfig::on_library(
        directory.path().join("restored.sqlite"),
    ))
    .await?;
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
        let (result, _) = facade
            .grade_with_undo(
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
        let package = directory.path().join("transfer.ndeck");
        let copy = directory.path().join("copy.apkg");
        ensure!(
            facade
                .export_deck_ndeck_to_path(home.id, true, &copy)
                .await
                .is_err(),
            "native package accepted an Anki filename"
        );
        facade
            .export_anki_compatible_copy_to_path(home.id, None, &copy)
            .await?;
        neondojo::learning::visit_package_notes(&copy, |_| Ok(()))?;
        facade
            .export_deck_ndeck_to_path(home.id, true, &package)
            .await?;
        let target = restored.facade();
        target.import_ndeck_from_path(&package, true).await?;
        target.import_ndeck_from_path(&package, true).await?;
        let actual = find_card(&target, card.id).await?;
        let expected = find_card(&facade, card.id).await?;
        ensure!(
            serde_json::to_value(actual)? == serde_json::to_value(expected)?,
            "portable decision, schedule or provenance differs for {name}"
        );
        ensure!(
            serde_json::to_value(target.preview_card(card.id).await?)?
                == serde_json::to_value(facade.preview_card(card.id).await?)?,
            "portable answer differs for {name}"
        );
        for side in [
            neondojo::learning::Side::Front,
            neondojo::learning::Side::Back,
        ] {
            let from = facade.get_anki_card_face_parts(card.id, side).await?;
            let to = target.get_anki_card_face_parts(card.id, side).await?;
            ensure!(
                from.reviewer_body() == to.reviewer_body()
                    && from.css == to.css
                    && from.template_number == to.template_number,
                "original face differs after .ndeck transfer for {name} ({side:?})"
            );
            ensure!(
                neondojo::learning::anki_flashcards::is_valid_media_namespace(&to.package)
                    && to.package.starts_with("ndeck-")
                    && to
                        .package
                        .rsplit_once('-')
                        .is_some_and(|(_, source)| source == from.package),
                "portable media namespace lost its original package reference for {name}"
            );
        }
    }
    restored.shutdown().await?;
    Ok(())
}

/// Export ephemeral reviewer input for the two-browser corpus comparison.
pub(super) async fn display_faces(
    package: &std::path::Path,
    output: &std::path::Path,
) -> Result<()> {
    use neondojo::{learning::Side, runtime::CoreConfig};
    let temp = tempfile::tempdir()?;
    let library = temp.path().join("library.sqlite");
    let runtime = CoreRuntime::start(CoreConfig::on_library(library.clone())).await?;
    let facade = runtime.facade();
    facade.import_anki_package_from_path(package).await?;
    let db = rusqlite::Connection::open(library)?;
    let mut statement = db.prepare(
        "SELECT c.id,n.guid FROM learning_cards c JOIN anki_card_notes n ON c.id=n.card_id",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut faces = std::collections::BTreeMap::new();
    for (bytes, guid) in rows {
        let card = Uuid::from_slice(&bytes)?;
        let front = facade.get_anki_card_face_parts(card, Side::Front).await?;
        let back = facade.get_anki_card_face_parts(card, Side::Back).await?;
        ensure!(front.xg2anki && back.xg2anki);
        faces.insert(guid, serde_json::json!({"front":front.reviewer_body(), "back":back.reviewer_body(), "css":front.style_text()}));
    }
    serde_json::to_writer(std::fs::File::create(output)?, &faces)?;
    runtime.shutdown().await?;
    Ok(())
}
