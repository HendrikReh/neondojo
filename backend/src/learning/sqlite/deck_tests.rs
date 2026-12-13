use super::{Deck, Store, Uuid, list_decks, read_deck};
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

#[tokio::test]
async fn deck_picker_reads_native_card_availability_once() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("work.sqlite")).await?;
    seed(&store, 8, 0).await?;
    store
        .read(|db| -> anyhow::Result<()> {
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
            let deck = read_deck(db, Uuid::from_u128(4), Utc::now()).unwrap();
            db.trace_v2(TraceEventCodes::empty(), None);
            assert_eq!(counts(&deck), (512, 256, 128, 128, 138));
            let steps = STEPS.get();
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
#[ignore = "generates a temporary library with 64 decks and 32,768 cards"]
async fn deck_picker_benchmark() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("picker.sqlite")).await?;
    seed(&store, 64, 64).await?;
    for (label, expected) in [
        ("anki", (512, 256, 64, 128, 64)),
        ("native", (512, 256, 128, 128, 138)),
    ] {
        if label == "native" {
            store
                .write(|tx| -> anyhow::Result<()> {
                    tx.execute_batch("DELETE FROM anki_card_homes; ANALYZE")?;
                    Ok(())
                })
                .await?;
        }
        store
            .read(move |db| -> anyhow::Result<()> {
                use crate::learning::reviews::sqlite::{DECK_COUNTS_SQL, NATIVE_DECK_COUNTS_SQL};
                use crate::sqlite_store::codec::{Ids, Micros};
                let sql = if label == "native" {
                    NATIVE_DECK_COUNTS_SQL
                } else {
                    DECK_COUNTS_SQL
                };
                let ids: Vec<_> = (1..=64).map(Uuid::from_u128).collect();
                let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                let args = rusqlite::params![Ids(&ids), Micros(Utc::now()), 10];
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
    }
    store.close().await
}
