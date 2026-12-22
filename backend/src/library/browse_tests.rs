use super::test_support::{MISSING_GNUBG, OnLibrary};
use crate::{
    api::AppState,
    databases::{LibraryQuery, MetadataWrite},
    engine::Engine,
    facade::BackendFacade,
};
use chrono::NaiveDate;
use std::path::PathBuf;
pub(super) fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

const SORTS: [&str; 20] = [
    "id",
    "match_no",
    "created_at",
    "played_at",
    "name",
    "white",
    "black",
    "match_length",
    "tournament",
    "place",
    "play_mode",
    "format",
    "position_count",
    "analysis_status",
    "tags",
    "comment",
    "score",
    "result",
    "white_pr",
    "black_pr",
];

#[tokio::test]
async fn each_sort_pages_through_the_imported_matches_in_order() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let mut ids = std::collections::BTreeSet::new();
    for name in [
        "WC2014.xg",
        "tutorial.bgf",
        "analysis-game1.sgf",
        "xg-rollout.xg",
    ] {
        let response = facade
            .import_match_path(&fixture(name), None)
            .await
            .unwrap();
        ids.insert(response.r#match.id);
    }
    for sort in SORTS {
        for direction in ["asc", "desc"] {
            let all = facade
                .search_matches(sorted(sort, direction, 50))
                .await
                .unwrap();
            let expected: Vec<_> = all.items.iter().map(|m| m.id).collect();
            assert_eq!(
                expected
                    .iter()
                    .copied()
                    .collect::<std::collections::BTreeSet<_>>(),
                ids,
                "{sort} {direction}"
            );
            let mut query = sorted(sort, direction, 1);
            let mut found = Vec::new();
            loop {
                let page = facade.search_matches(query.clone()).await.unwrap();
                found.extend(page.items.iter().map(|m| m.id));
                assert!(
                    found.len() <= ids.len(),
                    "{sort} {direction} repeated a page"
                );
                let Some(next) = page.next_cursor else { break };
                query.after = Some(next);
            }
            assert_eq!(found, expected, "{sort} {direction}");
        }
    }
    library.close().await;
}

fn sorted(sort: &str, direction: &str, limit: i64) -> LibraryQuery {
    LibraryQuery {
        sort: Some(sort.into()),
        direction: Some(direction.into()),
        limit: Some(limit),
        ..LibraryQuery::default()
    }
}

fn metadata(m: &crate::databases::DatabaseMatch) -> MetadataWrite {
    MetadataWrite {
        version: m.version,
        display_name: m.display_name.clone(),
        played_on: m.played_on,
        tournament: m.tournament.clone(),
        round: m.round.clone(),
        place: m.place.clone(),
        result_state: m.result_state.clone(),
        white_score: m.white_score,
        black_score: m.black_score,
    }
}

#[tokio::test]
async fn location_filter_matches_saved_places_case_insensitively_and_literally() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let mut ids = Vec::new();
    for (name, place) in [
        ("tutorial.bgf", "Zürich _ West"),
        ("analysis-game1.sgf", "Zürich A West"),
    ] {
        let id = facade
            .import_match_path(&fixture(name), None)
            .await
            .unwrap()
            .r#match
            .id;
        let current = facade.get_match_metadata(id).await.unwrap();
        facade
            .update_match_metadata(
                id,
                MetadataWrite {
                    place: Some(place.into()),
                    ..metadata(&current)
                },
            )
            .await
            .unwrap();
        ids.push(id);
    }
    let query = serde_json::from_value::<LibraryQuery>(serde_json::json!({
        "place": "ZÜRICH _",
        "page": 1,
    }))
    .unwrap();
    let page = facade.search_matches(query).await.unwrap();
    assert_eq!(page.total, Some(1));
    assert_eq!(page.items[0].id, ids[0]);
    assert_eq!(page.items[0].place.as_deref(), Some("Zürich _ West"));

    let sorted = facade
        .search_matches(sorted("place", "asc", 50))
        .await
        .unwrap();
    assert_eq!(
        sorted.items.iter().map(|row| row.id).collect::<Vec<_>>(),
        ids
    );
    library.close().await;
}

#[tokio::test]
async fn a_new_played_date_drops_the_match_from_the_decision_index() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let imported = facade
        .import_match_path(&fixture("tutorial.bgf"), None)
        .await
        .unwrap();
    let id = imported.r#match.id;
    let indexed = move |db: &rusqlite::Connection| -> anyhow::Result<bool> {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM decision_index_matches WHERE match_id = ?1)",
            [crate::sqlite_store::codec::Id(id)],
            |row| row.get(0),
        )?)
    };
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                 VALUES (?1, 'f', 0)",
                [crate::sqlite_store::codec::Id(id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let current = facade.get_match_metadata(id).await.unwrap();
    let renamed = MetadataWrite {
        display_name: "Renamed".into(),
        ..metadata(&current)
    };
    let current = facade.update_match_metadata(id, renamed).await.unwrap();
    assert!(library.store().read(indexed).await.unwrap());

    let dated = MetadataWrite {
        played_on: NaiveDate::from_ymd_opt(2021, 3, 4).map(Into::into),
        ..metadata(&current)
    };
    facade.update_match_metadata(id, dated).await.unwrap();
    assert!(!library.store().read(indexed).await.unwrap());
    library.close().await;
}

#[tokio::test]
async fn unrated_matches_exclude_completed_whole_match_jobs_without_a_selection() {
    use crate::sqlite_store::codec::Id;
    use rusqlite::params;

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let id = facade
        .import_match_path(&fixture("tutorial.bgf"), None)
        .await
        .unwrap()
        .r#match
        .id;
    let store = library.store();
    let player = store
        .read(move |db| -> anyhow::Result<_> {
            Ok(db.query_row(
            "SELECT profile_id FROM player_match_sides WHERE match_id = ?1 AND side = 0 AND rated",
            [Id(id)],
            |row| row.get::<_, Id>(0),
        )?.0)
        })
        .await
        .unwrap();
    let unrated = async || facade.unrated_match_ids(player, false).await.unwrap();
    assert!(unrated().await.contains(&id));

    let job = uuid::Uuid::new_v4();
    store
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                r#"INSERT INTO jobs (id, match_uuid, kind, plies, status, created_at, updated_at,
                               engine_config, engine_snapshot, source_revision, completed_games,
                               total_games, game_no, result)
             SELECT ?1, id, 'match', 1, 'completed', 0, 0, '', '{}', source_revision, 1, 1, 1,
                    '{"completed_games":1,"total_games":1,"players":[{"unavailable":1}]}'
             FROM matches WHERE id = ?2"#,
                params![Id(job), Id(id)],
            )?;
            tx.execute(
                r#"INSERT INTO match_analysis_games (job_id, game_no, summary)
             VALUES (?1, 1, '{"completed_games":1,"total_games":1}')"#,
                [Id(job)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    assert!(
        unrated().await.contains(&id),
        "a single game does not cover the match"
    );
    store
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE jobs SET game_no = NULL, total_games = 2,
                    result = json_set(result, '$.total_games', 2) WHERE id = ?1",
                [Id(job)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let shown = facade.get_match_metadata(id).await.unwrap();
    assert_eq!(shown.analysis_status.as_deref(), Some("partial"));
    assert_eq!((shown.white_pr, shown.black_pr), (None, None));
    assert!(
        !unrated().await.contains(&id),
        "a finished whole-match job must not be requeued"
    );

    store
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE matches SET source_revision = source_revision + 1 WHERE id = ?1",
                [Id(id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        unrated().await.contains(&id),
        "the job for the old source is stale"
    );
    library.close().await;
}

/// Browse timings and query plans on a real library file, for the numbers a
/// change to the browse SQL reports. The times are facade calls in this
/// process: database execution plus row decoding, without the UI.
/// `NEONDOJO_LIBRARY=<file> cargo test --release -p neondojo --lib library::browse_tests::timings -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to measure"]
async fn timings_on_a_library_file() {
    let path = PathBuf::from(std::env::var("NEONDOJO_LIBRARY").unwrap());
    let library = super::Library::open(path).await.unwrap();
    let state = AppState::on_library(
        library.clone(),
        Engine::new(MISSING_GNUBG.into()),
        crate::match_assessment::AssessmentProvider::unavailable(),
        None,
    )
    .await
    .unwrap();
    let facade = BackendFacade::new(state);
    // Measure the views of this build, not those the file was created with.
    library
        .store()
        .write(|tx| recreate_views(tx))
        .await
        .unwrap();
    let (matches, position_id) = library
        .store()
        .read(|db| -> anyhow::Result<(i64, String)> {
            for sql in [
                "SELECT (SELECT e.analysis_id FROM effective_analysis_selections e
                     WHERE e.match_id = m.id) FROM matches m WHERE m.id = x'00'",
                "SELECT count(*) FROM analysis_catalog_sources c WHERE c.match_id = x'00'",
            ] {
                let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                let rows = plan.query_map([], |row| row.get::<_, String>(3))?;
                println!("{sql}");
                for row in rows {
                    println!("    {}", row?);
                }
            }
            Ok((
                db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?,
                db.query_row(
                    "SELECT position_id FROM positions GROUP BY position_id
                     ORDER BY count(*) DESC LIMIT 1",
                    [],
                    |row| row.get(0),
                )?,
            ))
        })
        .await
        .unwrap();
    println!("{matches} matches");
    let probe = position_id.clone();
    let started = std::time::Instant::now();
    let occurrences: i64 = library
        .store()
        .read(move |db| -> anyhow::Result<i64> {
            Ok(db.query_row(
                "SELECT count(*) FROM positions hit JOIN matches m ON m.id = hit.match_uuid
                 LEFT JOIN play_sessions ps ON ps.library_match_id = m.id
                 WHERE hit.position_id = ?1 AND NOT m.collection_only",
                [probe],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    println!(
        "{occurrences} occurrences of the most frequent position, counted in {:?}",
        started.elapsed()
    );
    println!("SQLite library:");
    measure(&facade, &position_id).await;
    library.close().await.unwrap();
}

/// Time the browse cases of [`timings_on_a_library_file`] on `facade`.
async fn measure(facade: &BackendFacade, position_id: &str) {
    let position_id = position_id.to_owned();
    let cases = [
        ("newest first, 50 rows", sorted("created_at", "desc", 50)),
        ("by name, 50 rows", sorted("name", "asc", 50)),
        ("by white PR, 50 rows", sorted("white_pr", "asc", 50)),
        (
            "by analysis status, 50 rows",
            sorted("analysis_status", "desc", 50),
        ),
        ("by tags, 50 rows", sorted("tags", "asc", 50)),
        (
            "page 3 with total",
            LibraryQuery {
                page: Some(3),
                ..sorted("created_at", "desc", 50)
            },
        ),
        (
            "text search",
            LibraryQuery {
                q: Some("an".into()),
                ..sorted("created_at", "desc", 50)
            },
        ),
        (
            "most frequent position, 50 occurrences",
            LibraryQuery {
                position_id: Some(position_id.clone()),
                ..sorted("occurrence_game", "asc", 50)
            },
        ),
        (
            "most frequent position, 1 occurrence",
            LibraryQuery {
                position_id: Some(position_id.clone()),
                ..sorted("occurrence_game", "asc", 1)
            },
        ),
    ];
    for (name, query) in cases {
        let mut next = Some(query);
        let mut pages = 0;
        let started = std::time::Instant::now();
        let mut first = None;
        while let Some(query) = next.take() {
            let page_started = std::time::Instant::now();
            let page = facade.search_matches(query.clone()).await.unwrap();
            first.get_or_insert(page_started.elapsed());
            pages += 1;
            next = page
                .next_cursor
                .filter(|_| query.page.is_none())
                .map(|after| LibraryQuery {
                    after: Some(after),
                    ..query
                });
            if pages == 3 {
                break;
            }
        }
        println!(
            "{name}: first page {:?}, {pages} pages {:?}",
            first.unwrap(),
            started.elapsed()
        );
    }
    let ids = facade
        .search_matches(sorted("created_at", "desc", 50))
        .await
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    let started = std::time::Instant::now();
    facade.library_analysis_statuses(&ids, None).await.unwrap();
    println!("analysis status of 50 rows: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    facade.get_match_metadata(ids[0]).await.unwrap();
    println!("one match row: {:?}", started.elapsed());
}

pub(super) fn recreate_views(tx: &rusqlite::Connection) -> anyhow::Result<()> {
    let schema = include_str!("schema_v1.sql");
    let views = &schema[schema.find("CREATE VIEW").unwrap()..];
    for name in [
        "virtual_player_sides",
        "player_match_sides",
        "effective_analysis_selections",
        "analysis_catalog_sources",
        "analysis_catalog_imported",
        "analysis_catalog_position_jobs",
        "analysis_catalog_match_jobs",
        "primary_imported_analyses",
    ] {
        tx.execute_batch(&format!("DROP VIEW IF EXISTS {name}"))?;
    }
    tx.execute_batch(views)?;
    Ok(())
}

#[tokio::test]
async fn played_year_round_trips_and_paginates_with_full_dates() {
    use crate::databases::{MatchEdit, MatchEditTarget};

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let older = facade
        .import_match_path(&fixture("tutorial.bgf"), None)
        .await
        .unwrap()
        .r#match
        .id;
    let newer = facade
        .import_match_path(&fixture("WC2014.xg"), None)
        .await
        .unwrap()
        .r#match
        .id;
    for (id, played) in [(older, "1998"), (newer, "1998-06-15")] {
        let row = facade.get_match_metadata(id).await.unwrap();
        let write: MetadataWrite = serde_json::from_value(serde_json::json!({
            "version": row.version, "played_on": played, "result_state": row.result_state
        }))
        .unwrap();
        facade
            .edit_matches(
                vec![MatchEditTarget::from(&row)],
                MatchEdit {
                    played_on: Some(write.played_on),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let row = facade.get_match_metadata(id).await.unwrap();
        assert_eq!(serde_json::to_value(&row).unwrap()["played_on"], played);
    }

    let mut query = sorted("played_at", "asc", 1);
    query.date_from = NaiveDate::from_ymd_opt(1998, 1, 1);
    query.date_to = NaiveDate::from_ymd_opt(1998, 12, 31);
    let first = facade.search_matches(query.clone()).await.unwrap();
    assert_eq!(first.items[0].id, older);
    query.after = Some(first.next_cursor.unwrap());
    let second = facade.search_matches(query.clone()).await.unwrap();
    assert_eq!(second.items[0].id, newer);

    query.after = None;
    query.date_from = NaiveDate::from_ymd_opt(1998, 7, 1);
    let summer = facade.search_matches(query).await.unwrap();
    assert_eq!(summer.items[0].id, older);
    assert!(summer.next_cursor.is_none());

    library.close().await;
}

#[tokio::test]
async fn match_edits_preserve_unselected_fields_and_commit_as_a_batch() {
    use crate::databases::{MatchEdit, MatchEditTarget, MatchTagEdit};
    use crate::domain_error::ErrorKind;

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let first = facade
        .import_match_path(&fixture("tutorial.bgf"), None)
        .await
        .unwrap()
        .r#match
        .id;
    let second = facade
        .import_match_path(&fixture("WC2014.xg"), None)
        .await
        .unwrap()
        .r#match
        .id;
    let first = facade.get_match_metadata(first).await.unwrap();
    let second = facade.get_match_metadata(second).await.unwrap();
    let targets = vec![
        MatchEditTarget::from(&first),
        MatchEditTarget::from(&second),
    ];

    facade
        .edit_matches(
            targets.clone(),
            MatchEdit {
                tournament: Some(Some("Winter Open".into())),
                white_pr: Some(Some(4.5)),
                tags: Some(MatchTagEdit::Modify {
                    add: vec!["To Study".into()],
                    remove: vec![],
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let page = facade
        .search_matches(LibraryQuery {
            tournament: Some("Winter Open".into()),
            tag: Some("to study".into()),
            sort: Some("white_pr".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page.items.len(), 2);
    for row in &page.items {
        let before = if row.id == first.id { &first } else { &second };
        assert_eq!(
            (&row.white, &row.black, row.played_on),
            (&before.white, &before.black, before.played_on)
        );
        assert_eq!(row.white_pr, Some(4.5));
        assert_eq!(row.white_pr_override, Some(4.5));
    }
    let current = facade.get_match_metadata(first.id).await.unwrap();
    let error = facade
        .edit_matches(
            vec![MatchEditTarget::from(&current), targets[1]],
            MatchEdit {
                comment: Some("Should roll back".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict);
    assert_eq!(
        facade.get_match_metadata(first.id).await.unwrap().comment,
        first.comment
    );

    facade
        .edit_matches(
            vec![MatchEditTarget::from(&current)],
            MatchEdit {
                white: Some("Corrected White".into()),
                played_on: Some(None),
                white_pr: Some(None),
                comment: Some("Check the cube.\nReview the opening.".into()),
                tags: Some(MatchTagEdit::Replace(vec!["review".into()])),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let row = facade.get_match_metadata(first.id).await.unwrap();
    assert_eq!(row.white, "Corrected White");
    assert_eq!(row.played_on, None);
    assert_eq!(row.white_pr_override, None);
    assert_eq!(row.tags, vec!["review"]);
    assert_eq!(row.comment, "Check the cube.\nReview the opening.");
    let catalogued = library.store().read(move |db| -> anyhow::Result<bool> {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM match_players mp JOIN player_aliases pa ON pa.id = mp.alias_id
                 WHERE mp.match_id = ?1 AND mp.side = 0 AND pa.name = 'Corrected White')",
            [crate::sqlite_store::codec::Id(row.id)],
            |row| row.get(0),
        )?)
    }).await.unwrap();
    assert!(catalogued);
    library.close().await;
}

#[tokio::test]
async fn wave4_library_filters_coverage_player_ids_luck_and_engine_duel_error_code() {
    use crate::databases::{LibraryActionErrorCode, MatchEdit, MatchEditTarget};
    use crate::engine_matches::ENGINE_DUELS_DATABASE_ID;
    use crate::sqlite_store::codec::Id;

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;

    let xg = facade
        .import_match_path(&fixture("WC2014.xg"), None)
        .await
        .unwrap()
        .r#match;
    let bgf = facade
        .import_match_path(&fixture("tutorial.bgf"), None)
        .await
        .unwrap()
        .r#match;

    // 1. Per-database analyzed_count & unanalyzed_match_ids
    let dbs = facade.list_databases().await.unwrap();
    let unsorted = dbs.iter().find(|d| d.is_default).expect("default db");
    assert_eq!(unsorted.match_count, 2);
    assert_eq!(unsorted.analyzed_count, 1);

    let unanalyzed = facade
        .unanalyzed_match_ids(Some(unsorted.id))
        .await
        .unwrap();
    assert_eq!(unanalyzed, vec![bgf.id]);
    let all_unanalyzed = facade.unanalyzed_match_ids(None).await.unwrap();
    assert_eq!(all_unanalyzed, vec![bgf.id]);

    // 2. Exact player IDs & match_luck projection
    let xg_row = facade.get_match_metadata(xg.id).await.unwrap();
    assert!(xg_row.white_player_id.is_some());
    assert!(xg_row.black_player_id.is_some());
    assert_eq!(xg_row.white_net_luck, None);
    assert_eq!(xg_row.black_net_luck, None);

    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            let rev: i64 = tx.query_row(
                "SELECT source_revision FROM matches WHERE id = ?1",
                [Id(xg.id)],
                |row| row.get(0),
            )?;
            tx.execute(
                "INSERT INTO match_luck (match_id, source_revision, method, engine_fingerprint,
                     white_rolls, black_rolls, skipped_rolls, white_luck, black_luck, computed_at, games)
                 VALUES (?1, ?2, 'm', 'fp', 10, 10, 0, 1.75, -0.5, 1, '[]')",
                rusqlite::params![Id(xg.id), rev],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let xg_with_luck = facade.get_match_metadata(xg.id).await.unwrap();
    assert_eq!(xg_with_luck.white_net_luck, Some(2.25));
    assert_eq!(xg_with_luck.black_net_luck, Some(-2.25));

    let position_id: String = library
        .store()
        .read(move |db| -> anyhow::Result<_> {
            Ok(db.query_row(
                "SELECT position_id FROM positions WHERE match_uuid=?1 LIMIT 1",
                [Id(bgf.id)],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    for sort in ["occurrence_database", "occurrence_game", "occurrence_move"] {
        let page = facade
            .search_matches(LibraryQuery {
                position_id: Some(position_id.clone()),
                analysis_status: Some("none".into()),
                ..sorted(sort, "asc", 1)
            })
            .await
            .unwrap();
        assert_eq!(page.items[0].id, bgf.id);
    }

    // 3. LibraryQuery analysis_status, format, has_warnings, and pr_min/pr_max filters
    let unanalyzed_page = facade
        .search_matches(LibraryQuery {
            analysis_status: Some("none".into()),
            page: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(unanalyzed_page.total, Some(1));
    assert_eq!(unanalyzed_page.items.len(), 1);
    assert_eq!(unanalyzed_page.items[0].id, bgf.id);

    let imported_page = facade
        .search_matches(LibraryQuery {
            analysis_status: Some("imported".into()),
            page: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(imported_page.total, Some(1));
    assert_eq!(imported_page.items[0].id, xg.id);

    let format_page = facade
        .search_matches(LibraryQuery {
            format: Some("BGF".into()),
            page: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(format_page.total, Some(1));
    assert_eq!(format_page.items[0].id, bgf.id);

    let no_warn_page = facade
        .search_matches(LibraryQuery {
            has_warnings: Some(false),
            page: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(no_warn_page.total.unwrap_or(0) >= 1);

    // Set PR override on bgf to test pr_min / pr_max filter
    let bgf_row = facade.get_match_metadata(bgf.id).await.unwrap();
    facade
        .edit_matches(
            vec![MatchEditTarget::from(&bgf_row)],
            MatchEdit {
                white_pr: Some(Some(9.25)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let high_pr = facade
        .search_matches(LibraryQuery {
            pr_min: Some(8.0),
            pr_max: Some(10.0),
            page: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(high_pr.total, Some(1));
    assert_eq!(high_pr.items[0].id, bgf.id);

    // 4. Engine Duels copy/move structured error code + delete allowed
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE matches SET database_id = ?2 WHERE id = ?1",
                rusqlite::params![Id(bgf.id), Id(ENGINE_DUELS_DATABASE_ID)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let copy_resp = facade
        .copy_matches(vec![bgf.id], Some(ENGINE_DUELS_DATABASE_ID), unsorted.id)
        .await
        .unwrap();
    assert_eq!(copy_resp.results[0].status, "invalid");
    assert_eq!(
        copy_resp.results[0].error_code,
        Some(LibraryActionErrorCode::EngineDuelMatch)
    );

    let move_resp = facade
        .move_matches(vec![bgf.id], Some(ENGINE_DUELS_DATABASE_ID), unsorted.id)
        .await
        .unwrap();
    assert_eq!(move_resp.results[0].status, "invalid");
    assert_eq!(
        move_resp.results[0].error_code,
        Some(LibraryActionErrorCode::EngineDuelMatch)
    );

    let del_resp = facade
        .delete_matches(vec![bgf.id], Some(ENGINE_DUELS_DATABASE_ID))
        .await
        .unwrap();
    assert_eq!(del_resp.results[0].status, "deleted");

    library.close().await;
}

#[tokio::test]
async fn wave4_saved_library_filters_crud_and_isolation() {
    use crate::databases::{CreateLibraryFilter, LibraryFilterDefinition, UpdateLibraryFilter};
    use crate::position_browser::{
        CreateDecisionSearch, CreatePositionFilter, DecisionFilterDefinition,
        PositionFilterDefinition,
    };
    use crate::recurring_mistakes::DecisionSearchQuery;

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;

    // Seed one filter of each scope: positions, decisions, library
    let pos_filter = facade
        .save_position_search(CreatePositionFilter {
            name: "Saved Pos View".into(),
            definition: PositionFilterDefinition {
                schema_version: 1,
                ..Default::default()
            },
        })
        .await
        .unwrap();
    let dec_filter = facade
        .save_decision_search(CreateDecisionSearch {
            name: "Saved Decision View".into(),
            definition: DecisionFilterDefinition::from_query(DecisionSearchQuery::default(), None),
        })
        .await
        .unwrap();
    let lib_filter = facade
        .save_library_filter(CreateLibraryFilter {
            name: "High PR Unanalyzed".into(),
            definition: LibraryFilterDefinition::from_query(LibraryQuery {
                analysis_status: Some("none".into()),
                pr_min: Some(8.0),
                ..Default::default()
            }),
        })
        .await
        .unwrap();

    for (id, version) in [
        (lib_filter.id, lib_filter.version),
        (pos_filter.id, pos_filter.version),
    ] {
        assert!(
            facade
                .delete_saved_decision_search(id, version)
                .await
                .is_err()
        );
    }
    for (id, version) in [
        (lib_filter.id, lib_filter.version),
        (dec_filter.id, dec_filter.version),
    ] {
        assert!(facade.delete_saved_search(id, version).await.is_err());
        assert!(
            facade
                .update_saved_search(
                    id,
                    crate::position_browser::UpdatePositionFilter {
                        name: "Wrong scope".into(),
                        definition: pos_filter.definition.clone(),
                        expected_version: version,
                    }
                )
                .await
                .is_err()
        );
    }

    // Isolation check across all 3 scopes
    let lib_list = facade.list_saved_library_filters().await.unwrap();
    assert_eq!(lib_list.len(), 1);
    assert_eq!(lib_list[0].id, lib_filter.id);
    assert_eq!(
        lib_list[0].definition.query.analysis_status.as_deref(),
        Some("none")
    );
    assert_eq!(lib_list[0].definition.query.pr_min, Some(8.0));

    let pos_list = facade.list_saved_searches().await.unwrap();
    assert_eq!(pos_list.len(), 1);
    assert_eq!(pos_list[0].id, pos_filter.id);

    let dec_list = facade.list_saved_decision_searches().await.unwrap();
    assert_eq!(dec_list.len(), 1);
    assert_eq!(dec_list[0].id, dec_filter.id);

    // Update library filter
    let updated = facade
        .update_library_filter(
            lib_filter.id,
            UpdateLibraryFilter {
                name: "High PR Matches".into(),
                definition: LibraryFilterDefinition::from_query(LibraryQuery {
                    pr_min: Some(7.5),
                    ..Default::default()
                }),
                expected_version: lib_filter.version,
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.name, "High PR Matches");
    assert_eq!(updated.version, lib_filter.version + 1);

    // Refuses deleting a non-library filter via delete_library_filter
    assert!(
        facade
            .delete_library_filter(pos_filter.id, pos_filter.version)
            .await
            .is_err()
    );

    // Delete library filter cleanly
    facade
        .delete_library_filter(updated.id, updated.version)
        .await
        .unwrap();
    assert!(
        facade
            .list_saved_library_filters()
            .await
            .unwrap()
            .is_empty()
    );

    library.close().await;
}

/// The three kinds of saved filter share one table and the same rules and
/// errors, whichever facade methods reach them.
#[tokio::test]
async fn saved_filters_of_every_kind_follow_the_same_rules() {
    use crate::databases::{CreateLibraryFilter, LibraryFilterDefinition, UpdateLibraryFilter};
    use crate::domain_error::{DomainError, ErrorKind};
    use crate::position_browser::{
        CreateDecisionSearch, CreatePositionFilter, DecisionFilterDefinition,
        PositionFilterDefinition, UpdateDecisionSearch, UpdatePositionFilter,
    };
    use crate::recurring_mistakes::DecisionSearchQuery;
    use uuid::Uuid;

    fn refused<T>(result: Result<T, DomainError>) -> (ErrorKind, String) {
        let error = result.err().expect("the change is refused");
        (error.kind, error.body.error)
    }
    fn position(database_id: Option<Uuid>) -> PositionFilterDefinition {
        PositionFilterDefinition {
            database_id,
            ..Default::default()
        }
    }
    fn decision(database_id: Option<Uuid>) -> DecisionFilterDefinition {
        let query = DecisionSearchQuery {
            database_id,
            ..Default::default()
        };
        DecisionFilterDefinition::from_query(query, None)
    }
    fn matches(database_id: Option<Uuid>) -> LibraryFilterDefinition {
        LibraryFilterDefinition::from_query(LibraryQuery {
            database_id,
            ..Default::default()
        })
    }
    let duplicate = (
        ErrorKind::Conflict,
        "A position filter with this name already exists".to_owned(),
    );
    let stale = |action| {
        (
            ErrorKind::Conflict,
            format!("Position filter was changed; reload before {action}"),
        )
    };
    let missing = (ErrorKind::NotFound, "Not found".to_owned());
    let invalid = |message: &str| (ErrorKind::UnprocessableEntity, message.to_owned());

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;

    macro_rules! check {
        ($definition:ident, $create:ident, $update:ident, $list:ident, $save:ident, $change:ident, $delete:ident, $others:expr) => {{
            let create = |name: &str, database| {
                facade.$save($create {
                    name: name.into(),
                    definition: $definition(database),
                })
            };
            let change = |id, name: &str, database, expected_version| {
                facade.$change(
                    id,
                    $update {
                        name: name.into(),
                        definition: $definition(database),
                        expected_version,
                    },
                )
            };
            let kind = stringify!($definition);
            let first = create(&format!(" {kind} b "), None).await.unwrap();
            assert_eq!(
                (first.name.as_str(), first.version, first.database_missing),
                (format!("{kind} b").as_str(), 1, false)
            );
            let second = create(&format!("{kind} A"), None).await.unwrap();
            let listed = facade.$list().await.unwrap();
            assert_eq!(
                listed.iter().map(|f| f.id).collect::<Vec<_>>(),
                [second.id, first.id]
            );

            // Names are unique without regard to case, across all kinds.
            for name in [format!("{kind} a"), "TAKEN".to_owned()] {
                assert_eq!(refused(create(&name, None).await), duplicate);
                assert_eq!(refused(change(first.id, &name, None, 1).await), duplicate);
            }
            assert_eq!(
                refused(create(" ", None).await),
                invalid("Filter name must be 1–120 characters without control characters")
            );

            let gone = Some(Uuid::new_v4());
            let no_database = invalid(
                "The filter's database no longer exists; choose an existing database explicitly",
            );
            assert_eq!(refused(create("new", gone).await), no_database);
            assert_eq!(refused(change(first.id, "new", gone, 1).await), no_database);

            let changed = change(first.id, &format!("{kind} c"), None, 1)
                .await
                .unwrap();
            assert_eq!((changed.id, changed.version), (first.id, 2));
            assert_eq!(changed.created_at, first.created_at);
            assert_eq!(
                refused(change(first.id, "new", None, 1).await),
                stale("saving")
            );
            assert_eq!(
                refused(facade.$delete(first.id, 1).await),
                stale("deleting")
            );
            let version = invalid("expected_version must be positive");
            assert_eq!(refused(change(first.id, "new", None, 0).await), version);
            assert_eq!(refused(facade.$delete(first.id, 0).await), version);

            // Filters of another kind are as absent as unknown ones.
            for id in $others.into_iter().chain([Uuid::new_v4()]) {
                assert_eq!(refused(change(id, "new", None, 1).await), missing);
                assert_eq!(refused(facade.$delete(id, 1).await), missing);
            }
            facade.$delete(first.id, 2).await.unwrap();
            assert_eq!(refused(facade.$delete(first.id, 2).await), missing);
            second.id
        }};
    }
    let taken = facade
        .save_position_search(CreatePositionFilter {
            name: "Taken".into(),
            definition: position(None),
        })
        .await
        .unwrap();
    let search = check!(
        decision,
        CreateDecisionSearch,
        UpdateDecisionSearch,
        list_saved_decision_searches,
        save_decision_search,
        update_saved_decision_search,
        delete_saved_decision_search,
        [taken.id]
    );
    let smart = check!(
        matches,
        CreateLibraryFilter,
        UpdateLibraryFilter,
        list_saved_library_filters,
        save_library_filter,
        update_library_filter,
        delete_library_filter,
        [taken.id, search]
    );
    facade.delete_saved_search(taken.id, 1).await.unwrap();
    facade
        .save_decision_search(CreateDecisionSearch {
            name: "Taken".into(),
            definition: decision(None),
        })
        .await
        .unwrap();
    check!(
        position,
        CreatePositionFilter,
        UpdatePositionFilter,
        list_saved_searches,
        save_position_search,
        update_saved_search,
        delete_saved_search,
        [search, smart]
    );

    // Four filters are left. The limit counts all kinds together.
    for n in 4..200 {
        facade
            .save_position_search(CreatePositionFilter {
                name: format!("Filter {n}"),
                definition: position(None),
            })
            .await
            .unwrap();
    }
    let full = invalid("At most 200 saved position filters are supported");
    let name = || "One too many".to_owned();
    let input = CreatePositionFilter {
        name: name(),
        definition: position(None),
    };
    assert_eq!(refused(facade.save_position_search(input).await), full);
    let input = CreateDecisionSearch {
        name: name(),
        definition: decision(None),
    };
    assert_eq!(refused(facade.save_decision_search(input).await), full);
    let input = CreateLibraryFilter {
        name: name(),
        definition: matches(None),
    };
    assert_eq!(refused(facade.save_library_filter(input).await), full);

    library.close().await;
}
