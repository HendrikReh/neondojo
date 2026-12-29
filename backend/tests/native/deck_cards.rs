use super::open_library;
use neondojo::{
    api::PositionQuery,
    domain_error::ErrorKind,
    learning::{AddCards, CardQuery, DecisionAddStatus, RemoveCards},
    review_decisions::ReviewQuery,
};
use std::path::Path;

/// Adding a decision names the card that is new in the deck. Removing exactly this card
/// takes it back without touching other decks or the shared schedule.
#[tokio::test]
async fn added_decisions_name_the_cards_that_are_new_in_the_deck() {
    let (_directory, _library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    let match_id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let play = facade
        .list_positions(PositionQuery {
            match_id: Some(match_id),
            game_no: Some(1),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .remove(0);
    let request = || AddCards {
        analysis_id: None,
        match_id: Some(match_id),
        game_no: Some(1),
        position_id: Some(play.id),
        min_loss: None,
        player: None,
        tags: Vec::new(),
    };
    let first = facade.create_deck("First".into()).await.unwrap();
    let second = facade.create_deck("Second".into()).await.unwrap();

    let new = facade.add_cards(first.id, request()).await.unwrap();
    assert_eq!((new.added, new.total), (1, 1));
    let [card] = new.added_cards[..] else {
        panic!("one card is new: {new:?}");
    };
    let again = facade.add_cards(first.id, request()).await.unwrap();
    assert_eq!((again.added, again.added_cards.len()), (0, 0));
    // The other deck gets the same card, which is only new in this deck.
    let shared = facade.add_cards(second.id, request()).await.unwrap();
    assert_eq!((shared.added, shared.added_cards), (1, vec![card]));

    let decks = facade.list_decks().await.unwrap();
    let version = |id| decks.iter().find(|deck| deck.id == id).unwrap().version;
    let removal = |expected_version| RemoveCards {
        expected_version,
        card_ids: vec![card],
    };
    let in_deck = async |deck_id| {
        let query = CardQuery {
            deck_id: Some(deck_id),
            ..Default::default()
        };
        facade.card_window(query, None).await.unwrap().items
    };
    let before = in_deck(second.id).await;
    let stale = facade
        .remove_deck_cards(first.id, removal(first.version))
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);
    facade
        .remove_deck_cards(first.id, removal(version(first.id)))
        .await
        .unwrap();
    assert!(in_deck(first.id).await.is_empty());
    let after = in_deck(second.id).await;
    let schedule = |items: &[neondojo::learning::CardBrowseItem]| {
        let card = &items[0].card;
        (card.id, card.version, card.review_count, card.due_at)
    };
    assert_eq!(schedule(&after), schedule(&before));

    let cube = facade
        .list_review_decisions(
            match_id,
            ReviewQuery {
                kind: Some("cube".into()),
                limit: Some(100),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .items
        .iter()
        .find_map(|decision| decision.cube_card_reference())
        .expect("an evaluated cube decision");
    for expected in [DecisionAddStatus::Added, DecisionAddStatus::Duplicate] {
        let saved = facade
            .add_decisions_to_deck(first.id, vec![cube.clone()])
            .await
            .unwrap();
        assert_eq!(saved.items[0].status, expected);
        assert!(saved.items[0].card_id.is_some());
    }
}
