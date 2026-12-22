use super::*;
use crate::{
    library::{
        derived::{mark_imported_analysis_rows, mark_native_analysis_rows},
        test_support::{MISSING_GNUBG, OnLibrary},
    },
    match_analysis::{Decision, decision, unavailable_decision},
    model::Position,
    move_assessments::AssessmentSource,
    recurring_mistakes::DecisionSearchQuery,
};
use std::path::Path;

async fn import_fixture(app: &OnLibrary, name: &str) -> Uuid {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    app.facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id
}

async fn saved_hit_set(app: &OnLibrary, match_id: Uuid, analysis: &str) -> Option<String> {
    let analysis = analysis.to_owned();
    app.store()
        .read(move |db| stored_fingerprint(db, match_id, &analysis))
        .await
        .unwrap()
}

#[tokio::test]
async fn same_number_cube_precedes_checker_on_cold_and_warm_numbered_pages() {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let match_id = import_fixture(&app, "xg-rollout.xg").await;
    let analysis = format!("imported:{match_id}");
    let pair = app
        .store()
        .read(move |db| -> DomainResult<Vec<(String, String)>> {
            Ok(db
                .prepare(
                    "SELECT 'imported:' || nd_uuid(id), kind FROM primary_imported_analyses
                     WHERE match_uuid = ?1 AND game_no = 1 AND source_move_no = 2
                     ORDER BY kind DESC",
                )?
                .query_map([Id(match_id)], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    assert_eq!(
        pair.iter()
            .map(|(_, kind)| kind.as_str())
            .collect::<Vec<_>>(),
        ["cube", "checker"]
    );
    let mut total = None;
    for (offset, (expected_id, expected_kind)) in pair.iter().enumerate() {
        let key = analysis.clone();
        app.store()
            .write(move |tx| -> DomainResult<()> {
                tx.execute(
                    "DELETE FROM review_hit_sets WHERE match_id = ?1 AND analysis_id = ?2",
                    params![Id(match_id), key],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(saved_hit_set(&app, match_id, &analysis).await, None);
        let query = ReviewQuery {
            analysis_id: Some(analysis.clone()),
            game_no: Some(1),
            player: Some(0),
            page: Some(offset as i64 + 1),
            limit: Some(1),
            ..Default::default()
        };
        let cold = app
            .facade
            .list_review_decisions(match_id, query.clone())
            .await
            .unwrap();
        assert!(saved_hit_set(&app, match_id, &analysis).await.is_some());
        // A cold scan schedules a rebuild, while a warm page returns directly
        // from the hit set. Check the latter path as well as the facade result.
        let warm = app
            .store()
            .read(move |db| read_review(db, match_id, &query, 1, Some(offset as i64), true))
            .await
            .unwrap();
        assert!(warm.1.is_none());
        let reference = cold.items[0].cube_card_reference();
        if expected_kind == "cube" {
            let reference = reference.expect("evaluated imported cube");
            assert_eq!(
                format!("imported:{}", reference.imported_analysis_id.unwrap()),
                *expected_id
            );
            let deck = app.facade.create_deck("Cube review".into()).await.unwrap();
            let saved = app
                .facade
                .add_decisions_to_deck(deck.id, vec![reference])
                .await
                .unwrap();
            assert_eq!(saved.added, 1, "{saved:?}");
        } else {
            assert!(reference.is_none());
        }
        for page in [cold, warm.0] {
            let [item] = page.items.as_slice() else {
                panic!("expected exactly one decision");
            };
            assert_eq!(item.id, *expected_id);
            assert_eq!(item.decision.kind, *expected_kind);
            assert_eq!(item.decision.decision_no, 2);
            assert!(page.total.unwrap() >= 2);
            assert_eq!(page.total, *total.get_or_insert(page.total));
        }
    }
    app.close().await;
}

async fn opening_positions(app: &OnLibrary, match_id: Uuid) -> Vec<Position> {
    app.store()
        .read(move |db| -> DomainResult<Vec<Position>> {
            Ok(db
                .prepare(&format!(
                    "SELECT {POSITION} FROM positions p
                     WHERE p.match_uuid = ?1 AND p.game_no = 1 ORDER BY p.ply LIMIT 2"
                ))?
                .query_map([Id(match_id)], |row| position(row, 0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap()
}

fn checker(position: &Position) -> Decision {
    let mut saved = decision(
        position.player,
        "checker",
        &position.notation,
        &position.notation,
        Some((0.3, 0.3)),
    );
    saved.checker_no = Some(position.ply);
    saved.dice = Some([position.dice[0], position.dice[1]]);
    saved
}

async fn save_game_review(
    app: &OnLibrary,
    match_id: Uuid,
    decisions: Vec<(Option<Uuid>, Decision)>,
) -> (Uuid, Vec<String>) {
    let job = Uuid::new_v4();
    let ids = app
        .store()
        .write(move |tx| -> DomainResult<Vec<String>> {
            tx.execute(
                "INSERT INTO jobs (id, match_uuid, kind, plies, status, created_at, updated_at,
                    engine_config, engine_snapshot, source_revision, completed_games,
                    total_games, game_no)
                 SELECT ?1, id, 'match', 2, 'completed', 0, 0, '',
                     json_object('engine_id', 'tachiai', 'gnubg_path', ?3), source_revision, 1, 1, 1
                 FROM matches WHERE id = ?2",
                params![Id(job), Id(match_id), MISSING_GNUBG],
            )?;
            tx.execute(
                "INSERT INTO match_analysis_games (job_id, game_no, summary)
                 VALUES (?1, 1, '{\"completed_games\":1,\"total_games\":1}')",
                [Id(job)],
            )?;
            let mut ids = Vec::new();
            for (index, (position_id, mut decision)) in decisions.into_iter().enumerate() {
                decision.decision_no = index as i32 + 1;
                let id: i64 = tx.query_row(
                    "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player,
                         kind, equity_loss, data) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7)
                     RETURNING id",
                    params![
                        Id(job),
                        position_id.map(Id),
                        decision.decision_no,
                        decision.player,
                        decision.kind,
                        decision.equity_loss,
                        Json(&decision)
                    ],
                    |row| row.get(0),
                )?;
                ids.push(format!("native:{id}"));
            }
            mark_native_analysis_rows(tx, &[job])?;
            Ok(ids)
        })
        .await
        .unwrap();
    (job, ids)
}

#[tokio::test]
async fn selected_native_xg_review_only_returns_its_checkpointed_decisions() {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let match_id = import_fixture(&app, "WC2014.xg").await;
    let positions = opening_positions(&app, match_id).await;
    assert_eq!(positions.len(), 2);
    let native = positions
        .iter()
        .map(|position| (Some(position.id), checker(position)))
        .collect();
    let (job, expected) = save_game_review(&app, match_id, native).await;
    let key = format!("job:{job}");
    let imported_key = format!("imported:{match_id}");
    let imported = app
        .facade
        .list_review_decisions(
            match_id,
            ReviewQuery {
                analysis_id: Some(imported_key.clone()),
                game_no: Some(1),
                page: Some(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(imported.total.unwrap() > expected.len() as i64);
    assert!(
        imported
            .items
            .iter()
            .all(|item| matches!(item.source, AssessmentSource::Imported) && item.job_id.is_none())
    );
    assert!(saved_hit_set(&app, match_id, &imported_key).await.is_some());

    app.facade
        .select_displayed_analysis(match_id, Some(key.clone()))
        .await
        .unwrap();
    let query = ReviewQuery {
        limit: Some(1),
        ..Default::default()
    };
    let mut after = None;
    for id in &expected {
        let page = app
            .facade
            .list_review_decisions(
                match_id,
                ReviewQuery {
                    after,
                    ..query.clone()
                },
            )
            .await
            .unwrap();
        let [item] = page.items.as_slice() else {
            panic!("expected one native decision");
        };
        assert_eq!(&item.id, id);
        assert!(matches!(item.source, AssessmentSource::Native));
        assert_eq!(item.job_id, Some(job));
        after = page.next_cursor;
    }
    assert!(after.is_none());
    assert_eq!(saved_hit_set(&app, match_id, &key).await, None);

    let query = ReviewQuery {
        page: Some(1),
        limit: Some(100),
        ..Default::default()
    };
    for _ in 0..2 {
        let page = app
            .facade
            .list_review_decisions(match_id, query.clone())
            .await
            .unwrap();
        assert_eq!(page.total, Some(expected.len() as i64));
        assert_eq!(
            page.items.iter().map(|item| &item.id).collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );
        assert!(page.items.iter().all(|item| item.job_id == Some(job)));
        assert!(saved_hit_set(&app, match_id, &key).await.is_some());
    }
    app.close().await;
}

#[tokio::test]
async fn numbered_review_rebuilds_hits_after_source_and_analysis_revisions_change() {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let match_id = import_fixture(&app, "WC2014.xg").await;
    let analysis = format!("imported:{match_id}");
    let page = async || {
        app.facade
            .list_review_decisions(
                match_id,
                ReviewQuery {
                    analysis_id: Some(analysis.clone()),
                    game_no: Some(1),
                    page: Some(1),
                    limit: Some(1),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
    };
    let original = page().await;
    let first = &original.items[0];
    let (decision_no, kind) = (first.decision.decision_no, first.decision.kind.clone());
    let original_fingerprint = saved_hit_set(&app, match_id, &analysis).await.unwrap();
    let original_hit = first.id.clone();
    app.store()
        .write(move |tx| -> DomainResult<()> {
            // A stale set may have the wrong membership even if every remaining hit still loads.
            assert_eq!(
                tx.execute("DELETE FROM review_hits WHERE id = ?1", [original_hit])?,
                1
            );
            tx.execute(
                "UPDATE matches SET source_revision = source_revision + 1 WHERE id = ?1",
                [Id(match_id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let rebuilt = page().await;
    assert_eq!(rebuilt.total, original.total);
    assert_eq!(rebuilt.items[0].id, first.id);
    let source_fingerprint = saved_hit_set(&app, match_id, &analysis).await.unwrap();
    assert_ne!(source_fingerprint, original_fingerprint);

    app.store()
        .write(move |tx| -> DomainResult<()> {
            assert!(
                tx.execute(
                    "DELETE FROM imported_analyses WHERE match_uuid = ?1 AND game_no = 1
                     AND source_move_no = ?2 AND kind = ?3",
                    params![Id(match_id), decision_no, kind],
                )? > 0
            );
            mark_imported_analysis_rows(tx, &[match_id])?;
            Ok(())
        })
        .await
        .unwrap();
    let rebuilt = page().await;
    assert_eq!(rebuilt.total, original.total.map(|total| total - 1));
    assert_ne!(rebuilt.items[0].id, first.id);
    assert_ne!(
        saved_hit_set(&app, match_id, &analysis).await.unwrap(),
        source_fingerprint
    );
    app.close().await;
}

#[tokio::test]
async fn an_unavailable_dead_cube_is_visible_but_never_graded_or_indexed() {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let source = tempfile::tempdir().unwrap();
    let path = source.path().join("dead-cube.sgf");
    // The trailer doubles at 0–1 with a live 1-cube. The leader then redoubles
    // with an owned 2-cube at 1–0 in this 3-point match, so the cube is dead.
    std::fs::write(
        &path,
        "(;GM[6]MI[length:3][ws:1][bs:0]PW[Leader]PB[Trailer];W[31hefe];B[double];W[take];B[42qusu];W[double];B[take];W[31mjfe])",
    )
    .unwrap();
    let match_id = app
        .facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let opening = opening_positions(&app, match_id).await;
    let (job, _) = save_game_review(
        &app,
        match_id,
        vec![
            (Some(opening[0].id), checker(&opening[0])),
            (
                None,
                decision(1, "cube", "double", "no double", Some((0.1, 0.3))),
            ),
            (None, decision(0, "cube", "take", "take", Some((0.2, 0.2)))),
            (Some(opening[1].id), checker(&opening[1])),
            (None, unavailable_decision(0, "cube", "double")),
            (None, unavailable_decision(1, "cube", "take")),
        ],
    )
    .await;
    let analysis = format!("job:{job}");
    app.facade
        .select_displayed_analysis(match_id, Some(analysis.clone()))
        .await
        .unwrap();
    let review = async |errors_only| {
        app.facade
            .list_review_decisions(
                match_id,
                ReviewQuery {
                    kind: Some("cube".into()),
                    page: Some(1),
                    errors_only,
                    ..Default::default()
                },
            )
            .await
            .unwrap()
    };
    for _ in 0..2 {
        let errors = review(true).await;
        assert_eq!(errors.total, Some(1));
        assert_eq!(errors.items[0].decision.decision_no, 2);
    }
    let all = review(false).await;
    assert_eq!(all.total, Some(4));
    for (item, expected) in all.items[2..].iter().zip([5, 6]) {
        assert_eq!(item.decision.decision_no, expected);
        assert_eq!(item.decision.evaluation_status, "unavailable");
        assert_eq!(item.decision.played_equity, None);
        assert_eq!(item.decision.best_equity, None);
    }
    // All-decisions review retains the recorded actions. The hit set must
    // never count their placeholders as evaluated decisions.
    let hit_flags = app
        .store()
        .read(move |db| -> DomainResult<Vec<(i32, bool)>> {
            Ok(db
                .prepare(
                    "SELECT decision_no, evaluated FROM review_hits
                     WHERE match_id = ?1 AND analysis_id = ?2 AND NOT checker ORDER BY decision_no",
                )?
                .query_map(params![Id(match_id), analysis], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    assert_eq!(hit_flags, [(2, true), (3, true), (5, false), (6, false)]);

    for (player, kind, live_decision_no) in
        [("Leader", "cube_response", 3), ("Trailer", "cube_offer", 2)]
    {
        let search: DecisionSearchQuery = serde_json::from_value(serde_json::json!({
            "player": player,
            "kind": kind,
            "min_loss": 0.0
        }))
        .unwrap();
        let page = app.facade.search_decisions(search).await.unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0]["reference"]["decision_no"], live_decision_no);
    }
    let indexed = app
        .store()
        .read(move |db| -> DomainResult<Vec<i32>> {
            Ok(db
                .prepare(
                    "SELECT decision_no FROM decision_index WHERE match_id = ?1
                     AND question_kind IN ('cube_offer', 'cube_response') ORDER BY decision_no",
                )?
                .query_map([Id(match_id)], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    assert_eq!(indexed, [2, 3]);
    app.close().await;
}
