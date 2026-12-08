use super::test_support::{MISSING_GNUBG, OnLibrary};
use crate::{
    annotations::{AnnotationKind, SearchQuery},
    databases::{DatabaseWrite, LibraryQuery, MetadataWrite},
    decision_library::{DecisionLibrary, ReviewKind},
    domain_error::ErrorKind,
    position_browser::PositionFilterDefinition,
    position_retention::COLLECTION_DATABASE_ID,
    practice::evaluation::{CubeOfferAction, PracticeAnswer},
    sqlite_store::codec::Id,
};
use anyhow::{Context, Result};
use chrono::NaiveDate;
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

fn wc2014() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg")
}

fn xg_rollout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/xg-rollout.xg")
}

#[tokio::test]
async fn imports_standalone_matches_details_notes_saved_positions_retained_hosts_and_practice()
-> Result<()> {
    // 1. Build a real Standalone SQLite library populated through DecisionLibrary APIs.
    let standalone_dir = tempfile::tempdir()?;
    let standalone_path = standalone_dir.path().join("standalone.sqlite3");
    let standalone_backup = standalone_dir.path().join("standalone.neondojo-sqlite");
    let standalone = Arc::new(DecisionLibrary::sqlite(standalone_path.clone()).await?);

    // Full match #1: WC2014 with edited match details, checker note, cube note,
    // bookmarked checker position, bookmarked cube move (skipped on main), and practice attempt.
    let wc_id = standalone.import(wc2014()).await?.played.match_uuid;
    let checker = standalone.decision(wc_id, 150).await?;
    let position = checker
        .checker
        .as_ref()
        .context("WC2014 checker position")?;
    let checker_target = (position.game_no, position.ply);
    assert!(checker_target.0 > 1 && checker_target.1 > 1);
    let cube = standalone
        .event(checker.neighbors.next_cube.context("WC2014 cube action")?)
        .await?;
    let cube_target = (cube.played.game_no, cube.played.move_no);
    assert!(cube_target.1 > 1);
    standalone.save(&checker, "WC checker note".into()).await?;
    standalone.save(&cube, "WC cube note".into()).await?;
    standalone.set_saved(&checker, true).await?;
    standalone.set_saved(&cube, true).await?;

    let mut edit = standalone.match_details(wc_id).await?;
    edit.display_name = "WC2014 Final".into();
    edit.played_on = NaiveDate::from_ymd_opt(2014, 8, 3);
    edit.tournament = Some("Monte Carlo World Championship".into());
    standalone.update_match_details(wc_id, edit).await?;

    let page = standalone
        .search_errors("Douglas Mayfield".into(), Some(ReviewKind::Cube), None)
        .await?;
    let hit = page
        .items
        .iter()
        .find(|hit| hit.row.target.is_before_roll() && hit.row.game_no == 6)
        .context("WC2014 missed double")?;
    let question = standalone
        .practice_question(hit.row.target)
        .await?
        .context("Cube question")?;
    standalone
        .check_practice_answer(
            &question,
            &PracticeAnswer::CubeOffer {
                action: CubeOfferAction::NoDouble,
            },
        )
        .await?;

    // Full match #2: xg-rollout, bookmark its first checker decision + add a note,
    // then delete the match in Standalone so it becomes a `collection_only = 1` retained host!
    let retained_checker = standalone.import(xg_rollout()).await?;
    let retained_id = retained_checker.played.match_uuid;
    standalone
        .save(&retained_checker, "Retained host note".into())
        .await?;
    standalone.set_saved(&retained_checker, true).await?;
    standalone.delete_match(retained_id).await?;

    // Leave the Standalone writer open with a committed match edit in its WAL.
    standalone.backup(standalone_backup.clone()).await?;
    {
        let checkpoint = Connection::open(&standalone_path)?;
        let busy: i32 =
            checkpoint.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        assert_eq!(busy, 0);
    }
    let live_name = "WC2014 Final (live)";
    let mut live_edit = standalone.match_details(wc_id).await?;
    live_edit.display_name = live_name.into();
    standalone.update_match_details(wc_id, live_edit).await?;
    assert!(fs::metadata(standalone_dir.path().join("standalone.sqlite3-wal"))?.len() > 0);

    // 2. Import through a symlink. The WAL lives next to the real database.
    let source_link = standalone_dir.path().join("live-library.sqlite3");
    std::os::unix::fs::symlink(&standalone_path, &source_link)?;
    let main = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let report = main
        .facade
        .import_standalone_library_path(&source_link, None)
        .await
        .unwrap();
    drop(standalone);

    assert_eq!(report.matches_imported, 1);
    assert_eq!(report.matches_skipped, 0);
    assert_eq!(report.retained_hosts_imported, 1);
    assert_eq!(report.retained_hosts_skipped, 0);
    assert_eq!(report.match_details_applied, 1);
    assert_eq!(report.notes_imported, 3); // WC checker, WC cube, retained host checker
    assert_eq!(report.notes_skipped, 0);
    assert_eq!(report.saved_positions_imported, 2); // WC checker + retained host checker
    assert_eq!(report.saved_positions_skipped, 0);
    assert_eq!(report.skipped_cube_bookmarks, 1); // WC cube bookmark
    assert_eq!(report.practice_attempts_imported, 1);
    assert_eq!(report.practice_attempts_skipped, 0);

    // Verify full match & its match details in the main library.
    let library_page = main
        .facade
        .search_matches(LibraryQuery::default())
        .await
        .unwrap();
    assert_eq!(library_page.items.len(), 1);
    let m = &library_page.items[0];
    assert_eq!(m.display_name, live_name);
    assert_eq!(m.played_on, NaiveDate::from_ymd_opt(2014, 8, 3));
    assert_eq!(
        m.tournament.as_deref(),
        Some("Monte Carlo World Championship")
    );

    // Verify all 3 notes are searchable (proving `search_text` was generated).
    let notes_page = main
        .facade
        .search_annotations(SearchQuery {
            q: Some("note".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(notes_page.items.len(), 3);
    let comments: Vec<&str> = notes_page
        .items
        .iter()
        .map(|h| h.comment_excerpt.as_str())
        .collect();
    assert!(comments.contains(&"WC checker note"));
    assert!(comments.contains(&"WC cube note"));
    assert!(comments.contains(&"Retained host note"));
    assert!(
        notes_page
            .items
            .iter()
            .any(|h| h.target_kind == AnnotationKind::Move && h.comment_excerpt == "WC cube note")
    );

    // Verify saved positions (both the full match bookmark and the retained host bookmark)
    // appear in the position browser with game plans & projections populated!
    let saved_page = main
        .facade
        .search_saved_positions(PositionFilterDefinition::default(), None, Some(1), Some(50))
        .await
        .unwrap();
    assert_eq!(saved_page.items.len(), 2);

    let match_id = m.id;
    main.store().read(move |db| -> Result<()> {
        let noted = db.query_row(
            "SELECT p.game_no, p.ply FROM annotations a JOIN positions p ON p.id = a.position_uuid
             WHERE p.match_uuid = ?1 AND a.comment = 'WC checker note'",
            [Id(match_id)], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let saved = db.query_row(
            "SELECT p.game_no, p.ply FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
             WHERE p.match_uuid = ?1",
            [Id(match_id)], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let cube = db.query_row(
            "SELECT mv.game_no, mv.move_no FROM annotations a JOIN match_moves mv ON mv.id = a.move_uuid
             WHERE mv.match_uuid = ?1 AND a.comment = 'WC cube note'",
            [Id(match_id)], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(noted, checker_target);
        assert_eq!(saved, checker_target);
        assert_eq!(cube, cube_target);
        Ok(())
    }).await?;

    // Verify the retained host sits in `Saved positions` (`collection_only = 1`) with
    // imported analyses and revision row.
    main.store()
        .read(|db| -> Result<()> {
            let (count, analyses_count, rev_count): (i64, i64, i64) = db.query_row(
                "SELECT
                     (SELECT count(*) FROM matches WHERE collection_only = 1 AND database_id = ?1),
                     (SELECT count(*) FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid WHERE m.collection_only = 1),
                     (SELECT count(*) FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id WHERE m.collection_only = 1)",
                [Id(COLLECTION_DATABASE_ID)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            assert_eq!(count, 1);
            assert!(analyses_count > 0);
            assert_eq!(rev_count, 1);
            Ok(())
        })
        .await?;

    // Verify practice history carried over cleanly.
    let history = main.facade.list_mistake_practice_history().await.unwrap();
    assert_eq!(history.items.len(), 1);
    assert_eq!(history.items[0].player, "Douglas Mayfield");
    assert_eq!(history.items[0].game_plan, "Standalone");
    assert_eq!(history.items[0].mistake_kind, "unclassified_cube");
    assert_eq!(history.items[0].attempts, 1);
    assert_eq!(history.items[0].best, 0);

    // Keep main-library details and match identity after the user edits and moves the match.
    let edited_date = NaiveDate::from_ymd_opt(2020, 5, 6);
    let edited = main
        .facade
        .update_match_metadata(
            match_id,
            MetadataWrite {
                version: m.version,
                display_name: "Main library title".into(),
                played_on: edited_date,
                tournament: Some("Main library event".into()),
                round: m.round.clone(),
                place: m.place.clone(),
                result_state: m.result_state.clone(),
                white_score: m.white_score,
                black_score: m.black_score,
            },
        )
        .await?;
    let target = main
        .facade
        .create_database(DatabaseWrite {
            name: "Moved matches".into(),
            description: String::new(),
            version: None,
        })
        .await?;
    main.facade
        .move_matches(vec![match_id], None, target.id)
        .await?;
    assert_eq!(
        main.facade.get_match_metadata(match_id).await?.database_id,
        target.id
    );

    // Re-importing from the exported Standalone backup skips existing records.
    let repeat = main
        .facade
        .import_standalone_library_path(&standalone_backup, None)
        .await
        .unwrap();
    assert_eq!(repeat.matches_imported, 0);
    assert_eq!(repeat.matches_skipped, 1);
    assert_eq!(repeat.retained_hosts_imported, 0);
    assert_eq!(repeat.retained_hosts_skipped, 1);
    assert_eq!(repeat.match_details_applied, 0);
    assert_eq!(repeat.notes_imported, 0);
    assert_eq!(repeat.notes_skipped, 2); // WC checker + WC cube (retained host already skipped as whole)
    assert_eq!(repeat.saved_positions_imported, 0);
    assert_eq!(repeat.saved_positions_skipped, 1);
    assert_eq!(repeat.practice_attempts_imported, 0);
    assert_eq!(repeat.practice_attempts_skipped, 1);
    let again = main.facade.get_match_metadata(match_id).await?;
    assert_eq!(again.database_id, target.id);
    assert_eq!(again.display_name, edited.display_name);
    assert_eq!(again.played_on, edited_date);
    assert_eq!(again.tournament, edited.tournament);
    let copies = main
        .store()
        .read(move |db| -> Result<i64> {
            Ok(db.query_row(
                "SELECT count(*) FROM matches WHERE NOT collection_only
             AND sha256 = (SELECT sha256 FROM matches WHERE id = ?1)",
                [Id(match_id)],
                |row| row.get(0),
            )?)
        })
        .await?;
    assert_eq!(copies, 1);

    main.close().await;
    Ok(())
}

#[tokio::test]
async fn standalone_import_keeps_cleared_date_and_tournament() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("standalone.sqlite3");
    let standalone = DecisionLibrary::sqlite(source.clone()).await?;
    let id = standalone.import(wc2014()).await?.played.match_uuid;
    let mut details = standalone.match_details(id).await?;
    assert!(details.played_on.is_some() && details.tournament.is_some());
    details.played_on = None;
    details.tournament = None;
    standalone.update_match_details(id, details).await?;
    drop(standalone);

    let main = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let report = main
        .facade
        .import_standalone_library_path(&source, None)
        .await?;
    assert_eq!(report.match_details_applied, 1);
    let page = main.facade.search_matches(LibraryQuery::default()).await?;
    let imported = &page.items[0];
    assert_eq!(
        (imported.played_on, imported.tournament.as_deref()),
        (None, None)
    );
    main.close().await;
    Ok(())
}

#[tokio::test]
async fn retained_positions_preserve_asymmetric_crawford_scores() -> Result<()> {
    use crate::backgammon::ids::{Field, MatchId};

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("standalone.sqlite3");
    let source = DecisionLibrary::sqlite(path.clone()).await?;
    let checker = source.import(wc2014()).await?;
    let position = checker.checker.as_ref().context("checker position")?;
    let mut mid = MatchId::decode(&position.gnubg_match_id).context("valid Match ID")?;
    let (white, black) = (10, 7);
    mid.set(Field::SCORE_0, white);
    mid.set(Field::SCORE_1, black);
    mid.set(Field::CRAWFORD, 1);
    let game_no = position.game_no;
    source.set_saved(&checker, true).await?;
    source.delete_match(checker.played.match_uuid).await?;
    drop(source);
    // Seed a Crawford context in the retained row, whose original file was deleted.
    let db = Connection::open(&path)?;
    assert_eq!(
        db.execute(
            "UPDATE decisions SET position = json_set(position, '$.gnubg_match_id', ?2)
         WHERE id = ?1",
            rusqlite::params![Id(position.id), mid.encode()],
        )?,
        1
    );
    drop(db);

    let main = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let report = main
        .facade
        .import_standalone_library_path(&path, None)
        .await?;
    assert_eq!(report.retained_hosts_imported, 1);
    let game: (i32, i32, bool) = main
        .store()
        .read(move |db| -> Result<_> {
            Ok(db.query_row(
                "SELECT g.white_score, g.black_score, g.crawford
             FROM match_games g JOIN matches m ON m.id = g.match_uuid
             WHERE m.collection_only AND g.game_no = ?1",
                [game_no],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?)
        })
        .await?;
    assert_eq!(game, (white, black, true));
    main.close().await;
    Ok(())
}

#[tokio::test]
async fn standalone_import_rejects_missing_foreign_main_and_unsupported_version() -> Result<()> {
    let main = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let dir = tempfile::tempdir()?;

    // Missing file -> NotFound.
    assert_eq!(
        main.facade
            .import_standalone_library_path(&dir.path().join("missing.sqlite3"), None)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );

    // Directory / garbage -> UnprocessableEntity.
    assert_eq!(
        main.facade
            .import_standalone_library_path(dir.path(), None)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );
    let garbage = dir.path().join("garbage.sqlite3");
    fs::write(&garbage, b"not sqlite")?;
    assert_eq!(
        main.facade
            .import_standalone_library_path(&garbage, None)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // Main-schema NDJ2 file -> rejected (must be Standalone NDJ1).
    let main_copy = dir.path().join("main.sqlite3");
    {
        let db = Connection::open(&main_copy)?;
        db.pragma_update(None, "application_id", super::APPLICATION_ID)?;
        db.pragma_update(None, "user_version", 1)?;
        db.execute("CREATE TABLE dummy (id INTEGER PRIMARY KEY)", [])?;
    }
    assert_eq!(
        main.facade
            .import_standalone_library_path(&main_copy, None)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // Outdated Standalone schema (user_version = 8) -> rejected with version error.
    let old_standalone = dir.path().join("old.sqlite3");
    {
        let db = Connection::open(&old_standalone)?;
        db.pragma_update(None, "application_id", 0x4e44_4a31)?;
        db.pragma_update(None, "user_version", 8)?;
        db.execute("CREATE TABLE dummy (id INTEGER PRIMARY KEY)", [])?;
    }
    let err = main
        .facade
        .import_standalone_library_path(&old_standalone, None)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::UnprocessableEntity);
    assert!(err.body.error.contains("version 8"), "{err:?}");

    // Unknown target collection -> NotFound.
    assert_eq!(
        main.facade
            .import_standalone_library_path(&old_standalone, Some(Uuid::new_v4()))
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );

    main.close().await;
    Ok(())
}

#[tokio::test]
async fn retained_cube_only_hosts_keep_the_move_and_note_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("standalone.sqlite3");
    let source = DecisionLibrary::sqlite(path.clone()).await?;
    let checker = source.import(xg_rollout()).await?;
    let cube = source
        .event(checker.neighbors.next_cube.context("cube move")?)
        .await?;
    source.set_saved(&cube, true).await?;
    source.save(&cube, "Retained cube".into()).await?;
    source.delete_match(checker.played.match_uuid).await?;
    drop(source);
    let main = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let first = main
        .facade
        .import_standalone_library_path(&path, None)
        .await
        .unwrap();
    assert_eq!(
        (
            first.retained_hosts_imported,
            first.notes_imported,
            first.skipped_cube_bookmarks
        ),
        (1, 1, 1)
    );
    let repeat = main
        .facade
        .import_standalone_library_path(&path, None)
        .await
        .unwrap();
    assert_eq!(
        (repeat.retained_hosts_skipped, repeat.notes_imported),
        (1, 0)
    );
    main.store()
        .read(|db| -> Result<()> {
            let count: i64 = db.query_row(
                "SELECT count(*) FROM annotations a JOIN match_moves m ON m.id = a.move_uuid
             WHERE a.comment = 'Retained cube'",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(count, 1);
            Ok(())
        })
        .await?;
    main.close().await;
    Ok(())
}

#[tokio::test]
async fn standalone_selector_errors_cannot_import_old_root_attempts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("study.sqlite3");
    drop(DecisionLibrary::sqlite(root.clone()).await?);
    let selector = dir.path().join("study.sqlite3.current");
    let generation = Uuid::new_v4().to_string();
    let selected_dir = dir
        .path()
        .join("study.sqlite3.generations")
        .join(&generation);
    Connection::open(&root)?.execute(
        "INSERT INTO practice_attempts VALUES (?1, '2026-01-01', 'old', '13/8', 1, 0)",
        [Id(Uuid::new_v4())],
    )?;
    let main = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    for value in ["invalid", &format!("{generation}\nroot\n"), "root\nroot\n"] {
        fs::write(&selector, value)?;
        let error = main
            .facade
            .import_standalone_library_path(&root, None)
            .await
            .unwrap_err();
        assert_eq!(error.kind, ErrorKind::UnprocessableEntity);
    }
    fs::create_dir_all(&selected_dir)?;
    let selected = selected_dir.join("library.sqlite3");
    drop(DecisionLibrary::sqlite(selected.clone()).await?);
    fs::write(&selector, format!("{generation}\nroot\n"))?;
    let attempts = [
        ("best", "6/4", 1, 0.0),
        ("playable", "6/3", 0, 0.019),
        ("threshold", "6/2", 0, 0.02),
        ("error", "6/1", 0, 0.03),
        ("forced", "Cannot move", 0, 0.0),
    ];
    let db = Connection::open(&selected)?;
    for (name, answer, best, loss) in attempts {
        db.execute(
            "INSERT INTO practice_attempts VALUES (?1, '2026-01-01', ?2, ?3, ?4, ?5)",
            rusqlite::params![Id(Uuid::new_v4()), name, answer, best, loss],
        )?;
    }
    drop(db);
    let report = main
        .facade
        .import_standalone_library_path(&root, None)
        .await
        .unwrap();
    assert_eq!(report.practice_attempts_imported, 5);
    main.store().read(|db| -> Result<()> {
        let expected = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()
            .and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp_micros();
        let correct_day: i64 = db.query_row(
            "SELECT count(*) FROM mistake_practice_attempts WHERE attempted_at = ?1",
            [expected], |row| row.get(0),
        )?;
        assert_eq!(correct_day, 5);
        let rows = db.prepare("SELECT player || '=' || verdict FROM mistake_practice_attempts ORDER BY player")?
            .query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(rows, ["best=best", "error=error", "forced=forced", "playable=playable", "threshold=error"]);
        Ok(())
    }).await?;
    main.close().await;
    Ok(())
}
