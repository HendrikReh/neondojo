//! Durable aggregates from completed similar-position practice rounds.
use crate::api::AppState;
use crate::domain_error::DomainError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const PAGE_SIZE: usize = 25;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveSimilarPracticeSummary {
    /// Stable round ID for safe retries after a lost response.
    pub id: Uuid,
    /// Time the user finished the round, preserved across save retries.
    pub completed_at: DateTime<Utc>,
    pub total_positions: i32,
    /// One loss for every scored move, including correct plays with zero loss.
    pub losses: Vec<f64>,
    pub is_retry: bool,
}

#[derive(Debug, Serialize)]
pub struct SimilarPracticeSummary {
    pub id: Uuid,
    pub completed_at: DateTime<Utc>,
    pub total_positions: i32,
    pub scored_moves: i32,
    pub missed_moves: i32,
    pub total_equity_loss: f64,
    pub average_equity_loss: f64,
    pub is_retry: bool,
}

impl SimilarPracticeSummary {
    /// Whether a stored round is the same as `round`, the one being saved.
    pub(super) fn same_round(&self, round: &Self) -> bool {
        self.completed_at == round.completed_at
            && self.total_positions == round.total_positions
            && self.scored_moves == round.scored_moves
            && self.missed_moves == round.missed_moves
            && self.total_equity_loss == round.total_equity_loss
            && self.is_retry == round.is_retry
    }

    pub(super) fn with_average(mut self) -> Self {
        self.average_equity_loss = self.total_equity_loss / f64::from(self.scored_moves);
        self
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryQuery {
    /// Pass next_cursor to continue from the previous page.
    pub before: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct SimilarPracticeHistory {
    pub items: Vec<SimilarPracticeSummary>,
    pub next_cursor: Option<Uuid>,
}


pub(crate) async fn save_similar_practice_summary_service(
    state: &AppState,
    round: SaveSimilarPracticeSummary,
) -> Result<SimilarPracticeSummary, DomainError> {
    let completed_at = DateTime::from_timestamp_millis(round.completed_at.timestamp_millis())
        .ok_or_else(|| DomainError::invalid("Invalid practice completion time"))?;
    if !(1..=super::RESULT_LIMIT as i32).contains(&round.total_positions)
        || round.losses.is_empty()
        || round.losses.len() > round.total_positions as usize
        || round
            .losses
            .iter()
            .any(|loss| !loss.is_finite() || *loss < 0.0)
    {
        return Err(DomainError::invalid(
            "Supply one nonnegative equity loss per scored move within the round",
        ));
    }
    let total: f64 = round.losses.iter().sum();
    if !total.is_finite() {
        return Err(DomainError::invalid("Total equity loss must be finite"));
    }
    let scored = round.losses.len() as i32;
    let missed = round.losses.iter().filter(|loss| **loss > 0.0).count() as i32;
    let summary = SimilarPracticeSummary {
        id: round.id,
        completed_at,
        total_positions: round.total_positions,
        scored_moves: scored,
        missed_moves: missed,
        total_equity_loss: total,
        average_equity_loss: 0.0,
        is_retry: round.is_retry,
    };
    {
            let saved = super::sqlite::save_summary(state.library(), summary).await?;
            Ok(saved.with_average())
        }
}

/// A retried save of a round that was saved with another summary.
pub(super) const SAVED_DIFFERENTLY: &str =
    "This practice round was already saved with a different summary";


pub(crate) async fn list_similar_practice_history_service(
    state: &AppState,
    before: Option<Uuid>,
) -> Result<SimilarPracticeHistory, DomainError> {
    let mut items: Vec<SimilarPracticeSummary> = {
super::sqlite::summaries(state.library(), before, PAGE_SIZE + 1).await?
}
;
    let next_cursor = if items.len() > PAGE_SIZE {
        items.truncate(PAGE_SIZE);
        items.last().map(|item| item.id)
    } else {
        None
    };
    Ok(SimilarPracticeHistory {
        items: items
            .into_iter()
            .map(SimilarPracticeSummary::with_average)
            .collect(),
        next_cursor,
    })
}



#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

}
