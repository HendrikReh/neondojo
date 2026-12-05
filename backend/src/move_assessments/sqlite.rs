//! Move assessments on the SQLite library.

use super::{GameMoveAssessments, MoveAssessmentQuery, checker_marks};
use crate::{
    analysis_catalog::{SelectedAnalysis, sqlite::resolve_selection},
    domain_error::DomainError,
    review_decisions::sqlite::{all_review, require_cataloged},
    sqlite_store::{Store, codec::Id},
};
use rusqlite::params;
use uuid::Uuid;

/// [`load_move_assessments`](super::load_move_assessments) on a library,
/// after its query checks. `legacy` is the analysis the query's `job_id`
/// names.
pub(super) async fn move_assessments(
    library: &Store,
    id: Uuid,
    query: MoveAssessmentQuery,
    legacy: Option<String>,
) -> Result<GameMoveAssessments, DomainError> {
    require_cataloged(library, id).await?;
    library
        .read(move |db| {
            let selected = resolve_selection(
                db,
                id,
                query.analysis_id.as_deref().or(legacy.as_deref()),
            )?;
            if query.job_id.is_some()
                && let Some(SelectedAnalysis::Job(job)) = &selected
                && job.game_no.is_some_and(|game| game != query.game_no)
            {
                return Err(DomainError::invalid("Job belongs to another game"));
            }
            let analysis_id = selected.as_ref().map(|s| s.id());
            let items = if let Some(key) = &analysis_id {
                checker_marks(all_review(
                    db,
                    id,
                    key,
                    Some(query.game_no),
                    Some("checker".into()),
                )?)
            } else {
                // Still validate nonexistent games for an empty catalog.
                let exists: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM match_games WHERE match_uuid = ?1 AND game_no = ?2)",
                    params![Id(id), query.game_no],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Err(DomainError::missing());
                }
                Vec::new()
            };
            Ok(GameMoveAssessments {
                match_id: id,
                game_no: query.game_no,
                job_id: query.job_id,
                analysis_id,
                items,
            })
        })
        .await
}
