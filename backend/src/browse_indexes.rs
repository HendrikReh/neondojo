//! Maintain derived Saved Positions and Study indexes outside browse requests.
use std::{collections::BTreeSet, sync::Mutex};
use uuid::Uuid;

const MAX_DIRTY_MATCHES: usize = 512;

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



}
