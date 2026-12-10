use super::open_library;
use neondojo::{
    annotations::{AnnotationKind, AnnotationUpdate, SearchQuery, TagQuery},
    api::PositionQuery,
    databases::LibraryAction,
    domain_error::ErrorKind,
    facade::BackendFacade,
};
use std::path::Path;
use uuid::Uuid;

async fn import_match(facade: &BackendFacade) -> Uuid {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id
}

fn update(tags: &[&str], comment: &str, expected_version: i64) -> AnnotationUpdate {
    AnnotationUpdate {
        tags: tags.iter().map(|tag| (*tag).into()).collect(),
        comment: comment.into(),
        expected_version,
    }
}

#[tokio::test]
async fn annotation_tag_catalog_keeps_unused_tags_out_of_assignment_filters() {
    let (_directory, library, facade) = open_library().await;
    assert!(
        facade
            .annotation_tag_names()
            .await
            .unwrap()
            .contains(&"opening".into())
    );
    assert_eq!(
        facade
            .create_annotation_tag("  ÜBER  ANALYSE  ".into())
            .await
            .unwrap(),
        "über analyse"
    );
    let duplicate = facade
        .create_annotation_tag("Über Analyse".into())
        .await
        .unwrap_err();
    assert_eq!(duplicate.kind, ErrorKind::Conflict);
    let invalid = facade.create_annotation_tag("  ".into()).await.unwrap_err();
    assert_eq!(invalid.kind, ErrorKind::UnprocessableEntity);

    let catalog = facade.annotation_tag_catalog().await.unwrap();
    assert_eq!(
        catalog
            .iter()
            .find(|tag| tag.name == "über analyse")
            .unwrap()
            .uses,
        0
    );
    assert!(
        facade
            .list_tags(TagQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
    facade
        .remove_annotation_tag("opening".into(), 0)
        .await
        .unwrap();
    assert!(
        !facade
            .annotation_tag_names()
            .await
            .unwrap()
            .contains(&"opening".into())
    );
    library.close().await.unwrap();
}

#[tokio::test]
async fn annotation_tag_rename_and_remove_update_match_and_saved_position_annotations() {
    let (_directory, library, facade) = open_library().await;
    let match_id = import_match(&facade).await;
    let position_id = facade
        .list_positions(PositionQuery {
            match_id: Some(match_id),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap()
        .items[0]
        .id;
    facade.bookmark_position(position_id).await.unwrap();

    let targets = [
        (AnnotationKind::Match, match_id, "match comment"),
        (AnnotationKind::Position, position_id, "position comment"),
    ];
    for (kind, id, comment) in targets {
        facade
            .save_annotations(kind, id, update(&["Old Label", "sort before"], comment, 0))
            .await
            .unwrap();
    }
    let catalog = facade.annotation_tag_catalog().await.unwrap();
    assert_eq!(
        catalog
            .iter()
            .find(|tag| tag.name == "old label")
            .unwrap()
            .uses,
        2
    );
    let collision = facade
        .rename_annotation_tag("old label".into(), "opening".into())
        .await
        .unwrap_err();
    assert_eq!(collision.kind, ErrorKind::Conflict);
    assert_eq!(
        facade
            .rename_annotation_tag("OLD LABEL".into(), "  ZEBRA  label ".into())
            .await
            .unwrap(),
        "zebra label"
    );
    for (kind, id, comment) in targets {
        let saved = facade.get_annotations(kind, id).await.unwrap();
        assert_eq!(saved.tags, ["sort before", "zebra label"]);
        assert_eq!(saved.comment, comment);
        assert_eq!(saved.version, 2);
    }
    let stale = facade
        .save_annotations(
            AnnotationKind::Match,
            match_id,
            update(&["old label"], "", 1),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);

    for (query, count) in [
        (
            SearchQuery {
                q: Some("zebra label".into()),
                ..Default::default()
            },
            2,
        ),
        (
            SearchQuery {
                q: Some("old label".into()),
                ..Default::default()
            },
            0,
        ),
        (
            SearchQuery {
                tag: Some("zebra label".into()),
                ..Default::default()
            },
            2,
        ),
    ] {
        assert_eq!(
            facade.search_annotations(query).await.unwrap().items.len(),
            count
        );
    }
    let stale = facade
        .remove_annotation_tag("zebra label".into(), 1)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);
    assert_eq!(
        facade
            .annotation_tag_catalog()
            .await
            .unwrap()
            .into_iter()
            .find(|tag| tag.name == "zebra label")
            .unwrap()
            .uses,
        2
    );

    facade
        .remove_annotation_tag("ZEBRA LABEL".into(), 2)
        .await
        .unwrap();
    for (kind, id, comment) in targets {
        let saved = facade.get_annotations(kind, id).await.unwrap();
        assert_eq!(saved.tags, ["sort before"]);
        assert_eq!(saved.comment, comment);
        assert_eq!(saved.version, 3);
    }
    assert!(
        facade
            .search_annotations(SearchQuery {
                q: Some("zebra label".into()),
                ..Default::default()
            })
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert_eq!(
        facade.list_tags(TagQuery::default()).await.unwrap(),
        ["sort before"]
    );
    let names = facade.annotation_tag_names().await.unwrap();
    assert!(!names.contains(&"old label".into()));
    assert!(!names.contains(&"zebra label".into()));
    library.close().await.unwrap();
}

#[tokio::test]
async fn annotation_tag_catalog_recognizes_bulk_match_tags_after_unassigning_them() {
    let (_directory, library, facade) = open_library().await;
    let match_id = import_match(&facade).await;
    let action = |add_tags, remove_tags| LibraryAction {
        action: "tags".into(),
        match_ids: vec![match_id],
        database_id: None,
        target_database_id: None,
        add_tags,
        remove_tags,
    };
    facade
        .apply_library_action(action(vec!["Bulk  Tag".into()], vec![]))
        .await
        .unwrap();
    assert_eq!(
        facade
            .annotation_tag_catalog()
            .await
            .unwrap()
            .into_iter()
            .find(|tag| tag.name == "bulk tag")
            .unwrap()
            .uses,
        1
    );
    facade
        .apply_library_action(action(vec![], vec!["bulk tag".into()]))
        .await
        .unwrap();
    assert_eq!(
        facade
            .annotation_tag_catalog()
            .await
            .unwrap()
            .into_iter()
            .find(|tag| tag.name == "bulk tag")
            .unwrap()
            .uses,
        0
    );
    library.close().await.unwrap();
}
