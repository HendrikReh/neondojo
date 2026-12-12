//! Opt-in query plans and timings of Stats and Insights on a disposable copy
//! of a library. Opening the copy migrates it and builds its decision index,
//! so never point it at a library in use.
use super::*;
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
