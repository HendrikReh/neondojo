//! Opt-in query plans and timings of Stats and Insights on a disposable copy
//! of a library. Opening the copy migrates it and builds its decision index,
//! so never point it at a library in use.
use super::*;
use crate::library::test_support::{MISSING_GNUBG, OnLibrary};
use anyhow::{Context, Result, ensure};
use rusqlite::StatementStatus;
use std::time::Instant;

const LIBRARY: &str = "NEONDOJO_INSIGHTS_LIBRARY";
const LIMIT: i64 = 20;

fn measure(db: &Connection, name: &str, sql: &str, args: &[&dyn ToSql]) -> Result<()> {
    let plan = db
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
        .query_map(args, |row| row.get::<_, String>(3))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut statement = db.prepare(sql)?;
    let mut times = Vec::new();
    let (mut rows, mut steps, mut scans) = (0, 0, 0);
    for run in 0..6 {
        statement.reset_status(StatementStatus::VmStep);
        statement.reset_status(StatementStatus::FullscanStep);
        let before = Instant::now();
        let mut result = statement.query(args)?;
        rows = 0;
        while result.next()?.is_some() {
            rows += 1;
        }
        let elapsed = before.elapsed();
        drop(result);
        steps = statement.get_status(StatementStatus::VmStep);
        scans = statement.get_status(StatementStatus::FullscanStep);
        if run > 0 {
            times.push(elapsed.as_secs_f64() * 1000.);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{name}: {:.2} ms median, {steps} VM steps, {scans} full-scan steps, {rows} rows",
        times[2]
    );
    println!("  {}", plan.join("\n  "));
    ensure!(
        plan.iter()
            .filter(|line| line.starts_with("SEARCH d") || line.starts_with("SCAN d"))
            .all(|line| line.contains("(match_id=?")),
        "{name} reads the decision index other than by scoped match"
    );
    Ok(())
}

fn timed<T>(name: &str, run: impl Fn() -> Result<T, DomainError>) -> Result<()> {
    let mut times = Vec::new();
    for attempt in 0..6 {
        let before = Instant::now();
        run().map_err(|error| anyhow::anyhow!("{name}: {error:?}"))?;
        if attempt > 0 {
            times.push(before.elapsed().as_secs_f64() * 1000.);
        }
    }
    times.sort_by(f64::total_cmp);
    println!("{name}: {:.2} ms median", times[2]);
    Ok(())
}

/// The virtual profile marked as the user's, or else the player profile
/// with the most matches that carry an imported checker analysis.
fn busiest_player(db: &Connection) -> rusqlite::Result<InsightPlayer> {
    if let Some(id) = db
        .query_row(
            "SELECT id FROM virtual_player_profiles WHERE is_me",
            [],
            |row| row.get::<_, Id>(0),
        )
        .optional()?
    {
        return Ok(InsightPlayer::Virtual(id.0));
    }
    db.query_row(
        "SELECT a.profile_id FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
         GROUP BY a.profile_id
         ORDER BY sum(EXISTS (SELECT 1 FROM imported_analyses i
                      WHERE i.match_uuid = mp.match_id AND i.kind = 'checker')) DESC,
             count(*) DESC, a.profile_id
         LIMIT 1",
        [],
        |row| Ok(InsightPlayer::Profile(row.get::<_, Id>(0)?.0)),
    )
}

#[tokio::test]
#[ignore = "measures a disposable library named by NEONDOJO_INSIGHTS_LIBRARY"]
async fn insights_query_plans() -> Result<()> {
    let path = std::env::var_os(LIBRARY).with_context(|| format!("set {LIBRARY}"))?;
    let store = crate::library::open(path.into()).await?;
    let player = store
        .read(|db| -> Result<_> { Ok(busiest_player(db)?) })
        .await?;
    let all_time = PlayerStatsQuery::new(player);
    let before = Instant::now();
    refresh(&store, all_time)
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    println!(
        "Decision index refresh before the reads: {:.0} ms",
        before.elapsed().as_secs_f64() * 1000.
    );
    store
        .read(move |db| -> Result<()> {
            let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0));
            let scope = |sql: &str| -> rusqlite::Result<i64> {
                let params = ScopeParams::from_query(&all_time);
                db.query_row(
                    &format!("WITH {} {sql}", scope_sql(&all_time)),
                    params_from_iter(params.values()),
                    |row| row.get(0),
                )
            };
            println!(
                "Library: {} matches, {} positions, {} indexed decisions, {} luck rows",
                count("SELECT count(*) FROM matches")?,
                count("SELECT count(*) FROM positions")?,
                count("SELECT count(*) FROM decision_index")?,
                count("SELECT count(*) FROM match_luck")?,
            );
            println!(
                "Scope {player:?}: {} matches, {} against an opponent, {} decisions of both sides",
                scope("SELECT count(*) FROM scoped")?,
                scope(&format!("SELECT count(*) FROM scoped s WHERE {VERSUS}"))?,
                scope(&format!(
                    "SELECT count(*) FROM scoped s JOIN decision_index d ON d.match_id = s.id
                     WHERE {VERSUS} AND +d.player_name IN (s.own_name, s.opponent_name)"
                ))?,
            );
            let thresholds = crate::configuration::sqlite::error_thresholds(db)?;
            let recent = PlayerStatsQuery {
                since: chrono::Local::now()
                    .date_naive()
                    .checked_sub_days(chrono::Days::new(365)),
                ..all_time
            };
            for (label, query) in [("all time", all_time), ("12 months", recent)] {
                let params = ScopeParams::from_query(&query);
                let base = params.values();
                let method: &dyn ToSql = &luck::METHOD;
                let luck_args: [&dyn ToSql; 6] =
                    [base[0], base[1], base[2], base[3], base[4], method];
                let group_args: [&dyn ToSql; 7] = [
                    base[0],
                    base[1],
                    base[2],
                    base[3],
                    base[4],
                    &thresholds.error,
                    &thresholds.blunder,
                ];
                measure(
                    db,
                    &format!("Index candidates, {label}"),
                    &decision_index::report_candidates_sql(&scope_sql(&query)),
                    &base,
                )?;
                measure(
                    db,
                    &format!("Matches, {label}"),
                    &match_rows_sql(&query),
                    &base,
                )?;
                measure(
                    db,
                    &format!("Rates per match, {label}"),
                    &match_rates_sql(&query),
                    &base,
                )?;
                measure(db, &format!("Dice, {label}"), &dice_sql(&query), &base)?;
                measure(db, &format!("Luck, {label}"), &luck_sql(&query), &luck_args)?;
                measure(
                    db,
                    &format!("Decision groups, {label}"),
                    &decision_groups_sql(&query),
                    &group_args,
                )?;
                measure(
                    db,
                    &format!("Analysed matches, {label}"),
                    &analysed_sql(&query),
                    &base,
                )?;
                for (name, focus) in [
                    ("all", InsightFocus::All),
                    ("priming", InsightFocus::Category(InsightCategory::Priming)),
                    ("hitting theme", InsightFocus::Theme(CheckerTheme::Hitting)),
                    ("missed hit note", InsightFocus::Note(CoachNote::MissedHit)),
                    ("wrong pass", InsightFocus::Cube(MistakeKind::WrongPass)),
                ] {
                    let (filter, value) = focus_filter(focus);
                    let args: [&dyn ToSql; 7] = [
                        base[0],
                        base[1],
                        base[2],
                        base[3],
                        base[4],
                        &LIMIT,
                        value.as_ref(),
                    ];
                    measure(
                        db,
                        &format!("Largest errors, {name}, {label}"),
                        &decisions_sql(&query, filter),
                        &args,
                    )?;
                }
                let pending: [&dyn ToSql; 7] =
                    [base[0], base[1], base[2], base[3], base[4], method, &LIMIT];
                measure(
                    db,
                    &format!("Pending luck, {label}"),
                    &pending_luck_sql(&query),
                    &pending,
                )?;
                timed(&format!("Stats read, {label}"), || stats(db, query))?;
                timed(&format!("Insights read, {label}"), || insights(db, query))?;
            }
            Ok(())
        })
        .await
}

#[tokio::test]
async fn query_plans_use_primary_key_lookups_on_decision_index_and_no_dice_subquery() -> Result<()>
{
    let directory = tempfile::tempdir()?;
    let store = crate::library::open(directory.path().join("plan.sqlite3")).await?;
    let player = InsightPlayer::Profile(Uuid::new_v4());
    let thresholds = ErrorThresholds::default();
    let queries = [
        PlayerStatsQuery::new(player),
        PlayerStatsQuery {
            since: chrono::NaiveDate::from_ymd_opt(2025, 1, 1),
            independent_only: true,
            database_id: Some(Uuid::new_v4()),
            format: MatchFormatFilter::ExactLength(7),
            last_n_matches: Some(25),
            ..PlayerStatsQuery::new(player)
        },
    ];
    store
        .read(move |db| -> Result<()> {
            for query in queries {
                let params = ScopeParams::from_query(&query);
                let base = params.values();
                let method: &dyn ToSql = &luck::METHOD;
                let group_args: [&dyn ToSql; 7] = [
                    base[0],
                    base[1],
                    base[2],
                    base[3],
                    base[4],
                    &thresholds.error,
                    &thresholds.blunder,
                ];
                let explain = |sql: &str, args: &[&dyn ToSql]| -> Result<Vec<String>> {
                    Ok(db
                        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                        .query_map(args, |row| row.get::<_, String>(3))?
                        .collect::<rusqlite::Result<Vec<_>>>()?)
                };

                for (name, sql, args) in [
                    ("match_rates", match_rates_sql(&query), base.as_slice()),
                    (
                        "decision_groups",
                        decision_groups_sql(&query),
                        group_args.as_slice(),
                    ),
                    ("analysed", analysed_sql(&query), base.as_slice()),
                ] {
                    let plan = explain(&sql, args)?;
                    ensure!(
                        plan.iter()
                            .filter(|line| line.starts_with("SEARCH d") || line.starts_with("SCAN d"))
                            .all(|line| line.contains("(match_id=?")),
                        "{name} plan did not look up decision_index by match_id: {plan:?}"
                    );
                }

                let dice_plan = explain(&dice_sql(&query), &base)?;
                let positions_scans = dice_plan
                    .iter()
                    .filter(|line| line.contains("positions"))
                    .count();
                ensure!(
                    positions_scans == 1,
                    "dice_sql should touch positions once without a per-row min(ordinal) subquery: {dice_plan:?}"
                );
                ensure!(
                    dice_plan
                        .iter()
                        .filter(|line| line.starts_with("SEARCH p") || line.starts_with("SCAN p"))
                        .all(|line| line.contains("(match_uuid=?")),
                    "dice_sql did not look up positions by match_uuid: {dice_plan:?}"
                );

                let (filter, value) = focus_filter(InsightFocus::Theme(CheckerTheme::Hitting));
                let dec_args: [&dyn ToSql; 7] = [
                    base[0],
                    base[1],
                    base[2],
                    base[3],
                    base[4],
                    &LIMIT,
                    value.as_ref(),
                ];
                let dec_plan = explain(&decisions_sql(&query, filter), &dec_args)?;
                ensure!(
                    dec_plan
                        .iter()
                        .filter(|line| line.starts_with("SEARCH d") || line.starts_with("SCAN d"))
                        .all(|line| line.contains("(match_id=?")),
                    "decisions_sql plan did not look up decision_index by match_id: {dec_plan:?}"
                );

                let luck_args: [&dyn ToSql; 6] =
                    [base[0], base[1], base[2], base[3], base[4], method];
                let _ = explain(&luck_sql(&query), &luck_args)?;
            }
            Ok(())
        })
        .await?;
    store.close().await?;
    Ok(())
}

async fn scoped_library(n: i32) -> (OnLibrary, Uuid) {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let profile = Uuid::new_v4();
    app.store()
        .write(move |tx| -> DomainResult<()> {
            crate::library::query_tests::matches(tx, n)?;
            tx.execute(
                "INSERT INTO player_profiles(id,source_name) VALUES (?1,'Alice')",
                [Id(profile)],
            )?;
            tx.execute(
                "INSERT INTO player_aliases(id,platform,name,profile_id) VALUES (?1,'','Alice',?1)",
                [Id(profile)],
            )?;
            tx.execute(
                "INSERT INTO match_players(match_id,side,alias_id) SELECT id,0,?1 FROM matches",
                [Id(profile)],
            )?;
            tx.execute(
                "UPDATE matches SET played_on='2026-01-10',position_count=0",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    (app, profile)
}

#[tokio::test]
async fn selected_rating_profile_precedes_recent_limit() -> Result<()> {
    let (app, profile) = scoped_library(3).await;
    let label = crate::match_analysis::performance_rating_profile("Example", 2);
    let key = crate::player_insights::rating_profile_id(&label);
    let job = Uuid::new_v4();
    app.store()
        .write(move |tx| -> Result<()> {
            tx.execute(
                "UPDATE matches SET played_on='2025-01-01' WHERE match_no=1",
                [],
            )?;
            let result = serde_json::json!({
                "engine": "Example", "plies": 2, "total_games": 1, "completed_games": 1,
                "total_moves": 1, "analyzed_moves": 1,
                "players": [{"unavailable": 0}, {"unavailable": 0}],
                "performance_rating": {
                    "method": "gnubg_emg_500_v1", "games": 1, "profile": label,
                    "players": [{"player": 0, "value": 3.0}, {"player": 1, "value": 4.0}]
                }
            });
            tx.execute(
                "INSERT INTO jobs(id,match_uuid,kind,plies,status,created_at,updated_at,engine_config,
                     engine_snapshot,source_revision,completed_games,total_games,game_no,result)
                 SELECT ?1,id,'match',2,'completed',0,0,'','{}',source_revision,1,1,NULL,?2
                 FROM matches WHERE match_no=1",
                rusqlite::params![Id(job), result.to_string()],
            )?;
            tx.execute(
                "INSERT INTO match_analysis_games(job_id,game_no,summary)
                 VALUES (?1,1,json_object('completed_games',1,'total_games',1))",
                [Id(job)],
            )?;
            let selected: Id = tx.query_row(
                "SELECT job_id FROM effective_analysis_selections s
                 JOIN matches m ON m.id=s.match_id WHERE m.match_no=1",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(selected.0, job);
            Ok(())
        })
        .await?;
    let mut query = PlayerStatsQuery::new(InsightPlayer::Profile(profile));
    query.last_n_matches = Some(1);
    query.rating_profile = Some(key);
    assert_eq!(app.facade.get_player_stats(query).await?.record.matches, 1);
    assert_eq!(indexed_matches(&app).await, [1]);
    query.rating_profile = Some(crate::player_insights::rating_profile_id(
        &crate::match_analysis::performance_rating_profile("Example", 3),
    ));
    assert_eq!(app.facade.get_player_stats(query).await?.record.matches, 0);
    app.close().await;
    Ok(())
}

async fn indexed_matches(app: &OnLibrary) -> Vec<i32> {
    app.store()
        .read(|db| -> DomainResult<_> {
            Ok(db
                .prepare(
                    "SELECT m.match_no FROM decision_index_matches d
                     JOIN matches m ON m.id=d.match_id ORDER BY m.match_no",
                )?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn phase3_stats_refresh_only_the_last_n_matches() {
    let bench = crate::library::query_tests::benchmark();
    let (n, limit) = if bench { (200, 20) } else { (12, 2) };
    let (app, profile) = scoped_library(n).await;
    let request = PlayerStatsQuery {
        last_n_matches: Some(limit),
        ..PlayerStatsQuery::new(InsightPlayer::Profile(profile))
    };
    let mut cold = Vec::new();
    let mut warm = Vec::new();
    for _ in 0..if bench { 8 } else { 1 } {
        app.store()
            .write(|tx| -> DomainResult<()> {
                tx.execute("DELETE FROM decision_index_matches", [])?;
                Ok(())
            })
            .await
            .unwrap();
        for times in [&mut cold, &mut warm] {
            let start = Instant::now();
            let stats = app.facade.get_player_stats(request).await.unwrap();
            times.push(start.elapsed());
            assert_eq!(stats.record.matches, limit);
        }
    }
    let ids = indexed_matches(&app).await;
    if bench {
        app.store()
            .read(move |db| -> Result<()> {
                let scope = ScopeParams::from_query(&request);
                measure(
                    db,
                    "Scoped index candidates",
                    &decision_index::report_candidates_sql(&scope_sql(&request)),
                    &scope.values(),
                )
            })
            .await
            .unwrap();
        cold[1..].sort();
        warm[1..].sort();
        println!(
            "last {limit} of {n}: median unindexed {:?}, current {:?}, indexed {} matches",
            cold[4],
            warm[4],
            ids.len()
        );
    }
    assert_eq!(ids, (n - limit as i32 + 1..=n).collect::<Vec<_>>());
    app.close().await;
}

#[tokio::test]
async fn phase3_virtual_insights_apply_filters_before_the_limit() {
    let (app, profile) = scoped_library(10).await;
    let group = Uuid::new_v4();
    let database = app
        .store()
        .write(move |tx| -> DomainResult<Uuid> {
            tx.execute(
                "INSERT INTO virtual_player_profiles(id,name) VALUES (?1,'Group')",
                [Id(group)],
            )?;
            tx.execute(
                "INSERT INTO virtual_player_members(virtual_id,profile_id) VALUES (?1,?2)",
                [Id(group), Id(profile)],
            )?;
            tx.execute_batch(
                "UPDATE matches SET played_on='2025-01-01' WHERE match_no=10;
                 UPDATE matches SET match_length=0 WHERE match_no=9;
                 UPDATE matches SET match_length=5 WHERE match_no=8;
                 UPDATE matches SET database_id=x'00000000000000000000000000000001' WHERE match_no=7;
                 UPDATE matches SET play_assisted=1 WHERE match_no=6;
                 DELETE FROM match_players WHERE match_id=(SELECT id FROM matches WHERE match_no=5);
                 UPDATE matches SET created_at=4 WHERE match_no=3;",
            )?;
            Ok(crate::store::matches_sqlite::default_database_id(tx)?)
        })
        .await
        .unwrap();
    let mut request = PlayerStatsQuery {
        player: InsightPlayer::Virtual(group),
        since: chrono::NaiveDate::from_ymd_opt(2026, 1, 1),
        independent_only: true,
        database_id: Some(database),
        format: MatchFormatFilter::ExactLength(7),
        last_n_matches: Some(0),
        ..PlayerStatsQuery::new(InsightPlayer::Virtual(group))
    };
    let empty = app.facade.get_player_insights(request).await.unwrap();
    assert_eq!(empty.matches, 0);
    assert!(indexed_matches(&app).await.is_empty());
    request.last_n_matches = Some(1);
    let result = app.facade.get_player_insights(request).await.unwrap();
    assert_eq!(result.matches, 1);
    // Matches 3 and 4 tie on played and created dates. The lower UUID wins.
    assert_eq!(indexed_matches(&app).await, [3]);
    request.format = MatchFormatFilter::Money;
    app.facade.get_player_stats(request).await.unwrap();
    assert_eq!(indexed_matches(&app).await, [3, 9]);
    app.close().await;
}
