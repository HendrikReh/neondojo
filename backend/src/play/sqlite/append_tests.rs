use super::*;
use crate::library::{
    query_tests::benchmark,
    test_support::{MISSING_GNUBG, OnLibrary},
};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::{cell::Cell, time::Instant};

const ROOT: &str = "(;GM[6]FF[4]MI[length:0][ws:0][bs:0]";
const FIRST: &str = ";W[31hefe]";
const TAKE: &str = ";B[double];W[take]";
const NEXT: &str = ";B[42qusu]";

fn session() -> PlaySession {
    serde_json::from_value(crate::play::test_session_json(
        Uuid::new_v4(),
        json!({"match_length":0}),
    ))
    .unwrap()
}

async fn archive(store: &Store, session: &PlaySession, source: &str) -> Uuid {
    let prepared = PreparedSync::prepare(session, source).await.unwrap();
    insert_saved_session(store, session.clone(), MISSING_GNUBG.into(), prepared)
        .await
        .unwrap()
}

// Count attempted inserts, including ones SQLite discards on conflict.
thread_local! {
    static ATTEMPTS: Cell<(usize,usize)> = const { Cell::new((0,0)) };
}

fn record(event: TraceEvent<'_>) {
    if let TraceEvent::Stmt(_, sql) = event {
        let (moves, games) = ATTEMPTS.get();
        ATTEMPTS.set((
            moves + usize::from(sql.starts_with("INSERT INTO match_moves ")),
            games + usize::from(sql.starts_with("INSERT INTO match_games ")),
        ));
    }
}

async fn apply(
    store: &Store,
    session: &PlaySession,
    id: Uuid,
    source: &str,
    mode: SyncMode,
    trace: bool,
) -> Result<(std::time::Duration, (usize, usize))> {
    let prepared = PreparedSync::prepare(session, source).await?;
    let session = session.clone();
    let start = Instant::now();
    let attempts = store
        .write(move |tx| -> Result<_> {
            if trace {
                tx.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(record));
            }
            let result = sync(tx, &session, prepared, ArchiveTarget::Existing(id), mode);
            if trace {
                tx.trace_v2(TraceEventCodes::empty(), None);
            }
            result?;
            Ok(ATTEMPTS.take())
        })
        .await?;
    Ok((start.elapsed(), attempts))
}

async fn check_archive(store: &Store, id: Uuid, events: usize, positions: usize) -> Result<()> {
    store
        .read(move |db| -> Result<()> {
            let (moves, links, stored, hash): (usize, usize, usize, Option<Vec<u8>>) = db
                .query_row(
                "SELECT count(*), count(p.id), (SELECT position_count FROM matches WHERE id=?1),
                     (SELECT played_record_fingerprint FROM matches WHERE id=?1)
                 FROM match_moves e LEFT JOIN positions p
                   ON e.position_uuid=p.id AND p.match_uuid=e.match_uuid AND e.game_no=p.game_no
                   AND p.position_id=e.position_id AND p.gnubg_match_id=e.gnubg_match_id
                 WHERE e.match_uuid=?1",
                [Id(id)],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            assert_eq!((moves, links, stored), (events, positions, positions));
            assert_eq!(hash, derived::played_record_fingerprint(db, id)?);
            Ok(())
        })
        .await
}

#[tokio::test]
async fn phase3_live_append_writes_only_the_new_event_and_changed_game() -> Result<()> {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    // Replay the 48 checker plays of game two as finished money games.
    let game = include_str!("../../../tests/fixtures/game-results-match.sgf")
        .split("(;")
        .nth(2)
        .unwrap();
    let (_, actions) = game.split_once('\n').unwrap();
    let history = format!("{ROOT}{actions}").repeat(if benchmark() { 20 } else { 2 });
    let before = format!("{history}{ROOT}{FIRST}{TAKE})");
    let after = format!("{history}{ROOT}{FIRST}{TAKE}{NEXT})");
    let (imported, events) = crate::import::sgf::parse_sgf_source_moves(&after)?;
    let mut times = Vec::new();
    let mut total = Vec::new();
    let mut attempts = (0, 0);
    for run in 0..if benchmark() { 9 } else { 1 } {
        let session = session();
        let id = archive(store, &session, &before).await;
        let start = Instant::now();
        let (elapsed, counts) =
            apply(store, &session, id, &after, SyncMode::AppendOnly, run == 0).await?;
        if run == 0 {
            if benchmark() {
                store
                    .read(move |db| -> Result<()> {
                        let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {SAVED_GAMES}"))?;
                        for line in plan.query_map([Id(id)], |row| row.get::<_, String>(3))? {
                            println!("Saved games: {}", line?);
                        }
                        Ok(())
                    })
                    .await?;
            }
            attempts = counts;
            check_archive(store, id, events.len(), imported.positions.len()).await?;
        } else if run > 1 {
            total.push(start.elapsed());
            times.push(elapsed);
        }
    }
    if benchmark() {
        times.sort();
        total.sort();
        println!(
            "live append to {} events across {} games: median writer {:?}, including preparation {:?}, move/game attempts {attempts:?}",
            events.len() - 1,
            imported.games.len(),
            times[3],
            total[3]
        );
    }
    assert_eq!(attempts, (1, 1));
    app.close().await;
    Ok(())
}

#[tokio::test]
async fn phase3_cube_only_append_replay_and_rewind_preserve_occurrences() -> Result<()> {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    let session = session();
    let first = format!("{ROOT}{FIRST})");
    let id = archive(store, &session, &first).await;
    let original = store
        .write(|tx| -> Result<_> {
            let ids = tx.query_row("SELECT id, position_uuid FROM match_moves", [], |r| {
                Ok((r.get::<_, Id>(0)?, r.get::<_, Id>(1)?))
            })?;
            tx.execute(
                "INSERT INTO annotations (id, move_uuid, comment, version, updated_at)
                 VALUES (?1, ?2, 'opening', 1, ?3)",
                params![Id(Uuid::new_v4()), ids.0, Micros(tx.now())],
            )?;
            Ok(ids)
        })
        .await?;
    let cube = format!("{ROOT}{FIRST}{TAKE})");
    let full = format!("{ROOT}{FIRST}{TAKE}{NEXT})");
    let (_, cube_writes) = apply(store, &session, id, &cube, SyncMode::AppendOnly, true).await?;
    check_archive(store, id, 3, 1).await?;
    apply(store, &session, id, &full, SyncMode::AppendOnly, false).await?;
    let (_, same) = apply(store, &session, id, &full, SyncMode::AppendOnly, true).await?;
    assert!(
        apply(store, &session, id, &first, SyncMode::AppendOnly, false)
            .await
            .is_err()
    );
    check_archive(store, id, 4, 2).await?;
    apply(store, &session, id, &first, SyncMode::Rewind, false).await?;
    check_archive(store, id, 1, 1).await?;
    apply(store, &session, id, &full, SyncMode::AppendOnly, false).await?;
    store
        .write(|tx| -> Result<()> {
            tx.execute("DELETE FROM match_moves WHERE move_no=2", [])?;
            Ok(())
        })
        .await?;
    // A gap before the last move must still be repaired on reconciliation.
    apply(store, &session, id, &full, SyncMode::AppendOnly, false).await?;
    check_archive(store, id, 4, 2).await?;
    store
        .read(move |db| -> Result<()> {
            let retained = db.query_row(
                "SELECT e.id, e.position_uuid FROM match_moves e
                 JOIN annotations a ON a.move_uuid=e.id
                 WHERE e.match_uuid=?1 AND e.move_no=1 AND a.comment='opening'",
                [Id(id)],
                |r| Ok((r.get::<_, Id>(0)?, r.get::<_, Id>(1)?)),
            )?;
            assert_eq!(retained, original);
            Ok(())
        })
        .await?;
    assert_eq!(cube_writes, (2, 0));
    assert_eq!(same, (0, 0));
    app.close().await;
    Ok(())
}

#[tokio::test]
async fn phase3_rejects_rewrites_and_preserves_a_resignation_across_games() -> Result<()> {
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let store = app.store();
    let session = session();
    let first = format!("{ROOT}{FIRST})");
    let id = archive(store, &session, &first).await;
    let changed = format!("{ROOT};W[42hdfd])");
    let error = apply(store, &session, id, &changed, SyncMode::AppendOnly, false)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("rewrote an existing decision"));
    let resigned = format!("{ROOT}RE[B+1R]{FIRST})");
    let second = format!("{resigned}{first}");
    assert!(
        apply(store, &session, id, &second, SyncMode::Rewind, false)
            .await
            .is_err()
    );
    check_archive(store, id, 1, 1).await?;
    let (_, writes) = apply(store, &session, id, &second, SyncMode::AppendOnly, true).await?;
    check_archive(store, id, 3, 2).await?;
    assert_eq!(writes, (2, 1));
    apply(store, &session, id, &resigned, SyncMode::Rewind, false).await?;
    check_archive(store, id, 2, 1).await?;
    app.close().await;
    Ok(())
}
