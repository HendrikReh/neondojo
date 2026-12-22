//! Read-only archive of learning reports already durably stored with completed sessions.
use crate::domain_error::{DomainError, DomainResult};
use crate::{api::AppState, play::PlaySession};
use anyhow::Context;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod sqlite;

#[derive(Serialize)]
pub struct StudyReportSummary {
    pub id: Uuid,
    pub session_id: Uuid,
    /// Current cumulative session score; never the sum of per-report scores.
    pub session_scores: Vec<i32>,
    pub money_session_ended: bool,
    pub library_match_id: Option<Uuid>,
    pub game_no: Option<i32>,
    /// Library match name, or "<human> · <bot>" when the match has no name.
    pub name: String,
    /// Engine ID the session was played against (`gnubg` or `neongammon`).
    pub engine_id: String,
    /// User-facing name of that engine, for example "NeonGammon".
    pub bot_name: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub human_player: i32,
    pub human_name: String,
    pub match_length: i32,
    pub scores: Vec<i32>,
    pub play_mode: String,
    pub first_attempt_rating: Option<f64>,
    pub assisted: bool,
    pub analysis_plies: i32,
    pub has_assessment: bool,
}
#[derive(Serialize)]
pub struct StudyReportPage {
    pub items: Vec<StudyReportSummary>,
    pub next_cursor: Option<String>,
}
#[derive(Debug, Default, Deserialize)]
pub struct ReportQuery {
    pub limit: Option<i64>,
    pub after: Option<String>,
    /// "session" paginates complete money sessions; point reports remain individual.
    pub group_by: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct Cursor {
    updated_at: DateTime<Utc>,
    id: Uuid,
    #[serde(default)]
    grouped: bool,
}
struct ReportRow {
    report: StudyReportSummary,
    library_name: Option<String>,
    opponent_name: Option<String>,
    page_id: Uuid,
    page_updated_at: DateTime<Utc>,
}
impl ReportRow {
    fn into_summary(self) -> StudyReportSummary {
        let mut report = self.report;
        report.bot_name = self.opponent_name.unwrap_or_else(|| {
            crate::engines::display_name(&report.engine_id)
                .unwrap_or("GNUbg")
                .to_owned()
        });
        report.name = self
            .library_name
            .unwrap_or_else(|| format!("{} · {}", report.human_name, report.bot_name));
        report
    }
}
pub(crate) async fn list_reports_service(
    state: &AppState,
    query: ReportQuery,
) -> Result<StudyReportPage, crate::domain_error::DomainError> {
    let grouped = match query.group_by.as_deref() {
        None => false,
        Some("session") => true,
        _ => {
            return Err(crate::domain_error::DomainError::invalid(
                "group_by must be session",
            ));
        }
    };
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(crate::domain_error::DomainError::invalid(
            "limit must be between 1 and 100",
        ));
    }
    let cursor: Option<Cursor> = query
        .after
        .as_deref()
        .map(|encoded| crate::cursor::decode(encoded, 512, "Invalid report cursor"))
        .transpose()?;
    if cursor
        .as_ref()
        .is_some_and(|cursor| cursor.grouped != grouped)
    {
        return Err(crate::domain_error::DomainError::invalid(
            "Report cursor uses a different grouping",
        ));
    }
    let mut rows = sqlite::report_rows(state.library(), cursor, limit, grouped).await?;
    let mut group_ids = Vec::new();
    for row in &rows {
        if group_ids.last() != Some(&row.page_id) {
            group_ids.push(row.page_id);
        }
    }
    let has_more = group_ids.len() > limit as usize;
    if has_more {
        let extra_group = group_ids[limit as usize];
        rows.retain(|row| row.page_id != extra_group);
    }
    let next_cursor = if has_more {
        let last = rows.last().context("Study report page has no cursor row")?;
        Some(crate::cursor::encode(&Cursor {
            updated_at: last.page_updated_at,
            id: last.page_id,
            grouped,
        })?)
    } else {
        None
    };
    let items = rows.into_iter().map(ReportRow::into_summary).collect();
    Ok(StudyReportPage { items, next_cursor })
}

pub(crate) async fn get_report_service(
    state: &AppState,
    id: Uuid,
) -> Result<PlaySession, crate::domain_error::DomainError> {
    let (session, _) = report_checkpoint(state, id).await?;
    Ok(session)
}

pub(crate) async fn report_checkpoint(
    state: &AppState,
    id: Uuid,
) -> DomainResult<(PlaySession, String)> {
    sqlite::report_checkpoint(state.library(), id)
        .await?
        .ok_or_else(DomainError::missing)
}
/// The saved report and its SGF on the library `library`, or `None` when the
/// report no longer exists.
pub(crate) async fn sqlite_report_checkpoint(
    library: &crate::sqlite_store::Store,
    id: Uuid,
) -> anyhow::Result<Option<(PlaySession, String)>> {
    sqlite::report_checkpoint(library, id).await
}
pub(crate) async fn report_history_service(
    state: &AppState,
    id: Uuid,
    version: i64,
) -> Result<crate::play::PlayHistorySnapshots, crate::domain_error::DomainError> {
    let (session, sgf) = report_checkpoint(state, id).await?;
    if session.version != version {
        return Err(crate::domain_error::DomainError::conflict(
            "Report version differs from saved snapshot",
        ));
    }
    let history =
        tokio::task::spawn_blocking(move || crate::play::build_history_snapshots(&session, &sgf))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(history)
}
