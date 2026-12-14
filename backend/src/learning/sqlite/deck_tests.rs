use super::{Deck, Store, Uuid, list_decks, read_deck, read_decks};
use crate::{
    learning::reviews::sqlite::{Queue, queue, queue_sql, summary},
    sqlite_store::codec::{Id, Micros},
};
use chrono::Utc;
use rusqlite::{
    StatementStatus,
    trace::{TraceEvent, TraceEventCodes},
};
use std::{cell::Cell, time::Instant};

/// Each deck has 128 due reviews, 128 due new cards and 256 future reviews.
async fn seed(store: &Store, decks: i64, homes: i64) -> anyhow::Result<()> {
    store.write(move |tx| -> anyhow::Result<()> {
        tx.execute_batch(
            "INSERT INTO anki_source_packages VALUES('fixture');
             INSERT INTO anki_deck_presets(package,source_id,name,settings)
             VALUES('fixture',1,'Study','{\"new\":{\"perDay\":20},\"rev\":{\"perDay\":64}}');
             UPDATE learning_preferences SET new_cards_per_day=10;",
        )?;
        tx.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<?1)
             INSERT INTO decks(id,name,created_at)
             SELECT unhex(printf('%032x',i)),printf('Deck %d',i),0 FROM n", [decks])?;
        tx.execute_batch(
            "INSERT INTO anki_package_decks(package,source_id,name,preset_id)
             SELECT 'fixture',rowid,name,1 FROM decks;
             CREATE TEMP TABLE fixture AS
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<512)
             SELECT d.id AS deck,d.rowid AS home,i,
                    unhex(printf('%032x',(d.rowid-1)*512+i)) AS card
             FROM decks d CROSS JOIN n;
             INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at,review_count)
             SELECT card,hex(card),'{}',iif(i<=256,0,4102444800000000),0,0,i>128 FROM fixture;
             INSERT INTO deck_cards SELECT deck,card FROM fixture;",
        )?;
        tx.execute("INSERT INTO anki_card_homes(card_id,package,source_id,source_card_id)
             SELECT card,'fixture',home,rowid FROM fixture WHERE home<=?1", [homes])?;
        tx.execute_batch("DROP TABLE fixture; ANALYZE")?;
        Ok(())
    }).await
}

fn counts(d: &Deck) -> (i64, i64, u64, u64, u64) {
    (
        d.card_count,
        d.due_count,
        d.review_due_count,
        d.new_count,
        d.today_due_count,
    )
}

#[tokio::test]
async fn deck_picker_preserves_empty_shared_future_and_limited_counts() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("decks.sqlite")).await?;
    seed(&store, 2, 1).await?;
    store
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "INSERT INTO decks(id,name,created_at) VALUES
                (x'00000000000000000000000000000003','Empty',0),
                (x'00000000000000000000000000000004','Future',0),
                (x'00000000000000000000000000000005','Mixed',0);
             INSERT INTO deck_cards SELECT d.id,c.id FROM decks d, learning_cards c
             WHERE d.name='Future' AND c.due_at>0;
             INSERT INTO deck_cards SELECT d.id,c.id FROM decks d, learning_cards c
             WHERE d.name='Mixed' AND c.due_at=0;",
            )?;
            Ok(())
        })
        .await?;
    // Shared cards still use their original home's allowance in the overview.
    let mixed = summary(&store).await.unwrap();
    assert_eq!(
        (mixed.card_count, mixed.review_due_count, mixed.today_count),
        (1024, 192, 202)
    );
    let decks = list_decks(&store).await.unwrap();
    let expected = [
        (512, 256, 64, 128, 64),
        (512, 256, 128, 128, 138),
        (0, 0, 0, 0, 0),
        (512, 0, 0, 0, 0),
        (512, 512, 192, 256, 202),
    ];
    assert_eq!(decks.len(), expected.len());
    store
        .read(move |db| -> anyhow::Result<()> {
            for (i, (deck, expected)) in decks.iter().zip(expected).enumerate() {
                assert_eq!(deck.id, Uuid::from_u128(i as u128 + 1));
                assert_eq!(counts(deck), expected, "{}", deck.name);
                let one = read_deck(db, deck.id, Utc::now()).unwrap();
                assert_eq!(counts(&one), expected, "{}", deck.name);
            }
            Ok(())
        })
        .await?;
    // A completely exhausted budget must not erase the raw due count.
    store
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "UPDATE learning_preferences SET new_cards_per_day=0;
             UPDATE anki_package_decks SET review_limit=0, new_limit=0;",
            )?;
            Ok(())
        })
        .await?;
    let capped = list_decks(&store).await.unwrap();
    assert_eq!(counts(&capped[0]), (512, 256, 0, 128, 0));
    assert_eq!(counts(&capped[1]), (512, 256, 128, 128, 128));
    assert_eq!(counts(&capped[4]), (512, 512, 128, 256, 128));
    store.close().await
}

fn measure_steps<T>(db: &rusqlite::Connection, read: impl FnOnce() -> T) -> (T, i32) {
    // VM counters accumulate across executions of a cached statement.
    db.flush_prepared_statement_cache();
    thread_local! { static STEPS: Cell<i32> = const { Cell::new(0) }; }
    STEPS.set(0);
    db.trace_v2(
        TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(|event| {
            if let TraceEvent::Profile(stmt, _) = event {
                STEPS.set(STEPS.get() + stmt.get_status(StatementStatus::VmStep));
            }
        }),
    );
    let result = read();
    db.trace_v2(TraceEventCodes::empty(), None);
    (result, STEPS.get())
}

#[tokio::test]
async fn deck_picker_reads_native_card_availability_once() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("work.sqlite")).await?;
    seed(&store, 8, 0).await?;
    store
        .read(|db| -> anyhow::Result<()> {
            let (deck, steps) = measure_steps(db, || {
                read_deck(db, Uuid::from_u128(4), Utc::now()).unwrap()
            });
            assert_eq!(counts(&deck), (512, 256, 128, 128, 138));
            println!("Single native deck: {steps} VM steps");
            // Leave headroom for planner changes, but reject repeated card lookups
            // or a scan of all eight decks when only one was requested.
            assert!(
                (1..32_000).contains(&steps),
                "one native deck took {steps} VM steps"
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn preset_counts_reserve_each_waiting_review_once_across_decks() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("shared.sqlite")).await?;
    seed(&store, 1, 1).await?;
    // Two reviews use two of the three slots. One is shared, one is only
    // in the original deck. A third has no memberships and takes no slot.
    store
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "UPDATE anki_package_decks SET review_limit=3;
                UPDATE learning_cards SET due_at=4102444800000000 WHERE rowid>131;
                DELETE FROM deck_cards WHERE card_id=(SELECT id FROM learning_cards WHERE rowid=131);
                INSERT INTO decks(id,name,created_at) VALUES
                   (unhex(printf('%032x',2)),'Shared',0),(unhex(printf('%032x',3)),'New only',0);
                INSERT INTO deck_cards SELECT d.id,c.id FROM decks d CROSS JOIN learning_cards c
                WHERE (d.name IN ('Shared','New only') AND c.rowid<=3)
                   OR (d.name='Shared' AND c.rowid=129);",
            )?;
            Ok(())
        })
        .await?;
    let decks = list_decks(&store).await.unwrap();
    let expected = [(511, 130, 2, 128, 3), (4, 4, 1, 3, 2), (3, 3, 0, 3, 1)];
    assert_eq!(decks.len(), expected.len());
    store
        .read(move |db| -> anyhow::Result<()> {
            for (deck, want) in decks.iter().zip(expected) {
                assert_eq!(counts(deck), want, "{}", deck.name);
                let one = read_deck(db, deck.id, Utc::now()).unwrap();
                assert_eq!(counts(&one), want, "{}", deck.name);
            }
            Ok(())
        })
        .await?;
    store.close().await
}

async fn sparse_due_cards(store: &Store) -> anyhow::Result<()> {
    // Keep four new cards and four reviews due per deck.
    store
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "UPDATE learning_cards SET due_at=4102444800000000
                 WHERE (rowid-1)%128>=4; ANALYZE",
            )?;
            Ok(())
        })
        .await
}

#[tokio::test]
async fn preset_counts_skip_future_cards_before_applying_limits() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("sparse.sqlite")).await?;
    seed(&store, 8, 8).await?;
    sparse_due_cards(&store).await?;
    store
        .read(|db| -> anyhow::Result<()> {
            let (decks, steps) = measure_steps(db, || read_decks(db, None, Utc::now()).unwrap());
            assert_eq!(decks.len(), 8);
            for deck in decks {
                assert_eq!(counts(&deck), (512, 8, 4, 4, 8));
            }
            println!("Sparse preset counts: {steps} VM steps");
            assert!(
                (1..300_000).contains(&steps),
                "sparse deck list took {steps} VM steps"
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
#[ignore = "generates temporary libraries with 64 decks and 32,768 cards"]
async fn deck_picker_benchmark() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for (label, expected) in [
        ("anki", (512, 256, 64, 128, 64)),
        ("sparse", (512, 8, 4, 4, 8)),
        ("native", (512, 256, 128, 128, 138)),
    ] {
        let store = crate::library::open(dir.path().join(format!("{label}.sqlite"))).await?;
        seed(&store, 64, if label == "native" { 0 } else { 64 }).await?;
        if label == "sparse" {
            sparse_due_cards(&store).await?;
        }
        store
            .read(move |db| -> anyhow::Result<()> {
                use crate::learning::reviews::sqlite::{DECK_COUNTS_SQL, NATIVE_DECK_COUNTS_SQL};
                use crate::sqlite_store::codec::Ids;
                let sql = if label == "native" {
                    NATIVE_DECK_COUNTS_SQL
                } else {
                    DECK_COUNTS_SQL
                };
                let (_, steps) = measure_steps(db, || read_decks(db, None, Utc::now()).unwrap());
                println!("{label} {steps} VM steps");
                let ids: Vec<_> = (1..=64).map(Uuid::from_u128).collect();
                let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                let now = Micros(Utc::now());
                let ids = Ids(&ids);
                let args = if label == "native" {
                    rusqlite::params![ids, now, 10]
                } else {
                    rusqlite::params![None::<Id>, now, 10, ids]
                };
                for line in plan.query_map(args, |r| r.get::<_, String>(3))? {
                    println!("{label} {}", line?);
                }
                Ok(())
            })
            .await?;
        let mut samples = Vec::new();
        for _ in 0..8 {
            let start = Instant::now();
            let decks = list_decks(&store).await.unwrap();
            samples.push(start.elapsed());
            assert_eq!(decks.len(), 64);
            for (i, d) in decks.iter().enumerate() {
                assert_eq!(d.id, Uuid::from_u128(i as u128 + 1));
                assert_eq!(counts(d), expected);
            }
        }
        samples[1..].sort();
        println!("{label}_ns={}", samples[4].as_nanos());
        store.close().await?;
    }
    Ok(())
}

type QueueCounts = (i64, i64, i64, i64, i64);

fn queue_counts(q: &Queue) -> QueueCounts {
    (q.total, q.raw_due, q.reviews, q.new, q.new_available)
}

#[tokio::test]
async fn native_queue_deduplicates_cards_and_resumes_current_attempts() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("queue.sqlite")).await?;
    seed(&store, 2, 0).await?;
    store
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "DELETE FROM deck_cards;
                INSERT INTO deck_cards SELECT d.id,c.id FROM decks d, learning_cards c
                WHERE c.rowid IN (1,2,3,257) OR (d.rowid=2 AND c.rowid IN (129,130,131));
                UPDATE learning_cards SET due_at=10 WHERE rowid IN (129,130);
                UPDATE learning_cards SET due_at=11 WHERE rowid=131;
                UPDATE learning_cards SET due_at=5 WHERE rowid=1;
                INSERT INTO review_sessions
                   (id,card_id,card_version,expires_at,attempt_request_id,attempt_input,attempt_result)
                SELECT id,id,rowid=2,100,id,'{}','{}' FROM learning_cards WHERE rowid IN (2,3);",
            )?;
            Ok(())
        })
        .await?;
    store
        .read(|db| -> anyhow::Result<()> {
            let at = |t| Micros(chrono::DateTime::from_timestamp_micros(t).unwrap());
            // Only a deck may resume an attempt while new cards are paused.
            let early = queue(db, None, at(9), 0).unwrap();
            assert_eq!(
                (early.raw_due, early.first, early.next_due),
                (3, None, Some(at(10)))
            );
            let read = |id, remaining| queue(db, id, at(10), remaining).unwrap();
            let all = read(None, 1);
            assert_eq!(queue_counts(&all), (7, 5, 2, 3, 1));
            assert_eq!(all.next_due, Some(at(11)));
            assert_eq!(all.first, Some(Id(Uuid::from_u128(129))));
            let deck = Some(Id(Uuid::from_u128(1)));
            assert_eq!(read(deck, 1).first, Some(Id(Uuid::from_u128(2))));
            let paused = read(deck, 0);
            assert_eq!(
                (paused.total, paused.raw_due, paused.new_available),
                (4, 3, 0)
            );
            assert_eq!(paused.first, Some(Id(Uuid::from_u128(3))));
            let empty = read(Some(Id(Uuid::from_u128(99))), 10);
            assert_eq!((empty.total, empty.first, empty.next_due), (0, None, None));
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn native_queue_avoids_preset_ranking() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("native.sqlite")).await?;
    seed(&store, 8, 0).await?;
    store
        .read(|db| -> anyhow::Result<()> {
            let now = Micros(Utc::now());
            let (all, overview_steps) = measure_steps(db, || queue(db, None, now, 10).unwrap());
            let (one, deck_steps) = measure_steps(db, || {
                queue(db, Some(Id(Uuid::from_u128(4))), now, 10).unwrap()
            });
            assert_eq!(queue_counts(&all), (4096, 2048, 1024, 1024, 10));
            assert_eq!(queue_counts(&one), (512, 256, 128, 128, 10));
            println!(
                "Native overview {overview_steps} VM steps, selected deck {deck_steps} VM steps"
            );
            // Allow headroom for planner changes, but reject ranking every due card by home.
            assert!(
                (1..450_000).contains(&overview_steps),
                "overview took {overview_steps} steps"
            );
            assert!(
                (1..55_000).contains(&deck_steps),
                "deck took {deck_steps} steps"
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn preset_queue_preserves_shared_held_and_suspended_cards() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("holds.sqlite")).await?;
    seed(&store, 1, 1).await?;
    // One new card is due at zero. The two shared reviews have a temporary
    // hold and a suspension. The final review is due at 20.
    store.write(|tx| -> anyhow::Result<()> {
        tx.execute_batch(
            "DELETE FROM deck_cards WHERE card_id NOT IN
                (SELECT id FROM learning_cards WHERE rowid IN (1,129,130,257));
             UPDATE learning_cards SET due_at=20 WHERE rowid=257;
             INSERT INTO decks(id,name,created_at) VALUES(unhex(printf('%032x',2)),'Shared',0);
             INSERT INTO deck_cards SELECT d.id,c.id FROM decks d CROSS JOIN learning_cards c
                WHERE d.name='Shared' AND c.rowid IN (129,130);
             INSERT INTO anki_note_types VALUES ('fixture',1,'{}');
             INSERT INTO anki_collection_timing VALUES ('fixture',0,NULL,4);
             INSERT INTO anki_notes SELECT 'fixture',hex(id),rowid,1,0,0,0,0,0,'','','prompt'
                FROM learning_cards WHERE rowid IN (129,130);
             INSERT INTO anki_card_schedules SELECT 'fixture',rowid,rowid,1,0,0,-1,2,2,0,5,2500,1,0,0,0,0,0,''
                FROM learning_cards WHERE rowid IN (129,130);
             INSERT INTO anki_imported_progress SELECT id,'fixture',rowid,
                iif(rowid=129,10,9223372036854775807) FROM learning_cards WHERE rowid IN (129,130);"
        )?;
        Ok(())
    }).await?;
    store
        .read(|db| -> anyhow::Result<()> {
            let at = |t| Micros(chrono::DateTime::from_timestamp_micros(t).unwrap());
            let read = |deck, t| queue(db, deck, at(t), 10).unwrap();
            let all = read(None, 0);
            assert_eq!(queue_counts(&all), (4, 1, 0, 1, 1));
            assert_eq!(
                (all.first, all.next_due),
                (Some(Id(Uuid::from_u128(1))), Some(at(10)))
            );
            let shared = Some(Id(Uuid::from_u128(2)));
            let waiting = read(shared, 9);
            assert_eq!(queue_counts(&waiting), (2, 0, 0, 0, 0));
            assert_eq!((waiting.first, waiting.next_due), (None, Some(at(10))));
            let due = read(None, 10);
            assert_eq!(queue_counts(&due), (4, 2, 1, 1, 1));
            assert_eq!(
                (due.first, due.next_due),
                (Some(Id(Uuid::from_u128(129))), Some(at(20)))
            );
            let last = read(shared, 10);
            assert_eq!(queue_counts(&last), (2, 1, 1, 0, 0));
            assert_eq!(last.next_due, None);
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn preset_queue_limits_schedule_work_to_due_cards() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("sparse-queue.sqlite")).await?;
    seed(&store, 8, 8).await?;
    sparse_due_cards(&store).await?;
    store
        .read(|db| -> anyhow::Result<()> {
            let now = Micros(Utc::now());
            let (all, steps) = measure_steps(db, || queue(db, None, now, 10).unwrap());
            assert_eq!(queue_counts(&all), (4096, 64, 32, 32, 32));
            assert_eq!(all.first, Some(Id(Uuid::from_u128(129))));
            assert_eq!(all.next_due.unwrap().0.timestamp_micros(), 4102444800000000);
            println!("Sparse preset overview: {steps} VM steps");
            assert!(
                (1..370_000).contains(&steps),
                "sparse overview took {steps} VM steps"
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
#[ignore = "generates temporary libraries with 64 decks and 32,768 cards"]
async fn study_queue_benchmark() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    // Total, raw due, eligible reviews, due new and available new.
    for (name, all, one) in [
        (
            "native",
            (32768, 16384, 8192, 8192, 10),
            (512, 256, 128, 128, 10),
        ),
        (
            "anki",
            (32768, 16384, 4096, 8192, 0),
            (512, 256, 64, 128, 0),
        ),
        ("sparse", (32768, 512, 256, 256, 256), (512, 8, 4, 4, 4)),
        (
            "dense",
            (32768, 32768, 4096, 8192, 0),
            (512, 512, 64, 128, 0),
        ),
    ] {
        let store = crate::library::open(dir.path().join(format!("{name}.sqlite"))).await?;
        seed(&store, 64, if name == "native" { 0 } else { 64 }).await?;
        if name == "sparse" {
            sparse_due_cards(&store).await?;
        } else if name == "dense" {
            store
                .write(|tx| -> anyhow::Result<()> {
                    tx.execute_batch("UPDATE learning_cards SET due_at=0; ANALYZE")?;
                    Ok(())
                })
                .await?;
        }
        benchmark_queue(&store, name, all, one).await?;
        store.close().await?;
    }
    Ok(())
}

async fn benchmark_queue(
    store: &Store,
    name: &'static str,
    all: QueueCounts,
    one: QueueCounts,
) -> anyhow::Result<()> {
    let (total, due, reviews, new, available) = all;
    let mut times = Vec::new();
    for _ in 0..8 {
        let start = Instant::now();
        let s = summary(store).await.unwrap();
        times.push(start.elapsed());
        assert_eq!(
            (
                s.card_count,
                s.due_count,
                s.review_due_count,
                s.new_count,
                s.today_count
            ),
            (total, due, reviews, new, reviews + available)
        );
        assert_eq!(s.next_deck.unwrap().id, Uuid::from_u128(1));
    }
    times[1..].sort();
    println!("{name}_summary_ns={}", times[4].as_nanos());
    store
        .read(move |db| -> anyhow::Result<()> {
            let now = Micros(Utc::now());
            for (label, deck, expected, first) in [
                ("overview", None, all, 129),
                ("selected", Some(Id(Uuid::from_u128(4))), one, 1665),
            ] {
                let sql = queue_sql(db)?;
                let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                for detail in plan.query_map(rusqlite::params![deck, now, 10], |row| {
                    row.get::<_, String>(3)
                })? {
                    println!("{name} {label} {}", detail?);
                }
                let read = || queue(db, deck, now, 10).unwrap();
                let (_, steps) = measure_steps(db, read);
                let mut times = Vec::new();
                for _ in 0..8 {
                    let start = Instant::now();
                    let q = read();
                    times.push(start.elapsed());
                    assert_eq!(queue_counts(&q), expected);
                    assert_eq!(q.first, Some(Id(Uuid::from_u128(first))));
                    assert_eq!(
                        q.next_due.map(|t| t.0.timestamp_micros()),
                        (due < total).then_some(4102444800000000)
                    );
                }
                times[1..].sort();
                println!(
                    "{name}_{label}_ns={} {name}_{label}_steps={steps}",
                    times[4].as_nanos()
                );
            }
            Ok(())
        })
        .await
}
