use super::open_library;
use neondojo::{
    api::PositionQuery,
    databases::{DatabaseWrite, LibraryActionErrorCode},
    domain_error::ErrorKind,
    model::{ImportWarning, ImportWarningKind},
    sqlite_store::codec::{Id, Json},
};
use serde_json::json;
use std::path::Path;
use uuid::Uuid;

const SOURCE: &str = include_str!("../fixtures/game-results-match.sgf");

#[tokio::test]
async fn source_games_warnings_positions_and_rolls_share_the_imported_match() {
    let (dir, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;

    assert_eq!(
        facade.match_source_bytes(id).await.unwrap(),
        SOURCE.as_bytes()
    );
    assert!(facade.match_import_warnings(id).await.unwrap().is_empty());
    let warning = ImportWarning::at(ImportWarningKind::ScoreMismatch, 2, None);
    let stored = vec![warning.clone()];
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE matches SET import_warnings = ?1 WHERE id = ?2",
                rusqlite::params![Json(stored), Id(id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        facade.match_import_warnings(id).await.unwrap(),
        vec![warning]
    );

    let games = facade.match_games(id).await.unwrap();
    assert_eq!(games.len(), 6);
    assert_eq!(
        serde_json::to_value(&games[5].result).unwrap(),
        json!({"winner":1,"points":4,"cube":2,"multiplier":2,"reason":"gammon","scores_after":[6,7]})
    );
    let game_slice = |cursor, limit| PositionQuery {
        match_id: Some(id),
        game_no: Some(1),
        after: cursor,
        limit: Some(limit),
        ..Default::default()
    };
    let first = facade.list_positions(game_slice(None, 1)).await.unwrap();
    let first_id = first.items[0].id;
    let marks = facade.history_marks(id, 1).await.unwrap();
    assert!(!marks[&first_id].bookmark);
    facade.bookmark_position(first_id).await.unwrap();
    assert!(facade.history_marks(id, 1).await.unwrap()[&first_id].bookmark);
    facade.unbookmark_position(first_id).await.unwrap();
    assert_eq!(
        facade
            .rollout_summary(neondojo::position_rollouts::RolloutTargetQuery {
                position_id: Some(first_id),
                move_id: None,
                subject: None
            })
            .await
            .unwrap()
            .count,
        0
    );
    let pos_id = first.items[0].position_id.clone();
    assert_eq!(first.next_cursor, Some(first_id));
    let rest = facade
        .list_positions(game_slice(first.next_cursor, 100))
        .await
        .unwrap();
    assert!(rest.next_cursor.is_none());
    assert!(
        rest.items
            .iter()
            .all(|p| p.game_no == 1 && p.ordinal > first.items[0].ordinal)
    );
    assert_eq!(rest.items.len() + 1, games[0].position_count as usize);
    let dice = facade.match_dice(id, Some(1)).await.unwrap();
    assert_eq!(dice.total as usize, rest.items.len() + 1);
    assert_eq!(dice.rolls.len(), 21);
    for roll in &dice.rolls {
        let count = first
            .items
            .iter()
            .chain(&rest.items)
            .filter(|p| {
                let dice = &p.dice;
                [dice[0].min(dice[1]), dice[0].max(dice[1])] == roll.dice
            })
            .count();
        assert_eq!(roll.count as usize, count);
        let probability = if roll.dice[0] == roll.dice[1] {
            1.0 / 36.0
        } else {
            2.0 / 36.0
        };
        assert_eq!(roll.expected_probability, probability);
    }
    assert!(facade.match_dice(id, None).await.unwrap().total > dice.total);

    let second = dir.path().join("other.sgf");
    std::fs::write(&second, SOURCE.replace("PW[Hendrik]", "PW[Other]")).unwrap();
    let other = facade
        .import_match_path(&second, None)
        .await
        .unwrap()
        .r#match
        .id;
    let by_position = |after| PositionQuery {
        position_id: Some(pos_id.clone()),
        after,
        limit: Some(1),
        ..Default::default()
    };
    let a = facade.list_positions(by_position(None)).await.unwrap();
    let b = facade
        .list_positions(by_position(a.next_cursor))
        .await
        .unwrap();
    assert!(a.items[0].id < b.items[0].id);
    assert_eq!(a.items[0].position_id, b.items[0].position_id);
    for bad in [
        PositionQuery {
            match_id: Some(other),
            after: Some(first_id),
            ..Default::default()
        },
        PositionQuery {
            match_id: Some(id),
            game_no: Some(2),
            after: Some(first_id),
            ..Default::default()
        },
        PositionQuery {
            match_id: Some(id),
            after: Some(Uuid::new_v4()),
            ..Default::default()
        },
        PositionQuery {
            database_id: Some(Uuid::new_v4()),
            ..game_slice(Some(first_id), 1)
        },
    ] {
        assert_eq!(
            facade.list_positions(bad).await.unwrap_err().kind,
            ErrorKind::UnprocessableEntity
        );
    }
    assert_eq!(
        facade.match_games(Uuid::new_v4()).await.unwrap_err().kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        facade
            .match_import_warnings(Uuid::new_v4())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        facade
            .match_source_bytes(Uuid::new_v4())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
    assert_eq!(
        facade.match_dice(id, Some(8)).await.unwrap_err().kind,
        ErrorKind::UnprocessableEntity
    );
    // A damaged source still has a catalog, with unavailable results.
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute("UPDATE matches SET sgf = 'invalid' WHERE id = ?1", [Id(id)])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        facade
            .match_games(id)
            .await
            .unwrap()
            .iter()
            .all(|g| g.result.is_none())
    );
    library.close().await.unwrap();
}

#[tokio::test]
async fn running_competition_hides_match_reads_and_cross_match_position_search() {
    let (_dir, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let matched = facade
        .list_positions(PositionQuery {
            match_id: Some(id),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    let position_id = matched.items[0].position_id.clone();
    library.store().write(move |tx| -> anyhow::Result<()> {
        tx.execute("INSERT INTO play_sessions(id,gnubg_path,native_id,created_at,updated_at,library_match_id,state,sgf)
             VALUES(?1,'unused','unused',0,0,?2,?3,'')",
             rusqlite::params![Id(Uuid::new_v4()), Id(id), Json(json!({"play_mode":"competition","phase":"awaiting_roll","match_length":7}))])?;
        Ok(())
    }).await.unwrap();
    for error in [
        facade.match_games(id).await.unwrap_err(),
        facade.match_source_bytes(id).await.unwrap_err(),
        facade.match_import_warnings(id).await.unwrap_err(),
        facade.match_dice(id, None).await.unwrap_err(),
        facade.get_match_luck(id).await.unwrap_err(),
        facade.calculate_match_luck(id).await.unwrap_err(),
        facade
            .list_positions(PositionQuery {
                match_id: Some(id),
                ..Default::default()
            })
            .await
            .unwrap_err(),
    ] {
        assert_eq!(error.kind, ErrorKind::UnprocessableEntity);
    }
    assert!(
        facade
            .list_positions(PositionQuery {
                position_id: Some(position_id),
                ..Default::default()
            })
            .await
            .unwrap()
            .items
            .is_empty()
    );
    library.close().await.unwrap();
}

/// A copy has a new id and no play session, so neither the review gate nor
/// `player_match_sides.rated` would recognise it as part of a running match.
#[tokio::test]
async fn running_competition_match_cannot_be_copied_into_a_rated_match() {
    let (_dir, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let target = facade
        .create_database(DatabaseWrite {
            name: "Copies".into(),
            description: String::new(),
            version: None,
        })
        .await
        .unwrap()
        .id;
    let session = Uuid::new_v4();
    library.store().write(move |tx| -> anyhow::Result<()> {
        tx.execute(
            "UPDATE matches SET play_mode = 'competition', play_human_side = 0 WHERE id = ?1",
            [Id(id)],
        )?;
        tx.execute("INSERT INTO play_sessions(id,gnubg_path,native_id,created_at,updated_at,library_match_id,state,sgf)
             VALUES(?1,'unused','unused',0,0,?2,?3,'')",
             rusqlite::params![Id(session), Id(id), Json(json!({"play_mode":"competition","phase":"awaiting_roll","match_length":7}))])?;
        Ok(())
    }).await.unwrap();
    // Matches and their rated sides, as the performance rating reads them.
    let counts = || async {
        library
            .store()
            .read(|db| -> anyhow::Result<(i64, i64)> {
                Ok((
                    db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?,
                    db.query_row(
                        "SELECT count(*) FROM player_match_sides WHERE rated",
                        [],
                        |row| row.get(0),
                    )?,
                ))
            })
            .await
            .unwrap()
    };
    assert_eq!(counts().await, (1, 0));

    let refused = facade
        .copy_matches(vec![id], None, target)
        .await
        .unwrap()
        .results;
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].status, "invalid");
    assert_eq!(
        refused[0].error_code,
        Some(LibraryActionErrorCode::RunningCompetitionMatch)
    );
    assert_eq!(refused[0].created_id, None);
    assert_eq!(counts().await, (1, 0));

    // A move keeps the id, so the session still gates the match where it lands.
    let moved = facade
        .move_matches(vec![id], None, target)
        .await
        .unwrap()
        .results;
    assert_eq!(moved[0].status, "moved");
    assert_eq!(
        facade.match_games(id).await.unwrap_err().kind,
        ErrorKind::UnprocessableEntity
    );
    assert_eq!(counts().await, (1, 0));

    // Once the match is over, it and its copy both count.
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE play_sessions SET state = ?2 WHERE id = ?1",
                rusqlite::params![
                    Id(session),
                    Json(json!({"play_mode":"competition","phase":"match_over","match_length":7}))
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let source_sides = counts().await.1;
    assert!(source_sides > 0);
    let default_database = facade
        .list_databases()
        .await
        .unwrap()
        .into_iter()
        .find(|database| database.is_default)
        .unwrap()
        .id;
    let copied = facade
        .copy_matches(vec![id], None, default_database)
        .await
        .unwrap()
        .results;
    assert_eq!(copied[0].status, "copied");
    assert!(copied[0].created_id.is_some());
    assert_eq!(counts().await, (2, 2 * source_sides));
    library.close().await.unwrap();
}

#[tokio::test]
async fn match_dice_reports_per_player_counts_and_get_match_luck_reads_stored_rows() {
    use neondojo::sqlite_store::codec::Micros;

    let (_dir, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;

    // Dice stats include per-side roll counts summing to the total.
    let dice = facade.match_dice(id, None).await.unwrap();
    assert!(dice.total > 0);
    assert_eq!(dice.player_totals[0] + dice.player_totals[1], dice.total);
    let sum_per_roll: i64 = dice
        .rolls
        .iter()
        .map(|r| r.player_counts[0] + r.player_counts[1])
        .sum();
    assert_eq!(sum_per_roll, dice.total);

    // Unknown match returns NotFound; imported match initially has no stored luck.
    assert_eq!(
        facade
            .get_match_luck(uuid::Uuid::new_v4())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
    assert_eq!(facade.get_match_luck(id).await.unwrap(), None);

    // Insert a stored match_luck row for the match's current source_revision & method.
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            let rev: i64 = tx.query_row(
                "SELECT source_revision FROM matches WHERE id = ?1",
                [Id(id)],
                |row| row.get(0),
            )?;
            tx.execute(
                "INSERT INTO match_luck (match_id, source_revision, method, engine_fingerprint,
                    white_rolls, black_rolls, skipped_rolls, white_luck, black_luck, computed_at, games)
                 VALUES (?1, ?2, ?3, ?4, 12, 11, 0, 0.75, -0.25, ?5, ?6)",
                rusqlite::params![
                    Id(id),
                    rev,
                    neondojo::player_insights::luck::METHOD,
                    "test-fp",
                    Micros(tx.now()),
                    Json(vec![json!([1, 0.75, -0.25])]),
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let luck = facade
        .get_match_luck(id)
        .await
        .unwrap()
        .expect("stored luck");
    assert_eq!(luck.match_id, id);
    assert_eq!(luck.white_rolls, 12);
    assert_eq!(luck.black_rolls, 11);
    assert!((luck.white_luck - 0.75).abs() < 1e-9);
    assert!((luck.black_luck + 0.25).abs() < 1e-9);
    assert_eq!(luck.games.len(), 1);
    assert_eq!(luck.games[0].game_no, 1);

    library.close().await.unwrap();
}

#[test]
fn source_metadata_uses_explicit_sgf_context_and_rejects_guesses() {
    let m = neondojo::databases::source_metadata(
        "(;MI[length:7][ws:5][bs:4]DT[2025-04-03]EV[Open]RO[Final]PC[Berlin]RE[W+2R])",
    );
    assert_eq!(m.played_on.unwrap().to_string(), "2025-04-03");
    assert_eq!(m.tournament.as_deref(), Some("Open"));
    assert_eq!(m.result_state, "completed");
    assert_eq!(m.white_score, Some(7));
    assert_eq!(m.black_score, Some(4));
    let m = neondojo::databases::source_metadata("(;DT[2025]RE[W+2])");
    assert!(m.played_on.is_none());
    assert_eq!(m.result_state, "unknown");
    assert!(m.white_score.is_none());
}

#[tokio::test]
#[ignore = "requires the NeonGammon assets"]
async fn temporary_lines_analyze_one_or_all_rolls_without_saving_a_job() {
    use neondojo::{
        api::MatchAnalysisEngine,
        variation::{Evaluation, Line, Request},
    };
    let (_directory, _library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let source = facade
        .list_positions(PositionQuery {
            match_id: Some(id),
            game_no: Some(1),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .remove(0);
    let query = |all_rolls| Request {
        line: Line {
            origin: source.id,
            turns: Vec::new(),
            dice: [3, 1],
            away: Some([2, 4]),
        },
        engine: MatchAnalysisEngine::NeonGammonNative,
        all_rolls,
    };
    let Evaluation::Checker(analysis) = facade.evaluate_variation(query(false)).await.unwrap()
    else {
        panic!("expected a checker evaluation");
    };
    let Evaluation::Rolls(rolls) = facade.evaluate_variation(query(true)).await.unwrap() else {
        panic!("expected a roll distribution");
    };
    assert_eq!(rolls.rolls.len(), 21);
    assert_eq!(rolls.rolls.iter().map(|r| r.weight).sum::<i32>(), 36);
    let single = &analysis.candidates[0];
    let paired = &rolls.rolls.iter().find(|r| r.dice == [1, 3]).unwrap().best;
    assert_eq!(single.notation, paired.notation);
    assert!((single.equity - paired.equity).abs() < 1e-6);
    let stored = facade.get_position(source.id).await.unwrap();
    assert_eq!(stored.gnubg_match_id, source.gnubg_match_id);
    assert_eq!(stored.board, source.board);
    assert!(
        facade
            .list_position_jobs(source.id, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn player_report_keeps_the_same_side_and_window_in_positions() {
    use neondojo::player_insights::{
        InsightFocus, InsightPlayer, MatchFormatFilter, PlayerStatsQuery,
    };
    use neondojo::recurring_mistakes::{CubeStage, DecisionSearchQuery};

    let (_dir, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let db = facade
        .create_database(DatabaseWrite {
            name: "Second".into(),
            description: String::new(),
            version: None,
        })
        .await
        .unwrap();
    let second = facade
        .import_match_path(&path, Some(db.id))
        .await
        .unwrap()
        .r#match
        .id;
    let profiles = library
        .store()
        .read(move |db| -> anyhow::Result<Vec<Uuid>> {
            let mut statement = db.prepare(
                "SELECT a.profile_id FROM match_players mp
                 JOIN player_aliases a ON a.id = mp.alias_id
                 WHERE mp.match_id = ?1 ORDER BY mp.side",
            )?;
            let profiles = statement
                .query_map([Id(id)], |row| Ok(row.get::<_, Id>(0)?.0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(profiles)
        })
        .await
        .unwrap();
    let selection = PlayerStatsQuery {
        last_n_matches: Some(1),
        opponent: Some(profiles[1]),
        format: MatchFormatFilter::MatchPlay,
        ..PlayerStatsQuery::new(InsightPlayer::Profile(profiles[0]))
    };
    let future = PlayerStatsQuery {
        added_after: Some(i64::MAX),
        ..selection
    };
    assert!(
        facade
            .get_player_stats(future)
            .await
            .unwrap()
            .selection
            .is_empty()
    );
    let recent = facade.get_player_stats(selection).await.unwrap();
    let prior = facade
        .get_player_stats(PlayerStatsQuery {
            previous_window: true,
            ..selection
        })
        .await
        .unwrap();
    assert_eq!(recent.selection.len(), 1);
    assert_eq!(prior.selection.len(), 1);
    assert_ne!(recent.selection[0].id, prior.selection[0].id);
    let query = PlayerStatsQuery {
        database_id: Some(db.id),
        ..selection
    };
    let stats = facade.get_player_stats(query).await.unwrap();
    assert_eq!(stats.selection[0].id, second);
    assert_eq!(facade.get_player_luck(query).await.unwrap(), stats.luck);
    let report = facade.get_player_insights(query).await.unwrap();
    assert_eq!(stats.unrated, report.unrated);
    let situation = report
        .score_situations
        .iter()
        .max_by_key(|s| s.own.decisions)
        .unwrap()
        .situation;
    for (focus, score_situation, cube_stage) in [
        (InsightFocus::All, None, None),
        (InsightFocus::Score(situation), Some(situation), None),
        (
            InsightFocus::Stage(CubeStage::InitialDouble),
            None,
            Some(CubeStage::InitialDouble),
        ),
    ] {
        let hits = facade
            .list_player_insight_decisions(query, focus, 20)
            .await
            .unwrap();
        let page = facade
            .search_decisions(DecisionSearchQuery {
                report: Some(query),
                min_loss: Some(0.),
                score_situation,
                cube_stage,
                limit: Some(20),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(page.items.len(), hits.len());
        assert!(!hits.is_empty());
        for (row, hit) in page.items.iter().zip(hits) {
            assert_eq!(row["reference"], hit["reference"]);
            assert_eq!(row["position"]["match_uuid"], json!(second));
            assert!(row["equity_loss"].as_f64().unwrap() > 0.);
        }
    }
    let empty = facade
        .search_decisions(DecisionSearchQuery {
            report: Some(PlayerStatsQuery {
                format: MatchFormatFilter::Money,
                ..query
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(empty.total, 0);
    library.close().await.unwrap();
}
