//! Parity of practice rounds, transfer practice and the pip and score
//! exercises, on PostgreSQL and on a library transferred from it. The
//! answers of every call and the rows they leave behind are compared.
//!
//! Rounds shuffle their cards, so a round of several cards is compared by
//! the parts its order leaves the same, and its items by round, pass and
//! card. Card rounds run on the card search seed; transfer rounds on the
//! recurring mistakes seed, whose analysed matches have no cards yet.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::seed,
    catalog_tests::seed_catalog,
    mistakes_tests::{index, seed_mistakes, steps_to},
    parity::{self, MISSING_GNUBG, Transcript},
    positions_tests::seed_positions,
    statistics_tests::seed_statistics,
    study_tests::{ANKI, BLOCKED, MISSING, blank_times, graded, record, request, seed_study},
};
use crate::{
    domain_error::DomainError,
    facade::BackendFacade,
    game_plan::GamePlan,
    learning::{
        CardKind, CardQuery, DeleteCard, DeleteCards, PipAnswer, PracticeRound, Rating, ReviewCard,
        RoundAdvance, RoundAnswer, ScoreAnswer, TransferRequest,
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// The expired score profile of the cube card.
const EXPIRED_PROFILE: Uuid = Uuid::from_u128(0xe1);

/// The parts of a round its random order leaves the same on both stores.
fn shape(round: &PracticeRound) -> Value {
    json!({
        "version": round.version,
        "pass": round.pass,
        "index": round.index,
        "total": round.total,
        "missing": round.missing,
        "marked": round.marked,
        "transfer": round.transfer,
        "answered": round.result.is_some(),
        "summary": round.summary,
    })
}

/// [`Transcript::step`] with a round's [`shape`].
fn shaped(
    t: &mut Transcript,
    name: &str,
    outcome: Result<PracticeRound, DomainError>,
) -> Result<PracticeRound, DomainError> {
    match outcome {
        Ok(round) => {
            t.step::<Value>(name, Ok(shape(&round))).unwrap();
            Ok(round)
        }
        Err(error) => t.step::<PracticeRound>(name, Err(error)),
    }
}

fn advance(round: &PracticeRound, marked: bool, diagnosis: &str, lesson: &str) -> RoundAdvance {
    RoundAdvance {
        version: round.version,
        marked,
        diagnosis: Some(diagnosis.into()),
        lesson: Some(lesson.into()),
    }
}

fn reveal(round: &PracticeRound) -> RoundAnswer {
    RoundAnswer {
        version: round.version,
        card_version: round.card.as_ref().unwrap().version,
        request_id: Uuid::new_v4(),
        answer: None,
        confidence: None,
    }
}

/// Reveal, optionally mark, and advance every card of the round's pass, in
/// whatever order the store chose. Each card's lesson follows from its
/// position, and some cards have none; the round's lessons are returned in
/// the order they were given.
async fn walk(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    mut round: PracticeRound,
    mark: bool,
) -> (PracticeRound, Vec<String>) {
    let mut step = 0;
    let mut lessons = Vec::new();
    while round.card.is_some() {
        if round.result.is_none() {
            round = shaped(
                t,
                &format!("{name}: reveal {step}"),
                facade
                    .submit_practice_round_item(round.id, reveal(&round))
                    .await,
            )
            .unwrap();
        }
        if mark && round.pass == 1 {
            let body = advance(&round, true, "", "");
            round = shaped(
                t,
                &format!("{name}: mark {step}"),
                facade.mark_practice_round(round.id, body).await,
            )
            .unwrap();
        }
        let card = round.card.as_ref().unwrap();
        let key = match &card.position {
            Some(position) => format!("{}:{}", position.position_id, position.gnubg_match_id),
            None => card.id.to_string(),
        };
        let lesson = if key.bytes().map(u32::from).sum::<u32>() % 3 == 0 {
            String::new()
        } else {
            lessons.push(format!("Lesson {key}"));
            format!("Lesson {key}")
        };
        let body = advance(&round, false, "calculation", &lesson);
        round = shaped(
            t,
            &format!("{name}: advance {step}"),
            facade.advance_practice_round(round.id, body).await,
        )
        .unwrap();
        step += 1;
        assert!(step <= 40, "{name}: the round does not end");
    }
    (round, lessons)
}

/// The played action of the cube card `id`, in the shape of `answer`.
async fn played_cube_action(facade: &BackendFacade, id: Uuid, answer: &Value) -> Value {
    let solution = serde_json::to_value(facade.preview_card(id).await.unwrap().solution).unwrap();
    let action = match solution["decision"]["played"].as_str().unwrap() {
        "no double" => "no_double",
        action => action,
    };
    json!({"kind": answer["kind"], "action": action})
}

/// Start a round of the cards `q` finds, which must be one card.
async fn one(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    q: CardQuery,
) -> PracticeRound {
    let round = record(t, name, facade.start_practice_round(q).await).unwrap();
    assert_eq!(round.total, 1, "{name}");
    round
}

/// Practice rounds and exercises on the card search seed.
async fn practice(
    facade: &BackendFacade,
    t: &mut Transcript,
    (cube, cube_answer): (Uuid, Value),
    graded_card: Uuid,
    playable: Uuid,
) {
    let decks = facade.list_decks().await.unwrap();
    let deck = |name: &str| decks.iter().find(|deck| deck.name == name).unwrap().id;
    let rounds_of = |q: CardQuery| CardQuery {
        limit: Some(10),
        ..q
    };

    // Refusals.
    for (name, q) in [
        (
            "start: a limit of 15",
            CardQuery {
                limit: Some(15),
                ..CardQuery::default()
            },
        ),
        (
            "start: a cursor",
            rounds_of(CardQuery {
                after: Some(MISSING),
                ..CardQuery::default()
            }),
        ),
        (
            "start: a missing deck",
            rounds_of(CardQuery {
                deck_id: Some(MISSING),
                ..CardQuery::default()
            }),
        ),
        (
            "start: no cards",
            rounds_of(CardQuery {
                q: Some("nothing matches this".into()),
                ..CardQuery::default()
            }),
        ),
    ] {
        record(t, name, facade.start_practice_round(q).await).unwrap_err();
    }
    record(t, "read: missing", facade.get_practice_round(MISSING).await).unwrap_err();
    let body = RoundAdvance {
        version: 0,
        marked: false,
        diagnosis: None,
        lesson: None,
    };
    record(
        t,
        "advance: missing",
        facade.advance_practice_round(MISSING, body).await,
    )
    .unwrap_err();
    record(
        t,
        "retry: missing",
        facade.retry_practice_round(MISSING, 0).await,
    )
    .unwrap_err();

    // A card the saved analysis grades: answered, marked, advanced and
    // retried.
    let graded = graded(facade, graded_card).await;
    let card = facade.get_card(graded.id).await.unwrap();
    let position_id = card.card.position.as_ref().unwrap().position_id.clone();
    let deck_id = card.browse.decks.first().unwrap().id;
    let round = one(
        facade,
        t,
        "graded round",
        rounds_of(CardQuery {
            deck_id: Some(deck_id),
            position_id: Some(position_id),
            ..CardQuery::default()
        }),
    )
    .await;
    let id = round.id;
    let card_version = round.card.as_ref().unwrap().version;
    record(t, "graded: read", facade.get_practice_round(id).await).unwrap();
    let answer = |version, card_version, n: u128, answer: &Value, confidence| RoundAnswer {
        version,
        card_version,
        request_id: request(0x100 + n),
        answer: Some(serde_json::from_value(answer.clone()).unwrap()),
        confidence,
    };
    for (name, round_id, body) in [
        (
            "graded: a stale round",
            id,
            answer(round.version + 1, card_version, 1, &graded.best, None),
        ),
        (
            "graded: a stale card",
            id,
            answer(round.version, card_version + 1, 1, &graded.best, None),
        ),
        (
            "graded: a missing round",
            MISSING,
            answer(round.version, card_version, 1, &graded.best, None),
        ),
    ] {
        record(
            t,
            name,
            facade.submit_practice_round_item(round_id, body).await,
        )
        .unwrap_err();
    }
    let round = record(
        t,
        "graded: answer",
        facade
            .submit_practice_round_item(
                id,
                answer(round.version, card_version, 1, &graded.best, Some(true)),
            )
            .await,
    )
    .unwrap();
    record(
        t,
        "graded: answer repeated",
        facade
            .submit_practice_round_item(
                id,
                answer(round.version - 1, card_version, 1, &graded.best, Some(true)),
            )
            .await,
    )
    .unwrap();
    record(
        t,
        "graded: the same request with another answer",
        facade
            .submit_practice_round_item(
                id,
                answer(round.version, card_version, 1, &graded.other, Some(true)),
            )
            .await,
    )
    .unwrap_err();
    record(
        t,
        "graded: another answer",
        facade
            .submit_practice_round_item(
                id,
                answer(round.version, card_version, 2, &graded.best, None),
            )
            .await,
    )
    .unwrap_err();
    for (name, body) in [
        (
            "graded: advance with an unknown diagnosis",
            advance(&round, false, "guess", ""),
        ),
        (
            "graded: advance with a long lesson",
            advance(&round, false, "pattern", &"x".repeat(501)),
        ),
        (
            "graded: advance a stale round",
            RoundAdvance {
                version: round.version + 1,
                ..advance(&round, false, "", "")
            },
        ),
    ] {
        record(t, name, facade.advance_practice_round(id, body).await).unwrap_err();
    }
    record(
        t,
        "graded: mark a stale round",
        facade
            .mark_practice_round(
                id,
                RoundAdvance {
                    version: round.version + 1,
                    ..advance(&round, true, "", "")
                },
            )
            .await,
    )
    .unwrap_err();
    let round = record(
        t,
        "graded: mark",
        facade
            .mark_practice_round(id, advance(&round, true, "", ""))
            .await,
    )
    .unwrap();
    let round = record(
        t,
        "graded: unmark",
        facade
            .mark_practice_round(id, advance(&round, false, "", ""))
            .await,
    )
    .unwrap();
    let round = record(
        t,
        "graded: mark again",
        facade
            .mark_practice_round(id, advance(&round, true, "", ""))
            .await,
    )
    .unwrap();
    record(
        t,
        "graded: retry before the end",
        facade.retry_practice_round(id, round.version).await,
    )
    .unwrap_err();
    let round = record(
        t,
        "graded: advance",
        facade
            .advance_practice_round(id, advance(&round, false, "pattern", "Count the pips  "))
            .await,
    )
    .unwrap();
    for (name, outcome) in [
        (
            "graded: mark at the end",
            facade
                .mark_practice_round(id, advance(&round, true, "", ""))
                .await,
        ),
        (
            "graded: advance at the end",
            facade
                .advance_practice_round(id, advance(&round, false, "", ""))
                .await,
        ),
        (
            "graded: answer at the end",
            facade
                .submit_practice_round_item(
                    id,
                    answer(round.version, card_version, 3, &graded.best, None),
                )
                .await,
        ),
        (
            "graded: retry a stale round",
            facade.retry_practice_round(id, round.version + 1).await,
        ),
    ] {
        record(t, name, outcome).unwrap_err();
    }
    let round = record(
        t,
        "graded: retry",
        facade.retry_practice_round(id, round.version).await,
    )
    .unwrap();
    record(
        t,
        "graded: retry again",
        facade.retry_practice_round(id, round.version).await,
    )
    .unwrap_err();
    record(
        t,
        "graded: mark on the second pass",
        facade
            .mark_practice_round(id, advance(&round, true, "", ""))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "graded: advance before answering",
        facade
            .advance_practice_round(id, advance(&round, false, "", ""))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "graded: another play, which needs an engine",
        facade
            .submit_practice_round_item(
                id,
                answer(round.version, card_version, 4, &graded.other, None),
            )
            .await,
    )
    .unwrap_err();
    let round = record(
        t,
        "graded: answer on the second pass",
        facade
            .submit_practice_round_item(
                id,
                answer(round.version, card_version, 5, &graded.best, Some(false)),
            )
            .await,
    )
    .unwrap();
    record(
        t,
        "graded: mark on the second pass after answering",
        facade
            .mark_practice_round(id, advance(&round, true, "", ""))
            .await,
    )
    .unwrap_err();
    let round = record(
        t,
        "graded: advance on the second pass",
        facade
            .advance_practice_round(id, advance(&round, true, "", " "))
            .await,
    )
    .unwrap();
    record(
        t,
        "graded: read at the end",
        facade.get_practice_round(id).await,
    )
    .unwrap();
    record(
        t,
        "graded: retry on the second pass",
        facade.retry_practice_round(id, round.version).await,
    )
    .unwrap_err();

    // The cube card answered with its played action, a mistake: an error,
    // which is retried without a mark.
    let cube_card = facade.get_card(cube).await.unwrap();
    let round = one(
        facade,
        t,
        "error round",
        rounds_of(CardQuery {
            deck_id: Some(cube_card.browse.decks.first().unwrap().id),
            position_id: Some(
                cube_card
                    .card
                    .position
                    .as_ref()
                    .unwrap()
                    .position_id
                    .clone(),
            ),
            kind: serde_json::from_value(json!(cube_card.card.kind)).unwrap(),
            ..CardQuery::default()
        }),
    )
    .await;
    let card = round.card.clone().unwrap();
    record(
        t,
        "error: mark before answering",
        facade
            .mark_practice_round(round.id, advance(&round, true, "", ""))
            .await,
    )
    .unwrap_err();
    let worst = played_cube_action(facade, cube, &cube_answer).await;
    let round = record(
        t,
        "error: answer",
        facade
            .submit_practice_round_item(
                round.id,
                answer(round.version, card.version, 6, &worst, None),
            )
            .await,
    )
    .unwrap();
    let verdict = serde_json::to_value(&round.result).unwrap();
    assert_eq!(verdict["evaluation"]["verdict"], "error", "{verdict}");
    let round = record(
        t,
        "error: advance",
        facade
            .advance_practice_round(round.id, advance(&round, false, "", ""))
            .await,
    )
    .unwrap();
    record(
        t,
        "error: retry",
        facade.retry_practice_round(round.id, round.version).await,
    )
    .unwrap();

    // Another cube card answered with its played action, a small mistake:
    // playable, so there is nothing to retry.
    let playable_card = facade.get_card(playable).await.unwrap();
    let round = one(
        facade,
        t,
        "playable round",
        rounds_of(CardQuery {
            deck_id: Some(playable_card.browse.decks.first().unwrap().id),
            position_id: Some(
                playable_card
                    .card
                    .position
                    .as_ref()
                    .unwrap()
                    .position_id
                    .clone(),
            ),
            kind: serde_json::from_value(json!(playable_card.card.kind)).unwrap(),
            ..CardQuery::default()
        }),
    )
    .await;
    let kind = json!({"kind": playable_card.card.kind});
    let played = played_cube_action(facade, playable, &kind).await;
    let round = record(
        t,
        "playable: answer",
        facade
            .submit_practice_round_item(
                round.id,
                answer(
                    round.version,
                    playable_card.card.version,
                    0x10,
                    &played,
                    None,
                ),
            )
            .await,
    )
    .unwrap();
    let verdict = serde_json::to_value(&round.result).unwrap();
    assert_eq!(verdict["evaluation"]["verdict"], "playable", "{verdict}");
    let round = record(
        t,
        "playable: advance",
        facade
            .advance_practice_round(round.id, advance(&round, false, "", ""))
            .await,
    )
    .unwrap();
    record(
        t,
        "playable: retry",
        facade.retry_practice_round(round.id, round.version).await,
    )
    .unwrap_err();

    // The Anki card: revealed, not answered.
    let round = one(
        facade,
        t,
        "Anki round",
        rounds_of(CardQuery {
            q: Some("front side".into()),
            ..CardQuery::default()
        }),
    )
    .await;
    let card_version = round.card.as_ref().unwrap().version;
    record(
        t,
        "Anki: an answer",
        facade
            .submit_practice_round_item(
                round.id,
                answer(round.version, card_version, 7, &graded.best, None),
            )
            .await,
    )
    .unwrap_err();
    let round = record(
        t,
        "Anki: reveal",
        facade
            .submit_practice_round_item(
                round.id,
                RoundAnswer {
                    request_id: request(0x108),
                    ..reveal(&round)
                },
            )
            .await,
    )
    .unwrap();
    let round = record(
        t,
        "Anki: advance",
        facade
            .advance_practice_round(round.id, advance(&round, true, "principle", "Front"))
            .await,
    )
    .unwrap();
    let round = record(
        t,
        "Anki: retry the marked card",
        facade.retry_practice_round(round.id, round.version).await,
    )
    .unwrap();
    assert_eq!(round.total, 1);

    // A card whose match is in a running competition.
    let round = one(
        facade,
        t,
        "blocked round",
        rounds_of(CardQuery {
            without_deck: Some(true),
            player: Some("örjan".into()),
            ..CardQuery::default()
        }),
    )
    .await;
    assert_eq!(round.card.as_ref().unwrap().id, BLOCKED);
    record(
        t,
        "blocked: reveal",
        facade
            .submit_practice_round_item(round.id, reveal(&round))
            .await,
    )
    .unwrap_err();
    record(
        t,
        "blocked: advance",
        facade
            .advance_practice_round(round.id, advance(&round, false, "", ""))
            .await,
    )
    .unwrap_err();

    // A card deleted during its round: skipped.
    let round = one(
        facade,
        t,
        "deleted round",
        rounds_of(CardQuery {
            q: Some("banana".into()),
            ..CardQuery::default()
        }),
    )
    .await;
    let deleted = facade
        .get_card(round.card.as_ref().unwrap().id)
        .await
        .unwrap();
    facade
        .delete_cards(DeleteCards {
            cards: vec![DeleteCard {
                id: deleted.card.id,
                version: deleted.card.version,
                deck_ids: deleted.browse.decks.iter().map(|deck| deck.id).collect(),
            }],
        })
        .await
        .unwrap();
    let round = record(
        t,
        "deleted: read",
        facade.get_practice_round(round.id).await,
    )
    .unwrap();
    assert!(round.missing);
    record(
        t,
        "deleted: answer",
        facade
            .submit_practice_round_item(
                round.id,
                RoundAnswer {
                    version: round.version,
                    card_version: deleted.card.version,
                    request_id: request(0x109),
                    answer: None,
                    confidence: None,
                },
            )
            .await,
    )
    .unwrap_err();
    let round = record(
        t,
        "deleted: advance",
        facade
            .advance_practice_round(round.id, advance(&round, true, "", ""))
            .await,
    )
    .unwrap();
    record(
        t,
        "deleted: retry",
        facade.retry_practice_round(round.id, round.version).await,
    )
    .unwrap_err();

    // Rounds of several cards, in random order. The Zeta round takes all of
    // its deck's eleven cards.
    let zeta = shaped(
        t,
        "Zeta round",
        facade
            .start_practice_round(CardQuery {
                deck_id: Some(deck("Zeta")),
                limit: Some(20),
                ..CardQuery::default()
            })
            .await,
    )
    .unwrap();
    let (zeta, _) = walk(facade, t, "Zeta", zeta, true).await;
    let zeta = shaped(
        t,
        "Zeta: retry",
        facade.retry_practice_round(zeta.id, zeta.version).await,
    )
    .unwrap();
    walk(facade, t, "Zeta again", zeta, false).await;
    for (name, q) in [
        (
            "twenty cards",
            CardQuery {
                limit: Some(20),
                ..CardQuery::default()
            },
        ),
        (
            "a game plan",
            rounds_of(CardQuery {
                game_plan: Some(GamePlan::Racing),
                ..CardQuery::default()
            }),
        ),
        (
            "due cube offers",
            rounds_of(CardQuery {
                kind: Some(CardKind::CubeOffer),
                status: Some(crate::learning::CardReviewState::Due),
                ..CardQuery::default()
            }),
        ),
    ] {
        shaped(t, name, facade.start_practice_round(q).await).ok();
    }

    // Pip counts.
    let pips = |card_id, counts| PipAnswer { card_id, counts };
    for (name, body) in [
        ("pips: a missing card", pips(MISSING, [0, 0])),
        ("pips: a negative count", pips(graded.id, [-1, 0])),
        ("pips: too many", pips(graded.id, [0, 376])),
        ("pips: the Anki card", pips(ANKI, [0, 0])),
        ("pips: a blocked card", pips(BLOCKED, [0, 0])),
    ] {
        record(t, name, facade.check_card_pips(body).await).unwrap_err();
    }
    let counts = record(
        t,
        "pips: wrong",
        facade.check_card_pips(pips(graded.id, [0, 0])).await,
    )
    .unwrap()
    .counts;
    record(
        t,
        "pips: right",
        facade.check_card_pips(pips(graded.id, counts)).await,
    )
    .unwrap();

    // Score variants of a cube card, first with an expired profile.
    record(
        t,
        "score: an expired profile",
        facade
            .score_practice_variants(
                cube,
                ScoreAnswer {
                    index: 0,
                    practice_id: EXPIRED_PROFILE,
                    answer: serde_json::from_value(cube_answer.clone()).unwrap(),
                },
            )
            .await,
    )
    .unwrap_err();
    for (name, id) in [
        ("score: a missing card", MISSING),
        ("score: the Anki card", ANKI),
        ("score: a checker card", graded.id),
    ] {
        record(t, name, facade.start_score_variants(id).await).unwrap_err();
    }
    let score = record(t, "score", facade.start_score_variants(cube).await);
    let practice_id = score.as_ref().map_or(MISSING, |score| score.id);
    let score_answer = |practice_id, index| ScoreAnswer {
        index,
        practice_id,
        answer: serde_json::from_value(cube_answer.clone()).unwrap(),
    };
    for (name, card, body) in [
        ("score: a missing profile", cube, score_answer(MISSING, 0)),
        (
            "score: another card",
            graded.id,
            score_answer(practice_id, 0),
        ),
        (
            "score: an unknown variant",
            cube,
            score_answer(practice_id, 99),
        ),
        (
            "score: an answer, which needs an engine",
            cube,
            score_answer(practice_id, 0),
        ),
    ] {
        record(t, name, facade.score_practice_variants(card, body).await).ok();
    }
    // A review changes the card: the variants are stale.
    let version = facade.get_card(cube).await.unwrap().card.version;
    let session = facade
        .reveal_fsrs_card(cube, version)
        .await
        .unwrap()
        .session_id;
    facade
        .submit_fsrs_grade(
            cube,
            ReviewCard {
                session_id: session,
                request_id: request(0x10a),
                rating: Rating::Good,
            },
        )
        .await
        .unwrap();
    record(
        t,
        "score: a changed card",
        facade
            .score_practice_variants(cube, score_answer(practice_id, 0))
            .await,
    )
    .ok();
    record(t, "score again", facade.start_score_variants(cube).await).ok();
}

/// Transfer rounds on the recurring mistakes seed. `best` is the best play
/// of Zoe Black's only checker decision in an anchoring game.
async fn transfer(facade: &BackendFacade, t: &mut Transcript, best: &str, trained: Uuid) {
    let request = |player: &str, game_plan, kind| TransferRequest {
        player: player.into(),
        database_id: None,
        game_plan,
        kind,
        follow_up: false,
    };
    history(facade, t, "history at first").await;
    for (name, body) in [
        (
            "start: no player",
            request("  ", GamePlan::Opening, CardKind::Checker),
        ),
        (
            "start: a control character",
            request("Zoe\u{7}Black", GamePlan::Opening, CardKind::Checker),
        ),
        (
            "start: a long name",
            request(&"z".repeat(241), GamePlan::Opening, CardKind::Checker),
        ),
        (
            "start: an unknown player",
            request("Nobody", GamePlan::Opening, CardKind::Checker),
        ),
        (
            "start: a missing database",
            TransferRequest {
                database_id: Some(MISSING),
                ..request("Zoe Black", GamePlan::Opening, CardKind::Checker)
            },
        ),
        (
            "start: cube offers",
            request("Zoe Black", GamePlan::Opening, CardKind::CubeOffer),
        ),
        (
            "start: cube responses",
            request("Douglas Mayfield", GamePlan::Racing, CardKind::CubeResponse),
        ),
    ] {
        record(t, name, facade.start_transfer_practice(body).await).unwrap_err();
    }

    // One question, answered and completed.
    let round = record(
        t,
        "one question",
        facade
            .start_transfer_practice(TransferRequest {
                follow_up: true,
                ..request(" zoe black ", GamePlan::Anchoring, CardKind::Checker)
            })
            .await,
    )
    .unwrap();
    assert_eq!(round.total, 1);
    history(facade, t, "history with the round started").await;
    let card = round.card.clone().unwrap();
    let position = card.position.clone().unwrap();
    let answer = json!({"kind": "checker", "steps": steps_to(&position, best).unwrap()});
    let body = |card_version, confidence| RoundAnswer {
        version: round.version,
        card_version,
        request_id: super::study_tests::request(0x200),
        answer: Some(serde_json::from_value(answer.clone()).unwrap()),
        confidence,
    };
    record(
        t,
        "one question: a stale card",
        facade
            .submit_practice_round_item(round.id, body(1, None))
            .await,
    )
    .unwrap_err();
    let round = record(
        t,
        "one question: answer",
        facade
            .submit_practice_round_item(round.id, body(0, Some(false)))
            .await,
    )
    .unwrap();
    let round = record(
        t,
        "one question: advance",
        facade
            .advance_practice_round(
                round.id,
                advance(&round, false, "principle", "Hold the anchor"),
            )
            .await,
    )
    .unwrap();
    record(
        t,
        "one question: read",
        facade.get_practice_round(round.id).await,
    )
    .unwrap();
    record(
        t,
        "one question: retry",
        facade.retry_practice_round(round.id, round.version).await,
    )
    .unwrap_err();
    history(facade, t, "history after one round").await;
    record(
        t,
        "one question again: seen",
        facade
            .start_transfer_practice(request("Zoe Black", GamePlan::Anchoring, CardKind::Checker))
            .await,
    )
    .unwrap_err();

    // Several questions in random order: revealed and marked, then retried.
    let round = shaped(
        t,
        "openings",
        facade
            .start_transfer_practice(request("Zoe Black", GamePlan::Opening, CardKind::Checker))
            .await,
    )
    .unwrap();
    let (round, lessons) = walk(facade, t, "openings", round, true).await;
    assert!(!lessons.is_empty() && lessons.len() < round.total as usize);
    history_with(
        facade,
        t,
        "history after the openings",
        Some((round.id, &lessons)),
    )
    .await;
    let round = shaped(
        t,
        "openings: retry",
        facade.retry_practice_round(round.id, round.version).await,
    )
    .unwrap();
    walk(facade, t, "openings again", round, false).await;
    // A card of her match that asks none of her questions: she has trained
    // the match, so its questions are left out.
    train(facade, trained).await;
    record(
        t,
        "attacking: a trained match",
        facade
            .start_transfer_practice(request("Zoe Black", GamePlan::Attacking, CardKind::Checker))
            .await,
    )
    .unwrap_err();
    // Ten of a player's many questions, left open: not in the history.
    shaped(
        t,
        "Douglas Mayfield's racing",
        facade
            .start_transfer_practice(request(
                "Douglas Mayfield",
                GamePlan::Racing,
                CardKind::Checker,
            ))
            .await,
    )
    .unwrap();
    history(facade, t, "history at the end").await;
}

/// Add a card of the match `id` that asks no question of its own, on the
/// store `facade` runs on.
async fn train(facade: &BackendFacade, id: Uuid) {
    let state = facade.state();
    let card = Uuid::from_u128(0x7a1);
    let payload = json!({"source": {"match_id": id}}).to_string();
    match state.library() {
        Some(library) => library
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "INSERT INTO learning_cards (id, signature, payload, due_at, created_at, updated_at)
                     VALUES (?1, 'trained', ?2, 0, 0, 0)",
                    rusqlite::params![crate::sqlite_store::codec::Id(card), payload],
                )?;
                Ok(())
            })
            .await
            .unwrap(),
        None => {
            sqlx::query(
                "INSERT INTO learning_cards (id, signature, payload) VALUES ($1, 'trained', $2::jsonb)",
            )
            .bind(card)
            .bind(payload)
            .execute(state.reference_pool())
            .await
            .unwrap();
        }
    }
}

/// The transfer history, with completion times and durations blanked.
async fn history(facade: &BackendFacade, t: &mut Transcript, name: &str) {
    history_with(facade, t, name, None).await;
}

/// [`history`], requiring the round `lessons.0` to list the lessons
/// `lessons.1` in that order. The transcript lists each round's lessons
/// sorted, since the stores order a round's cards differently.
async fn history_with(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    lessons: Option<(Uuid, &[String])>,
) {
    let rows = facade.transfer_practice_history().await.unwrap();
    if let Some((id, lessons)) = lessons {
        let row = rows.iter().find(|row| row.id == id).unwrap();
        assert_eq!(row.lessons, lessons);
    }
    let mut value = serde_json::to_value(&rows).unwrap();
    for row in value.as_array_mut().unwrap() {
        row["lessons"]
            .as_array_mut()
            .unwrap()
            .sort_by_key(|lesson| lesson.to_string());
        row["completed_at"] = json!("time");
        let seconds = row["duration_seconds"].as_i64().unwrap();
        assert!((0..60).contains(&seconds), "{row}");
        row["duration_seconds"] = json!("seconds");
    }
    blank_times(&mut value);
    t.step::<Value>(name, Ok(value)).unwrap();
}

/// Rows the scenarios write: PostgreSQL and SQLite forms. Rounds are
/// numbered by start; items are listed by round, pass and card, a transfer
/// item's card by its question's position and match state.
///
/// The racing round picks ten of more questions at random, and a card round
/// as full as its limit may have left cards out. So the cards of the racing
/// round and of full card rounds that were only started, and the positions
/// the racing round marks seen, are listed as `random`.
const TABLES: [(&str, &str, &str); 4] = [
    (
        "rounds",
        "SELECT json_build_array(row_number() OVER (ORDER BY started_at), version, pass,
             transfer, completed_at IS NOT NULL, completed_at >= started_at)::text
         FROM card_practice_rounds ORDER BY started_at",
        "SELECT json_array(row_number() OVER (ORDER BY started_at), version, pass,
             json(transfer), json(iif(completed_at IS NOT NULL, 'true', 'false')),
             json(CASE WHEN completed_at IS NULL THEN 'null'
                 WHEN completed_at >= started_at THEN 'true' ELSE 'false' END))
         FROM card_practice_rounds ORDER BY started_at",
    ),
    (
        "items",
        "SELECT json_build_array(dense_rank() OVER (ORDER BY r.started_at), i.pass,
             CASE WHEN r.transfer ->> 'game_plan' = 'racing' THEN 'random'
                 WHEN r.transfer IS NULL AND (SELECT count(*) FROM card_practice_items f
                     WHERE f.round_id = r.id AND f.pass = 1) IN (10, 20)
                     AND NOT EXISTS (SELECT 1 FROM card_practice_items f
                         WHERE f.round_id = r.id AND f.advanced) THEN 'random'
                 ELSE
                 coalesce((i.question #>> '{position,position_id}') || ':'
                 || (i.question #>> '{position,gnubg_match_id}'), i.card_id::text) END,
             i.answered_by IS NOT NULL, i.submitted, i.result, i.marked, i.advanced,
             i.diagnosis, i.lesson)::text
         FROM card_practice_items i JOIN card_practice_rounds r ON r.id = i.round_id
         ORDER BY r.started_at, i.pass,
             CASE WHEN r.transfer ->> 'game_plan' = 'racing' THEN 'random'
                 WHEN r.transfer IS NULL AND (SELECT count(*) FROM card_practice_items f
                     WHERE f.round_id = r.id AND f.pass = 1) IN (10, 20)
                     AND NOT EXISTS (SELECT 1 FROM card_practice_items f
                         WHERE f.round_id = r.id AND f.advanced) THEN 'random'
                 ELSE
                 coalesce((i.question #>> '{position,position_id}') || ':'
                 || (i.question #>> '{position,gnubg_match_id}'), i.card_id::text) END COLLATE \"C\"",
        "SELECT json_array(dense_rank() OVER (ORDER BY r.started_at), i.pass,
             CASE WHEN r.transfer ->> '$.game_plan' = 'racing' THEN 'random'
                 WHEN r.transfer IS NULL AND (SELECT count(*) FROM card_practice_items f
                     WHERE f.round_id = r.id AND f.pass = 1) IN (10, 20)
                     AND NOT EXISTS (SELECT 1 FROM card_practice_items f
                         WHERE f.round_id = r.id AND f.advanced) THEN 'random'
                 ELSE
                 coalesce((i.question ->> '$.position.position_id') || ':'
                 || (i.question ->> '$.position.gnubg_match_id'), nd_uuid(i.card_id)) END,
             json(iif(i.answered_by IS NOT NULL, 'true', 'false')), json(i.submitted),
             json(i.result), json(iif(i.marked, 'true', 'false')),
             json(iif(i.advanced, 'true', 'false')), i.diagnosis, i.lesson)
         FROM card_practice_items i JOIN card_practice_rounds r ON r.id = i.round_id
         ORDER BY r.started_at, i.pass,
             CASE WHEN r.transfer ->> '$.game_plan' = 'racing' THEN 'random'
                 WHEN r.transfer IS NULL AND (SELECT count(*) FROM card_practice_items f
                     WHERE f.round_id = r.id AND f.pass = 1) IN (10, 20)
                     AND NOT EXISTS (SELECT 1 FROM card_practice_items f
                         WHERE f.round_id = r.id AND f.advanced) THEN 'random'
                 ELSE
                 coalesce((i.question ->> '$.position.position_id') || ':'
                 || (i.question ->> '$.position.gnubg_match_id'), nd_uuid(i.card_id)) END",
    ),
    (
        "score profiles",
        "SELECT json_build_array(c.signature, p.card_version, p.plies, p.expires_at > now())::text
         FROM score_practice_profiles p JOIN learning_cards c ON c.id = p.card_id
         ORDER BY c.signature COLLATE \"C\", p.card_version",
        "SELECT json_array(c.signature, p.card_version, p.plies,
             json(iif(p.expires_at > CAST(unixepoch('subsec') * 1000000 AS INTEGER),
                 'true', 'false')))
         FROM score_practice_profiles p JOIN learning_cards c ON c.id = p.card_id
         ORDER BY c.signature, p.card_version",
    ),
    (
        "seen transfer positions",
        "SELECT json_build_array(key)::text FROM (
             SELECT CASE WHEN EXISTS (SELECT 1 FROM card_practice_items i
                     JOIN card_practice_rounds r ON r.id = i.round_id
                     WHERE r.transfer ->> 'game_plan' = 'racing'
                         AND starts_with(s.signature, (i.question #>> '{position,position_id}')
                             || ':' || (i.question #>> '{position,gnubg_match_id}') || ':'))
                 THEN 'random' ELSE s.signature END AS key
             FROM transfer_practice_seen s) seen
         ORDER BY key COLLATE \"C\"",
        "SELECT json_array(key) FROM (
             SELECT CASE WHEN EXISTS (SELECT 1 FROM card_practice_items i
                     JOIN card_practice_rounds r ON r.id = i.round_id
                     WHERE r.transfer ->> '$.game_plan' = 'racing'
                         AND substr(s.signature, 1, length(i.question ->> '$.position.position_id')
                             + length(i.question ->> '$.position.gnubg_match_id') + 2)
                             = (i.question ->> '$.position.position_id') || ':'
                                 || (i.question ->> '$.position.gnubg_match_id') || ':')
                 THEN 'random' ELSE s.signature END AS key
             FROM transfer_practice_seen s)
         ORDER BY key",
    ),
];

/// Run `scenario` on PostgreSQL and on a library transferred from `pool`,
/// and require the same answers and rows.
async fn compare<F>(pool: &PgPool, scenario: F)
where
    F: AsyncFn(&BackendFacade, &mut Transcript),
{
    let library = parity::OnLibrary::transferred(pool, MISSING_GNUBG, |state| state).await;
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    parity::require_same(&found, &expected);
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn practice_rounds_and_exercises_match_postgres(pool: PgPool) {
    seed(&pool).await;
    seed_positions(&pool).await;
    let ids = seed_study(&pool).await;
    parity::use_missing_gnubg(&pool).await;
    // The cube card's player chose the other action and lost 0.1: the
    // saved analysis grades that answer as an error.
    sqlx::query(
        "UPDATE learning_cards SET payload = jsonb_set(jsonb_set(jsonb_set(payload,
             '{solution,decision,played}',
             to_jsonb(CASE payload #>> '{solution,decision,best}'
                 WHEN 'no double' THEN 'double' WHEN 'double' THEN 'no double'
                 WHEN 'take' THEN 'drop' ELSE 'take' END)),
             '{solution,decision,played_equity}',
             to_jsonb((payload #>> '{solution,decision,best_equity}')::float8 - 0.1)),
             '{solution,decision,equity_loss}', '0.1')
         WHERE id = $1",
    )
    .bind(ids.cube.0)
    .execute(&pool)
    .await
    .unwrap();
    // Another cube card's player lost 0.01, below the default error
    // threshold of 0.02: a playable answer.
    let playable: Uuid = sqlx::query_scalar(
        "UPDATE learning_cards SET payload = jsonb_set(jsonb_set(jsonb_set(payload,
             '{solution,decision,played}',
             to_jsonb(CASE payload #>> '{solution,decision,best}'
                 WHEN 'no double' THEN 'double' WHEN 'double' THEN 'no double'
                 WHEN 'take' THEN 'drop' ELSE 'take' END)),
             '{solution,decision,played_equity}',
             to_jsonb((payload #>> '{solution,decision,best_equity}')::float8 - 0.01)),
             '{solution,decision,equity_loss}', '0.01')
         WHERE id = (SELECT c.id FROM learning_cards c
             JOIN deck_cards dc ON dc.card_id = c.id JOIN decks d ON d.id = dc.deck_id
             WHERE d.name = 'Rollouts' AND c.payload->>'kind' LIKE 'cube%' AND c.id <> $1
             ORDER BY c.signature COLLATE \"C\" LIMIT 1)
         RETURNING id",
    )
    .bind(ids.cube.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    // An expired score profile of the cube card's current version.
    let state = crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    );
    let (plies, engine) = crate::settings::snapshot_for_practice(&state)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO score_practice_profiles (id, card_id, card_version, plies, engine, expires_at)
         SELECT $1, id, version, $2, $3, now() - interval '1 hour' FROM learning_cards
         WHERE id = $4",
    )
    .bind(EXPIRED_PROFILE)
    .bind(plies)
    .bind(sqlx::types::Json(engine))
    .bind(ids.cube.0)
    .execute(&pool)
    .await
    .unwrap();
    let (cube, graded_card) = (ids.cube, ids.position_card);
    compare(&pool, async |facade, t| {
        practice(facade, t, cube.clone(), graded_card, playable).await
    })
    .await;
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn transfer_rounds_match_postgres(pool: PgPool) {
    seed(&pool).await;
    seed_catalog(&pool).await;
    seed_statistics(&pool).await;
    seed_mistakes(&pool).await;
    parity::use_missing_gnubg(&pool).await;
    // The mistakes seed gives the rollout match to Zoe Black or Aaron Black
    // by the order of random match ids; these rounds need Zoe Black's.
    sqlx::query("UPDATE matches SET black = 'Zoe Black' WHERE filename = 'rollout-54.sgf'")
        .execute(&pool)
        .await
        .unwrap();
    // PostgreSQL's decision index, which its browse-index worker builds; a
    // library builds what a read needs.
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    index(&postgres).await;
    let names = crate::player_scope::names(&pool, "Zoe Black")
        .await
        .unwrap();
    let rows = crate::recurring_mistakes::source::load(&pool, None, None, Some(&names))
        .await
        .unwrap();
    let best: Vec<String> = rows
        .iter()
        .filter(|row| {
            row.in_scope(&names, Some(GamePlan::Anchoring))
                && row.question.kind == "checker"
                && row.question.reference.job_id.is_some()
        })
        .map(|row| row.decision.best.clone())
        .collect();
    assert_eq!(best.len(), 1, "{best:?}");
    let best = best[0].clone();
    // A card with the signature of one of her opening questions, which she
    // has seen.
    let names = &names;
    let plan = |plan| {
        rows.iter()
            .filter(move |row| row.in_scope(names, Some(plan)) && row.question.kind == "checker")
            .collect::<Vec<_>>()
    };
    let opening = plan(GamePlan::Opening);
    assert!(opening.len() > 1);
    // Her questions all come from one match.
    let trained = opening[0].question.position.match_uuid;
    assert!(
        rows.iter()
            .filter(|row| row.in_scope(names, None))
            .all(|row| row.question.position.match_uuid == trained)
    );
    let seen = format!(
        "{}:{}:checker",
        opening[0].question.position.position_id,
        opening[0].original_match_state.as_ref().unwrap()
    );
    sqlx::query("INSERT INTO learning_cards (id, signature, payload) VALUES ($1, $2, '{}')")
        .bind(Uuid::from_u128(0x7a2))
        .bind(&seen)
        .execute(&pool)
        .await
        .unwrap();
    compare(&pool, async |facade, t| {
        transfer(facade, t, &best, trained).await
    })
    .await;
}
