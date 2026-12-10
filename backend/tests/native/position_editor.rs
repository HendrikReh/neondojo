use super::open_library;
use neondojo::{domain_error::ErrorKind, position_editor::PositionSetup};
use neondojo_rules::backgammon::ids;

#[tokio::test]
async fn manual_positions_use_standard_ids_and_open_from_saved_positions() {
    let (_directory, _library, facade) = open_library().await;
    let mut setup = PositionSetup {
        player: 1,
        dice: [2, 5],
        length: 7,
        scores: [2, 4],
        cube_value: 2,
        cube_owner: 1,
        ..PositionSetup::default()
    };
    setup.board[6] = 3;
    setup.board[19] = -4;
    setup.board[0] = -1;
    setup.board[25] = 2;

    let saved = facade
        .save_manual_position("Bar entry".into(), setup.clone())
        .await
        .unwrap();
    let position = facade.get_position(saved.id).await.unwrap();
    assert_eq!(position.gnubg_match_id, "UYnqACAAIAAE");
    assert_eq!(position.dice, [5, 2]);
    assert_eq!(
        ids::decode_board(&position.position_id, &position.gnubg_match_id).unwrap(),
        setup.board
    );
    let summary = facade.get_match(saved.match_uuid).await.unwrap();
    assert!(!summary.source_available);
    assert!(summary.manual_position);
    let games = facade.match_games(saved.match_uuid).await.unwrap();
    assert_eq!((games[0].white_score, games[0].black_score), (2, 4));

    let page = facade
        .search_saved_positions(Default::default(), None, None, None)
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].position.id, saved.id);
    assert_eq!(page.items[0].display_name, "Bar entry");

    setup.dice = [5, 2];
    setup.jacoby = false;
    let mut variant = facade.position_setup(saved.id).await.unwrap();
    assert_eq!(variant, setup);
    variant.board[6] -= 1;
    variant.board[5] += 1;
    let edited = facade
        .save_manual_position("Variant".into(), variant)
        .await
        .unwrap();
    assert_ne!(saved.id, edited.id);
    assert_eq!(
        facade.get_position(saved.id).await.unwrap().board,
        setup.board
    );
    assert_ne!(
        facade.get_position(edited.id).await.unwrap().position_id,
        position.position_id
    );
}

#[tokio::test]
async fn invalid_drafts_do_not_save_a_position() {
    let (_directory, _library, facade) = open_library().await;
    let mut setup = PositionSetup {
        board: neondojo_rules::backgammon::initial_board(),
        ..PositionSetup::default()
    };
    setup.dice = [0, 5];
    let invalid_roll = facade
        .save_manual_position("Invalid".into(), setup.clone())
        .await
        .unwrap_err();
    assert_eq!(invalid_roll.kind, ErrorKind::UnprocessableEntity);
    setup.dice = [0, 0];
    setup.board[25] = 1;
    let excess = facade
        .save_manual_position("Invalid".into(), setup)
        .await
        .unwrap_err();
    assert_eq!(excess.kind, ErrorKind::UnprocessableEntity);

    let page = facade
        .search_saved_positions(Default::default(), None, None, None)
        .await
        .unwrap();
    assert!(page.items.is_empty());
}
