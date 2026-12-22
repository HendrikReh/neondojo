use super::*;
use crate::domain_error::DomainResult;
use crate::{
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
        .read(move |db| -> DomainResult<Vec<Uuid>> {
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
    PlayerStatsQuery::new(InsightPlayer::Profile(profile))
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
    assert_eq!(stats.rivals[0].analysed_matches, 1);
    assert_eq!(stats.rivals[0].recent.len(), 1);
    assert!(stats.rivals[0].rate.is_some() && stats.rivals[0].opponent_rate.is_some());
    assert!(stats.rivals[0].own_checker_rate.is_some());
    assert_eq!(stats.rivals[0].avg_net_luck, None);
    assert_eq!(
        stats.analysis_sources,
        AnalysisSourceMix {
            native_matches: 0,
            imported_matches: 1,
        }
    );
    assert_eq!(stats.skill_vs_luck.paired_matches, 0);

    // Every recorded play is one roll of one side, and each game has one
    // opening roll.
    let (positions, games): (i64, i64) = library
        .store()
        .read(move |db| -> DomainResult<(i64, i64)> {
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
    assert_eq!(
        insights.analysis_sources,
        AnalysisSourceMix {
            native_matches: 0,
            imported_matches: 1,
        }
    );
    assert!(insights.own.decisions > 0 && insights.opponent.decisions > 0);
    assert_eq!(
        insights.own.decisions,
        insights.own_checker.decisions + insights.own_cube.decisions
    );
    let categorised: usize = insights.categories.iter().map(|c| c.own.decisions).sum();
    assert_eq!(categorised, insights.own.decisions);
    assert_eq!(insights.categories.len(), InsightCategory::ALL.len());
    assert_eq!(insights.themes.len(), CheckerTheme::ALL.len());
    assert_eq!(insights.score_situations.len(), ScoreSituation::ALL.len());
    let situated: usize = insights
        .score_situations
        .iter()
        .map(|s| s.own.decisions)
        .sum();
    assert_eq!(situated, insights.own.decisions);
    // Thresholded error & blunder invariants.
    assert!(insights.errors_ge_error >= insights.blunders);
    assert!(insights.blunder_loss <= insights.own.loss + 1e-9);
    assert!(insights.blunder_rate.is_some());
    if insights.blunders > 0 {
        assert!(insights.blunder_loss > 0.0);
        assert!(insights.blunder_loss_share.unwrap() > 0.0);
        assert!(insights.blunder_loss_share.unwrap() <= 1.0 + 1e-9);
    }
    let cat_blunders: u64 = insights.categories.iter().map(|c| c.blunders).sum();
    assert_eq!(cat_blunders, insights.blunders);
    // Single match has < MIN_TREND_MATCHES, so trend deltas stay None.
    assert!(insights.categories.iter().all(|c| c.trend_delta.is_none()));
    assert!(insights.themes.iter().all(|t| t.trend_delta.is_none()));
    assert!(insights.notes.iter().all(|n| n.trend_delta.is_none()));
    // Cube stage totals match own cube decisions.
    let cube_stage_opps = insights.cube_stages.initial_double.opportunities
        + insights.cube_stages.redouble.opportunities
        + insights.cube_stages.initial_take.opportunities
        + insights.cube_stages.recube_take.opportunities;
    assert_eq!(cube_stage_opps, insights.own_cube.decisions);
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
    for (own, other) in insights.themes.iter().zip(&theirs.themes) {
        assert_eq!(own.opponent_errors_ge_error, other.errors_ge_error);
    }
    assert!(
        insights
            .themes
            .iter()
            .any(|t| t.own.decisions > 0 && t.errors_ge_error == 0)
    );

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

    let mine_stats = library.facade.get_player_stats(query(white)).await.unwrap();
    let theirs_stats = library.facade.get_player_stats(query(black)).await.unwrap();
    let mine = &mine_stats.luck;
    let theirs = &theirs_stats.luck;
    assert_eq!((mine.points.len(), mine.pending), (1, 0));
    let point = &mine.points[0];
    assert_eq!(point.match_id, match_id);
    assert!(point.games > 0);
    assert!(point.own_rolls > 0 && point.opponent_rolls > 0);
    assert_eq!(point.own_rolls, theirs.points[0].opponent_rolls);
    assert_eq!(point.opponent_rolls, theirs.points[0].own_rolls);
    assert_eq!(mine.total_own_rolls, u64::from(point.own_rolls));
    assert_eq!(mine.total_opponent_rolls, u64::from(point.opponent_rolls));
    let per_100 = mine.luck_per_100_rolls.unwrap();
    let opp_per_100 = theirs.luck_per_100_rolls.unwrap();
    assert!((per_100 + opp_per_100).abs() < 1e-12);
    assert_eq!(
        point.skipped_rolls, 0,
        "a 17-point match is in NeonGammon's range"
    );
    assert!((point.net() + theirs.points[0].net()).abs() < 1e-12);
    assert!(point.own.is_finite() && point.opponent.is_finite());

    // Skill-vs-luck pairing and rival avg_net_luck populate with zero extra queries.
    assert_eq!(mine_stats.skill_vs_luck.paired_matches, 1);
    assert_eq!(mine_stats.skill_vs_luck.points.len(), 1);
    let paired = &mine_stats.skill_vs_luck.points[0];
    assert_eq!(paired.match_id, match_id);
    assert!((paired.net_luck - point.net()).abs() < 1e-12);
    assert!((mine_stats.rivals[0].avg_net_luck.unwrap() - point.net()).abs() < 1e-12);
    assert!((theirs_stats.rivals[0].avg_net_luck.unwrap() + point.net()).abs() < 1e-12);

    // A changed record is calculated again.
    library
        .store()
        .write(move |tx| -> DomainResult<()> {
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

#[tokio::test]
async fn scope_filters_restrict_by_database_format_and_last_n() {
    let (library, _, [white, _black]) = imported_match().await;
    // WC2014 is a 17-point match in the default database.
    let match_play = PlayerStatsQuery {
        format: MatchFormatFilter::MatchPlay,
        ..query(white)
    };
    assert_eq!(
        library
            .facade
            .get_player_stats(match_play)
            .await
            .unwrap()
            .record
            .matches,
        1
    );
    let money = PlayerStatsQuery {
        format: MatchFormatFilter::Money,
        ..query(white)
    };
    assert_eq!(
        library
            .facade
            .get_player_stats(money)
            .await
            .unwrap()
            .record
            .matches,
        0
    );
    let all = library.facade.get_player_stats(query(white)).await.unwrap();
    let actual_length = u16::try_from(all.lengths[0].match_length).unwrap();
    assert!(actual_length > 0);
    let exact_match = PlayerStatsQuery {
        format: MatchFormatFilter::ExactLength(actual_length),
        ..query(white)
    };
    assert_eq!(
        library
            .facade
            .get_player_stats(exact_match)
            .await
            .unwrap()
            .record
            .matches,
        1
    );
    let other_length = PlayerStatsQuery {
        format: MatchFormatFilter::ExactLength(actual_length + 1),
        ..query(white)
    };
    assert_eq!(
        library
            .facade
            .get_player_stats(other_length)
            .await
            .unwrap()
            .record
            .matches,
        0
    );
    let wrong_db = PlayerStatsQuery {
        database_id: Some(Uuid::new_v4()),
        ..query(white)
    };
    assert_eq!(
        library
            .facade
            .get_player_stats(wrong_db)
            .await
            .unwrap()
            .record
            .matches,
        0
    );
    let zero_matches = PlayerStatsQuery {
        last_n_matches: Some(0),
        ..query(white)
    };
    assert_eq!(
        library
            .facade
            .get_player_stats(zero_matches)
            .await
            .unwrap()
            .record
            .matches,
        0
    );
    library.close().await;
}

#[tokio::test]
async fn insights_compute_trend_deltas_score_situations_cube_stages_and_sources() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let alice_profile = Uuid::new_v4();
    let bob_profile = Uuid::new_v4();
    let alice_alias = Uuid::new_v4();
    let bob_alias = Uuid::new_v4();
    let match_ids = [
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
    ];

    library
        .store()
        .write(move |tx| -> DomainResult<()> {
            tx.execute(
                "INSERT INTO player_profiles (id, source_name) VALUES (?1, 'Alice'), (?2, 'Bob')",
                rusqlite::params![Id(alice_profile), Id(bob_profile)],
            )?;
            tx.execute(
                "INSERT INTO player_aliases (id, platform, name, profile_id)
                 VALUES (?1, '', 'Alice', ?2), (?3, '', 'Bob', ?4)",
                rusqlite::params![
                    Id(alice_alias),
                    Id(alice_profile),
                    Id(bob_alias),
                    Id(bob_profile)
                ],
            )?;
            // 4 matches across 4 dates: earlier 2 (2026-01-01, 02) have large errors,
            // recent 2 (2026-01-03, 04) have much smaller errors -> negative trend_delta!
            // Matches 0 & 1: native; matches 2 & 3: imported -> mixed AnalysisSourceMix(2, 2).
            let dates = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04"];
            for (idx, (&mid, date)) in match_ids.iter().zip(dates).enumerate() {
                let match_len = if idx == 0 { 0 } else { 7 };
                let sha = format!("sha-{idx}");
                tx.execute(
                    "INSERT INTO matches
                     (id, filename, format, sha256, white, black, match_length, position_count,
                      created_at, played_on, result_state, white_score, black_score, match_no,
                      original, sgf)
                     VALUES (?1, ?2, 'sgf', ?3, 'Alice', 'Bob', ?4, 10, ?5, ?6, 'completed',
                             7, 3, ?7, x'', '')",
                    rusqlite::params![
                        Id(mid),
                        format!("m{idx}.sgf"),
                        sha,
                        match_len,
                        (idx as i64 + 1) * 1_000_000,
                        date,
                        idx as i64 + 100
                    ],
                )?;
                tx.execute(
                    "INSERT INTO match_players (match_id, side, alias_id)
                     VALUES (?1, 0, ?2), (?1, 1, ?3)",
                    rusqlite::params![Id(mid), Id(alice_alias), Id(bob_alias)],
                )?;
                let source = if idx < 2 { "native" } else { "imported" };
                let fp = format!("5:opensage_rules_v1_opening1|id:{mid}|{source}|0");
                tx.execute(
                    "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                     VALUES (?1, ?2, 1000)",
                    rusqlite::params![Id(mid), fp],
                )?;

                let early = idx < 2;
                let checker_loss = if early { 0.10 } else { 0.01 }; // blunder early, minor recent
                let cube_loss = if early { 0.09 } else { 0.00 }; // blunder early, clean recent
                let (away_own, away_opp): (Option<i32>, Option<i32>) = match idx {
                    0 => (None, None),       // Money
                    1 => (Some(1), Some(1)), // DMP
                    2 => (Some(2), Some(5)), // GammonGo
                    _ => (Some(5), Some(2)), // GammonSave
                };

                // Seq 0: Alice checker decision (bearoff theme on idx 0, hitting on others).
                let theme = if idx == 0 { "bearoff" } else { "hitting" };
                let notes = if idx == 0 {
                    0
                } else {
                    CoachNote::MissedHit.bit()
                };
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind, game_plan,
                      opportunity, mistake_kind, equity_loss, match_length, away_own,
                      away_opponent, cube_value, cube_owner, theme, theme_notes, played_on, hit)
                     VALUES (?1, 0, 1, 1, 'alice', 'checker', 'attacking', 'checker', 'checker',
                             ?2, ?3, ?4, ?5, 1, 'centered', ?6, ?7, ?8, '{}')",
                    rusqlite::params![
                        Id(mid),
                        checker_loss,
                        match_len,
                        away_own,
                        away_opp,
                        theme,
                        notes,
                        date
                    ],
                )?;
                // Seq 1: Alice initial double (cube_offer, centered).
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind, game_plan,
                      opportunity, mistake_kind, equity_loss, match_length, away_own,
                      away_opponent, cube_value, cube_owner, theme, theme_notes, played_on, hit)
                     VALUES (?1, 1, 1, 2, 'alice', 'cube_offer', 'attacking', 'missed_double',
                             'missed_double', ?2, ?3, ?4, ?5, 1, 'centered', NULL, 0, ?6, '{}')",
                    rusqlite::params![Id(mid), cube_loss, match_len, away_own, away_opp, date],
                )?;
                // Seq 2: Alice recube take (cube_response, cube_value = 2).
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind, game_plan,
                      opportunity, mistake_kind, equity_loss, match_length, away_own,
                      away_opponent, cube_value, cube_owner, theme, theme_notes, played_on, hit)
                     VALUES (?1, 2, 1, 3, 'alice', 'cube_response', 'attacking', 'wrong_take',
                             'wrong_take', 0.03, ?2, ?3, ?4, 2, 'opponent', NULL, 0, ?5, '{}')",
                    rusqlite::params![Id(mid), match_len, away_own, away_opp, date],
                )?;
                // Seq 3: Bob checker decision (opponent).
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind, game_plan,
                      opportunity, mistake_kind, equity_loss, match_length, away_own,
                      away_opponent, cube_value, cube_owner, theme, theme_notes, played_on, hit)
                     VALUES (?1, 3, 1, 4, 'bob', 'checker', 'attacking', 'checker', 'checker',
                             0.02, ?2, ?3, ?4, 1, 'centered', 'hitting', 0, ?5, '{}')",
                    rusqlite::params![Id(mid), match_len, away_own, away_opp, date],
                )?;
                // Match luck row for skill-vs-luck and luck_per_100_rolls.
                tx.execute(
                    "INSERT INTO match_luck
                     (match_id, source_revision, method, engine_fingerprint, white_rolls,
                      black_rolls, skipped_rolls, white_luck, black_luck, computed_at, games)
                     VALUES (?1, 0, ?2, 'fp', 50, 50, 0, 0.25, -0.15, 1000, '[[1, 0.25, -0.15]]')",
                    rusqlite::params![Id(mid), luck::METHOD],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();

    // Call sqlite::stats & sqlite::insights directly (no refresh needed since we populated index).
    let q = query(alice_profile);
    let (stats, ins) = library
        .store()
        .read(
            move |db| -> Result<(PlayerStats, PlayerInsights), DomainError> {
                Ok((sqlite::stats(db, q)?, sqlite::insights(db, q)?))
            },
        )
        .await
        .unwrap();

    // Source mix: 2 native + 2 imported.
    assert_eq!(
        stats.analysis_sources,
        AnalysisSourceMix {
            native_matches: 2,
            imported_matches: 2,
        }
    );
    assert!(stats.analysis_sources.is_mixed());
    assert_eq!(ins.analysis_sources, stats.analysis_sources);

    // Luck per 100 rolls: 4 matches × net (+0.40) = +1.60 over 4 × 100 = 400 rolls -> +0.40 per 100.
    assert_eq!(stats.luck.total_own_rolls, 200);
    assert_eq!(stats.luck.total_opponent_rolls, 200);
    assert!((stats.luck.luck_per_100_rolls.unwrap() - 0.40).abs() < 1e-12);
    assert_eq!(stats.skill_vs_luck.paired_matches, 4);
    assert_eq!(stats.skill_vs_luck.won_matches, 4);
    assert_eq!(stats.rivals[0].analysed_matches, 4);
    assert!((stats.rivals[0].avg_net_luck.unwrap() - 0.40).abs() < 1e-12);

    let mut patched = stats.clone();
    let mut empty = stats.luck.clone();
    empty.points.clear();
    patched.replace_luck(empty);
    assert_eq!(patched.rivals[0].avg_net_luck, None);
    patched.replace_luck(stats.luck.clone());
    assert_eq!(patched.rivals, stats.rivals);
    assert_eq!(patched.skill_vs_luck, stats.skill_vs_luck);

    // Last-N filter narrows to the 2 most recent matches (both imported).
    let last2 = PlayerStatsQuery {
        last_n_matches: Some(2),
        ..q
    };
    let last2_stats = library
        .store()
        .read(move |db| sqlite::stats(db, last2))
        .await
        .unwrap();
    assert_eq!(last2_stats.record.matches, 2);
    assert_eq!(
        last2_stats.analysis_sources,
        AnalysisSourceMix {
            native_matches: 0,
            imported_matches: 2,
        }
    );

    // Blunders: 2 checker blunders (0.10 each) + 2 cube blunders (0.09 each) = 4 blunders, loss 0.38.
    assert_eq!(ins.blunders, 4);
    assert!((ins.blunder_loss - 0.38).abs() < 1e-12);
    // Errors >= 0.020: 4 blunders + 4 recube takes (0.03 each) = 8.
    assert_eq!(ins.errors_ge_error, 8);
    assert!((ins.blunder_rate.unwrap() - (100.0 * 4.0 / 12.0)).abs() < 1e-12);

    // Trend delta for Attacking category: early avg 0.10 (PR 50.0), recent avg 0.01 (PR 5.0) -> -45.0!
    let attacking = ins
        .categories
        .iter()
        .find(|c| c.category == InsightCategory::Attacking)
        .unwrap();
    assert!((attacking.trend_delta.unwrap() - (-45.0)).abs() < 1e-9);

    // Trend delta for MissedDouble: early avg 0.09 (PR 45.0), recent avg 0.0 (PR 0.0) -> -45.0!
    assert!((ins.cube.missed_doubles.trend_delta.unwrap() - (-45.0)).abs() < 1e-9);

    // Bearoff theme recorded separately from Race.
    let bearoff = ins
        .themes
        .iter()
        .find(|t| t.theme == CheckerTheme::Bearoff)
        .unwrap();
    assert_eq!(bearoff.own.decisions, 1);
    assert!((bearoff.own.loss - 0.10).abs() < 1e-12);

    // Score situations: Money, Dmp, GammonGo, GammonSave each got 3 own decisions.
    for expected in [
        ScoreSituation::Money,
        ScoreSituation::Dmp,
        ScoreSituation::GammonGo,
        ScoreSituation::GammonSave,
    ] {
        let sit = ins
            .score_situations
            .iter()
            .find(|s| s.situation == expected)
            .unwrap();
        assert_eq!(sit.own.decisions, 3, "situation {expected:?}");
        assert_eq!(sit.own_checker.decisions, 1);
        assert_eq!(sit.own_cube.decisions, 2);
    }

    // Cube stages: 4 initial_double, 0 redouble, 0 initial_take, 4 recube_take.
    assert_eq!(ins.cube_stages.initial_double.opportunities, 4);
    assert_eq!(ins.cube_stages.initial_double.blunders, 2);
    assert_eq!(ins.cube_stages.redouble.opportunities, 0);
    assert_eq!(ins.cube_stages.initial_take.opportunities, 0);
    assert_eq!(ins.cube_stages.recube_take.opportunities, 4);
    assert_eq!(ins.cube_stages.recube_take.errors_ge_error, 4);

    library.close().await;
}
