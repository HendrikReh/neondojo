//! Learning reports on the SQLite library: the same report sources and pages
//! as on PostgreSQL.
//!
//! A report is a snapshot saved with a completed session, or the review of a
//! finished session that has no snapshot yet. PostgreSQL stamps the report's
//! identity into its state in SQL; here [`stamped`] does it to the read state.

use super::{Cursor, ReportRow, StudyReportSummary};
use crate::{
    play::PlaySession,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
    },
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use uuid::Uuid;

/// A session `s` that is a report: finished, with a review and no snapshot.
/// The first two conditions are the index `play_sessions_study_reports_recent`'s.
const LIVE_REPORT: &str = "(s.state ->> 'phase') = 'match_over'
    AND json_type((s.state -> 'review')) = 'object'
    AND NOT EXISTS (SELECT 1 FROM study_report_snapshots r WHERE r.session_id = s.id)";

/// The game of a session `s`'s report: its game in a money session, 0 in a
/// point match.
const LIVE_GAME: &str = "CASE WHEN CAST(s.state ->> 'match_length' AS INTEGER) = 0
    THEN CAST(s.state ->> 'game_no' AS INTEGER) ELSE 0 END";

/// `REPORT_SOURCES` of PostgreSQL.
fn report_sources() -> String {
    format!(
        "WITH report_sources AS (
            SELECT id, session_id, library_match_id, game_no, state, sgf, created_at,
                updated_at, 1 AS archived
            FROM study_report_snapshots
            UNION ALL
            SELECT s.id, s.id AS session_id, s.library_match_id, {LIVE_GAME},
                s.state, s.sgf, s.created_at, s.updated_at, 0
            FROM play_sessions s WHERE {LIVE_REPORT}
        )"
    )
}

/// Read every report in up to `limit + 1` groups after `cursor`.
pub(super) async fn report_rows(
    library: &Store,
    cursor: Option<Cursor>,
    limit: i64,
    grouped: bool,
) -> Result<Vec<ReportRow>> {
    library
        .read(move |db| {
            let groups = if grouped {
                "SELECT CASE WHEN money THEN session_id ELSE id END AS id,
                        max(updated_at) AS updated_at FROM report_keys GROUP BY 1"
            } else {
                "SELECT id, updated_at FROM report_keys"
            };
            // PostgreSQL inlines its report sources into the page join.
            // SQLite would materialize them, state and SGF of every report,
            // so each source joins the selected groups by its own index. A
            // group is a report's id, or in a grouped page a money session's.
            let sql = format!(
                "WITH report_keys AS (
                    SELECT id, session_id, game_no > 0 AS money, updated_at
                    FROM study_report_snapshots
                    UNION ALL
                    SELECT s.id, s.id, CAST(s.state ->> 'match_length' AS INTEGER) = 0, s.updated_at
                    FROM play_sessions s WHERE {LIVE_REPORT}
                ), report_groups AS ({groups}), selected_groups AS (
                    SELECT id, updated_at FROM report_groups
                    WHERE ?1 IS NULL OR (updated_at, id) < (?1, ?2)
                    ORDER BY updated_at DESC, id DESC LIMIT ?3
                ), page AS (
                    SELECT r.id, r.session_id, r.library_match_id, r.game_no, r.state,
                        r.created_at, r.updated_at, g.id AS page_id, g.updated_at AS page_updated_at
                    FROM selected_groups g JOIN study_report_snapshots r
                        ON r.id = g.id AND NOT (?4 AND r.game_no > 0)
                    UNION ALL
                    SELECT r.id, r.session_id, r.library_match_id, r.game_no, r.state,
                        r.created_at, r.updated_at, g.id, g.updated_at
                    FROM selected_groups g JOIN study_report_snapshots r
                        ON ?4 AND r.session_id = g.id AND r.game_no > 0
                    UNION ALL
                    SELECT s.id, s.id, s.library_match_id, {LIVE_GAME},
                        s.state, s.created_at, s.updated_at, g.id, g.updated_at
                    FROM selected_groups g JOIN play_sessions s ON s.id = g.id
                    WHERE {LIVE_REPORT}
                )
                SELECT s.id, s.session_id,
                    CAST(coalesce(live.state, s.state) ->> '$.scores[0]' AS INTEGER),
                    CAST(coalesce(live.state, s.state) ->> '$.scores[1]' AS INTEGER),
                    coalesce(live.state ->> 'money_session_ended', 0),
                    s.library_match_id, nullif(s.game_no, 0),
                    nullif(m.display_name, ''), nullif(s.state ->> 'opponent_name', ''),
                    coalesce(s.state ->> '$.engine.id', 'gnubg'),
                    s.created_at, s.updated_at, CAST(s.state ->> 'human_player' AS INTEGER),
                    s.state ->> 'human_name', CAST(s.state ->> 'match_length' AS INTEGER),
                    CAST(s.state ->> '$.scores[0]' AS INTEGER),
                    CAST(s.state ->> '$.scores[1]' AS INTEGER),
                    coalesce(s.state ->> 'play_mode', 'competition'),
                    s.state ->> '$.review.first_attempt_rating',
                    coalesce(s.state ->> '$.review.assisted', 0),
                    CAST(s.state ->> '$.review.analysis_plies' AS INTEGER),
                    EXISTS (SELECT 1 FROM match_assessments ma WHERE ma.report_id = s.id AND ma.status = 'completed'),
                    s.page_id, s.page_updated_at
                FROM page s
                LEFT JOIN play_sessions live ON live.id = s.session_id
                LEFT JOIN matches m ON m.id = s.library_match_id
                ORDER BY s.page_updated_at DESC, s.page_id DESC, s.game_no ASC, s.id DESC"
            );
            let mut statement = db.prepare(&sql)?;
            let rows = statement
                .query_map(
                    params![
                        cursor.as_ref().map(|cursor| Micros(cursor.updated_at)),
                        cursor.as_ref().map(|cursor| Id(cursor.id)),
                        limit + 1,
                        grouped,
                    ],
                    report_row,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await
}

fn report_row(row: &Row<'_>) -> rusqlite::Result<ReportRow> {
    Ok(ReportRow {
        report: StudyReportSummary {
            id: row.get::<_, Id>(0)?.0,
            session_id: row.get::<_, Id>(1)?.0,
            session_scores: vec![row.get(2)?, row.get(3)?],
            money_session_ended: row.get(4)?,
            library_match_id: row.get::<_, Option<Id>>(5)?.map(Uuid::from),
            game_no: row.get(6)?,
            name: String::new(),
            engine_id: row.get(9)?,
            bot_name: String::new(),
            created_at: row.get::<_, Micros>(10)?.0,
            updated_at: row.get::<_, Micros>(11)?.0,
            human_player: row.get(12)?,
            human_name: row.get(13)?,
            match_length: row.get(14)?,
            scores: vec![row.get(15)?, row.get(16)?],
            play_mode: row.get(17)?,
            first_attempt_rating: row.get(18)?,
            assisted: row.get(19)?,
            analysis_plies: row.get(20)?,
            has_assessment: row.get(21)?,
        },
        library_name: row.get(7)?,
        opponent_name: row.get(8)?,
        page_id: row.get::<_, Id>(22)?.0,
        page_updated_at: row.get::<_, Micros>(23)?.0,
    })
}

/// The saved report `id` and its SGF, or `None` when it no longer exists.
pub(crate) async fn report_checkpoint(
    library: &Store,
    id: Uuid,
) -> Result<Option<(PlaySession, String)>> {
    library.read(move |db| load_checkpoint(db, id)).await
}

/// [`report_checkpoint`] inside a read or write.
fn load_checkpoint(db: &Connection, id: Uuid) -> Result<Option<(PlaySession, String)>> {
    let row = db
        .query_row(
            &format!(
                "{} SELECT state, sgf, archived, library_match_id, game_no
                 FROM report_sources WHERE id = ?1",
                report_sources()
            ),
            [Id(id)],
            |row| {
                Ok((
                    row.get::<_, Json<Value>>(0)?.0,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, Option<Id>>(3)?.map(Uuid::from),
                    row.get::<_, Option<i32>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((state, sgf, archived, library_match_id, game_no)) = row else {
        return Ok(None);
    };
    let state = stamped(state, id, archived, library_match_id, game_no);
    let session = serde_json::from_value(state).context("Read a saved learning report")?;
    Ok(Some((session, sgf)))
}

/// The report's state with its library match and, for a snapshot, the
/// report's id, version and game, as PostgreSQL's `jsonb_set` chain writes
/// them.
fn stamped(
    mut state: Value,
    id: Uuid,
    archived: bool,
    library_match_id: Option<Uuid>,
    game_no: Option<i32>,
) -> Value {
    if let Value::Object(fields) = &mut state {
        fields.insert("library_match_id".into(), json!(library_match_id));
        if archived {
            let version = fields.get("version").cloned().unwrap_or(Value::Null);
            fields.insert("study_report_id".into(), json!(id));
            fields.insert("study_report_version".into(), version);
            fields.insert(
                "review_game_no".into(),
                json!(game_no.filter(|game| *game != 0)),
            );
        }
    }
    state
}
