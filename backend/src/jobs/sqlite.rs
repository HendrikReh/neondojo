//! The analysis job queue on the SQLite library.
//!
//! The same states, leases and events as on PostgreSQL. The library has one
//! writer, so the advisory lock and `FOR UPDATE SKIP LOCKED` of a claim are
//! not needed: a claim recovers expired leases and takes the oldest queued
//! job inside one write. Every transition fences on `(id, lease_token)` and
//! the `running` status as on PostgreSQL, and leases still expire for crash
//! recovery.
//!
//! Unlike PostgreSQL, a transition does not also require an unexpired lease.
//! One process owns a library, which its file lock guarantees, and
//! [`recover_interrupted`] fails or requeues every running job when it opens.
//! Within that process a claim stays valid while its token and the `running`
//! status are unchanged, so a renewal, progress, checkpoint or finish that
//! waited for the writer longer than [`LEASE`] still belongs to its task.
//! [`claim`] recovers an expired lease only if no live task of this process
//! holds it. The worker passes the tokens of its tasks, so the lease still
//! recovers a job whose task died without finishing.
//!
//! The library writes here what PostgreSQL derives in triggers on `jobs`:
//!
//! | PostgreSQL trigger | Here |
//! | --- | --- |
//! | `jobs_source_revision` | [`create_position_job`] reads the match's source revision |
//! | `jobs_prune_finished_progress` | [`finished`] |
//! | `jobs_revision_update` | [`status_changed`] for match jobs |
//!
//! A worker on a library claims only the kinds it can run there, see
//! [`CLAIMABLE`]; rollouts stay queued until their port.

use super::{CANCELLED_ERROR, LEASE};
use crate::{
    library::derived,
    model::{Job, JobEvent},
    settings::EngineSnapshot,
    sqlite_store::{
        Store, WriteTx,
        codec::{Id, Ids, Json, Micros},
    },
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use uuid::Uuid;

/// The job kinds a worker runs on a library.
const CLAIMABLE: &str = "kind IN ('analysis', 'dice', 'match')";

/// The columns [`job`] reads from a `jobs` row.
pub(crate) const JOB: &str = "engine_snapshot, id, position_uuid, match_uuid, game_no,
    total_games, completed_games, kind, plies, status, progress, result, error, attempts,
    created_at, updated_at";

/// A job read with [`JOB`].
pub(crate) fn job(row: &Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job {
        engine_snapshot: row.get::<_, Json<EngineSnapshot>>(0)?.0,
        id: row.get::<_, Id>(1)?.0,
        position_uuid: row.get::<_, Option<Id>>(2)?.map(Uuid::from),
        match_uuid: row.get::<_, Option<Id>>(3)?.map(Uuid::from),
        game_no: row.get(4)?,
        total_games: row.get(5)?,
        completed_games: row.get(6)?,
        kind: row.get(7)?,
        plies: row.get(8)?,
        status: row.get(9)?,
        progress: row.get(10)?,
        result: row
            .get::<_, Option<Json<Value>>>(11)?
            .map(|result| result.0),
        error: row.get(12)?,
        attempts: row.get(13)?,
        created_at: row.get::<_, Micros>(14)?.0,
        updated_at: row.get::<_, Micros>(15)?.0,
    })
}

fn lease_until(now: DateTime<Utc>) -> Micros {
    Micros(now + chrono::Duration::from_std(LEASE).expect("the lease fits a duration"))
}

/// [`get_job`](crate::store::get_job) inside a read or write.
pub(crate) fn get_job(db: &Connection, id: Uuid) -> Result<Option<Job>> {
    Ok(db
        .query_row(
            &format!("SELECT {JOB} FROM jobs WHERE id = ?1"),
            [Id(id)],
            job,
        )
        .optional()?)
}

/// [`jobs_with_review_status`](crate::store::jobs_with_review_status) on a
/// library.
pub(crate) fn jobs_with_review_status(
    db: &Connection,
    ids: &[Uuid],
) -> Result<Vec<crate::store::JobReviewStatus>> {
    let sql = format!(
        "SELECT {JOB}, EXISTS (SELECT 1 FROM play_sessions live
             WHERE live.library_match_id = coalesce(j.match_uuid,
                 (SELECT p.match_uuid FROM positions p WHERE p.id = j.position_uuid))
                 AND {})
         FROM jobs j WHERE j.id IN (SELECT unhex(value) FROM json_each(?1)) ORDER BY j.id",
        crate::play::ACTIVE_COMPETITION_SQLITE
    );
    Ok(db
        .prepare(&sql)?
        .query_map([Ids(ids)], |row| {
            Ok(crate::store::JobReviewStatus {
                job: job(row)?,
                restricted: row.get(16)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// [`events`](crate::store::events) on a library: the next 100 events of a
/// job after event `after`.
pub(crate) fn events(db: &Connection, job_id: Uuid, after: i64) -> Result<Vec<JobEvent>> {
    Ok(db
        .prepare(
            "SELECT id, job_id, event, data, created_at FROM job_events
             WHERE job_id = ?1 AND id > ?2 ORDER BY id LIMIT 100",
        )?
        .query_map(params![Id(job_id), after], |row| {
            Ok(JobEvent {
                id: row.get(0)?,
                job_id: row.get::<_, Id>(1)?.0,
                event: row.get(2)?,
                data: row.get::<_, Json<Value>>(3)?.0,
                created_at: row.get::<_, Micros>(4)?.0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The id of a job's last event.
pub(crate) fn last_event(db: &Connection, job_id: Uuid) -> Result<Option<i64>> {
    Ok(db.query_row(
        "SELECT max(id) FROM job_events WHERE job_id = ?1",
        [Id(job_id)],
        |row| row.get(0),
    )?)
}

pub(crate) fn insert_event(
    tx: &WriteTx<'_>,
    job_id: Uuid,
    event: &str,
    data: &Value,
) -> Result<()> {
    tx.execute(
        "INSERT INTO job_events (job_id, event, data, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![Id(job_id), event, Json(data), Micros(tx.now())],
    )?;
    Ok(())
}

/// The event of a job's current status, named after it, as PostgreSQL's
/// `jsonb_build_object` writes it after recovery, release and completion.
fn insert_status_event(tx: &WriteTx<'_>, job_id: Uuid) -> Result<()> {
    tx.execute(
        "INSERT INTO job_events (job_id, event, data, created_at)
         SELECT id, status, json_object('status', status, 'progress', progress, 'error', error,
             'completed_games', completed_games, 'total_games', total_games), ?2
         FROM jobs WHERE id = ?1",
        params![Id(job_id), Micros(tx.now())],
    )?;
    Ok(())
}

/// Forget the active time of a job's attempt, optionally only for one lease.
fn reset_timing(tx: &WriteTx<'_>, job_id: Uuid, lease: Option<Uuid>) -> Result<()> {
    tx.execute(
        "UPDATE match_analysis_timing SET active_started_at = NULL, active_elapsed_ms = 0
         WHERE job_id = ?1 AND (?2 IS NULL OR lease_token = ?2)",
        params![Id(job_id), lease.map(Id)],
    )?;
    Ok(())
}

/// What `jobs_revision_update` does after a status change: a match job's
/// saved analysis gets a new revision.
fn status_changed(tx: &WriteTx<'_>, job_id: Uuid, kind: &str) -> Result<()> {
    if kind == "match" {
        derived::mark_native_analysis_rows(tx, &[job_id])?;
    }
    Ok(())
}

/// What `jobs_prune_finished_progress` does when a job finishes: its
/// progress events go, its other events stay.
fn finished(tx: &WriteTx<'_>, job_id: Uuid) -> Result<()> {
    tx.execute(
        "DELETE FROM job_events WHERE job_id = ?1 AND event = 'progress'",
        [Id(job_id)],
    )?;
    Ok(())
}

/// [`create_job`](crate::store::create_job) on a
/// library: the active job of the same position, kind, depth and engine, or
/// a new queued one.
pub(crate) async fn create_position_job(
    library: &Store,
    position_id: Uuid,
    kind: &'static str,
    plies: i32,
    snapshot: EngineSnapshot,
) -> Result<Job> {
    let engine_config = snapshot.fingerprint();
    library
        .write(move |tx| {
            let source_revision: Option<i64> = tx
                .query_row(
                    "SELECT m.source_revision FROM positions p JOIN matches m ON m.id = p.match_uuid
                     WHERE p.id = ?1",
                    [Id(position_id)],
                    |row| row.get(0),
                )
                .optional()?;
            let source_revision = source_revision.context("Position not found")?;
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            let added = tx.execute(
                "INSERT INTO jobs (id, position_uuid, kind, plies, status, engine_config,
                     engine_snapshot, source_revision, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?6, ?7, ?8, ?8)
                 ON CONFLICT DO NOTHING",
                params![
                    Id(id),
                    Id(position_id),
                    kind,
                    plies,
                    engine_config,
                    Json(&snapshot),
                    source_revision,
                    now
                ],
            )?;
            if added == 1 {
                insert_event(
                    tx,
                    id,
                    "queued",
                    &json!({"status": "queued", "progress": 0}),
                )?;
                return get_job(tx, id)?.context("The new job");
            }
            tx.query_row(
                &format!(
                    "SELECT {JOB} FROM jobs WHERE position_uuid = ?1 AND kind = ?2 AND plies = ?3
                         AND engine_config = ?4 AND status IN ('queued', 'running')"
                ),
                params![Id(position_id), kind, plies, engine_config],
                job,
            )
            .context("The active job")
        })
        .await
}

/// [`cancel`](super::cancel) on a library.
pub(crate) async fn cancel(library: &Store, id: Uuid) -> Result<Option<(bool, Job)>> {
    library
        .write(move |tx| {
            let cancelled = tx
                .query_row(
                    &format!(
                        "UPDATE jobs SET status = 'failed', error = ?2, lease_token = NULL,
                             lease_until = NULL, updated_at = ?3
                         WHERE id = ?1 AND status IN ('queued', 'running') RETURNING {JOB}"
                    ),
                    params![Id(id), CANCELLED_ERROR, Micros(tx.now())],
                    job,
                )
                .optional()?;
            let Some(cancelled) = cancelled else {
                return Ok(get_job(tx, id)?.map(|job| (false, job)));
            };
            finished(tx, id)?;
            status_changed(tx, id, &cancelled.kind)?;
            reset_timing(tx, id, None)?;
            insert_event(
                tx,
                id,
                "failed",
                &json!({
                    "status": "failed",
                    "progress": cancelled.progress,
                    "error": CANCELLED_ERROR,
                    "completed_games": cancelled.completed_games,
                    "total_games": cancelled.total_games,
                }),
            )?;
            Ok(Some((true, cancelled)))
        })
        .await
}

/// Requeue or fail the running jobs whose lease expired, or every running
/// job with `all`, as PostgreSQL's `RECOVER_EXPIRED`. A lease whose token is
/// in `owned` belongs to a live task of this process and is kept however
/// long ago it was renewed. PostgreSQL's `least(99, NULL)` is 99, so a
/// checker rollout without lines keeps 99.
fn recover_expired_in(tx: &WriteTx<'_>, all: bool, owned: &[Uuid]) -> Result<Vec<Uuid>> {
    let mut expired = tx
        .prepare(
            "UPDATE jobs SET
                 status = CASE WHEN attempts >= 3 THEN 'failed' ELSE 'queued' END,
                 error = CASE WHEN attempts >= 3 THEN 'Worker lease expired after 3 attempts' END,
                 lease_token = NULL, lease_until = NULL,
                 progress = CASE
                     WHEN kind = 'match' THEN progress
                     WHEN kind = 'rollout' THEN CASE
                         WHEN result ->> 'subject' = 'checker'
                             THEN min(99, coalesce(json_array_length(result -> 'lines') * 50, 99))
                         WHEN json_array_length(result -> 'lines') IN (3, 4) THEN 99
                         ELSE 0
                     END
                     ELSE 0
                 END,
                 updated_at = ?1
             WHERE status = 'running' AND (?2 OR (lease_until < ?1
                 AND coalesce(lease_token NOT IN (SELECT unhex(value) FROM json_each(?3)), 1)))
             RETURNING id, kind, status",
        )?
        .query_map(params![Micros(tx.now()), all, Ids(owned)], |row| {
            Ok((
                row.get::<_, Id>(0)?.0,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    expired.sort();
    for (id, kind, status) in &expired {
        if status == "failed" {
            finished(tx, *id)?;
        }
        status_changed(tx, *id, kind)?;
        reset_timing(tx, *id, None)?;
        insert_status_event(tx, *id)?;
    }
    Ok(expired.into_iter().map(|(id, _, _)| id).collect())
}

/// Recover every job left running when the library was last open, before
/// this process starts its worker.
///
/// PostgreSQL's [`recover_expired`](super::recover_expired) waits for a
/// lease to expire, because another process may still hold it. A library
/// has one owner, which [`Library::open`](crate::library::Library::open)
/// guarantees with its file lock, so a lease found at open belongs to a
/// process that is gone. Each job is requeued at once, or failed after its
/// third attempt, exactly as an expired lease would be.
pub(crate) async fn recover_interrupted(library: &Store) -> Result<usize> {
    library
        .write(|tx| Ok(recover_expired_in(tx, true, &[])?.len()))
        .await
}

/// A claim: the jobs whose lease expired and the job claimed, if any.
pub(crate) struct Claim {
    pub(crate) expired: Vec<Uuid>,
    pub(crate) job: Option<Job>,
}

/// [`claim`](super::claim) on a library: recover expired leases, except
/// those whose token is in `owned`, the claims of this process's live tasks,
/// then take the oldest queued job with lease `token`. NeonGammon analyses
/// run one at a time. Ties on the creation time go by id.
pub(crate) async fn claim(library: &Store, token: Uuid, owned: Vec<Uuid>) -> Result<Claim> {
    library
        .write(move |tx| {
            let expired = recover_expired_in(tx, false, &owned)?;
            let now = tx.now();
            let job = tx
                .query_row(
                    &format!(
                        "UPDATE jobs SET status = 'running', lease_token = ?1, lease_until = ?2,
                             attempts = attempts + 1, updated_at = ?3
                         WHERE id = (SELECT id FROM jobs WHERE status = 'queued' AND {CLAIMABLE}
                             ORDER BY created_at, id LIMIT 1)
                         RETURNING {JOB}"
                    ),
                    params![Id(token), lease_until(now), Micros(now)],
                    job,
                )
                .optional()?;
            if let Some(job) = &job {
                status_changed(tx, job.id, &job.kind)?;
                reset_timing(tx, job.id, None)?;
                insert_event(
                    tx,
                    job.id,
                    "running",
                    &json!({
                        "status": "running",
                        "progress": job.progress,
                        "attempt": job.attempts,
                        "completed_games": job.completed_games,
                        "total_games": job.total_games,
                    }),
                )?;
            }
            Ok(Claim { expired, job })
        })
        .await
}

/// [`release_leases`](super::release_leases) on a library.
pub(crate) async fn release_leases(
    library: &Store,
    claims: Vec<(Uuid, Uuid)>,
) -> Result<Vec<Uuid>> {
    library
        .write(move |tx| {
            let mut released = Vec::new();
            for (id, token) in claims {
                let kind: Option<String> = tx
                    .query_row(
                        "UPDATE jobs SET status = 'queued', error = NULL,
                             attempts = max(attempts - 1, 0), lease_token = NULL,
                             lease_until = NULL,
                             progress = CASE
                                 WHEN kind = 'match' THEN progress
                                 WHEN kind = 'rollout' THEN CASE
                                     WHEN result ->> 'subject' = 'checker'
                                         THEN min(99, coalesce(json_array_length(result -> 'lines') * 50, 99))
                                     WHEN json_array_length(result -> 'lines') IN (3, 4) THEN 99
                                     ELSE 0
                                 END
                                 ELSE 0
                             END,
                             updated_at = ?3
                         WHERE id = ?1 AND lease_token = ?2 AND status = 'running'
                         RETURNING kind",
                        params![Id(id), Id(token), Micros(tx.now())],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(kind) = kind {
                    status_changed(tx, id, &kind)?;
                    reset_timing(tx, id, Some(token))?;
                    insert_status_event(tx, id)?;
                    released.push(id);
                }
            }
            Ok(released)
        })
        .await
}

/// Record how a claimed job ended, fenced by its claim: the token and the
/// `running` status, not the lease's expiry (see the module documentation).
/// Whether the job was still this worker's to finish.
pub(crate) async fn finish(
    library: &Store,
    id: Uuid,
    token: Uuid,
    status: &'static str,
    data: Option<Value>,
    error: Option<String>,
) -> Result<bool> {
    library
        .write(move |tx| {
            let kind: Option<String> = tx
                .query_row(
                    "UPDATE jobs SET status = ?3, result = coalesce(?4, result), error = ?5,
                         progress = CASE WHEN ?3 = 'completed' THEN 100 ELSE progress END,
                         lease_token = NULL, lease_until = NULL, updated_at = ?6
                     WHERE id = ?1 AND lease_token = ?2 AND status = 'running'
                     RETURNING kind",
                    params![
                        Id(id),
                        Id(token),
                        status,
                        data.as_ref().map(Json),
                        error,
                        Micros(tx.now())
                    ],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(kind) = kind else {
                return Ok(false);
            };
            finished(tx, id)?;
            status_changed(tx, id, &kind)?;
            reset_timing(tx, id, Some(token))?;
            insert_status_event(tx, id)?;
            Ok(true)
        })
        .await
}

/// Extend a running job's lease. Whether the claim was still held; a lease
/// that expired while the renewal waited for the writer is still held.
pub(crate) async fn renew(library: &Store, id: Uuid, token: Uuid) -> Result<bool> {
    library
        .write(move |tx| {
            Ok(tx.execute(
                "UPDATE jobs SET lease_until = ?3
                 WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                params![Id(id), Id(token), lease_until(tx.now())],
            )? == 1)
        })
        .await
}

/// [`progress_once`](super::progress_once) on a library.
pub(crate) async fn progress(library: &Store, id: Uuid, token: Uuid, progress: i32) -> Result<()> {
    library
        .write(move |tx| {
            let now = tx.now();
            let updated = tx.execute(
                "UPDATE jobs SET progress = ?3, updated_at = ?4, lease_until = ?5
                 WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                params![Id(id), Id(token), progress, Micros(now), lease_until(now)],
            )?;
            ensure!(updated == 1, "Job lease was lost");
            insert_event(
                tx,
                id,
                "progress",
                &json!({"status": "running", "progress": progress}),
            )
        })
        .await
}

/// The engine snapshot of a job this worker still holds.
pub(crate) async fn claimed_engine_snapshot(
    library: &Store,
    id: Uuid,
    token: Uuid,
) -> Result<EngineSnapshot> {
    library
        .read(move |db| -> Result<_> {
            let snapshot: Option<Json<EngineSnapshot>> = db
                .query_row(
                    "SELECT engine_snapshot FROM jobs
                     WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                    params![Id(id), Id(token)],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(snapshot.context("Job lease was lost")?.0)
        })
        .await
}
