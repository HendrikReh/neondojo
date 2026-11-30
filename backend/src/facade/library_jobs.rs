//! Committed Library analysis progress for visible matches and tracked bulk jobs.
use super::BackendFacade;
use crate::{
    database_pool::begin_read_snapshot,
    databases::{self, LibraryBulkJobStatus},
    domain_error::DomainError,
    job_events::{JobEventKind, JobNotification},
};
use std::{future::Future, pin::Pin, time::Duration};
use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

const COALESCE_WINDOW: Duration = Duration::from_millis(150);

fn is_relevant_hint(scope: &LibraryJobScope, note: JobNotification) -> bool {
    note.kind != JobEventKind::Progress || scope.bulk.contains(&note.job_id)
}

#[derive(PartialEq, Eq)]
pub struct LibraryJobScope {
    pub rows: Vec<Uuid>,
    pub bulk: Vec<Uuid>,
    /// At least one visible match currently has queued or running analysis.
    pub pending: bool,
}

pub struct LibraryJobSnapshot {
    pub rows: Vec<(Uuid, Option<String>)>,
    pub missing_row: bool,
    pub bulk: Vec<LibraryBulkJobStatus>,
}

impl LibraryJobScope {
    async fn snapshot(
        &self,
        facade: &BackendFacade,
        changed_job: Option<Uuid>,
    ) -> Result<LibraryJobSnapshot, DomainError> {
        let ids = match changed_job.as_ref() {
            None => &self.bulk,
            Some(id) if self.bulk.contains(id) => std::slice::from_ref(id),
            Some(_) => &[][..],
        };
        let (rows, bulk) = match (self.rows.as_slice(), ids) {
            ([], []) => (Vec::new(), Vec::new()),
            (matches, []) => (
                facade
                    .library_analysis_statuses(matches, changed_job)
                    .await?,
                Vec::new(),
            ),
            ([], jobs) => (Vec::new(), facade.library_bulk_job_statuses(jobs).await?),
            (matches, jobs) => {
                // A commit between reads must not give the row and bulk panel different statuses.
                let _guard = facade.db_access_guard()?;
                let mut tx = begin_read_snapshot(&facade.state.pool).await?;
                let rows =
                    databases::library_analysis_statuses(&mut *tx, matches, changed_job).await?;
                let bulk = databases::library_bulk_job_statuses(&mut *tx, jobs).await?;
                tx.commit().await.map_err(anyhow::Error::from)?;
                (rows, bulk)
            }
        };
        let missing_row = changed_job.is_none() && rows.len() < self.rows.len();
        Ok(LibraryJobSnapshot {
            rows,
            missing_row,
            bulk,
        })
    }
}

impl BackendFacade {
    /// Follow the current Library page until its receiver closes or the task is cancelled.
    pub fn follow_library_jobs<'a>(
        &'a self,
        scope: &'a LibraryJobScope,
        tx: mpsc::Sender<LibraryJobSnapshot>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            // Subscribe before reading so commits during a query are queued.
            let mut hints = self.state.subscribe_job_updates();
            let mut changed_job = None;
            let recheck = Duration::from_secs(15);
            let mut safety_read =
                tokio::time::interval_at(tokio::time::Instant::now() + recheck, recheck);
            safety_read.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                // Multiple commits, lag or listener reconnect require one full reconciliation.
                if !hints.is_empty() {
                    hints = hints.resubscribe();
                    changed_job = None;
                }
                let result = scope.snapshot(self, changed_job).await;
                let retry = result.is_err();
                match result {
                    Ok(snapshot) => {
                        if tx.send(snapshot).await.is_err() {
                            return;
                        }
                    }
                    Err(err) => tracing::warn!(%err, "Could not read Library job status"),
                }
                let mut pending_change: Option<Option<Uuid>> = None;
                let mut should_coalesce = false;
                while pending_change.is_none() {
                    let hint = tokio::select! {
                        _ = safety_read.tick(), if retry || scope.pending || !scope.bulk.is_empty() => {
                            pending_change = Some(None);
                            break;
                        }
                        _ = tx.closed() => return,
                        hint = hints.recv() => hint,
                    };
                    match hint {
                        Ok(Some(note)) if !is_relevant_hint(scope, note) => continue,
                        Ok(_) if retry => {
                            pending_change = Some(None);
                            should_coalesce = true;
                        }
                        Ok(Some(note)) => {
                            pending_change = Some(Some(note.job_id));
                            should_coalesce = true;
                        }
                        Ok(None) | Err(broadcast::error::RecvError::Lagged(_)) => {
                            pending_change = Some(None);
                            should_coalesce = true;
                        }
                        Err(broadcast::error::RecvError::Closed) => return,
                    }
                }
                changed_job = pending_change.flatten();
                if should_coalesce {
                    let deadline = tokio::time::Instant::now() + COALESCE_WINDOW;
                    loop {
                        tokio::select! {
                            _ = tokio::time::sleep_until(deadline) => break,
                            _ = tx.closed() => return,
                            next = hints.recv() => match next {
                                Ok(Some(note)) if !is_relevant_hint(scope, note) => {}
                                Ok(Some(note)) => {
                                    if changed_job != Some(note.job_id) {
                                        changed_job = None;
                                    }
                                }
                                Ok(None) | Err(broadcast::error::RecvError::Lagged(_)) => {
                                    changed_job = None;
                                }
                                Err(broadcast::error::RecvError::Closed) => return,
                            },
                        }
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_events_outside_bulk_scope_are_ignored() {
        let bulk_id = Uuid::new_v4();
        let other_id = Uuid::new_v4();
        let scope = LibraryJobScope {
            rows: vec![Uuid::new_v4()],
            bulk: vec![bulk_id],
            pending: true,
        };
        assert!(!is_relevant_hint(
            &scope,
            JobNotification {
                job_id: other_id,
                kind: JobEventKind::Progress,
            }
        ));
        assert!(is_relevant_hint(
            &scope,
            JobNotification {
                job_id: bulk_id,
                kind: JobEventKind::Progress,
            }
        ));
        assert!(is_relevant_hint(
            &scope,
            JobNotification {
                job_id: other_id,
                kind: JobEventKind::Status,
            }
        ));
    }
}
