use super::open_library;
use neondojo::{
    annotations::{AnnotationKind, AnnotationUpdate, SearchQuery},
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

async fn tag_names(facade: &BackendFacade) -> Vec<String> {
    let catalog = facade.annotation_tag_catalog().await.unwrap();
    catalog.into_iter().map(|tag| tag.name).collect()
}

#[tokio::test]
async fn annotation_tag_catalog_keeps_unused_tags_out_of_assignment_filters() {
    let (_directory, library, facade) = open_library().await;
    assert!(tag_names(&facade).await.contains(&"opening".into()));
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
    assert!(catalog.iter().all(|tag| tag.uses == 0));
    facade
        .remove_annotation_tag("opening".into(), 0)
        .await
        .unwrap();
    assert!(!tag_names(&facade).await.contains(&"opening".into()));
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
    let used: Vec<_> = facade
        .annotation_tag_catalog()
        .await
        .unwrap()
        .into_iter()
        .filter(|tag| tag.uses > 0)
        .map(|tag| tag.name)
        .collect();
    assert_eq!(used, ["sort before"]);
    let names = tag_names(&facade).await;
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

#[tokio::test]
async fn annotation_tag_color_is_shared_and_survives_rename() {
    use neondojo::annotations::AnnotationTagColor;

    let (_directory, library, facade) = open_library().await;
    let id = import_match(&facade).await;
    let original = facade
        .save_annotations(AnnotationKind::Match, id, update(&["opening"], "study", 0))
        .await
        .unwrap();

    facade
        .set_annotation_tag_color(" OPENING ".into(), Some(AnnotationTagColor::Blue))
        .await
        .unwrap();
    let unchanged = facade
        .get_annotations(AnnotationKind::Match, id)
        .await
        .unwrap();
    assert_eq!(
        (unchanged.tags, unchanged.version),
        (original.tags, original.version)
    );

    facade
        .rename_annotation_tag("opening".into(), "opening review".into())
        .await
        .unwrap();
    let tag = facade
        .annotation_tag_catalog()
        .await
        .unwrap()
        .into_iter()
        .find(|tag| tag.name == "opening review")
        .unwrap();
    assert_eq!((tag.uses, tag.color), (1, Some(AnnotationTagColor::Blue)));
    let styles = facade.annotation_tag_styles().await.unwrap();
    assert!(
        styles
            .iter()
            .any(|style| style.name == tag.name && style.color == tag.color)
    );

    facade
        .set_annotation_tag_color(tag.name.clone(), None)
        .await
        .unwrap();
    let styles = facade.annotation_tag_styles().await.unwrap();
    assert!(
        styles
            .iter()
            .any(|style| style.name == tag.name && style.color.is_none())
    );
    library.close().await.unwrap();
}
