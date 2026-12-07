//! Maintain derived Saved Positions and Study indexes outside browse requests.
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::{ApiError, AppState};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::{api::ApiResult, imported_analysis::projections, position_game_plans};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::http::StatusCode;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::PgPool;
#[cfg(any(test, feature = "postgres-reference"))]
use std::time::Duration;
#[cfg(any(test, feature = "postgres-reference"))]
use std::time::Instant;
use std::{collections::BTreeSet, sync::Mutex};
use uuid::Uuid;

const MAX_DIRTY_MATCHES: usize = 512;
#[cfg(any(test, feature = "postgres-reference"))]
const DIRTY_BATCH_SIZE: usize = 16;
#[cfg(any(test, feature = "postgres-reference"))]
/// Periodic safety-net reconciliation for external edits or missed notifications.
const FULL_RECONCILE_INTERVAL: Duration = Duration::from_secs(12 * 60);

struct DirtyBrowseState {
    matches: BTreeSet<Uuid>,
    saved_positions_dirty: bool,
    full_reconcile_requested: bool,
}

impl Default for DirtyBrowseState {
    fn default() -> Self {
        Self {
            matches: BTreeSet::new(),
            saved_positions_dirty: false,
            // Run one reconciliation pass on startup.
            full_reconcile_requested: true,
        }
    }
}

/// Bounded in-memory queue of matches and derived views needing targeted
/// browse-index maintenance. Overflows fall back to a full reconciliation pass.
#[derive(Default)]
pub(crate) struct DirtyBrowseQueue {
    state: Mutex<DirtyBrowseState>,
}

impl DirtyBrowseQueue {
    fn lock(&self) -> std::sync::MutexGuard<'_, DirtyBrowseState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn mark_match(&self, match_id: Uuid) {
        let mut state = self.lock();
        if state.matches.len() < MAX_DIRTY_MATCHES {
            state.matches.insert(match_id);
        } else {
            state.full_reconcile_requested = true;
        }
    }

    pub(crate) fn mark_matches(&self, ids: impl IntoIterator<Item = Uuid>) {
        let mut state = self.lock();
        for id in ids {
            if state.matches.len() < MAX_DIRTY_MATCHES {
                state.matches.insert(id);
            } else {
                state.full_reconcile_requested = true;
                break;
            }
        }
    }

    pub(crate) fn mark_saved_positions(&self) {
        self.lock().saved_positions_dirty = true;
    }

    pub(crate) fn request_full_reconcile(&self) {
        self.lock().full_reconcile_requested = true;
    }

    #[cfg(any(test, feature = "postgres-reference"))]
    fn take_match_batch(&self, limit: usize) -> (Vec<Uuid>, bool) {
        let mut state = self.lock();
        let mut batch = Vec::with_capacity(limit.min(state.matches.len()));
        for _ in 0..limit {
            let Some(id) = state.matches.pop_first() else {
                break;
            };
            batch.push(id);
        }
        let more = !state.matches.is_empty();
        (batch, more)
    }

    #[cfg(any(test, feature = "postgres-reference"))]
    fn take_saved_positions_dirty(&self) -> bool {
        let mut state = self.lock();
        std::mem::take(&mut state.saved_positions_dirty)
    }

    #[cfg(any(test, feature = "postgres-reference"))]
    fn take_full_reconcile(&self) -> bool {
        let mut state = self.lock();
        std::mem::take(&mut state.full_reconcile_requested)
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn preparing(state: &AppState, name: &str) -> ApiError {
    state.wake_browse_full();
    let mut error = crate::api::ErrorBody::from(format!(
        "{name} is being prepared in the background. Retry after indexing finishes."
    ));
    error.code = Some("index_preparing".into());
    ApiError(StatusCode::SERVICE_UNAVAILABLE, error)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Default)]
pub struct BackfillCursor {
    decisions: Option<Uuid>,
    saved_complete: bool,
    decisions_complete: bool,
}

#[cfg(any(test, feature = "postgres-reference"))]
impl BackfillCursor {
    #[cfg(any(test, feature = "postgres-reference"))]
    fn in_progress(&self) -> bool {
        self.decisions.is_some() || self.saved_complete || self.decisions_complete
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn refresh_saved_positions(pool: &PgPool) -> ApiResult<bool> {
    let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
    let plans = position_game_plans::refresh(&mut tx, None)
        .await
        .map_err(anyhow::Error::from)?;
    let projections = projections::refresh(&mut tx, None).await?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(plans || projections)
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn drain_dirty_matches(state: &AppState) -> ApiResult<bool> {
    let (batch, more_matches) = state.browse_dirty.take_match_batch(DIRTY_BATCH_SIZE);
    for id in batch {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM matches WHERE id=$1 AND NOT collection_only)",
        )
        .bind(id)
        .fetch_one(state.reference_pool())
        .await
        .map_err(anyhow::Error::from)?;
        if exists
            && let Err(ApiError(status, body)) =
                crate::recurring_mistakes::refresh_match(state.reference_pool(), id).await
        {
            tracing::warn!(match_id=%id, %status, error=%body.error, "Could not prepare targeted decision index");
        }
    }
    let more_saved = if state.browse_dirty.take_saved_positions_dirty() {
        let more = refresh_saved_positions(state.reference_pool()).await?;
        if more {
            state.browse_dirty.mark_saved_positions();
        }
        more
    } else {
        false
    };
    Ok(more_matches || more_saved)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Run one bounded page, including after an upgrade or a database restore.
/// A full page asks the worker to continue from the cursor immediately.
pub async fn backfill_batch(pool: &PgPool, cursor: &mut BackfillCursor) -> ApiResult<bool> {
    if !cursor.saved_complete {
        cursor.saved_complete = !refresh_saved_positions(pool).await?;
    }
    if !cursor.decisions_complete {
        cursor.decisions_complete =
            !crate::recurring_mistakes::backfill_batch(pool, &mut cursor.decisions).await?;
    }
    if cursor.saved_complete && cursor.decisions_complete {
        *cursor = BackfillCursor::default();
        Ok(false)
    } else {
        Ok(true)
    }
}

/// Run one maintenance pass: drain queued review hit-sets and targeted dirty
/// matches first, and run full-library reconciliation only when requested or
/// already in progress.
#[cfg(any(test, feature = "postgres-reference"))]
pub async fn backfill_state_batch(
    state: &AppState,
    cursor: &mut BackfillCursor,
) -> ApiResult<bool> {
    let more_hits = crate::review_decisions::drain_hit_queue(state).await?;
    let more_dirty = drain_dirty_matches(state).await?;
    let run_full = cursor.in_progress() || state.browse_dirty.take_full_reconcile();
    let more_full = if run_full {
        backfill_batch(state.reference_pool(), cursor).await?
    } else {
        false
    };
    Ok(more_hits || more_dirty || more_full)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn worker(state: AppState) {
    let mut cursor = BackfillCursor::default();
    let mut next_full_reconcile = Instant::now() + FULL_RECONCILE_INTERVAL;
    while !state.shutdown.is_cancelled() {
        if Instant::now() >= next_full_reconcile && !cursor.in_progress() {
            state.browse_dirty.request_full_reconcile();
        }
        let delay = if let Some(_access) = state
            .backup
            .try_background(crate::database_backup::BackgroundWork::BrowseIndexes)
        {
            let full_was_active = cursor.in_progress();
            let next = tokio::select! {
                _ = state.shutdown.cancelled() => break,
                next = backfill_state_batch(&state, &mut cursor) => next,
            };
            match next {
                // Preserve notifications arriving during a pass: a later pass must
                // revisit changes that fell behind either cursor.
                Ok(true) => {
                    tokio::task::yield_now().await;
                    continue;
                }
                // Targeted wakeups finish without sweeping the full library;
                // schedule the next periodic safety-net reconciliation.
                Ok(false) => {
                    if full_was_active || Instant::now() >= next_full_reconcile {
                        next_full_reconcile = Instant::now() + FULL_RECONCILE_INTERVAL;
                    }
                    next_full_reconcile
                        .saturating_duration_since(Instant::now())
                        .max(Duration::from_secs(1))
                }
                Err(error) => {
                    tracing::warn!(error=%error.1.error, "Browse index maintenance failed");
                    Duration::from_secs(5)
                }
            }
        } else {
            Duration::from_secs(1)
        };
        tokio::select! {
            _ = state.shutdown.cancelled() => break,
            _ = state.browse_wake.notified() => {},
            _ = tokio::time::sleep(delay) => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_browse_queue_batches_targeted_matches_and_overflows_to_full_reconcile() {
        let queue = DirtyBrowseQueue::default();
        // Startup requests one initial full reconciliation.
        assert!(queue.take_full_reconcile());
        assert!(!queue.take_full_reconcile());

        let first = Uuid::from_u128(1);
        let second = Uuid::from_u128(2);
        queue.mark_match(second);
        queue.mark_match(first);
        queue.mark_match(first);

        let (batch, more) = queue.take_match_batch(1);
        assert_eq!(batch, vec![first]);
        assert!(more);
        let (batch, more) = queue.take_match_batch(16);
        assert_eq!(batch, vec![second]);
        assert!(!more);
        assert!(!queue.take_full_reconcile());

        queue.mark_saved_positions();
        assert!(queue.take_saved_positions_dirty());
        assert!(!queue.take_saved_positions_dirty());

        for idx in 1..=(MAX_DIRTY_MATCHES as u128 + 1) {
            queue.mark_match(Uuid::from_u128(idx));
        }
        assert!(
            queue.take_full_reconcile(),
            "overflowing the bounded dirty set must fall back to full reconciliation"
        );
    }
}
