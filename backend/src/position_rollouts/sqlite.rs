//! Position rollouts on the SQLite library.
//!
//! The same targets, submissions and checkpoints as on PostgreSQL. The
//! library has one writer, so a submission needs no `FOR SHARE` on its match
//! and no retry around the insert: it checks the occurrence and the review
//! gate again, then finds or queues the job, in one write.

use super::{
    LocalRolloutResult, RolloutSubject, RolloutTargetQuery, rollout_fingerprint,
    source::{MAX_RULES_SOURCE, Source},
};
use crate::{
    domain_error::DomainError,
    import::MatchFormat,
    jobs::sqlite::{JOB, get_job, insert_event, job},
    model::Job,
    settings::EngineSnapshot,
    sqlite_store::{
        Store,
        codec::{Board, Flag, Id, Json, Micros},
    },
};
use anyhow::{Context, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde_json::json;
use uuid::Uuid;

/// The source of a position, as [`source`] reads it.
const POSITION_SOURCE: &str = "SELECT p.id, p.match_uuid, m.source_revision, m.format,
        p.game_no, 'checker', p.notation, p.player, p.board, p.die1, p.die2, p.gnubg_match_id,
        g.cube_enabled, m.beaver_enabled, m.max_cube_value
    FROM positions p JOIN matches m ON m.id = p.match_uuid
    LEFT JOIN match_games g ON g.match_uuid = m.id AND g.game_no = p.game_no
    WHERE p.id = ?1";

/// The source of a move, as [`source`] reads it. A move with a position is
/// that position's occurrence.
const MOVE_SOURCE: &str = "SELECT coalesce(e.position_uuid, e.id), e.match_uuid,
        m.source_revision, m.format, e.game_no, e.kind, e.notation, e.player, e.board, e.die1,
        e.die2, e.gnubg_match_id, g.cube_enabled, m.beaver_enabled, m.max_cube_value
    FROM match_moves e JOIN matches m ON m.id = e.match_uuid
    LEFT JOIN match_games g ON g.match_uuid = m.id AND g.game_no = e.game_no
    WHERE e.id = ?1";

fn source(row: &Row<'_>) -> rusqlite::Result<Source> {
    let format: String = row.get(3)?;
    Ok(Source {
        occurrence_id: row.get::<_, Id>(0)?.0,
        match_uuid: row.get::<_, Id>(1)?.0,
        source_revision: row.get(2)?,
        format: MatchFormat::from_extension(&format).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                Type::Text,
                format!("Unknown stored match format {format}").into(),
            )
        })?,
        game_no: row.get(4)?,
        kind: row.get(5)?,
        notation: row.get(6)?,
        player: row.get(7)?,
        board: row.get::<_, Board>(8)?.points(),
        dice: vec![row.get(9)?, row.get(10)?],
        gnubg_match_id: row.get(11)?,
        cube_enabled: row.get::<_, Option<Flag>>(12)?.map(|flag| flag.0),
        beaver_enabled: row.get::<_, Option<Flag>>(13)?.map(|flag| flag.0),
        max_cube_value: row.get(14)?,
    })
}

fn resolve(db: &Connection, query: RolloutTargetQuery) -> Result<Source, DomainError> {
    let (id, sql) = match (query.position_id, query.move_id) {
        (Some(id), None) => (id, POSITION_SOURCE),
        (None, Some(id)) => (id, MOVE_SOURCE),
        _ => {
            return Err(DomainError::invalid(
                "Identify exactly one source position or move",
            ));
        }
    };
    let source = db
        .query_row(sql, [Id(id)], source)
        .optional()?
        .ok_or_else(DomainError::missing)?;
    crate::play::require_review_available_sqlite(db, source.match_uuid)?;
    Ok(source)
}

fn occurrence_exists(
    db: &Connection,
    query: RolloutTargetQuery,
    match_uuid: Uuid,
) -> rusqlite::Result<bool> {
    let (id, sql) = match (query.position_id, query.move_id) {
        (Some(id), None) => (
            id,
            "SELECT EXISTS(SELECT 1 FROM positions WHERE id = ?1 AND match_uuid = ?2)",
        ),
        (None, Some(id)) => (
            id,
            "SELECT EXISTS(SELECT 1 FROM match_moves WHERE id = ?1 AND match_uuid = ?2)",
        ),
        _ => return Ok(false),
    };
    db.query_row(sql, params![Id(id), Id(match_uuid)], |row| row.get(0))
}

fn subject_name(subject: RolloutSubject) -> &'static str {
    match subject {
        RolloutSubject::Checker => "checker",
        RolloutSubject::Cube => "cube",
    }
}

const RECENT: &str = "FROM jobs
                     WHERE kind = 'rollout' AND match_uuid = ?1
                         AND result ->> 'occurrence_id' = ?2 AND result ->> 'subject' = ?3
                     ORDER BY created_at DESC, id DESC LIMIT 50";

/// Count the same recent jobs as the dialog without decoding snapshots, trial
/// checkpoints or generating legal plays just to paint a badge.
pub(crate) async fn summary(
    library: &Store,
    query: RolloutTargetQuery,
    subject: RolloutSubject,
) -> Result<super::RolloutSummary, DomainError> {
    library
        .read(move |db| {
            let source = resolve(db, query)?;
            // Only visit the JSON payload for the single most recent completed job.
            let sql = format!(
                "WITH recent AS (SELECT id, status, created_at {RECENT}),
                    finished AS (SELECT * FROM recent WHERE status = 'completed')
                 SELECT (SELECT count(*) FROM finished), j.engine_snapshot ->> 'engine_id',
                    j.result ->> '$.lines[0].label', j.result ->> '$.lines[1].label',
                    j.result ->> 'equity_unit', j.result ->> 'gap',
                    j.result ->> '$.gap_interval[0]', j.result ->> '$.gap_interval[1]'
                 FROM jobs j WHERE j.id = (
                    SELECT id FROM finished ORDER BY created_at DESC, id DESC LIMIT 1)"
            );
            let summary = db
                .query_row(
                    &sql,
                    params![
                        Id(source.match_uuid),
                        source.occurrence_id.to_string(),
                        subject_name(subject)
                    ],
                    |row| {
                        Ok(super::RolloutSummary {
                            count: row.get(0)?,
                            latest: match subject {
                                RolloutSubject::Checker => checker_gap(row),
                                RolloutSubject::Cube => None,
                            },
                        })
                    },
                )
                .optional()?
                .unwrap_or_default();
            Ok(summary)
        })
        .await
}

// Older or incomplete results may lack the gap or its uncertainty.
fn checker_gap(row: &Row<'_>) -> Option<super::GapSummary> {
    let interval = row
        .get::<_, f64>(6)
        .ok()
        .zip(row.get::<_, f64>(7).ok())
        .filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo <= hi)
        .map(|(lo, hi)| [lo, hi]);
    let gap = row.get::<_, f64>(5).ok()?;
    gap.is_finite().then_some(super::GapSummary {
        engine: row.get(1).ok()?,
        lines: [row.get(2).ok()?, row.get(3).ok()?],
        unit: row.get(4).ok()?,
        gap,
        interval,
    })
}

/// The source of a rollout target and its latest 50 rollouts of `subject`,
/// newest first.
pub(super) async fn target(
    library: &Store,
    query: RolloutTargetQuery,
    subject: RolloutSubject,
) -> Result<(Source, Vec<Job>), DomainError> {
    library
        .read(move |db| {
            let source = resolve(db, query)?;
            let jobs = db
                .prepare(&format!("SELECT {JOB} {RECENT}"))?
                .query_map(
                    params![
                        Id(source.match_uuid),
                        source.occurrence_id.to_string(),
                        subject_name(subject)
                    ],
                    job,
                )?
                .collect::<rusqlite::Result<_>>()?;
            Ok((source, jobs))
        })
        .await
}

/// The source of a submission and its beaver rule and cube limit.
pub(super) async fn source_with_rules(
    library: &Store,
    query: RolloutTargetQuery,
) -> Result<(Source, (bool, i32)), DomainError> {
    let source = library.read(move |db| resolve(db, query)).await?;
    let recorded = source.recorded_rules()?;
    if let (Some(beaver), Some(max_cube)) = recorded {
        return Ok((source, (beaver, max_cube)));
    }
    let match_uuid = source.match_uuid;
    let original: Option<Vec<u8>> = library
        .read(move |db| {
            db.query_row(
                "SELECT original FROM matches
                 WHERE id = ?1 AND length(original) > 0 AND length(original) <= ?2",
                params![Id(match_uuid), MAX_RULES_SOURCE],
                |row| row.get(0),
            )
            .optional()
            .map_err(anyhow::Error::from)
        })
        .await?;
    let rules = source.rules_from_original(recorded, original).await?;
    Ok((source, rules))
}

/// Recheck the source and review, then reuse the active rollout for this request or enqueue a
/// new one.
pub(crate) async fn enqueue(
    library: &Store,
    query: RolloutTargetQuery,
    result: LocalRolloutResult,
    snapshot: EngineSnapshot,
) -> Result<Job, DomainError> {
    library
        .write(move |tx| {
            // The occurrence names its match, which the foreign key keeps:
            // PostgreSQL's separate check of the match only takes its lock.
            if !occurrence_exists(tx, query, result.match_uuid)? {
                return Err(DomainError::conflict(
                    "The source match changed during rollout submission",
                ));
            }
            crate::play::require_review_available_sqlite(tx, result.match_uuid)?;
            // Jobs queued before the fingerprint left out the match revision
            // keep the key of their revision.
            let revisions: Vec<i64> = tx
                .prepare(
                    "SELECT DISTINCT source_revision FROM jobs
                     WHERE kind = 'rollout' AND status IN ('queued', 'running')
                         AND match_uuid = ?1 AND result ->> 'occurrence_id' = ?2
                         AND source_revision <> 0",
                )?
                .query_map(
                    params![Id(result.match_uuid), result.occurrence_id.to_string()],
                    |row| row.get(0),
                )?
                .collect::<rusqlite::Result<_>>()?;
            let canonical_key = rollout_fingerprint(&result, &snapshot, 0)?;
            let mut keys = vec![canonical_key.clone()];
            for revision in revisions {
                keys.push(rollout_fingerprint(&result, &snapshot, revision)?);
            }
            let active = tx
                .query_row(
                    &format!(
                        "SELECT {JOB} FROM jobs
                         WHERE kind = 'rollout' AND status IN ('queued', 'running')
                             AND engine_config IN (SELECT value FROM json_each(?1))
                         ORDER BY created_at, id LIMIT 1"
                    ),
                    [Json(&keys)],
                    job,
                )
                .optional()?;
            if let Some(active) = active {
                return Ok(active);
            }
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            tx.execute(
                "INSERT INTO jobs (id, match_uuid, source_revision, kind, plies, status,
                     engine_config, engine_snapshot, result, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'rollout', ?4, 'queued', ?5, ?6, ?7, ?8, ?8)",
                params![
                    Id(id),
                    Id(result.match_uuid),
                    result.source_revision,
                    result.checker_plies,
                    canonical_key,
                    Json(&snapshot),
                    Json(&result),
                    now
                ],
            )?;
            insert_event(
                tx,
                id,
                "queued",
                &json!({"status": "queued", "progress": 0}),
            )?;
            Ok(get_job(tx, id)?.context("The new rollout job")?)
        })
        .await
}

/// Save a rollout's finished lines as its checkpoint, fenced by the lease
/// token. As in [`crate::jobs::sqlite`], the lease's expiry does not fence it:
/// the checkpoint may wait behind another write past the lease, and this
/// process alone owns the library.
pub(crate) async fn checkpoint(
    library: &Store,
    id: Uuid,
    token: Uuid,
    result: serde_json::Value,
    percent: i32,
) -> anyhow::Result<()> {
    library
        .write_background(move |tx| {
            let now = Micros(tx.now());
            let updated = tx.execute(
                "UPDATE jobs SET result = ?3, progress = ?4, updated_at = ?5
                 WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                params![Id(id), Id(token), Json(&result), percent, now],
            )?;
            ensure!(updated == 1, "Job lease was lost");
            insert_event(
                tx,
                id,
                "progress",
                &json!({"status": "running", "progress": percent}),
            )
        })
        .await
}
