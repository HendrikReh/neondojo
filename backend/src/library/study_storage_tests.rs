//! Study and card browsing regressions on a temporary SQLite library.
use super::test_support::{MISSING_GNUBG, OnLibrary};
use crate::{
    domain_error::ErrorKind,
    facade::BackendFacade,
    learning::{
        AddDeckCards, CardPage, CardQuery, CardTableSort, Deck, LearningPreferences, Rating,
        RemoveCards, ReviewCard, ReviewResult,
    },
    sqlite_store::codec::{Id, Json, Micros},
};
use chrono::{Local, NaiveTime, TimeDelta, Utc};
use rusqlite::params;
use serde_json::json;
use uuid::Uuid;

const FIRST: Uuid = Uuid::from_u128(1);
const SECOND: Uuid = Uuid::from_u128(2);
const THIRD: Uuid = Uuid::from_u128(3);
const FOURTH: Uuid = Uuid::from_u128(4);
const FIFTH: Uuid = Uuid::from_u128(5);

async fn seed_cards(library: &OnLibrary, cards: &[(Uuid, &'static str)]) {
    let cards = cards.to_vec();
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            for (id, prompt) in cards {
                // A portable checker card with an opening position and a saved answer.
                let payload = json!({
                    "kind": "checker",
                    "prompt": prompt,
                    "players": ["White", "Black"],
                    "played": "8/5 6/5",
                    "source": {"kind": "ndeck", "match_id": Uuid::nil(), "game_no": 1},
                    "position": {
                        "id": id, "match_uuid": Uuid::nil(), "ordinal": 0, "game_no": 1,
                        "ply": 1, "player": 0, "dice": [3, 1],
                        "board": [0,-2,0,0,0,0,5,0,3,0,0,0,-5,5,0,0,0,-3,0,-5,0,0,0,0,2,0],
                        "position_id": "4HPwATDgc/ABMA", "gnubg_match_id": "cInlAAAAAAAE",
                        "notation": "8/5 6/5"
                    },
                    "solution": {
                        "engine": "Fixture", "plies": 1,
                        "candidates": [{
                            "rank": 1, "notation": "8/5 6/5", "equity": 0.1, "probabilities": []
                        }]
                    }
                });
                tx.execute(
                    "INSERT INTO learning_cards (id, signature, payload, due_at, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 0, 0, 0)",
                    params![Id(id), format!("test:{id}"), Json(payload)],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
}

async fn deck_with(facade: &BackendFacade, name: &str, cards: &[Uuid]) -> Deck {
    let deck = facade.create_deck(name.into()).await.unwrap();
    let added = facade
        .add_deck_cards(
            deck.id,
            AddDeckCards {
                expected_version: deck.version,
                card_ids: cards.to_vec(),
            },
        )
        .await
        .unwrap();
    assert_eq!(added.added, cards.len());
    listed_deck(facade, deck.id).await
}

async fn listed_deck(facade: &BackendFacade, id: Uuid) -> Deck {
    facade
        .list_decks()
        .await
        .unwrap()
        .into_iter()
        .find(|deck| deck.id == id)
        .unwrap()
}

async fn grade(facade: &BackendFacade, card: Uuid, version: i64) -> ReviewResult {
    let reveal = facade.reveal_fsrs_card(card, version).await.unwrap();
    facade
        .submit_fsrs_grade(
            card,
            ReviewCard {
                session_id: reveal.session_id,
                request_id: Uuid::new_v4(),
                rating: Rating::Good,
            },
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn decision_history_uses_the_shared_schedule_and_exact_cube_rules() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    seed_cards(&library, &[(FIRST, "Opening")]).await;
    library.store().write(|tx|->anyhow::Result<()>{
        tx.execute("UPDATE learning_cards SET signature='4HPwATDgc/ABMA:cInlAAAAAAAE:checker' WHERE id=?1",[Id(FIRST)])?;
        Ok(())
    }).await.unwrap();
    let f = &library.facade;
    deck_with(f, "One", &[FIRST]).await;
    deck_with(f, "Two", &[FIRST]).await;
    grade(f, FIRST, 0).await;
    let mut pos = f.get_card(FIRST).await.unwrap().card.position.unwrap();
    pos.id = Uuid::new_v4();
    let h = f
        .decision_history(pos.clone(), "checker".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(h.card.review_count, 1);
    assert_eq!(h.ratings.len(), 1);
    assert_eq!(h.ratings[0].1, "good");
    assert!(
        f.decision_history(pos.clone(), "cube_offer".into())
            .await
            .unwrap()
            .is_none()
    );
    pos.cube_enabled = Some(false);
    assert!(
        f.decision_history(pos, "checker".into())
            .await
            .unwrap()
            .is_none()
    );
    library.close().await;
}

#[tokio::test]
async fn native_allowance_counts_shared_cards_once_and_resets_at_local_midnight() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    seed_cards(
        &library,
        &[
            (FIRST, "Shared"),
            (SECOND, "First new"),
            (THIRD, "Second new"),
            (FOURTH, "Waiting"),
        ],
    )
    .await;
    let primary = deck_with(facade, "Primary", &[FIRST, SECOND, FOURTH]).await;
    let secondary = deck_with(facade, "Secondary", &[FIRST, THIRD]).await;
    facade
        .update_learning_preferences(LearningPreferences {
            new_cards_per_day: 2,
        })
        .await
        .unwrap();

    let initial = facade.study_overview().await.unwrap();
    assert_eq!(initial.card_count, 4);
    assert_eq!(initial.due_count, 4);
    assert_eq!(initial.new_count, 4);
    assert_eq!(initial.new_available_today, 2);

    let first = facade.next_fsrs_card(primary.id).await.unwrap();
    assert_eq!(first.card.unwrap().id, FIRST);
    assert_eq!(grade(facade, FIRST, 0).await.review_count, 1);
    let introduced = facade.study_overview().await.unwrap();
    assert_eq!(introduced.new_count, 3);
    assert_eq!(introduced.new_available_today, 1);

    // Move the persisted first review to the last microsecond before today's
    // local midnight and make the card due again.
    let yesterday = Local::now()
        .with_time(NaiveTime::MIN)
        .earliest()
        .unwrap()
        .with_timezone(&Utc)
        - TimeDelta::microseconds(1);
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            let time = params![Id(FIRST), Micros(yesterday)];
            assert_eq!(
                tx.execute(
                    "UPDATE card_reviews SET reviewed_at = ?2 WHERE card_id = ?1",
                    time
                )?,
                1
            );
            tx.execute(
                "UPDATE learning_cards SET last_review = ?2, due_at = ?2 WHERE id = ?1",
                time,
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let after_midnight = facade.study_overview().await.unwrap();
    assert_eq!(after_midnight.card_count, 4);
    assert_eq!(after_midnight.due_count, 4);
    assert_eq!(after_midnight.review_due_count, 1);
    assert_eq!(after_midnight.new_available_today, 2);
    assert_eq!(after_midnight.today_count, 3);
    let due = facade.next_fsrs_card(secondary.id).await.unwrap();
    assert_eq!(due.counts.due, 1);
    assert_eq!(due.card.unwrap().id, FIRST);

    assert_eq!(grade(facade, FIRST, 1).await.review_count, 2);
    let rereviewed = facade.study_overview().await.unwrap();
    assert_eq!(rereviewed.review_due_count, 0);
    assert_eq!(rereviewed.new_available_today, 2);

    assert_eq!(grade(facade, SECOND, 0).await.review_count, 1);
    let secondary_queue = facade.next_fsrs_card(secondary.id).await.unwrap();
    assert_eq!(secondary_queue.counts.new_available, 1);
    assert_eq!(secondary_queue.card.unwrap().id, THIRD);
    assert_eq!(grade(facade, THIRD, 0).await.review_count, 1);
    let waiting = facade.next_fsrs_card(primary.id).await.unwrap();
    assert_eq!(waiting.counts.new, 1);
    assert_eq!(waiting.counts.new_available, 0);
    assert!(waiting.card.is_none());
    let exhausted = facade.study_overview().await.unwrap();
    assert_eq!(exhausted.new_count, 1);
    assert_eq!(exhausted.today_count, 0);
    library.close().await;
}

#[tokio::test]
async fn grade_retry_returns_the_original_result_and_stale_reviews_conflict() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    seed_cards(&library, &[(FIRST, "Which opening play?")]).await;
    let first = facade.reveal_fsrs_card(FIRST, 0).await.unwrap();
    let also_open = facade.reveal_fsrs_card(FIRST, 0).await.unwrap();
    let request_id = Uuid::new_v4();
    let review = |session_id, request_id, rating| ReviewCard {
        session_id,
        request_id,
        rating,
    };
    let original = facade
        .submit_fsrs_grade(FIRST, review(first.session_id, request_id, Rating::Good))
        .await
        .unwrap();
    assert_eq!((original.version, original.review_count), (1, 1));

    let stale_reveal = facade.reveal_fsrs_card(FIRST, 0).await.unwrap_err();
    assert_eq!(stale_reveal.kind, ErrorKind::Conflict);
    let current = facade.reveal_fsrs_card(FIRST, 1).await.unwrap();
    for request in [
        review(first.session_id, request_id, Rating::Easy),
        review(current.session_id, request_id, Rating::Good),
        review(also_open.session_id, Uuid::new_v4(), Rating::Good),
    ] {
        let error = facade.submit_fsrs_grade(FIRST, request).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Conflict);
    }
    let next = facade
        .submit_fsrs_grade(
            FIRST,
            review(current.session_id, Uuid::new_v4(), Rating::Easy),
        )
        .await
        .unwrap();
    assert_eq!((next.version, next.review_count), (2, 2));

    let replayed = facade
        .submit_fsrs_grade(FIRST, review(first.session_id, request_id, Rating::Good))
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(replayed).unwrap(),
        serde_json::to_value(original).unwrap()
    );
    let current = facade.get_card(FIRST).await.unwrap().card;
    assert_eq!(current.version, next.version);
    assert_eq!(current.review_count, next.review_count);
    assert_eq!(current.due_at, next.due_at);
    let history = library
        .store()
        .read(|db| -> anyhow::Result<i64> {
            Ok(db.query_row(
                "SELECT count(*) FROM card_reviews WHERE card_id = ?1",
                [Id(FIRST)],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(history, 2);
    library.close().await;
}

fn ids(page: &CardPage) -> Vec<Uuid> {
    page.items.iter().map(|item| item.card.id).collect()
}

#[tokio::test]
async fn card_search_folds_umlauts_and_preserves_literal_wildcards_and_page_order() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    seed_cards(
        &library,
        &[
            (THIRD, r"zugfolge: 50%_\ ärger"),
            (SECOND, "Alfa: 50xy Ärger"),
            (FIFTH, r"zugfolge: 50%_\ ärger"),
            (FIRST, r"Zugfolge: 50%_\ ÄRGER"),
            (FOURTH, "Zeta: Spielplan"),
        ],
    )
    .await;
    let primary = deck_with(facade, "Primary", &[FIRST, SECOND, THIRD, FOURTH, FIFTH]).await;
    let shared = deck_with(facade, "Shared", &[FIRST]).await;
    for text in ["%", "_", r"\", r"50%_\ äRgEr"] {
        let page = facade
            .search_cards(
                None,
                CardQuery {
                    q: Some(text.into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(page.total, 3, "{text}");
        assert_eq!(ids(&page), [FIRST, THIRD, FIFTH], "{text}");
        assert_eq!(
            page.items[0]
                .browse
                .decks
                .iter()
                .map(|deck| deck.id)
                .collect::<Vec<_>>(),
            [primary.id, shared.id]
        );
    }

    let query = || CardQuery {
        q: Some("äRgEr".into()),
        limit: Some(2),
        ..Default::default()
    };
    let first = facade.search_cards(None, query()).await.unwrap();
    assert_eq!(first.total, 4);
    assert_eq!(ids(&first), [FIRST, SECOND]);
    assert_eq!(first.next_cursor, Some(SECOND));
    let after = facade
        .search_cards(
            None,
            CardQuery {
                after: first.next_cursor,
                ..query()
            },
        )
        .await
        .unwrap();
    let numbered = facade
        .search_cards(
            None,
            CardQuery {
                page: Some(2),
                ..query()
            },
        )
        .await
        .unwrap();
    assert_eq!(after.total, 4);
    assert_eq!(numbered.total, 4);
    assert_eq!(ids(&after), [THIRD, FIFTH]);
    assert_eq!(ids(&numbered), ids(&after));
    assert_eq!(after.next_cursor, None);
    assert_eq!(numbered.next_cursor, None);

    for (number, expected) in [(1, [SECOND, FIRST]), (2, [THIRD, FIFTH])] {
        let sorted = facade
            .search_cards_sorted(
                None,
                CardQuery {
                    page: Some(number),
                    ..query()
                },
                Some((CardTableSort::Question, false)),
            )
            .await
            .unwrap();
        assert_eq!(sorted.total, 4);
        assert_eq!(ids(&sorted), expected);
        assert_eq!(sorted.next_cursor, None);
    }
    library.close().await;
}

#[tokio::test]
async fn deck_membership_revisions_preserve_the_shared_card_schedule() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    seed_cards(&library, &[(FIRST, "Which opening play?")]).await;
    let primary = deck_with(facade, "Primary", &[FIRST]).await;
    let secondary = deck_with(facade, "Secondary", &[FIRST]).await;
    assert_eq!((primary.version, secondary.version), (1, 1));

    let unchanged = facade
        .add_deck_cards(
            primary.id,
            AddDeckCards {
                expected_version: primary.version,
                card_ids: vec![FIRST],
            },
        )
        .await
        .unwrap();
    assert_eq!((unchanged.added, unchanged.already_in_target), (0, 1));
    assert_eq!(
        listed_deck(facade, primary.id).await.version,
        primary.version
    );

    let rated = grade(facade, FIRST, 0).await;
    facade
        .remove_deck_cards(
            primary.id,
            RemoveCards {
                expected_version: primary.version,
                card_ids: vec![FIRST],
            },
        )
        .await
        .unwrap();
    let stale = facade
        .update_deck(primary.id, "Old dialog".into(), primary.version)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);
    let emptied = listed_deck(facade, primary.id).await;
    assert_eq!(emptied.name, "Primary");
    assert_eq!((emptied.version, emptied.card_count), (2, 0));
    assert_eq!(
        listed_deck(facade, secondary.id).await.version,
        secondary.version
    );
    let remaining = facade
        .search_cards(Some(secondary.id), CardQuery::default())
        .await
        .unwrap();
    assert_eq!(ids(&remaining), [FIRST]);
    let card = &remaining.items[0].card;
    assert_eq!(
        (card.version, card.review_count, card.due_at),
        (rated.version, 1, rated.due_at)
    );
    library.close().await;
}
