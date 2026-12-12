use super::*;
use crate::{
    api::ApiResult,
    library::test_support::{MISSING_GNUBG, OnLibrary},
    sqlite_store::codec::Id,
};

/// The WC2014 final with its XG analysis, and the profile of each side.
async fn imported_match() -> (OnLibrary, Uuid, [Uuid; 2]) {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    let match_id = library
        .facade
        .import_match_path(&fixture, None)
        .await
        .unwrap()
        .r#match
        .id;
    let profiles = library
        .store()
        .read(move |db| -> ApiResult<Vec<Uuid>> {
            Ok(db
                .prepare(
                    "SELECT a.profile_id FROM match_players mp
                     JOIN player_aliases a ON a.id = mp.alias_id
                     WHERE mp.match_id = ?1 ORDER BY mp.side",
                )?
                .query_map([Id(match_id)], |row| Ok(row.get::<_, Id>(0)?.0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    (library, match_id, [profiles[0], profiles[1]])
}

fn query(profile: Uuid) -> PlayerStatsQuery {
    PlayerStatsQuery {
        player: InsightPlayer::Profile(profile),
        since: None,
        independent_only: false,
    }
}

#[tokio::test]
async fn stats_count_the_match_its_rolls_and_the_rival() {
    let (library, match_id, [white, black]) = imported_match().await;
    let stats = library.facade.get_player_stats(query(white)).await.unwrap();
    assert_eq!(stats.record.matches, 1);
    assert_eq!(stats.lengths.len(), 1);
    let length = &stats.lengths[0];
    assert_eq!(length.record.matches, 1);
    assert_eq!(length.analysed_matches, 1, "the XG analysis is indexed");
    assert!(length.median_rate.is_some());
    assert!(length.median_checker_rate.is_some());

    assert_eq!(stats.rivals.len(), 1);
    assert_eq!(stats.rivals[0].profile_id, Some(black));
    assert_eq!(stats.rivals[0].record.matches, 1);
    assert_eq!(stats.rivals[0].recent.len(), 1);
    assert!(stats.rivals[0].rate.is_some() && stats.rivals[0].opponent_rate.is_some());

    // Every recorded play is one roll of one side, and each game has one
    // opening roll.
    let (positions, games): (i64, i64) = library
        .store()
        .read(move |db| -> ApiResult<(i64, i64)> {
            Ok(db.query_row(
                "SELECT (SELECT count(*) FROM positions WHERE match_uuid = ?1),
                        (SELECT count(*) FROM match_games WHERE match_uuid = ?1)",
                [Id(match_id)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .await
        .unwrap();
    let rolls: usize = stats
        .dice
        .phases
        .iter()
        .map(|phase| phase.own.rolls() + phase.opponent.rolls())
        .sum();
    assert_eq!(rolls as i64, positions);
    assert_eq!(
        (stats.dice.opening_rolls_won + stats.dice.opening_rolls_lost) as i64,
        games
    );
    let opening = &stats.dice.phases[DicePhase::Opening as usize];
    assert_eq!(opening.phase, DicePhase::Opening);
    assert_eq!(opening.own.counts[roll_index(3, 3).unwrap()], 0);
    assert_eq!(opening.own.rolls(), stats.dice.opening_rolls_won);

    // The opponent sees the same match from the other side.
    let theirs = library.facade.get_player_stats(query(black)).await.unwrap();
    assert_eq!(theirs.dice.opening_rolls_won, stats.dice.opening_rolls_lost);
    assert_eq!(theirs.rivals[0].profile_id, Some(white));
    assert_eq!(theirs.rivals[0].rate, stats.rivals[0].opponent_rate);
    assert_eq!(
        (theirs.record.wins, theirs.record.losses),
        (stats.record.losses, stats.record.wins)
    );

    // No match was played after the window starts.
    let later = PlayerStatsQuery {
        since: chrono::NaiveDate::from_ymd_opt(2100, 1, 1),
        ..query(white)
    };
    let empty = library.facade.get_player_stats(later).await.unwrap();
    assert_eq!(empty.record.matches, 0);
    assert!(empty.rivals.is_empty());
    assert_eq!(empty.luck.matches, 0);
    library.close().await;
}

#[tokio::test]
async fn insights_split_decisions_by_category_theme_and_side() {
    let (library, _, [white, black]) = imported_match().await;
    let insights = library
        .facade
        .get_player_insights(query(white))
        .await
        .unwrap();
    assert_eq!(insights.matches, 1);
    assert_eq!(insights.analysed_matches, 1);
    assert!(insights.own.decisions > 0 && insights.opponent.decisions > 0);
    assert_eq!(
        insights.own.decisions,
        insights.own_checker.decisions + insights.own_cube.decisions
    );
    let categorised: usize = insights.categories.iter().map(|c| c.own.decisions).sum();
    assert_eq!(categorised, insights.own.decisions);
    assert_eq!(insights.categories.len(), InsightCategory::ALL.len());
    // Themes describe checker errors only, and every error at most once.
    let themed: f64 = insights.themes.iter().map(|t| t.own.loss).sum();
    assert!(themed <= insights.own_checker.loss + 1e-9);
    assert!(themed > 0.0, "the XG analysis has checker errors");
    // The theme impacts add up to the checker errors measured against the
    // opponent's checker errors.
    let impacts: f64 = insights.themes.iter().filter_map(|t| t.impact).sum();
    let opponent_themed: f64 = insights.themes.iter().map(|t| t.opponent.loss).sum();
    let expected = RATE_SCALE
        * (themed
            - opponent_themed / insights.opponent_checker.decisions as f64
                * insights.own_checker.decisions as f64)
        / insights.own.decisions as f64;
    assert!((impacts - expected).abs() < 1e-9);

    // The opponent's insights mirror the own and opponent totals.
    let theirs = library
        .facade
        .get_player_insights(query(black))
        .await
        .unwrap();
    assert_eq!(theirs.own.decisions, insights.opponent.decisions);
    assert!((theirs.own.loss - insights.opponent.loss).abs() < 1e-9);
    assert_eq!(theirs.cube, insights.opponent_cube_tendency);

    // The largest themed errors come first.
    let theme = insights
        .themes
        .iter()
        .max_by(|a, b| a.own.loss.total_cmp(&b.own.loss))
        .unwrap()
        .theme;
    let hits = library
        .facade
        .list_player_insight_decisions(query(white), InsightFocus::Theme(theme), 5)
        .await
        .unwrap();
    assert!(!hits.is_empty());
    let losses: Vec<f64> = hits
        .iter()
        .map(|hit| hit["equity_loss"].as_f64().unwrap())
        .collect();
    assert!(losses.windows(2).all(|pair| pair[0] >= pair[1]));
    assert!(losses.iter().all(|loss| *loss > 0.0));
    assert!(hits.iter().all(|hit| hit["kind"] == "checker"));

    // Every error starts with the largest one of any kind.
    let all = library
        .facade
        .list_player_insight_decisions(query(white), InsightFocus::All, 20)
        .await
        .unwrap();
    assert_eq!(all.len(), 20);
    assert!(all[0]["equity_loss"].as_f64().unwrap() >= losses[0]);
    assert!(
        all.windows(2)
            .all(|pair| pair[0]["equity_loss"].as_f64() >= pair[1]["equity_loss"].as_f64())
    );
    assert!(
        library
            .facade
            .list_player_insight_decisions(query(white), InsightFocus::Theme(theme), 0)
            .await
            .is_err()
    );
    library.close().await;
}

#[tokio::test]
async fn an_unknown_player_is_missing() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let error = library
        .facade
        .get_player_stats(query(Uuid::new_v4()))
        .await
        .unwrap_err();
    assert_eq!(error.kind, crate::domain_error::ErrorKind::NotFound);
    library.close().await;
}

#[tokio::test]
async fn luck_is_calculated_once_per_match_record() {
    if crate::engines::neongammon_assets().is_err() {
        eprintln!("NeonGammon assets not installed: luck check skipped");
        return;
    }
    let (library, match_id, [white, black]) = imported_match().await;
    let before = library.facade.get_player_stats(query(white)).await.unwrap();
    assert_eq!((before.luck.matches, before.luck.pending), (1, 1));
    assert!(before.luck.points.is_empty());

    let progress = library
        .facade
        .calculate_player_luck(query(white), 5)
        .await
        .unwrap();
    assert_eq!(
        progress,
        luck::LuckProgress {
            calculated: 1,
            pending: 0
        }
    );
    let again = library
        .facade
        .calculate_player_luck(query(black), 5)
        .await
        .unwrap();
    assert_eq!(
        again,
        luck::LuckProgress {
            calculated: 0,
            pending: 0
        }
    );

    let mine = library
        .facade
        .get_player_stats(query(white))
        .await
        .unwrap()
        .luck;
    let theirs = library
        .facade
        .get_player_stats(query(black))
        .await
        .unwrap()
        .luck;
    assert_eq!((mine.points.len(), mine.pending), (1, 0));
    let point = &mine.points[0];
    assert_eq!(point.match_id, match_id);
    assert!(point.games > 0);
    assert_eq!(
        point.skipped_rolls, 0,
        "a 17-point match is in NeonGammon's range"
    );
    assert!((point.net() + theirs.points[0].net()).abs() < 1e-12);
    assert!(point.own.is_finite() && point.opponent.is_finite());

    // A changed record is calculated again.
    library
        .store()
        .write(move |tx| -> ApiResult<()> {
            tx.execute(
                "UPDATE matches SET source_revision = source_revision + 1 WHERE id = ?1",
                [Id(match_id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let stale = library
        .facade
        .get_player_stats(query(white))
        .await
        .unwrap()
        .luck;
    assert_eq!((stale.points.len(), stale.pending), (0, 1));
    library.close().await;
}
