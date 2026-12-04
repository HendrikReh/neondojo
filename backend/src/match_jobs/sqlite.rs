//! Match analysis on the SQLite library.
//!
//! Submission, the latest job and the comparison runs of a match, the
//! worker's game checkpoints and timing, the remaining-time sample and the
//! pages of move analyses: the same rows and fences as on PostgreSQL. Every
//! lease check compares the lease's expiry with the transaction's `now()`.
//!
//! The library writes here what PostgreSQL derives in triggers:
//!
//! | PostgreSQL trigger | Here |
//! | --- | --- |
//! | `jobs_source_revision` | [`create_match_job`] reads the match's source revision |
//! | `move_analyses_revision_insert`, `match_analysis_games_revision_insert` | [`write_checkpoint`] gives the job's saved analysis a new revision |
//! | `move_analyses_drop_review_hits` | none: it acts on updates, and nothing updates a saved decision |

use crate::{
    configuration::ErrorThresholds,
    jobs::{
        LEASE,
        sqlite::{JOB, get_job, insert_event, job},
    },
    library::derived,
    model::{
        AnalysisComparisonRun, Job, MatchAnalysisSummary, MoveAnalysis, MoveAnalysisPage, Position,
    },
    settings::EngineSnapshot,
    sqlite_store::{
        Store, WriteTx,
        codec::{Id, Json, Micros},
    },
    store::matches_sqlite::{POSITION, position},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value as Sql};
use serde_json::{Value, json};
use uuid::Uuid;

const UNAVAILABLE: &str = "Source match is unavailable; analyze the saved position instead";

fn lease_until(now: DateTime<Utc>) -> Micros {
    Micros(now + chrono::Duration::from_std(LEASE).expect("the lease fits a duration"))
}

/// What a submission found: the job, or a match without a game catalog
/// whose source has to be parsed first.
enum Submitted {
    Job(Box<Job>),
    Uncataloged {
        source_revision: i64,
        sha256: String,
        sgf: String,
    },
}

/// [`create_match_job_scoped_with_snapshot`](crate::store::create_match_job_scoped_with_snapshot)
/// on a library: the active job of the same match, game scope, depth and
/// engine, or a new queued one. A match without a game catalog takes its
/// games from its source, parsed outside the write.
pub(crate) async fn create_match_job(
    library: &Store,
    match_id: Uuid,
    plies: i32,
    total_games: i32,
    game_no: Option<i32>,
    snapshot: Option<EngineSnapshot>,
) -> Result<Job> {
    ensure!(
        game_no.is_none_or(|n| n > 0 && total_games == 1),
        "Invalid game scope"
    );
    let engine_config = snapshot
        .as_ref()
        .map_or_else(|| "legacy".into(), EngineSnapshot::fingerprint);
    let mut parsed: Option<(i64, String, Vec<i32>)> = None;
    loop {
        let (engine_config, snapshot, fallback) =
            (engine_config.clone(), snapshot.clone(), parsed.clone());
        let submitted = library
            .write(move |tx| {
                submit(
                    tx,
                    match_id,
                    plies,
                    game_no,
                    &engine_config,
                    snapshot,
                    fallback,
                )
            })
            .await?;
        match submitted {
            Submitted::Job(job) => return Ok(*job),
            Submitted::Uncataloged {
                source_revision,
                sha256,
                sgf,
            } => {
                let games = crate::store::parse_fallback_match_games(sgf).await?;
                parsed = Some((source_revision, sha256, games));
            }
        }
    }
}

fn submit(
    tx: &WriteTx<'_>,
    match_id: Uuid,
    plies: i32,
    game_no: Option<i32>,
    engine_config: &str,
    snapshot: Option<EngineSnapshot>,
    parsed: Option<(i64, String, Vec<i32>)>,
) -> Result<Submitted> {
    let source: Option<(bool, i64, String)> = tx
        .query_row(
            "SELECT NOT collection_only, source_revision, sha256 FROM matches WHERE id = ?1",
            [Id(match_id)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((available, source_revision, sha256)) = source else {
        bail!(UNAVAILABLE);
    };
    ensure!(available, UNAVAILABLE);
    let mut games: Vec<i32> = tx
        .prepare("SELECT game_no FROM match_games WHERE match_uuid = ?1 ORDER BY game_no")?
        .query_map([Id(match_id)], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if games.is_empty() {
        match parsed {
            Some((revision, parsed_sha256, parsed_games))
                if revision == source_revision && parsed_sha256 == sha256 =>
            {
                games = parsed_games;
            }
            _ => {
                let sgf = tx.query_row(
                    "SELECT sgf FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get(0),
                )?;
                return Ok(Submitted::Uncataloged {
                    source_revision,
                    sha256,
                    sgf,
                });
            }
        }
    }
    let total_games = if let Some(game_no) = game_no {
        ensure!(games.contains(&game_no), "Game not found");
        1
    } else {
        i32::try_from(games.len())?
    };
    ensure!(total_games > 0, "Match contains no games");
    let id = Uuid::new_v4();
    let now = Micros(tx.now());
    let added = tx.execute(
        "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, game_no,
             engine_config, engine_snapshot, source_revision, created_at, updated_at)
         VALUES (?1, ?2, 'match', ?3, 'queued', ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT DO NOTHING",
        params![
            Id(id),
            Id(match_id),
            plies,
            total_games,
            game_no,
            engine_config,
            snapshot.as_ref().map(Json),
            source_revision,
            now
        ],
    )?;
    if added == 1 {
        insert_event(
            tx,
            id,
            "queued",
            &json!({"status": "queued", "progress": 0, "total_games": total_games,
                "completed_games": 0}),
        )?;
        return Ok(Submitted::Job(Box::new(
            get_job(tx, id)?.context("The new job")?,
        )));
    }
    Ok(Submitted::Job(Box::new(
        tx.query_row(
            &format!(
                "SELECT {JOB} FROM jobs WHERE match_uuid = ?1 AND plies = ?2 AND game_no IS ?3
                     AND engine_config = ?4 AND kind = 'match'
                     AND status IN ('queued', 'running')"
            ),
            params![Id(match_id), plies, game_no, engine_config],
            job,
        )
        .context("The active job")?,
    )))
}

/// [`latest_match_job_scoped`](crate::store::latest_match_job_scoped) on a
/// library: the newest job of the match's current source in this game
/// scope, optionally of one engine.
pub(crate) fn latest_match_job(
    db: &Connection,
    match_id: Uuid,
    game_no: Option<i32>,
    engine_id: Option<&str>,
) -> Result<Option<Job>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {JOB} FROM jobs
                 WHERE source_revision = (SELECT source_revision FROM matches WHERE id = ?1)
                     AND match_uuid = ?1 AND game_no IS ?2 AND kind = 'match'
                     AND (?3 IS NULL OR coalesce(engine_snapshot ->> 'engine_id', 'gnubg') = ?3)
                 ORDER BY created_at DESC, id DESC LIMIT 1"
            ),
            params![Id(match_id), game_no, engine_id],
            job,
        )
        .optional()?)
}

/// [`match_analysis_jobs_for_scope`](crate::store::match_analysis_jobs_for_scope)
/// on a library. PostgreSQL's `DISTINCT ON` becomes the first row of each
/// engine, depth, status and scope in the same order.
pub(crate) fn comparison_runs(
    db: &Connection,
    match_id: Uuid,
    game_no: Option<i32>,
) -> Result<Vec<AnalysisComparisonRun>> {
    let sql = format!(
        "WITH history AS (
             SELECT j.*, CASE WHEN j.game_no IS NULL THEN c.summary END AS game_summary,
                 row_number() OVER (
                     PARTITION BY coalesce(j.engine_snapshot ->> 'engine_id', 'gnubg'), j.plies,
                         j.status, (j.game_no IS NULL)
                     ORDER BY (c.summary IS NOT NULL) DESC, j.created_at DESC, j.id DESC
                 ) AS n
             FROM jobs j JOIN matches m ON m.id = j.match_uuid AND m.source_revision = j.source_revision
             LEFT JOIN match_analysis_games c ON c.job_id = j.id AND c.game_no = ?2 AND j.game_no IS NULL
             WHERE j.match_uuid = ?1 AND j.kind = 'match' AND NOT m.collection_only
                 AND (coalesce(j.game_no, 0) = coalesce(?2, 0)
                     OR (c.job_id IS NOT NULL AND j.status = 'completed'
                         AND j.completed_games = j.total_games))
         )
         SELECT {JOB}, game_summary FROM history WHERE n = 1 ORDER BY created_at DESC, id DESC"
    );
    Ok(db
        .prepare(&sql)?
        .query_map(params![Id(match_id), game_no], |row| {
            Ok(AnalysisComparisonRun {
                job: job(row)?,
                game_summary: row
                    .get::<_, Option<Json<MatchAnalysisSummary>>>(16)?
                    .map(|summary| summary.0),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The source of a match job, the checker moves in its scope and the games
/// it has checkpointed, in game order.
pub(crate) fn source(db: &Connection, job: &Job) -> Result<(String, i32, Vec<i32>)> {
    let match_id = job.match_uuid.context("Match job has no match target")?;
    let sgf: String = db.query_row(
        "SELECT sgf FROM matches WHERE id = ?1",
        [Id(match_id)],
        |row| row.get(0),
    )?;
    let total_moves: i32 = db.query_row(
        "SELECT count(*) FROM positions WHERE match_uuid = ?1 AND (?2 IS NULL OR game_no = ?2)",
        params![Id(match_id), job.game_no],
        |row| row.get(0),
    )?;
    let completed = db
        .prepare("SELECT game_no FROM match_analysis_games WHERE job_id = ?1 ORDER BY game_no")?
        .query_map([Id(job.id)], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((sgf, total_moves, completed))
}

/// The positions of one game of a match in their order.
pub(crate) fn game_positions(
    db: &Connection,
    match_id: Uuid,
    game_no: i32,
) -> Result<Vec<Position>> {
    Ok(db
        .prepare(&format!(
            "SELECT {POSITION} FROM positions p WHERE p.match_uuid = ?1 AND p.game_no = ?2
             ORDER BY p.ordinal"
        ))?
        .query_map(params![Id(match_id), game_no], |row| position(row, 0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// [`assert_lease`](super::assert_lease) inside a write.
fn assert_lease(tx: &WriteTx<'_>, id: Uuid, token: Uuid) -> Result<()> {
    let owns = tx
        .query_row(
            "SELECT 1 FROM jobs WHERE id = ?1 AND lease_token = ?2 AND status = 'running'
                 AND lease_until > ?3",
            params![Id(id), Id(token), Micros(tx.now())],
            |_| Ok(()),
        )
        .optional()?;
    ensure!(owns.is_some(), "Job lease was lost");
    Ok(())
}

/// What the timing writes of [`analysis_timing`](crate::analysis_timing)
/// add to every step: the job was touched, with a progress event.
fn touch(tx: &WriteTx<'_>, id: Uuid, token: Uuid) -> Result<()> {
    let now = Micros(tx.now());
    tx.execute(
        "UPDATE jobs SET updated_at = ?3 WHERE id = ?1 AND lease_token = ?2",
        params![Id(id), Id(token), now],
    )?;
    tx.execute(
        "INSERT INTO job_events (job_id, event, data, created_at)
         SELECT id, 'progress', json_object('status', status, 'progress', progress,
             'attempt', attempts, 'completed_games', completed_games, 'total_games', total_games), ?2
         FROM jobs WHERE id = ?1",
        params![Id(id), now],
    )?;
    Ok(())
}

/// [`initialize`](crate::analysis_timing::initialize) on a library: the
/// timing of this attempt, with the matching benchmark's id and rate.
pub(crate) async fn initialize_timing(
    library: &Store,
    job: &Job,
    token: Uuid,
    total_moves: i32,
    completed_moves: i32,
    benchmark: Option<(Uuid, f64)>,
) -> Result<()> {
    let (id, attempts) = (job.id, job.attempts);
    library
        .write(move |tx| {
            assert_lease(tx, id, token)?;
            tx.execute(
                "INSERT INTO match_analysis_timing (job_id, total_moves, completed_moves,
                     benchmark_id, benchmark_average_move_ms, lease_token, attempt)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (job_id) DO UPDATE SET lease_token = excluded.lease_token,
                     attempt = excluded.attempt, active_started_at = NULL, active_elapsed_ms = 0",
                params![
                    Id(id),
                    i64::from(total_moves),
                    i64::from(completed_moves),
                    benchmark.map(|(benchmark, _)| Id(benchmark)),
                    benchmark.map(|(_, rate)| rate),
                    Id(token),
                    attempts
                ],
            )?;
            touch(tx, id, token)
        })
        .await
}

/// [`start_game`](crate::analysis_timing::start_game) on a library.
pub(crate) async fn start_game(library: &Store, job: &Job, token: Uuid) -> Result<()> {
    let (id, attempts) = (job.id, job.attempts);
    library
        .write(move |tx| {
            assert_lease(tx, id, token)?;
            // PostgreSQL's clock_timestamp(): the wall clock, not the
            // transaction's start.
            let changed = tx.execute(
                "UPDATE match_analysis_timing SET active_started_at = ?4, active_elapsed_ms = 0
                 WHERE job_id = ?1 AND lease_token = ?2 AND attempt = ?3",
                params![Id(id), Id(token), attempts, Micros(Utc::now())],
            )?;
            ensure!(changed == 1, "Job timing ownership was lost");
            touch(tx, id, token)
        })
        .await
}

/// [`sample_game`](crate::analysis_timing::sample_game) on a library.
pub(crate) async fn sample_game(
    library: &Store,
    job: &Job,
    token: Uuid,
    elapsed_ms: f64,
) -> Result<bool> {
    let (id, attempts) = (job.id, job.attempts);
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let changed = tx.execute(
                "UPDATE match_analysis_timing SET active_elapsed_ms = max(active_elapsed_ms, ?4)
                 WHERE job_id = ?1 AND lease_token = ?2 AND attempt = ?3
                     AND active_started_at IS NOT NULL
                     AND EXISTS (SELECT 1 FROM jobs j WHERE j.id = ?1 AND j.lease_token = ?2
                         AND j.attempts = ?3 AND j.status = 'running' AND j.lease_until > ?5)",
                params![Id(id), Id(token), attempts, elapsed_ms, now],
            )?;
            if changed == 1 {
                return Ok(true);
            }
            Ok(tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM jobs WHERE id = ?1 AND lease_token = ?2
                     AND status = 'running' AND lease_until > ?3)",
                params![Id(id), Id(token), now],
                |row| row.get(0),
            )?)
        })
        .await
}

/// One saved decision of a checkpoint.
pub(crate) struct MoveRow {
    pub(crate) position_uuid: Option<Uuid>,
    pub(crate) decision_no: i32,
    pub(crate) player: i32,
    pub(crate) kind: String,
    pub(crate) equity_loss: f64,
    pub(crate) data: Value,
}

/// A game checkpoint of a match job, as [`checkpoint`](super::checkpoint)
/// publishes it.
pub(crate) struct Checkpoint {
    pub(crate) job_id: Uuid,
    pub(crate) token: Uuid,
    pub(crate) attempts: i32,
    pub(crate) game_no: i32,
    pub(crate) rows: Vec<MoveRow>,
    pub(crate) game_summary: Value,
    /// The checker moves and milliseconds this attempt measured, if timed.
    pub(crate) confirmed: Option<(i64, f64)>,
    pub(crate) completed_games: i32,
    pub(crate) progress: i32,
    pub(crate) result: Value,
    pub(crate) event: Value,
}

/// Publish a game checkpoint in one write, fenced by the job's lease: its
/// decisions, its summary, the confirmed timing, the job's progress and the
/// progress event.
pub(crate) async fn write_checkpoint(library: &Store, checkpoint: Checkpoint) -> Result<()> {
    library
        .write(move |tx| {
            let Checkpoint {
                job_id,
                token,
                attempts,
                game_no,
                rows,
                game_summary,
                confirmed,
                completed_games,
                progress,
                result,
                event,
            } = checkpoint;
            assert_lease(tx, job_id, token)?;
            {
                let mut insert = tx.prepare(
                    "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no,
                         player, kind, equity_loss, data)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?;
                for row in &rows {
                    insert.execute(params![
                        Id(job_id),
                        row.position_uuid.map(Id),
                        game_no,
                        row.decision_no,
                        row.player,
                        row.kind,
                        row.equity_loss,
                        Json(&row.data)
                    ])?;
                }
            }
            tx.execute(
                "INSERT INTO match_analysis_games (job_id, game_no, summary) VALUES (?1, ?2, ?3)",
                params![Id(job_id), game_no, Json(&game_summary)],
            )?;
            match confirmed {
                Some((moves, elapsed_ms)) => {
                    let changed = tx.execute(
                        "UPDATE match_analysis_timing SET completed_moves = completed_moves + ?4,
                             timed_moves = timed_moves + ?4,
                             measured_elapsed_ms = measured_elapsed_ms + ?5,
                             active_started_at = NULL, active_elapsed_ms = 0, attempt = 1
                         WHERE job_id = ?1 AND lease_token = ?2 AND attempt = ?3",
                        params![Id(job_id), Id(token), attempts, moves, elapsed_ms],
                    )?;
                    ensure!(changed == 1, "Job timing ownership was lost");
                }
                None => {
                    tx.execute(
                        "UPDATE match_analysis_timing SET attempt = 1
                         WHERE job_id = ?1 AND lease_token = ?2",
                        params![Id(job_id), Id(token)],
                    )?;
                }
            }
            let now = tx.now();
            tx.execute(
                "UPDATE jobs SET completed_games = ?3, progress = ?4, result = ?5, attempts = 1,
                     updated_at = ?6, lease_until = ?7
                 WHERE id = ?1 AND lease_token = ?2",
                params![
                    Id(job_id),
                    Id(token),
                    completed_games,
                    progress,
                    Json(&result),
                    Micros(now),
                    lease_until(now)
                ],
            )?;
            insert_event(tx, job_id, "progress", &event)?;
            derived::mark_native_analysis_rows(tx, &[job_id])
        })
        .await
}

/// What [`load_remaining_time`](crate::analysis_timing::load_remaining_time)
/// samples of a job at `now`.
pub(crate) fn remaining_time_sample(
    db: &Connection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<crate::analysis_timing::Sample>> {
    Ok(db
        .query_row(
            "SELECT j.id, j.status, j.attempts, j.total_games, j.completed_games,
                 t.job_id IS NOT NULL,
                 coalesce(t.total_moves, (SELECT count(*) FROM positions p
                     WHERE p.match_uuid = j.match_uuid
                         AND (j.game_no IS NULL OR p.game_no = j.game_no))),
                 coalesce(t.completed_moves, CAST(j.result ->> 'analyzed_moves' AS INTEGER), 0),
                 coalesce(t.timed_moves, 0), coalesce(t.measured_elapsed_ms, 0.0),
                 t.benchmark_average_move_ms, coalesce(t.active_elapsed_ms, 0.0),
                 coalesce(j.status = 'running' AND j.lease_until > ?2
                     AND t.lease_token = j.lease_token AND t.attempt = j.attempts
                     AND t.active_started_at IS NOT NULL, 0)
             FROM jobs j LEFT JOIN match_analysis_timing t ON t.job_id = j.id WHERE j.id = ?1",
            params![Id(id), Micros(now)],
            |row| {
                let active: bool = row.get(12)?;
                let active_elapsed_ms: f64 = row.get(11)?;
                Ok(crate::analysis_timing::Sample {
                    job_id: row.get::<_, Id>(0)?.0,
                    status: row.get(1)?,
                    attempt: row.get(2)?,
                    total_games: row.get(3)?,
                    completed_games: row.get(4)?,
                    ready: row.get(5)?,
                    total_moves: row.get(6)?,
                    completed_moves: row.get(7)?,
                    timed_moves: row.get(8)?,
                    measured_elapsed_ms: row.get(9)?,
                    benchmark_average_move_ms: row.get(10)?,
                    current_game_elapsed_ms: if active { active_elapsed_ms } else { 0.0 },
                    active,
                    sampled_at: now,
                })
            },
        )
        .optional()?)
}

/// A saved decision that a page of move analyses continues after: its job,
/// game, player, kind, equity loss and evaluation status.
pub(crate) type CursorRow = (Uuid, i32, i32, String, f64, String);

/// The decision with id `after`, for checking a cursor against the filters.
pub(crate) fn move_cursor(db: &Connection, after: i64) -> Result<Option<CursorRow>> {
    Ok(db
        .query_row(
            "SELECT job_id, game_no, player, kind, equity_loss,
                 coalesce(data ->> 'evaluation_status', '')
             FROM move_analyses WHERE id = ?1",
            [after],
            |row| {
                Ok((
                    row.get::<_, Id>(0)?.0,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?)
}

/// The filters of a page of move analyses.
pub(crate) struct MoveFilter {
    pub(crate) job_id: Uuid,
    pub(crate) after: i64,
    pub(crate) limit: i64,
    pub(crate) errors_only: bool,
    pub(crate) player: Option<i32>,
    pub(crate) kind: Option<String>,
    pub(crate) game_no: Option<i32>,
    pub(crate) severity: Option<&'static str>,
    pub(crate) thresholds: ErrorThresholds,
}

/// [`move_analyses_with_thresholds`](crate::store::move_analyses_with_thresholds)
/// on a library: a page of a job's saved decisions, graded by `thresholds`.
pub(crate) fn move_page(db: &Connection, filter: &MoveFilter) -> Result<MoveAnalysisPage> {
    let mut values: Vec<Sql> = Vec::new();
    let mut bind = |value: Sql| {
        values.push(value);
        format!("?{}", values.len())
    };
    let mut grade = String::from(
        "CASE WHEN coalesce(data ->> 'evaluation_status', '') NOT IN ('forced', 'unavailable')
             THEN CASE",
    );
    for (severity, minimum) in filter.thresholds.bands() {
        let minimum = bind(Sql::Real(minimum));
        let severity = bind(Sql::Text(severity.as_str().into()));
        grade.push_str(&format!(" WHEN equity_loss >= {minimum} THEN {severity}"));
    }
    grade.push_str(" ELSE 'none' END ELSE 'none' END");
    let mut sql = format!(
        "SELECT id, position_uuid, game_no, data, grade FROM (
             SELECT id, position_uuid, game_no, data, {grade} AS grade FROM move_analyses
             WHERE job_id = {} AND id > {}",
        bind(Sql::Blob(filter.job_id.as_bytes().to_vec())),
        bind(Sql::Integer(filter.after)),
    );
    if let Some(game_no) = filter.game_no {
        sql.push_str(&format!(
            " AND game_no = {}",
            bind(Sql::Integer(game_no.into()))
        ));
    }
    if filter.errors_only {
        sql.push_str(&format!(
            " AND equity_loss >= {}",
            bind(Sql::Real(filter.thresholds.questionable))
        ));
    }
    if let Some(player) = filter.player {
        sql.push_str(&format!(
            " AND player = {}",
            bind(Sql::Integer(player.into()))
        ));
    }
    if let Some(kind) = &filter.kind {
        sql.push_str(&format!(" AND kind = {}", bind(Sql::Text(kind.clone()))));
    }
    sql.push_str(") AS moves WHERE TRUE");
    if filter.errors_only {
        sql.push_str(" AND grade <> 'none'");
    }
    if let Some(severity) = filter.severity {
        sql.push_str(&format!(
            " AND grade = {}",
            bind(Sql::Text(severity.into()))
        ));
    }
    sql.push_str(&format!(
        " ORDER BY id LIMIT {}",
        bind(Sql::Integer(filter.limit + 1))
    ));
    let rows = db
        .prepare(&sql)?
        .query_map(params_from_iter(values), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<Id>>(1)?.map(Uuid::from),
                row.get::<_, i32>(2)?,
                row.get::<_, Json<Value>>(3)?.0,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut items = rows
        .into_iter()
        .map(|(id, position_uuid, game_no, data, severity)| {
            let mut decision: crate::match_analysis::Decision = serde_json::from_value(data)?;
            decision.severity = severity;
            Ok(MoveAnalysis {
                id,
                position_uuid,
                game_no,
                decision,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let next_cursor = if items.len() > filter.limit as usize {
        items.pop();
        items.last().map(|row| row.id)
    } else {
        None
    };
    Ok(MoveAnalysisPage { items, next_cursor })
}
