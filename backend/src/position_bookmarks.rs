//! Explicit collection membership for an exact imported position occurrence.
use crate::api::AppState;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod sqlite;

#[derive(Debug, Serialize, Deserialize)]
pub struct PositionBookmark {
    /// UUID of the exact imported occurrence, retaining its player and source context.
    pub position_id: Uuid,
    pub saved: bool,
    pub saved_at: Option<DateTime<Utc>>,
}





pub(crate) async fn read_bookmark(
    state: &AppState,
    id: Uuid,
) -> Result<PositionBookmark, crate::domain_error::DomainError> {
    sqlite::read(state.library(), id).await
}


pub(crate) async fn create_bookmark(
    state: &AppState,
    id: Uuid,
) -> Result<PositionBookmark, crate::domain_error::DomainError> {
    {
            let bookmark = sqlite::create(state.library(), id).await?;
            state.wake_browse_saved_positions();
            Ok(bookmark)
        }
}


pub(crate) async fn delete_bookmark(
    state: &AppState,
    id: Uuid,
) -> Result<(), crate::domain_error::DomainError> {
    sqlite::delete(state.library(), id).await
}

pub(crate) async fn batch_delete_bookmarks(
    state: &AppState,
    position_ids: Vec<Uuid>,
) -> Result<u64, crate::domain_error::DomainError> {
    if position_ids.is_empty() || position_ids.len() > 200 {
        return Err(crate::domain_error::DomainError::invalid(
            "position_ids must contain 1..200 UUIDs",
        ));
    }
    let mut unique: Vec<Uuid> = position_ids
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    unique.sort_unstable();
    sqlite::delete_many(state.library(), unique).await
}


