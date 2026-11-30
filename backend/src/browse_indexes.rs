//! Maintain derived Saved Positions and Study indexes outside browse requests.
use crate::{
    api::{ApiError, ApiResult, AppState},
    imported_analysis::projections,
    position_game_plans,
};
use axum::http::StatusCode;
use sqlx::PgPool;
use std::{
    collections::BTreeSet,
    sync::Mutex,
    time::{Duration, Instant},
};
use uuid::Uuid;

const MAX_DIRTY_MATCHES: usize = 512;
const DIRTY_BATCH_SIZE: usize = 16;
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

    fn take_saved_positions_dirty(&self) -> bool {
        let mut state = self.lock();
        std::mem::take(&mut state.saved_positions_dirty)
    }

    fn take_full_reconcile(&self) -> bool {
        let mut state = self.lock();
        std::mem::take(&mut state.full_reconcile_requested)
    }
}

pub(crate) fn preparing(state: &AppState, name: &str) -> ApiError {
    state.wake_browse_full();
    let mut error = crate::api::ErrorBody::from(format!(
        "{name} is being prepared in the background. Retry after indexing finishes."
    ));
    error.code = Some("index_preparing".into());
    ApiError(StatusCode::SERVICE_UNAVAILABLE, error)
}

#[derive(Default)]
pub struct BackfillCursor {
    catalogs: Option<Uuid>,
    legacy: Option<Uuid>,
    decisions: Option<Uuid>,
    catalogs_complete: bool,
    saved_complete: bool,
    decisions_complete: bool,
}

impl BackfillCursor {
    fn in_progress(&self) -> bool {
        self.catalogs.is_some()
            || self.legacy.is_some()
            || self.decisions.is_some()
            || self.catalogs_complete
            || self.saved_complete
            || self.decisions_complete
    }
}

async fn ensure_match_catalogs(pool: &PgPool, id: Uuid) {
    let catalog = async {
        crate::store::game_catalog(pool, id).await?;
        sqlx::query("UPDATE matches SET games_cataloged=true WHERE id=$1 AND NOT games_cataloged")
            .bind(id)
            .execute(pool)
            .await?;
        crate::move_catalog::ensure_catalog(pool, id).await?;
        crate::imported_analysis::ensure_catalog(pool, id).await?;
        anyhow::Ok(())
    };
    if let Err(error) = catalog.await {
        tracing::warn!(%id, %error, "Failed to backfill legacy match catalogs");
    }
}

async fn backfill_match_catalogs(pool: &PgPool, after: &mut Option<Uuid>) -> anyhow::Result<bool> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT m.id FROM matches m
         WHERE NOT m.collection_only
           AND (NOT m.moves_cataloged
                OR NOT m.imported_analysis_loaded
                OR NOT m.games_cataloged)
           AND ($1::uuid IS NULL OR m.id > $1)
         ORDER BY m.id LIMIT 16",
    )
    .bind(*after)
    .fetch_all(pool)
    .await?;
    let full = ids.len() == 16;
    *after = if full { ids.last().copied() } else { None };
    for id in ids {
        ensure_match_catalogs(pool, id).await;
    }
    Ok(full)
}

async fn refresh_saved_positions(
    pool: &PgPool,
    legacy_cursor: &mut Option<Uuid>,
) -> ApiResult<bool> {
    let legacy = projections::backfill_legacy(pool, legacy_cursor).await?;
    let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
    let plans = position_game_plans::refresh(&mut tx, None)
        .await
        .map_err(anyhow::Error::from)?;
    let projections = projections::refresh(&mut tx, None).await?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(legacy || plans || projections)
}

async fn drain_dirty_matches(state: &AppState) -> ApiResult<bool> {
    let (batch, more_matches) = state.browse_dirty.take_match_batch(DIRTY_BATCH_SIZE);
    for id in batch {
        let pending_catalogs: Option<bool> = sqlx::query_scalar(
            "SELECT (NOT moves_cataloged OR NOT imported_analysis_loaded OR NOT games_cataloged)
             FROM matches WHERE id=$1 AND NOT collection_only",
        )
        .bind(id)
        .fetch_optional(&state.pool)
        .await
        .map_err(anyhow::Error::from)?;
        if pending_catalogs == Some(true) {
            ensure_match_catalogs(&state.pool, id).await;
        }
        if pending_catalogs.is_some()
            && let Err(ApiError(status, body)) =
                crate::recurring_mistakes::refresh_match(&state.pool, id).await
        {
            tracing::warn!(match_id=%id, %status, error=%body.error, "Could not prepare targeted decision index");
        }
    }
    let more_saved = if state.browse_dirty.take_saved_positions_dirty() {
        let mut legacy = None;
        let more = refresh_saved_positions(&state.pool, &mut legacy).await?;
        if more {
            state.browse_dirty.mark_saved_positions();
        }
        more
    } else {
        false
    };
    Ok(more_matches || more_saved)
}

/// Run one bounded page, including after an upgrade or a database restore.
/// A full page asks the worker to continue from the cursor immediately.
pub async fn backfill_batch(pool: &PgPool, cursor: &mut BackfillCursor) -> ApiResult<bool> {
    if !cursor.catalogs_complete {
        cursor.catalogs_complete = !backfill_match_catalogs(pool, &mut cursor.catalogs).await?;
    }
    if !cursor.saved_complete {
        cursor.saved_complete = !refresh_saved_positions(pool, &mut cursor.legacy).await?;
    }
    if !cursor.decisions_complete {
        cursor.decisions_complete =
            !crate::recurring_mistakes::backfill_batch(pool, &mut cursor.decisions).await?;
    }
    if cursor.catalogs_complete && cursor.saved_complete && cursor.decisions_complete {
        *cursor = BackfillCursor::default();
        Ok(false)
    } else {
        Ok(true)
    }
}

/// Run one maintenance pass: drain queued review hit-sets and targeted dirty
/// matches first, and run full-library reconciliation only when requested or
/// already in progress.
pub async fn backfill_state_batch(
    state: &AppState,
    cursor: &mut BackfillCursor,
) -> ApiResult<bool> {
    let more_hits = crate::review_decisions::drain_hit_queue(state).await?;
    let more_dirty = drain_dirty_matches(state).await?;
    let run_full = cursor.in_progress() || state.browse_dirty.take_full_reconcile();
    let more_full = if run_full {
        backfill_batch(&state.pool, cursor).await?
    } else {
        false
    };
    Ok(more_hits || more_dirty || more_full)
}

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
