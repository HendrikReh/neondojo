use super::{REVIEW_STREAK_SQL, local_midnight_utc, review_streak, summary};
use crate::sqlite_store::codec::Micros;
use chrono::{Duration, Local, NaiveDate};
use rusqlite::{Connection, StatementStatus};
use std::time::Instant;

fn review_db() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE card_reviews(reviewed_at INTEGER, card_id BLOB, request_id BLOB);",
    )
    .unwrap();
    db.execute_batch(include_str!("../../../library/schema_v7.sql"))
        .unwrap();
    db
}

#[test]
fn streak_spans_more_than_a_year_and_stops_at_a_gap() {
    let db = review_db();
    let today = Local::now().date_naive();
    for n in (1..=400).chain([1, 402]) {
        db.execute(
            "INSERT INTO card_reviews(reviewed_at) VALUES (?1)",
            [Micros(local_midnight_utc(today - Duration::days(n)))],
        )
        .unwrap();
    }
    assert_eq!(review_streak(&db, today).unwrap(), 400);
}

#[test]
fn streak_observes_local_days_and_skips_only_a_missing_today() {
    for (month, day) in [(3, 30), (10, 26)] {
        let db = review_db();
        let today = NaiveDate::from_ymd_opt(2026, month, day).unwrap();
        let midnight = |days| local_midnight_utc(today - Duration::days(days));
        let check = |expected| assert_eq!(review_streak(&db, today).unwrap(), expected);
        let insert = |at| {
            db.execute(
                "INSERT INTO card_reviews(reviewed_at) VALUES (?1)",
                [Micros(at)],
            )
            .unwrap();
        };
        check(0);
        insert(midnight(-1));
        insert(midnight(3));
        check(0);
        insert(midnight(1));
        insert(midnight(0) - Duration::microseconds(1));
        check(1);
        insert(midnight(0));
        insert(midnight(-1) - Duration::microseconds(1));
        check(2);
        insert(midnight(2));
        check(4);
    }
}

fn work(db: &Connection, today: NaiveDate, print_plan: bool) -> rusqlite::Result<(i32, i32)> {
    let date = today.to_string();
    if print_plan {
        let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {REVIEW_STREAK_SQL}"))?;
        for detail in plan.query_map([&date], |r| r.get::<_, String>(3))? {
            println!("{}", detail?);
        }
    }
    let mut stmt = db.prepare(REVIEW_STREAK_SQL)?;
    let mut rows = stmt.query([date])?;
    while rows.next()?.is_some() {}
    drop(rows);
    Ok((
        stmt.get_status(StatementStatus::FullscanStep),
        stmt.get_status(StatementStatus::VmStep),
    ))
}

#[test]
fn streak_work_stops_at_first_gap() {
    let db = review_db();
    let today = NaiveDate::from_ymd_opt(2026, 10, 26).unwrap();
    for days in [0, 1, 3] {
        db.execute(
            "INSERT INTO card_reviews(reviewed_at) VALUES (?1)",
            [Micros(local_midnight_utc(today - Duration::days(days)))],
        )
        .unwrap();
    }
    let (_, small) = work(&db, today, false).unwrap();
    for days in [1, 30] {
        db.execute(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<4096)
            INSERT INTO card_reviews(reviewed_at) SELECT ?1+i FROM n",
            [Micros(local_midnight_utc(today - Duration::days(days)))],
        )
        .unwrap();
    }
    assert_eq!(review_streak(&db, today).unwrap(), 2);
    let (scans, large) = work(&db, today, false).unwrap();
    assert_eq!(scans, 0, "scanned duplicate reviews or unrelated history");
    assert!(
        large <= small + 20,
        "streak VM steps grew from {small} to {large}"
    );
}

#[tokio::test]
#[ignore = "generates a temporary SQLite library with 100,000 card reviews"]
async fn study_streak_benchmark() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("streak.sqlite")).await?;
    let today = Local::now().date_naive();
    // Use expires_at as the sequence number for synthetic sessions. Only the last
    // 300 reviews fall within the streak, with 100 on each of three local days.
    store.write(move |tx| -> anyhow::Result<()> {
        tx.execute_batch(
            "INSERT INTO decks(id,name,created_at) VALUES(zeroblob(16),'Study',0);
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<1000)
             INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at,review_count)
             SELECT unhex(printf('%032x',i)),printf('card-%d',i),'{\"kind\":\"checker\"}',0,0,0,100 FROM n;
             INSERT INTO deck_cards(deck_id,card_id) SELECT zeroblob(16),id FROM learning_cards;
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100000)
             INSERT INTO review_sessions(id,card_id,card_version,expires_at)
             SELECT unhex(printf('%032x',i)),unhex(printf('%032x',(i-1)%1000+1)),(i-1)/1000,i FROM n;"
        )?;
        tx.execute("INSERT INTO card_reviews(card_id,request_id,session_id,rating,result,reviewed_at)
            SELECT card_id,id,id,'good','{}',?1 - (expires_at%1000)*86400000000 + expires_at
            FROM review_sessions WHERE expires_at<=99700",
            [Micros(local_midnight_utc(today - Duration::days(30)))])?;
        for day in 0..3 {
            tx.execute("INSERT INTO card_reviews(card_id,request_id,session_id,rating,result,reviewed_at)
                SELECT card_id,id,id,'good','{}',?1+expires_at FROM review_sessions
                WHERE expires_at BETWEEN ?2 AND ?2+99",
                rusqlite::params![Micros(local_midnight_utc(today - Duration::days(day))), 99701+day*100])?;
        }
        tx.execute_batch("ANALYZE")?;
        Ok(())
    }).await?;
    store
        .read(move |db| -> anyhow::Result<()> {
            let (scans, steps) = work(db, today, true)?;
            println!(
                "SQLite {} streak scans={scans} steps={steps}",
                rusqlite::version()
            );
            assert_eq!(scans, 0, "streak scanned the migrated library");
            let mut samples = Vec::new();
            for _ in 0..8 {
                let start = Instant::now();
                let days = review_streak(db, today).unwrap();
                samples.push(start.elapsed());
                assert_eq!(days, 3);
            }
            samples[1..].sort();
            println!("streak_ns={}", samples[4].as_nanos());
            Ok(())
        })
        .await?;
    let mut samples = Vec::new();
    for _ in 0..8 {
        let start = Instant::now();
        let overview = summary(&store).await.unwrap();
        samples.push(start.elapsed());
        assert_eq!(overview.card_count, 1000);
        assert_eq!(overview.streak_days, 3);
        assert_eq!(overview.reviews_today, 100);
        assert_eq!(overview.retention_7d, Some(1.0));
    }
    samples[1..].sort();
    println!("summary_ns={}", samples[4].as_nanos());
    store.close().await?;
    Ok(())
}
