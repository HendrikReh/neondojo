//! Job statistics on the SQLite library.

use super::{
    DecisionTotals, GameRow, JobAnalysisStatistics, NOT_MATCH_JOB, SOURCE_ADVANCED, SOURCE_REMOVED,
    assemble, source_game_rows,
};
use crate::{
    api::{ApiError, ApiResult, AppState},
    configuration::ErrorThresholds,
    jobs::sqlite::get_job,
    model::Job,
    sqlite_store::{
        Store,
        codec::{Flag, Id, Json},
    },
};
use rusqlite::{Connection, params};
use serde_json::Value;
use uuid::Uuid;

/// The source of a job's match and the job's checkpoints, each a game and
/// its summary.
type Source = (String, Vec<(i32, Option<Value>)>);

/// What a job's statistics read: the job, its game rows (or, for a match
/// without a game catalog, its source and checkpoints) and its totals.
type Read = (Job, Vec<GameRow>, Option<Source>, Vec<DecisionTotals>);

/// [`load_statistics`](super::load_statistics) on a library.
pub(super) async fn statistics(
    state: &AppState,
    library: &Store,
    id: Uuid,
) -> ApiResult<JobAnalysisStatistics> {
    let visibility_job = library
        .read(move |db| get_job(db, id))
        .await?
        .ok_or_else(ApiError::missing)?;
    crate::play::require_job_review_available_in(state, &visibility_job).await?;
    let (job, rows, source, totals) = library
        .read(move |db| -> ApiResult<Read> {
            let job = verified_match_job(db, id)?;
            let rows = game_rows(db, id, &job)?;
            let source = if rows.is_empty() {
                Some(source_and_checkpoints(db, id, &job)?)
            } else {
                None
            };
            let thresholds = crate::configuration::sqlite::error_thresholds(db)?;
            let totals = decision_totals(db, id, job.game_no, thresholds)?;
            Ok((job, rows, source, totals))
        })
        .await?;
    let rows = match source {
        Some((sgf, checkpoints)) => source_game_rows(sgf, checkpoints, job.game_no).await?,
        None => rows,
    };
    assemble(id, job, rows, totals)
}

/// `load_verified_match_job` on a library.
fn verified_match_job(db: &Connection, id: Uuid) -> ApiResult<Job> {
    let job = get_job(db, id)?.ok_or_else(ApiError::missing)?;
    if job.kind != "match" {
        return Err(ApiError::invalid(NOT_MATCH_JOB));
    }
    let (current_source, source_available): (bool, bool) = db.query_row(
        "SELECT j.source_revision = m.source_revision, NOT m.collection_only
         FROM jobs j JOIN matches m ON m.id = j.match_uuid WHERE j.id = ?1",
        [Id(id)],
        |row| Ok((row.get::<_, Flag>(0)?.0, row.get::<_, Flag>(1)?.0)),
    )?;
    if !current_source {
        return Err(ApiError::invalid(SOURCE_ADVANCED));
    }
    if !source_available {
        return Err(ApiError::invalid(SOURCE_REMOVED));
    }
    Ok(job)
}

/// `load_game_rows` on a library, for a match with a game catalog.
fn game_rows(db: &Connection, id: Uuid, job: &Job) -> ApiResult<Vec<GameRow>> {
    Ok(db
        .prepare(
            "SELECT g.game_no, g.white_score, g.black_score, g.crawford, g.cube_enabled,
                 g.position_count, c.job_id IS NOT NULL, c.summary
             FROM match_games g
             LEFT JOIN match_analysis_games c ON c.job_id = ?1 AND c.game_no = g.game_no
             WHERE g.match_uuid = ?2 AND (?3 IS NULL OR g.game_no = ?3)
             ORDER BY g.game_no",
        )?
        .query_map(
            params![Id(id), job.match_uuid.map(Id), job.game_no],
            |row| {
                Ok(GameRow {
                    game_no: row.get(0)?,
                    white_score: row.get(1)?,
                    black_score: row.get(2)?,
                    crawford: row.get(3)?,
                    cube_enabled: row.get(4)?,
                    position_count: row.get(5)?,
                    analyzed: row.get(6)?,
                    summary: row.get::<_, Option<Json<Value>>>(7)?.map(|s| s.0),
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?)
}

/// The source of the job's match and the job's checkpoints.
fn source_and_checkpoints(db: &Connection, id: Uuid, job: &Job) -> ApiResult<Source> {
    let sgf: String = db.query_row(
        "SELECT sgf FROM matches WHERE id = ?1",
        [job.match_uuid.map(Id)],
        |row| row.get(0),
    )?;
    let checkpoints = db
        .prepare("SELECT game_no, summary FROM match_analysis_games WHERE job_id = ?1")?
        .query_map([Id(id)], |row| {
            Ok((
                row.get(0)?,
                row.get::<_, Option<Json<Value>>>(1)?.map(|s| s.0),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((sgf, checkpoints))
}

/// `load_decision_totals` on a library: the job's checkpointed decisions per
/// game, player and kind, with the grades they were saved with and the grades
/// the current `thresholds` give them.
fn decision_totals(
    db: &Connection,
    id: Uuid,
    game_no: Option<i32>,
    thresholds: ErrorThresholds,
) -> ApiResult<Vec<DecisionTotals>> {
    let [very_bad, blunder, bad, doubtful] = thresholds.bands();
    let counts = |column: &str| {
        [very_bad, blunder, bad, doubtful]
            .map(|(grade, _)| format!("count(*) FILTER (WHERE {column} = '{}')", grade.as_str()))
            .join(", ")
    };
    // The grades of `ErrorThresholds::push_classification`, bound as ?3–?6.
    let sql = format!(
        "SELECT game_no, player, kind, count(*),
             count(*) FILTER (WHERE status = 'forced'),
             count(*) FILTER (WHERE status = 'unavailable'),
             sum(equity_loss), {saved}, {graded}
         FROM (SELECT m.game_no, m.player, m.kind, m.equity_loss,
                   m.data ->> 'evaluation_status' AS status,
                   m.data ->> 'severity' AS saved_grade,
                   CASE WHEN coalesce(m.data ->> 'evaluation_status', '')
                            NOT IN ('forced', 'unavailable') THEN
                       CASE WHEN m.equity_loss >= ?3 THEN '{very_bad_name}'
                            WHEN m.equity_loss >= ?4 THEN '{blunder_name}'
                            WHEN m.equity_loss >= ?5 THEN '{bad_name}'
                            WHEN m.equity_loss >= ?6 THEN '{doubtful_name}'
                            ELSE 'none' END
                   ELSE 'none' END AS grade
               FROM move_analyses m
               JOIN match_analysis_games c ON c.job_id = m.job_id AND c.game_no = m.game_no
               WHERE m.job_id = ?1 AND (?2 IS NULL OR m.game_no = ?2))
         GROUP BY game_no, player, kind",
        saved = counts("saved_grade"),
        graded = counts("grade"),
        very_bad_name = very_bad.0.as_str(),
        blunder_name = blunder.0.as_str(),
        bad_name = bad.0.as_str(),
        doubtful_name = doubtful.0.as_str(),
    );
    Ok(db
        .prepare(&sql)?
        .query_map(
            params![Id(id), game_no, very_bad.1, blunder.1, bad.1, doubtful.1],
            |row| {
                // Columns 7–10 count saved grades and 11–14 current grades,
                // in the order of `bands`.
                let grade = |at: usize| -> rusqlite::Result<[i32; 4]> {
                    Ok([
                        row.get(at)?,
                        row.get(at + 1)?,
                        row.get(at + 2)?,
                        row.get(at + 3)?,
                    ])
                };
                let [saved_very_bad, saved_blunder, saved_bad, saved_doubtful] = grade(7)?;
                let [errors_very_bad, errors_blunder, errors_bad, errors_doubtful] = grade(11)?;
                Ok(DecisionTotals {
                    game_no: row.get(0)?,
                    player: row.get(1)?,
                    kind: row.get(2)?,
                    decisions: row.get(3)?,
                    forced: row.get(4)?,
                    unavailable: row.get(5)?,
                    loss: row.get(6)?,
                    very_bad: saved_very_bad,
                    blunder: saved_blunder,
                    bad: saved_bad,
                    doubtful: saved_doubtful,
                    errors_very_bad,
                    errors_blunder,
                    errors_bad,
                    errors_doubtful,
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?)
}
