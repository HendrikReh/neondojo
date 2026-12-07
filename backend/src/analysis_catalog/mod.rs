//! One persisted choice over immutable imported and native analysis histories.
mod results;
mod selection;
pub(crate) mod sqlite;

pub use results::{
    NativeCheckerEquityKind, PositionJobsQuery, PositionResultQuery, SelectedPositionAnalysis,
};
pub(crate) use results::{list_position_jobs, load_position_result, remove_position_job};
pub(crate) use selection::SelectedAnalysis;

use crate::domain_error::DomainError;
use crate::{api::AppState, model::Job};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisSource {
    Native,
    Imported,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisScope {
    Match,
    Game,
    Position,
}

#[derive(Debug, Serialize)]
pub struct AnalysisCatalogEntry {
    pub id: String,
    pub source: String,
    pub scope: String,
    pub engine: String,
    pub depth: Option<String>,
    pub game_no: Option<i32>,
    pub position_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub status: String,
    /// True only when the native scope has completed durable coverage.
    pub complete: bool,
    pub checker_count: i64,
    pub cube_count: i64,
    pub job: Option<Job>,
}
#[derive(Serialize)]
pub struct AnalysisCatalogPage {
    pub match_id: Uuid,
    pub source_revision: i64,
    pub items: Vec<AnalysisCatalogEntry>,
    /// Effective selection, also returned when it is outside the current page.
    pub selected: Option<AnalysisCatalogEntry>,
    /// Explicit persisted identity; null means the automatic policy is active.
    pub selected_id: Option<String>,
    pub next_cursor: Option<String>,
}
#[derive(Debug, Default, Deserialize)]
pub struct AnalysisCatalogQuery {
    /// 1–100; default 50.
    pub limit: Option<i64>,
    /// Opaque continuation bound to this match and position filter.
    pub cursor: Option<String>,
    /// Limit individual-position jobs, while retaining all match/game analyses.
    pub position_id: Option<Uuid>,
}
#[derive(Serialize, Deserialize)]
struct Cursor {
    match_id: Uuid,
    position_id: Option<Uuid>,
    revision: i64,
    created_at: DateTime<Utc>,
    id: String,
}

impl Cursor {
    /// The cursor of `query`, which has to belong to the match `id` at its
    /// source revision `revision` and to the query's position filter.
    fn read(
        query: &AnalysisCatalogQuery,
        id: Uuid,
        revision: i64,
    ) -> Result<Option<Self>, DomainError> {
        let Some(encoded) = query.cursor.as_deref() else {
            return Ok(None);
        };
        let cursor: Cursor = crate::cursor::decode(
            encoded,
            crate::cursor::DEFAULT_MAX_LEN,
            "Invalid catalog cursor",
        )?;
        if cursor.match_id != id
            || cursor.position_id != query.position_id
            || cursor.revision != revision
        {
            return Err(DomainError::invalid(
                "Catalog cursor does not match the current source and filters",
            ));
        }
        Ok(Some(cursor))
    }

    /// Drop the extra entry read past a page of `limit` entries, and the
    /// cursor after the page's last entry when there was one.
    fn after(
        items: &mut Vec<AnalysisCatalogEntry>,
        limit: i64,
        query: &AnalysisCatalogQuery,
        id: Uuid,
        revision: i64,
    ) -> Result<Option<String>, DomainError> {
        if items.len() <= limit as usize {
            return Ok(None);
        }
        items.pop();
        Ok(items
            .last()
            .map(|last| {
                crate::cursor::encode(&Cursor {
                    match_id: id,
                    position_id: query.position_id,
                    revision,
                    created_at: last.created_at,
                    id: last.id.clone(),
                })
            })
            .transpose()?)
    }
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalysisSelectionUpdate {
    /// Null returns the match to the shared automatic policy.
    pub analysis_id: Option<String>,
}
#[derive(Serialize)]
pub struct AnalysisSelection {
    pub match_id: Uuid,
    pub analysis_id: Option<String>,
}



// A native match can span games with different cube rules. The selected
// position result reports the applied unit for its own game or position job.


pub(crate) async fn list_catalog(
    state: &AppState,
    id: Uuid,
    query: AnalysisCatalogQuery,
) -> Result<AnalysisCatalogPage, DomainError> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(DomainError::invalid("limit must be between 1 and 100"));
    }
    sqlite::list_catalog(state, id, query, limit).await
}


pub(crate) async fn delete_analysis_entry(
    state: &AppState,
    id: Uuid,
    analysis_id: &str,
    source_revision: i64,
) -> Result<(), DomainError> {
    if source_revision < 0 {
        return Err(DomainError::invalid("Source revision must be nonnegative"));
    }
    {
            sqlite::delete_entry(state, id, analysis_id.to_owned(), source_revision).await
        }
}


pub(crate) async fn select_analysis(
    state: &AppState,
    id: Uuid,
    request: AnalysisSelectionUpdate,
) -> Result<AnalysisSelection, DomainError> {
    sqlite::select_analysis(state, id, request).await
}


