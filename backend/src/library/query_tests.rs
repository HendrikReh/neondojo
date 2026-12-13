//! Exercise the real statements, including those inside a worker's transaction.
//! Set NEONDOJO_SQLITE_BENCH=1 for larger fixtures, plans and warm timings.
use super::test_support::{MISSING_GNUBG, OnLibrary};
use crate::sqlite_store::{
    Store,
    codec::{Board, Id},
};
use rusqlite::{
    StatementStatus,
    trace::{TraceEvent, TraceEventCodes},
};
use std::{cell::RefCell, time::Instant};
use uuid::Uuid;

pub(crate) fn benchmark() -> bool {
    std::env::var("NEONDOJO_SQLITE_BENCH").as_deref() == Ok("1")
}

// SQLite trace callbacks are function pointers. Each temporary store runs
// all its writes on its own thread, so parallel tests have separate samples.
thread_local! {
    static SAMPLES: RefCell<Vec<(String, i32, i32)>> = const { RefCell::new(Vec::new()) };
}

fn record(event: TraceEvent<'_>) {
    if let TraceEvent::Profile(stmt, _) = event {
        let sql = stmt.sql();
        if !sql.starts_with("BEGIN") && sql != "COMMIT" {
            SAMPLES.with_borrow_mut(|samples| {
                samples.push((
                    sql.into_owned(),
                    stmt.get_status(StatementStatus::FullscanStep),
                    stmt.get_status(StatementStatus::VmStep),
                ));
            });
        }
    }
}

/// Trace the first execution on a fresh fixture. Keep tracing and EXPLAIN
/// outside the timed runs, and gate only on actual full-scan steps.
pub(crate) async fn check_writer_work(store: &Store, name: &str, run: impl AsyncFn()) {
    store
        .write(|tx| {
            tx.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(record));
            anyhow::Ok(())
        })
        .await
        .unwrap();
    run().await;
    let (scans, steps) = store
        .write(|tx| {
            tx.trace_v2(TraceEventCodes::empty(), None);
            let samples = SAMPLES.take();
            let mut scans = 0;
            let mut steps = 0;
            for (sql, fullscan, vm) in samples {
                scans += fullscan;
                steps += vm;
                if benchmark() || fullscan > 0 {
                    println!(
                        "{} ... {fullscan} scan steps, {vm} VM steps",
                        sql.lines().next().unwrap()
                    );
                    let mut explain = tx.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                    let mut plan = explain.raw_query();
                    while let Some(row) = plan.next()? {
                        println!("  {}", row.get::<_, String>(3)?);
                    }
                }
            }
            anyhow::Ok((scans, steps))
        })
        .await
        .unwrap();

    if benchmark() {
        let mut times = Vec::new();
        for _ in 0..7 {
            let start = Instant::now();
            run().await;
            times.push(start.elapsed());
        }
        times.sort();
        println!(
            "{name}: median {:?}, {steps} VM steps, {scans} full-scan steps",
            times[3]
        );
    }
    assert!(steps > 0, "no statements measured for {name}");
    assert_eq!(scans, 0, "{name} scanned unrelated history");
}

pub(crate) fn matches(db: &rusqlite::Connection, count: i32) -> rusqlite::Result<()> {
    db.execute(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < ?1)
         INSERT INTO matches(id,filename,format,sha256,white,black,match_length,
                             position_count,created_at,match_no,original,sgf)
         SELECT unhex(printf('%032x',i)), 'fixture.sgf', 'sgf', printf('%064x',i),
                'Alice','Bob',7,100,i,i,x'','(;GM[6])' FROM n",
        [count],
    )?;
    Ok(())
}

#[tokio::test]
async fn sqlite_work_idle_job_claim_skips_completed_history() {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    store
        .write(|tx| {
            matches(tx, 1)?;
            tx.execute(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < ?1)
             INSERT INTO jobs(id,match_uuid,kind,plies,status,created_at,updated_at,
                              engine_config,engine_snapshot,source_revision,result)
             SELECT unhex(printf('%032x',i)),m.id,'match',2,'completed',i,i,'cfg','{}',0,
                    json_object('summary',hex(zeroblob(450))) FROM matches m,n",
                [if benchmark() { 50_000 } else { 100 }],
            )?;
            anyhow::Ok(())
        })
        .await
        .unwrap();
    check_writer_work(store, "idle job claim", async || {
        let claim = crate::jobs::sqlite::claim(store, Uuid::new_v4(), vec![])
            .await
            .unwrap();
        assert!(claim.expired.is_empty() && claim.job.is_none());
    })
    .await;
    app.close().await;
}

#[tokio::test]
async fn sqlite_work_bookmark_classifies_only_the_requested_position() {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    store
        .write(|tx| {
            matches(tx, 1)?;
            tx.execute(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < ?1)
             INSERT INTO positions(id,match_uuid,ordinal,game_no,ply,player,die1,die2,
                                   board,position_id,gnubg_match_id,notation)
             SELECT unhex(printf('%032x',i)), m.id,i-1,1,i,0,3,2,?2,'pos','match',''
             FROM matches m,n",
                rusqlite::params![
                    if benchmark() { 50_000 } else { 100 },
                    Board::from_points(&crate::backgammon::initial_board()).unwrap()
                ],
            )?;
            tx.execute("INSERT INTO saved_positions SELECT id,0 FROM positions", [])?;
            anyhow::Ok(())
        })
        .await
        .unwrap();
    check_writer_work(store, "bookmark classification", async || {
        store
            .write(|tx| {
                // Each sample sees a missing plan and the same set of other bookmarks.
                tx.execute_batch("SAVEPOINT classify")?;
                crate::position_bookmarks::sqlite::save_on(tx, Uuid::from_u128(1)).unwrap();
                let id: Id =
                    tx.query_row("SELECT position_uuid FROM position_game_plans", [], |r| {
                        r.get(0)
                    })?;
                assert_eq!(id.0, Uuid::from_u128(1));
                tx.execute_batch("ROLLBACK TO classify; RELEASE classify")?;
                anyhow::Ok(())
            })
            .await
            .unwrap();
    })
    .await;
    if !benchmark() {
        store
            .write(|tx| {
                use crate::position_game_plans::sqlite::refresh;
                assert!(refresh(tx, Some(Uuid::from_u128(1)))?);
                assert!(!refresh(tx, Some(Uuid::from_u128(1)))?);
                assert!(refresh(tx, None)?);
                assert!(!refresh(tx, None)?);
                anyhow::Ok(())
            })
            .await
            .unwrap();
    }
    app.close().await;
}
