use super::open_library;
use neondojo::{
    databases::{DatabaseWrite, LibraryQuery},
    domain_error::ErrorKind,
    player_directory::{PlayerMerge, PlayerNameWrite, PlayerQuery},
};
use uuid::Uuid;

#[tokio::test]
async fn common_decisions_never_substitute_aggregate_ratings_for_missing_evidence()
-> anyhow::Result<()> {
    use neondojo::player_directory::{CommonDecisions, PlayerRatingPoint, compare_ratings};
    let (_dir, library, facade) = open_library().await;
    let id = Uuid::new_v4();
    let history = ["A", "B"].map(|profile| PlayerRatingPoint {
        match_id: id,
        profile: profile.to_owned(),
        decisions: 3,
        value: 25.,
        date: chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().into(),
        checker_value: None,
        cube_value: None,
        contribution: Default::default(),
    });
    let names = history.iter().map(|p| p.profile.clone()).collect();
    assert_eq!(compare_ratings(&history, &names).match_ids, [id]);
    let request = CommonDecisions::new(&history, &names);
    let group = facade.compare_common_decisions(request).await?;
    assert!(group.match_ids.is_empty() && group.ratings.is_empty());
    assert_eq!(group.skipped_sides, 1);
    library.close().await?;
    Ok(())
}

#[tokio::test]
async fn match_export_preserves_sort_and_side_across_pages() -> anyhow::Result<()> {
    let (_dir, library, facade) = open_library().await;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/game-results-match.sgf");
    let original = facade.import_match_path(&path, None).await?.r#match.id;
    let page = facade.list_players(PlayerQuery::default()).await?;
    let [a, b] = page.items.as_slice() else {
        panic!("expected two opponents")
    };
    let mut ids = vec![original];
    for name in ["League", "Training"] {
        let target = facade
            .create_database(DatabaseWrite {
                name: name.into(),
                description: String::new(),
                version: None,
            })
            .await?
            .id;
        let copy = facade.copy_matches(vec![original], None, target).await?;
        ids.push(copy.results[0].created_id.unwrap());
    }
    let mut group = LibraryQuery {
        player_id: Some(a.profile.id),
        comparison_match_ids: Some(vec![ids[0], ids[2]]),
        sort: Some("match_no".into()),
        direction: Some("asc".into()),
        page: Some(2),
        limit: Some(1),
        ..Default::default()
    };
    let page = facade.search_matches(group.clone()).await?;
    assert_eq!(page.total, Some(2));
    assert_eq!(page.items[0].id, ids[2]);
    let (tx, rx) = std::sync::mpsc::channel();
    facade
        .visit_player_matches(group.clone(), move |row| {
            tx.send(row.id).unwrap();
            Ok(())
        })
        .await?;
    assert_eq!(rx.into_iter().collect::<Vec<_>>(), [ids[0], ids[2]]);
    group.comparison_match_ids = Some(vec![]);
    group.page = Some(1);
    assert_eq!(facade.search_matches(group).await?.total, Some(0));

    for direction in ["asc", "desc"] {
        let (tx, rx) = std::sync::mpsc::channel();
        facade
            .visit_player_matches(
                LibraryQuery {
                    player_id: Some(a.profile.id),
                    page: Some(2),
                    limit: Some(1),
                    sort: Some("match_no".into()),
                    direction: Some(direction.into()),
                    ..Default::default()
                },
                move |row| {
                    tx.send(row).unwrap();
                    Ok(())
                },
            )
            .await?;
        let rows = rx.into_iter().collect::<Vec<_>>();
        assert_eq!(rows.iter().map(|row| row.id).collect::<Vec<_>>(), ids);
        for row in rows {
            assert_eq!(row.opponent_player_id, Some(b.profile.id));
            assert_eq!(row.player_sides.as_ref().unwrap().len(), 1);
        }
        ids.reverse();
    }
    library.close().await?;
    Ok(())
}

#[tokio::test]
async fn merge_preview_counts_a_shared_match_once_and_preserves_revision_checks()
-> anyhow::Result<()> {
    let (_dir, library, facade) = open_library().await;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/game-results-match.sgf");
    facade.import_match_path(&path, None).await?;
    let page = facade.list_players(PlayerQuery::default()).await?;
    let [a, b] = page.items.as_slice() else {
        panic!("expected two opponents")
    };
    let (a, b) = (a.profile.id, b.profile.id);
    let entries = facade
        .player_directory_entries(vec![b, Uuid::new_v4(), a])
        .await?;
    assert_eq!(
        entries.iter().map(|item| item.id).collect::<Vec<_>>(),
        [b, a]
    );
    assert!(entries[0].last_active.is_some());
    let preview = facade.preview_player_merge(a, b).await?;
    assert_eq!(preview.distinct_matches, 1);
    assert_eq!(preview.source.aliases.len(), 1);
    assert_eq!(preview.target.aliases.len(), 1);
    assert!(facade.preview_player_merge(a, a).await.is_err());
    let merge = PlayerMerge {
        source_id: b,
        source_version: preview.source.profile.version,
        version: preview.target.profile.version,
    };
    facade
        .update_player(
            b,
            PlayerNameWrite {
                first_name: "Renamed".into(),
                last_name: String::new(),
                version: merge.source_version,
            },
        )
        .await?;
    assert_eq!(
        facade.merge_players(a, merge).await.unwrap_err().kind,
        ErrorKind::Conflict
    );
    assert_eq!(
        facade.confirm_player_merge(preview).await.unwrap_err().kind,
        ErrorKind::Conflict
    );
    let fresh = facade.preview_player_merge(a, b).await?;
    assert_eq!(fresh.source.profile.display_name, "Renamed");
    let mut changed_membership = fresh.clone();
    changed_membership.distinct_matches += 1;
    assert_eq!(
        facade
            .confirm_player_merge(changed_membership)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::Conflict
    );
    let merged = facade.confirm_player_merge(fresh.clone()).await?;
    assert_eq!(merged.profile.match_count, fresh.distinct_matches);
    assert_eq!(merged.aliases.len(), 2);
    assert_eq!(facade.player_directory_entries(vec![a, b]).await?.len(), 1);
    library.close().await?;
    Ok(())
}
