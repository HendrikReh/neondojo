use super::open_library;
use neondojo::databases::{
    LibraryQuery, LibraryRefinements, MatchEdit, MatchEditTarget, MatchTagEdit, ReviewState,
};
use std::path::Path;

#[tokio::test]
async fn queue_filters_counts_and_bulk_scope_follow_the_same_matches() {
    let (_directory, _library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let row = facade.get_match_metadata(id).await.unwrap();
    assert_eq!(row.review_state, ReviewState::New);
    let databases = facade.list_databases().await.unwrap();
    assert_eq!(
        databases
            .iter()
            .find(|db| db.id == row.database_id)
            .unwrap()
            .eligible_count,
        1
    );
    let target = MatchEditTarget::from(&row);
    let edit = MatchEdit {
        review_state: Some(ReviewState::Revisit),
        tags: Some(MatchTagEdit::Replace(vec!["race".into()])),
        comment: Some("50% _test".into()),
        white_pr: Some(Some(9.5)),
        black_pr: Some(Some(3.0)),
        ..Default::default()
    };
    facade
        .edit_matches(vec![target], edit.clone())
        .await
        .unwrap();
    assert!(facade.edit_matches(vec![target], edit).await.is_err());
    let mut query = LibraryQuery {
        page: Some(1),
        limit: Some(1),
        tag: Some("race".into()),
        comment: Some("% _".into()),
        sort: Some("analysis_status".into()),
        refinements: LibraryRefinements {
            recent_days: Some(7),
            review: Some(ReviewState::Revisit),
            ..Default::default()
        },
        ..Default::default()
    };
    let page = facade.search_matches(query.clone()).await.unwrap();
    assert_eq!(page.total, Some(1));
    assert_eq!(page.items[0].review_state, ReviewState::Revisit);
    assert_eq!(
        facade.filtered_analysis_ids(query.clone()).await.unwrap(),
        vec![id]
    );
    let insights = facade.library_insights(query.clone()).await.unwrap();
    assert_eq!(insights.total, 1);
    assert_eq!(insights.months[0].1, 1);
    query.player_id = Some(row.white_player_id.unwrap());
    query.pr_min = Some(8.);
    assert_eq!(
        facade.library_insights(query.clone()).await.unwrap().total,
        1
    );
    query.player_id = Some(row.black_player_id.unwrap());
    assert!(
        facade
            .filtered_analysis_ids(query.clone())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        facade.search_matches(query.clone()).await.unwrap().total,
        Some(0)
    );
    let target = MatchEditTarget::from(&page.items[0]);
    facade
        .edit_matches(
            vec![target],
            MatchEdit {
                review_state: Some(ReviewState::New),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let row = facade.get_match_metadata(id).await.unwrap();
    assert_eq!(row.review_state, ReviewState::New);
    assert_eq!(row.comment, "50% _test");
    assert_eq!(row.tags, ["race"]);
    assert_eq!(row.white_pr_override, Some(9.5));
}

#[tokio::test]
async fn relative_results_and_queue_counts_respect_sides_and_source_revision() {
    let (_directory, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let row = facade.get_match_metadata(id).await.unwrap();
    let target = MatchEditTarget::from(&row);
    let edit = MatchEdit {
        result_state: Some("completed".into()),
        white_score: Some(Some(7)),
        black_score: Some(Some(3)),
        ..Default::default()
    };
    facade.edit_matches(vec![target], edit).await.unwrap();
    for (profile, result, expected) in [
        (row.white_player_id, "player_won", 1),
        (row.white_player_id, "player_lost", 0),
        (row.black_player_id, "player_won", 0),
        (row.black_player_id, "player_lost", 1),
    ] {
        let query = LibraryQuery {
            player_id: profile,
            result: Some(result.into()),
            page: Some(1),
            ..Default::default()
        };
        assert_eq!(
            facade.search_matches(query.clone()).await.unwrap().total,
            Some(expected)
        );
        assert_eq!(
            facade.library_insights(query).await.unwrap().total,
            expected
        );
    }
    let invalid = LibraryQuery {
        result: Some("player_won".into()),
        ..Default::default()
    };
    assert!(facade.search_matches(invalid).await.is_err());
    let check = async |expected: i64| {
        let db = facade
            .list_databases()
            .await
            .unwrap()
            .into_iter()
            .find(|db| db.id == row.database_id)
            .unwrap();
        assert_eq!(db.eligible_count, expected);
        assert_eq!(
            facade
                .unanalyzed_match_ids(Some(row.database_id))
                .await
                .unwrap()
                .len() as i64,
            expected
        );
    };
    check(1).await;
    library.store().write(|tx|->anyhow::Result<()>{
        tx.execute("INSERT INTO jobs(id,match_uuid,kind,plies,status,created_at,updated_at,engine_config,engine_snapshot,source_revision)
            SELECT randomblob(16),id,'match',3,'queued',1,1,'cfg','{}',source_revision FROM matches",[])?;
        Ok(())
    }).await.unwrap();
    check(0).await;
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute("UPDATE jobs SET status='running'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    check(0).await;
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute("UPDATE jobs SET status='failed'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    check(1).await;
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET status='completed',source_revision=source_revision+1",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    check(1).await;
}
