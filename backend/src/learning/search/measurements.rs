//! Opt-in SQL measurements on a freshly generated library.
use super::*;
use anyhow::{Result, ensure};
use rusqlite::{StatementStatus, types::Value};
use std::time::Instant;

const NOW: i64 = 1_796_644_800_000_000;
const DECK: u128 = 32;
const PAGE: i64 = 50;
const ALLOWANCE: &str = include_str!("../reviews/daily_allowance.sql");

fn measure(db: &Connection, name: &str, sql: &str, args: &[Value]) -> Result<Vec<Vec<Value>>> {
    let bind = || rusqlite::params_from_iter(args);
    let plan = db
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
        .query_map(bind(), |r| r.get::<_, String>(3))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = db.prepare(sql)?;
    let cols = stmt.column_count();
    let mut fetched = Vec::new();
    let mut times = Vec::new();
    let mut steps = 0;
    for run in 0..6 {
        fetched.clear();
        stmt.reset_status(StatementStatus::VmStep);
        stmt.reset_status(StatementStatus::FullscanStep);
        let before = Instant::now();
        let mut rows = stmt.query(bind())?;
        while let Some(row) = rows.next()? {
            fetched.push(
                (0..cols)
                    .map(|i| row.get(i))
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            );
        }
        let elapsed = before.elapsed();
        drop(rows);
        steps = stmt.get_status(StatementStatus::VmStep);
        if run > 0 {
            times.push(elapsed.as_secs_f64() * 1000.);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "{name}: {:.2} ms median, {} VM steps, {} rows",
        times[2],
        steps,
        fetched.len()
    );
    println!("  {}", plan.join("\n  "));
    if matches!(
        name,
        "Selected deck count" | "Selected deck page" | "Daily introductions"
    ) {
        ensure!(
            stmt.get_status(StatementStatus::FullscanStep) < 1_000,
            "{name} scanned beyond the selected deck or study day"
        );
    }
    Ok(fetched)
}

fn check_queue(row: &[Value], items: &[u128], all: &[u128]) -> Result<()> {
    // Index zero holds native cards. Each imported home has separate daily limits.
    let home = |id: u128| {
        if id.is_multiple_of(7) {
            0
        } else {
            ((id - 1) / 750 + 1) as usize
        }
    };
    let mut waiting = [0i64; 65];
    let mut introduced = [0i64; 65];
    for &id in all {
        if id % 5 != 0 && id % 4 == 0 {
            waiting[home(id)] += 1;
        }
        if id % 5 != 0 && id % 499 == 0 {
            introduced[home(id)] += 1;
        }
    }
    let mut reviews = [0i64; 65];
    let mut new = [0i64; 65];
    let mut next = None;
    let mut future = i64::MAX;
    for &id in items {
        let home = home(id);
        let fresh = id % 5 == 0;
        let delta = ((id % 97 + 1) as i64) * 60_000_000;
        if !fresh && id % 4 != 0 {
            future = future.min(NOW + delta);
            continue;
        }
        if fresh {
            new[home] += 1;
        } else {
            reviews[home] += 1;
        }
        let review_left = 200 - 6 * introduced[home];
        let available = home == 0
            || if fresh {
                introduced[home] < 20 && review_left > waiting[home]
            } else {
                review_left > 0
            };
        if available {
            let key = (fresh, NOW - delta, id);
            next = Some(next.map_or(key, |previous| std::cmp::min(key, previous)));
        }
    }
    let mut new_available = new[0].min(10);
    let mut review_available = reviews[0];
    for home in 1..=64 {
        let review_left = (200 - 6 * introduced[home]).max(0);
        review_available += reviews[home].min(review_left);
        new_available += new[home]
            .min(20 - introduced[home])
            .min((review_left - waiting[home]).max(0))
            .max(0);
    }
    let new_count = new.iter().sum::<i64>();
    let expected = vec![
        Value::Integer(items.len() as i64),
        Value::Integer(reviews.iter().sum::<i64>() + new_count),
        Value::Integer(review_available),
        Value::Integer(new_count),
        Value::Integer(new_available),
        Value::Integer(future),
        uuid(Uuid::from_u128(next.unwrap().2)),
    ];
    ensure!(
        row == expected,
        "Wrong queue result: {row:?}, expected {expected:?}"
    );
    Ok(())
}

fn metrics(db: &Connection) -> Result<()> {
    let now = DateTime::<Utc>::from_timestamp_micros(NOW).unwrap();
    let deck = Uuid::from_u128(DECK);
    let member = |i: u128| {
        let home = (i - 1) / 750 + 1;
        home == DECK || (i.is_multiple_of(31) && home % 64 + 1 == DECK)
    };
    let card_page =
        |name: &str, selected: Option<Uuid>, q: CardQuery, expected: Vec<u128>| -> Result<()> {
            let q = CardQuery {
                deck_id: selected,
                ..q
            };
            let count = count_query(&q, now);
            let page = page_query(&q, now, PAGE, None, None);
            ensure!(
                measure(db, &format!("{name} count"), &count.text, &count.params)?[0][0]
                    == Value::Integer(expected.len() as i64),
                "Wrong {name} total"
            );
            let target = expected
                .into_iter()
                .filter(|n| q.after.is_none_or(|after| *n > after.as_u128()))
                .take(PAGE as usize + 1)
                .collect::<Vec<_>>();
            let result = measure(db, &format!("{name} page"), &page.text, &page.params)?;
            let ids = result
                .iter()
                .map(|r| match &r[0] {
                    Value::Blob(b) => Ok(Uuid::from_slice(b)?.as_u128()),
                    _ => anyhow::bail!("Invalid card ID"),
                })
                .collect::<Result<Vec<_>>>()?;
            ensure!(ids == target, "Wrong {name} page");
            Ok(())
        };
    let all = (1..=48000u128).collect::<Vec<_>>();
    let deck_cards = all
        .iter()
        .copied()
        .filter(|i| member(*i))
        .collect::<Vec<_>>();
    let cursor = Some(Uuid::from_u128(23575));
    card_page(
        "All cards",
        None,
        CardQuery {
            after: cursor,
            ..Default::default()
        },
        all.clone(),
    )?;
    card_page(
        "Selected deck",
        Some(deck),
        CardQuery {
            after: cursor,
            ..Default::default()
        },
        deck_cards.clone(),
    )?;
    let text = || CardQuery {
        q: Some("anchor".into()),
        ..Default::default()
    };
    card_page(
        "Selected deck + text",
        Some(deck),
        text(),
        deck_cards
            .iter()
            .copied()
            .filter(|i| i % 101 == 0)
            .collect(),
    )?;
    card_page(
        "All decks + text",
        None,
        text(),
        all.iter().copied().filter(|i| i % 101 == 0).collect(),
    )?;
    let topics = CardQuery {
        topics: Some("race".into()),
        ..Default::default()
    };
    card_page(
        "Selected deck + topic",
        Some(deck),
        topics,
        deck_cards.iter().copied().filter(|i| i % 23 == 0).collect(),
    )?;
    card_page(
        "Selected deck + annotation",
        Some(deck),
        CardQuery {
            comment: Some("source annotation".into()),
            ..Default::default()
        },
        deck_cards.iter().copied().filter(|i| i % 7 == 0).collect(),
    )?;
    let sorted = page_query(
        &CardQuery {
            deck_id: Some(deck),
            ..Default::default()
        },
        now,
        PAGE,
        Some(450),
        Some((CardTableSort::Question, false)),
    );
    let mut expected = deck_cards.clone();
    expected.sort_by_key(|i| (i % 101 == 0, *i));
    let sorted = measure(
        db,
        "Selected deck question sort, page 10",
        &sorted.text,
        &sorted.params,
    )?;
    ensure!(
        sorted.len() == 51
            && sorted
                .iter()
                .zip(&expected[450..])
                .all(|(r, id)| r[0] == uuid(Uuid::from_u128(*id))),
        "Wrong question-sorted page"
    );
    let counts = measure(
        db,
        "Deck picker metadata",
        &format!(
            "{} ORDER BY d.created_at,d.id",
            crate::learning::sqlite::DECK
        ),
        &[],
    )?;
    ensure!(
        counts.len() == 64 && counts[31][4] == Value::Integer(deck_cards.len() as i64),
        "Wrong deck picker totals"
    );
    let ids: Vec<_> = (1..=64)
        .map(|id| Uuid::from_u128(id).simple().to_string())
        .collect();
    let batch = measure(
        db,
        "All deck queue counts",
        crate::learning::reviews::sqlite::DECK_COUNTS_SQL,
        &[
            Value::Null,
            NOW.into(),
            10.into(),
            serde_json::to_string(&ids)?.into(),
        ],
    )?;
    let selected = batch.iter().find(|row| row[0] == uuid(deck)).unwrap();
    let start = (now - chrono::Duration::hours(8)).timestamp_micros();
    let native = measure(db, "Daily introductions", ALLOWANCE, &[start.into()])?;
    let today = (1..=48000)
        .filter(|i| i % 499 == 0 && i % 7 == 0 && i % 5 != 0)
        .count() as i64;
    ensure!(
        native[0][1] == Value::Integer(today),
        "Wrong daily introduction count"
    );
    let queue = crate::learning::reviews::sqlite::queue_sql(db)?;
    for (name, id, items) in [
        ("Study overview", Value::Null, &all),
        ("Selected deck queue", uuid(deck), &deck_cards),
    ] {
        let result = measure(db, name, queue, &[id, NOW.into(), 10.into()])?;
        ensure!(result.len() == 1, "Queue should return one aggregate row");
        check_queue(&result[0], items, &all)?;
        if name == "Selected deck queue" {
            ensure!(
                selected[1..3] == result[0][2..4] && selected[4] == result[0][1],
                "Wrong batch review/new counts"
            );
            let count = |v: &Value| match v {
                Value::Integer(n) => *n,
                _ => panic!("expected count"),
            };
            ensure!(
                count(&selected[3]) == count(&result[0][2]) + count(&result[0][4]),
                "Wrong batch daily count"
            );
        }
    }
    println!(
        "SQLite {}, {} cards, {} selected, {} reviews",
        rusqlite::version(),
        all.len(),
        deck_cards.len(),
        db.query_row("SELECT count(*) FROM card_reviews", [], |r| r
            .get::<_, i64>(0))?
    );
    Ok(())
}

#[tokio::test]
#[ignore = "generates a 48,000-card library and prints SQLite query plans and timings"]
async fn study_query_plans() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let library = crate::library::open(temp.path().join("study.sqlite")).await?;
    library
        .write(|tx| -> Result<()> {
            tx.execute_batch(include_str!("study_query_fixture.sql"))?;
            Ok(())
        })
        .await?;
    library.read(metrics).await?;
    Ok(())
}
