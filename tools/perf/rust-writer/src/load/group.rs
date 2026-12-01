//! One SQLite writer, at most one outstanding request per benchmark producer.
use super::{Db, Decisions, Result, Row, Writer, insert_bound_match};
use crate::SAVE_SQL;
use sqlx::{Connection, SqliteConnection};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

struct Request<T> {
    submitted: Instant,
    data: T,
    reply: oneshot::Sender<Result<Row>>,
}
type Import = (i32, String, Decisions);

#[derive(Clone)]
pub(super) struct Group {
    imports: mpsc::Sender<Request<Import>>,
    notes: mpsc::Sender<Request<i32>>,
}

impl Group {
    pub(super) fn start(writer: Writer, grace_until_match: Option<i32>) -> Self {
        let (imports, mut work) = mpsc::channel::<Request<Import>>(1);
        let (notes, mut pending) = mpsc::channel::<Request<i32>>(1);
        tokio::spawn(async move {
            let mut connection = writer.lock().await;
            let Db::Lite(db) = &mut *connection else {
                unreachable!()
            };
            let mut between_matches = false;
            loop {
                let mut held_note = None;
                let job = tokio::select! {
                    biased;
                    Some(job) = work.recv() => Some(job),
                    Some(note) = pending.recv() => {
                        let deadline = note.submitted + Duration::from_millis(1);
                        held_note = Some(note);
                        if between_matches && deadline > Instant::now() {
                            tokio::time::timeout_at(deadline.into(), work.recv()).await.ok().flatten()
                        } else {
                            None
                        }
                    }
                    else => break,
                };
                if let Some(job) = job {
                    let id = job.data.0;
                    let result = import(db, job.submitted, job.data, || {
                        held_note.take().or_else(|| pending.try_recv().ok())
                    })
                    .await;
                    between_matches =
                        result.is_ok() && grace_until_match.is_some_and(|last| id < last);
                    let _ = job.reply.send(result);
                }
                // A failed match before note admission leaves the held note available.
                if let Some(note) = held_note {
                    let result = solo_note(db, note.submitted, note.data).await;
                    let _ = note.reply.send(result);
                }
            }
        });
        Self { imports, notes }
    }

    pub(super) async fn import(&self, id: i32, sgf: String, positions: Decisions) -> Result<Row> {
        submit(&self.imports, (id, sgf, positions)).await
    }

    pub(super) async fn save(&self, seq: i32) -> Result<Row> {
        let mut row = submit(&self.notes, seq).await?;
        // Include delivery/wakeup in user latency. The four phases end at the
        // physical commit timestamp shared with the match, used to join the trace.
        row.end = Instant::now();
        Ok(row)
    }
}

async fn submit<T>(queue: &mpsc::Sender<Request<T>>, data: T) -> Result<Row> {
    let (reply, result) = oneshot::channel();
    queue
        .send(Request {
            submitted: Instant::now(),
            data,
            reply,
        })
        .await
        .map_err(|_| "group writer stopped")?;
    result.await?
}

async fn update_note(db: &mut SqliteConnection, revision: i32) -> Result<()> {
    let saved: i32 = sqlx::query_scalar(SAVE_SQL)
        .bind(format!("Study note {revision}"))
        .bind(revision - 1)
        .fetch_one(db)
        .await?;
    if saved != revision {
        return Err("unexpected note revision".into());
    }
    Ok(())
}

async fn solo_note(db: &mut SqliteConnection, submitted: Instant, revision: i32) -> Result<Row> {
    let admitted = Instant::now();
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let began = Instant::now();
    update_note(&mut tx, revision).await?;
    let executed = Instant::now();
    tx.commit().await?;
    let end = Instant::now();
    Ok(Row {
        op: "save",
        start: submitted,
        end,
        phases: Some([
            admitted - submitted,
            began - admitted,
            executed - began,
            end - executed,
        ]),
    })
}

async fn import(
    db: &mut SqliteConnection,
    submitted: Instant,
    (id, sgf, decisions): Import,
    take_note: impl FnOnce() -> Option<Request<i32>>,
) -> Result<Row> {
    let Decisions::Bound(mut rows) = decisions else {
        return Err("group import requires prepared decisions".into());
    };
    let admitted = Instant::now();
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let began = Instant::now();
    insert_bound_match(&mut tx, id, sgf, &mut rows).await?;
    // A malformed match rolls back before we take a queued note.
    let note = take_note();
    let joined = Instant::now();
    if let Some(req) = &note
        && let Err(error) = update_note(&mut tx, req.data).await
    {
        // Abort the whole group. Neither caller can acknowledge its operation.
        let _ = note.unwrap().reply.send(Err(error.to_string().into()));
        return Err(error);
    }
    let executed = Instant::now();
    let committed = tx.commit().await;
    let end = Instant::now();
    if let Some(req) = note {
        // A joined note enters an already-open transaction, hence zero BEGIN time.
        let reply = committed
            .as_ref()
            .map(|_| Row {
                op: "save",
                start: req.submitted,
                end,
                phases: Some([
                    joined - req.submitted,
                    Duration::ZERO,
                    executed - joined,
                    end - executed,
                ]),
            })
            .map_err(|e| e.to_string().into());
        let _ = req.reply.send(reply);
    }
    committed?;
    Ok(Row {
        op: "match",
        start: admitted,
        end,
        phases: Some([
            admitted - submitted,
            began - admitted,
            executed - began,
            end - executed,
        ]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::prepare_decisions;

    fn positions(malformed: bool) -> Result<Decisions> {
        let rows: Vec<_> = (0..460)
            .map(|i| {
                serde_json::json!([
                    if malformed && i == 459 { 0 } else { i },
                    1,
                    1,
                    "board",
                    "context",
                    "",
                    [],
                    []
                ])
            })
            .collect();
        prepare_decisions(1, serde_json::value::to_raw_value(&rows)?, true)
    }

    #[tokio::test]
    async fn between_match_wait_finishes_a_note_when_the_next_match_is_late() -> Result<()> {
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        sqlx::raw_sql(
            "CREATE TABLE match_record(id INTEGER PRIMARY KEY, sgf TEXT);
            CREATE TABLE decision(match_key INTEGER REFERENCES match_record(id), ordinal INTEGER,
                board TEXT, context TEXT, payload TEXT, PRIMARY KEY(match_key,ordinal));
            CREATE TABLE note(id INTEGER PRIMARY KEY, revision INTEGER, body TEXT);
            INSERT INTO note VALUES(1,0,'Study note 0');",
        )
        .execute(&mut db)
        .await?;
        let writer = Group::start(
            std::sync::Arc::new(tokio::sync::Mutex::new(Db::Lite(db))),
            Some(2),
        );
        writer.import(1, "SGF".into(), positions(false)?).await?;
        let row = tokio::time::timeout(Duration::from_secs(2), writer.save(1)).await??;
        assert_eq!(row.op, "save");
        // A subsequent revision can only succeed after the standalone commit.
        tokio::time::timeout(Duration::from_secs(2), writer.save(2)).await??;
        Ok(())
    }

    #[tokio::test]
    async fn match_and_joined_note_are_acknowledged_only_after_a_successful_commit() -> Result<()> {
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        sqlx::raw_sql(
            "PRAGMA foreign_keys=ON;
            CREATE TABLE match_record(id INTEGER PRIMARY KEY, sgf TEXT);
            CREATE TABLE decision(match_key INTEGER REFERENCES match_record(id), ordinal INTEGER,
                board TEXT, context TEXT, payload TEXT, PRIMARY KEY(match_key,ordinal));
            CREATE TABLE allowed(rev INTEGER PRIMARY KEY);
            CREATE TABLE note(id INTEGER PRIMARY KEY, revision INTEGER REFERENCES allowed(rev)
                DEFERRABLE INITIALLY DEFERRED, body TEXT);
            INSERT INTO allowed VALUES(0); INSERT INTO note VALUES(1,0,'Study note 0');",
        )
        .execute(&mut db)
        .await?;
        let (send, mut pending) = mpsc::channel(1);
        for successful in [false, true] {
            if successful {
                sqlx::query("INSERT INTO allowed VALUES(1)")
                    .execute(&mut db)
                    .await?;
            }
            let (reply, result) = oneshot::channel();
            send.try_send(Request {
                submitted: Instant::now(),
                data: 1,
                reply,
            })
            .unwrap();
            if !successful {
                // A failed match statement leaves the queued note for the next turn.
                assert!(
                    import(
                        &mut db,
                        Instant::now(),
                        (1, "SGF".into(), positions(true)?),
                        || pending.try_recv().ok()
                    )
                    .await
                    .is_err()
                );
                assert_eq!(pending.len(), 1);
            }
            let job = import(
                &mut db,
                Instant::now(),
                (1, "SGF".into(), positions(false)?),
                || pending.try_recv().ok(),
            )
            .await;
            let note = result.await?;
            if successful {
                assert_eq!(job?.end, note?.end);
            } else {
                // Both statements succeeded. Only the outer COMMIT sees the FK violation.
                assert!(job.is_err() && note.is_err());
            }
            let state: (i64, i64, i64, String) = sqlx::query_as(
                "SELECT
                (SELECT count(*) FROM match_record), (SELECT count(*) FROM decision),
                revision,body FROM note",
            )
            .fetch_one(&mut db)
            .await?;
            let rev = i64::from(successful);
            assert_eq!(state, (rev, 460 * rev, rev, format!("Study note {rev}")));
        }
        Ok(())
    }
}
