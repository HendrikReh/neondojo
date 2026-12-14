use super::open_library;
use neondojo::{
    api::PositionQuery,
    backgammon::{ids, initial_board},
    position_editor::PositionSetup,
    similar_positions::SimilarQuery,
};
use std::path::Path;

#[tokio::test]
async fn unsaved_openings_keep_roll_and_occurrence_and_external_targets_are_read_only() {
    let (_directory, _library, f) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    let id = f.import_match_path(&path, None).await.unwrap().r#match.id;
    let first = f
        .list_positions(PositionQuery {
            match_id: Some(id),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .remove(0);
    assert!(
        f.decision_history(first.clone(), "checker".into())
            .await
            .unwrap()
            .is_none()
    );
    use neondojo::recurring_mistakes::{DecisionSearchQuery, DecisionSearchSort, LossDirection};
    let sorted = f
        .search_decisions_sorted(
            DecisionSearchQuery {
                direction: Some(LossDirection::Asc),
                min_loss: Some(0.),
                limit: Some(100),
                ..Default::default()
            },
            DecisionSearchSort::Dice,
        )
        .await
        .unwrap();
    let dice = sorted
        .items
        .iter()
        .map(|hit| {
            let roll = &hit["position"]["dice"];
            let a = roll[0].as_i64().unwrap();
            let b = roll[1].as_i64().unwrap();
            (a.max(b), a.min(b))
        })
        .collect::<Vec<_>>();
    assert!(dice.len() > 1 && dice.is_sorted());
    let pid = ids::position_id(&initial_board(), 0);
    let all = f
        .similar_occurrences(pid.clone(), None, None)
        .await
        .unwrap();
    assert!(all.items.len() > 1);
    let exact = f
        .similar_occurrences(pid.clone(), Some(first.gnubg_match_id.clone()), None)
        .await
        .unwrap();
    assert!(exact.items.iter().any(|(p, _)| p.id == first.id));
    assert!(
        exact
            .items
            .iter()
            .all(|(p, _)| p.gnubg_match_id == first.gnubg_match_id)
    );
    let setup = f.position_setup(first.id).await.unwrap();
    let hits = f
        .find_similar_setup(
            setup,
            SimilarQuery {
                same_dice: true,
                same_cube: true,
                same_score: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(
        hits.items
            .iter()
            .any(|h| h.position.id == first.id && h.distance == 0)
    );
    assert!(!f.get_position_bookmark(first.id).await.unwrap().saved);
    assert!(
        f.find_similar_setup(PositionSetup::default(), Default::default())
            .await
            .is_err()
    );
    assert!(
        f.similar_occurrences(pid, Some("invalid".into()), None)
            .await
            .is_err()
    );
}
