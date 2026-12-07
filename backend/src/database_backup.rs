//! Portable, data-only backups of the application's PostgreSQL tables.

use crate::api::{ApiError, AppState};
use crate::domain_error::DomainError;
use anyhow::Result;
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use serde::Serialize;
use std::{
    path::{Path as FsPath, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{OwnedRwLockReadGuard, RwLock, Semaphore, watch};


/// UTC export timestamp in a standard SQLite or PostgreSQL backup filename.
pub fn parse_backup_filename_timestamp(filename: &str) -> Option<DateTime<Utc>> {
    let basename = filename.strip_prefix("neondojo-")?;
    let rest = basename
        .strip_suffix(".neondojo-sqlite")
        .or_else(|| basename.strip_suffix(".neondojo-backup"))?;
    let (date_part, time_part) = rest.rsplit_once('-')?;
    if date_part.len() != 10
        || time_part.len() != 6
        || !time_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let date = NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()?;
    let h: u32 = time_part[0..2].parse().ok()?;
    let m: u32 = time_part[2..4].parse().ok()?;
    let s: u32 = time_part[4..6].parse().ok()?;
    let time = NaiveTime::from_hms_opt(h, m, s)?;
    Some(DateTime::from_naive_utc_and_offset(
        NaiveDateTime::new(date, time),
        Utc,
    ))
}


// Parent tables precede their children so foreign keys remain enforced. Host
// installations and the benchmark machine identity belong to the destination.

/// How long a restore waits for background work it cannot stop (see
/// [`BackgroundWork`]) to finish before it answers that the database is busy.
/// It only covers work between two short polls; no API request waits for it.
const RESTORE_PREFLIGHT: Duration = Duration::from_secs(2);
/// How long a restore waits for running requests and the analysis jobs it
/// stopped to release the database. New API requests get `503` meanwhile.
const RESTORE_DRAIN: Duration = Duration::from_secs(30);

/// Long-running background work that holds database access and that a restore
/// does not stop. A restore refuses to start while any of it runs, instead of
/// blocking every API request until it finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackgroundWork {
    Benchmark,
    EngineDuel,
    AiAssessment,
    AnkiSync,
}

impl BackgroundWork {
    fn label(self) -> &'static str {
        match self {
            Self::Benchmark => "benchmark",
            Self::EngineDuel => "engine duel",
            Self::AiAssessment => "AI assessment",
            Self::AnkiSync => "Anki sync",
        }
    }
}

pub(crate) struct Access {
    /// Shared so background tasks can hold an owned read guard while they run.
    pub(crate) requests: Arc<RwLock<()>>,
    transfer: Arc<Semaphore>,
    background: Arc<Background>,
    /// Monotonic counter incremented when a restore starts draining/replacing
    /// so long-lived streams (such as job-event SSE/facade streams) exit promptly.
    restore_started: watch::Sender<u64>,
    preflight: Duration,
    drain: Duration,
}

/// Admission of background work and analysis jobs. The same mutex closes it
/// for a restore and registers new holders, so no holder starts unseen.
#[derive(Default)]
struct Background {
    state: std::sync::Mutex<BackgroundState>,
    released: tokio::sync::Notify,
}

#[derive(Default)]
struct BackgroundState {
    restoring: bool,
    active: Vec<BackgroundWork>,
}

impl Background {
    fn lock(&self) -> std::sync::MutexGuard<'_, BackgroundState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Database access of one piece of [`BackgroundWork`] while it runs.
pub(crate) struct BackgroundAccess {
    _access: OwnedRwLockReadGuard<()>,
    work: BackgroundWork,
    background: Arc<Background>,
}

impl Drop for BackgroundAccess {
    fn drop(&mut self) {
        let mut state = self.background.lock();
        if let Some(index) = state.active.iter().position(|&work| work == self.work) {
            state.active.swap_remove(index);
        }
        drop(state);
        self.background.released.notify_waiters();
    }
}

/// Keeps new background work and analysis jobs out until a restore finishes
/// or fails.
struct RestoreAdmission(Arc<Background>);

impl Drop for RestoreAdmission {
    fn drop(&mut self) {
        self.0.lock().restoring = false;
    }
}

impl Default for Access {
    fn default() -> Self {
        Self::with_waits(RESTORE_PREFLIGHT, RESTORE_DRAIN)
    }
}

impl Access {
    pub(crate) fn with_waits(preflight: Duration, drain: Duration) -> Self {
        let (restore_started, _) = watch::channel(0u64);
        Self {
            requests: Arc::new(RwLock::new(())),
            transfer: Arc::new(Semaphore::new(1)),
            background: Arc::default(),
            restore_started,
            preflight,
            drain,
        }
    }

    /// Subscribes to restore-start notifications. Receivers observe a change as
    /// soon as a database restore begins draining and replacing tables.
    pub(crate) fn subscribe_restore(&self) -> watch::Receiver<u64> {
        self.restore_started.subscribe()
    }

    /// Signals open long-lived streams (e.g. `watch_job_events`) to terminate
    /// before the restore takes exclusive database locks.
    pub(crate) fn notify_restore_started(&self) {
        self.restore_started
            .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }

    /// Database access for background work, or `None` while the database is
    /// being restored or prepared for a restore.
    pub(crate) fn try_background(&self, work: BackgroundWork) -> Option<BackgroundAccess> {
        let mut state = self.background.lock();
        if state.restoring {
            return None;
        }
        let access = self.requests.clone().try_read_owned().ok()?;
        state.active.push(work);
        Some(BackgroundAccess {
            _access: access,
            work,
            background: self.background.clone(),
        })
    }

    /// Database access for an analysis job, which a restore stops, or `None`
    /// while the database is being restored or prepared for a restore.
    pub(crate) fn try_job(&self) -> Option<OwnedRwLockReadGuard<()>> {
        let state = self.background.lock();
        if state.restoring {
            return None;
        }
        self.requests.clone().try_read_owned().ok()
    }

    /// Close admission for a restore once no background work runs. Work that
    /// is still running after the preflight wait is returned as the blocker.
    async fn close_for_restore(&self) -> Result<RestoreAdmission, Vec<BackgroundWork>> {
        self.background.lock().restoring = true;
        let admission = RestoreAdmission(self.background.clone());
        let deadline = tokio::time::Instant::now() + self.preflight;
        loop {
            let released = self.background.released.notified();
            let mut released = std::pin::pin!(released);
            released.as_mut().enable();
            let active = self.background.lock().active.clone();
            if active.is_empty() {
                return Ok(admission);
            }
            if tokio::time::timeout_at(deadline, released).await.is_err() {
                let mut blockers = self.background.lock().active.clone();
                if blockers.is_empty() {
                    return Ok(admission);
                }
                blockers.sort_by_key(|work| work.label());
                blockers.dedup();
                return Err(blockers);
            }
        }
    }
}









fn busy() -> ApiError {
    ApiError(
        StatusCode::CONFLICT,
        "Database backup or restore is already in progress".into(),
    )
}


// The archive is the raw request/response body.





#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupCompatibility {
    Compatible,
    IncompatibleSchema,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupCheck {
    pub status: BackupCompatibility,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contents: Option<BackupContents>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupContents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<DateTime<Utc>>,
    pub matches: u64,
    pub saved_positions: u64,
    pub learning_cards: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupTargetCounts {
    pub matches: i64,
    pub saved_positions: i64,
    pub learning_cards: i64,
}

pub(crate) async fn read_target_counts_in(
    state: &AppState,
) -> Result<BackupTargetCounts, DomainError> {
    {
            crate::library::backup::read_target_counts(state.library()).await
        }
}





async fn drain_and_replace<F, Fut>(state: &AppState, replace: F) -> Result<(), DomainError>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), DomainError>>,
{
    // Benchmarks, engine duels, AI assessments and Anki syncs are not stopped.
    // Refuse at once while one runs: waiting for the write lock below would
    // turn every API request away with 503 until the work finished.
    let admission = state.backup.close_for_restore().await.map_err(|blockers| {
        let running = blockers
            .iter()
            .map(|work| work.label())
            .collect::<Vec<_>>()
            .join(", ");
        DomainError::conflict(format!(
            "Database is busy; retry the restore when current work finishes ({running} running)"
        ))
    })?;
    // Terminate long-lived job-event streams so they release database activity
    // before exclusive locks or generation replacement take effect.
    state.backup.notify_restore_started();
    // Analysis jobs can hold their read access for hours, and the restore
    // replaces their data anyway: stop them instead of waiting. The drain also
    // stops a job claimed just before admission closed once it registers.
    let drain = state
        .running_jobs
        .drain(crate::jobs::RESTORE_INTERRUPTED_ERROR);
    if drain.interrupted > 0 {
        tracing::info!(
            interrupted = drain.interrupted,
            "Database restore stops running analysis jobs"
        );
    }
    // Drain requests already using the destination and reject new ones until
    // the replacement finishes.
    let maintenance = tokio::time::timeout(state.backup.drain, state.backup.requests.write())
        .await
        .map_err(|_| {
            DomainError::conflict("Database is busy; retry the restore when current work finishes")
        })?;
    replace().await?;
    drop(maintenance);
    drop(admission);
    drop(drain);
    state.notify_database_restored();
    state.wake_browse_full();
    Ok(())
}


pub(crate) async fn export_to_path(
    state: &AppState,
    destination: &FsPath,
) -> Result<PathBuf, DomainError> {
    let _permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::from(busy()))?;
    let created_at = Utc::now();
    {let library = state.library_handle(); 
            let filename = format!(
                "neondojo-{}.neondojo-sqlite",
                created_at.format("%Y-%m-%d-%H%M%S")
            );
            let target = if tokio::fs::metadata(destination)
                .await
                .is_ok_and(|metadata| metadata.is_dir())
            {
                destination.join(filename)
            } else {
                destination.to_path_buf()
            };
            let library = library.clone();
            let target_for_task = target.clone();
            tokio::task::spawn_blocking(move || {
                crate::library::backup::export_snapshot(&library, &target_for_task)
            })
            .await
            .map_err(anyhow::Error::from)??;
            Ok(target)
        }
}

pub(crate) async fn check_path(
    state: &AppState,
    path: &FsPath,
) -> Result<BackupCheck, DomainError> {
    let permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::from(busy()))?;
    {
            let path = path.to_path_buf();
            let _permit = permit;
            tokio::task::spawn_blocking(move || crate::library::backup::check_snapshot(&path))
                .await
                .map_err(anyhow::Error::from)?
        }
}

pub(crate) async fn restore_path(
    state: &AppState,
    path: &FsPath,
    replace: bool,
) -> Result<(), DomainError> {
    if !replace {
        return Err(DomainError::invalid(
            "Replacing the target database must be confirmed",
        ));
    }
    let permit = state
        .backup
        .transfer
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::from(busy()))?;
    {let library = state.library_handle(); 
            let mut staged = library
                .stage_restore(path.to_path_buf(), state.engine.binary().to_owned())
                .await?;
            let default_gnubg = state.engine.binary().to_owned();
            let library = library.clone();
            let state = state.clone();
            // Once activation starts, the maintenance guard and staged generation
            // must outlive a caller that stops waiting for its result.
            tokio::spawn(async move {
                let _permit = permit;
                drain_and_replace(&state, || async {
                    library
                        .activate_restore(&mut staged, &default_gnubg)
                        .await
                        .map_err(DomainError::from)
                })
                .await
            })
            .await
            .map_err(anyhow::Error::from)?
        }
}






#[cfg(test)]
mod tests {
    use super::TABLES;


    #[test]
    fn every_migrated_table_has_an_explicit_backup_policy() {
        let migrator = sqlx::migrate!("./tests/fixtures/postgres/migrations");
        let table_name =
            regex::Regex::new(r"(?im)^CREATE TABLE (?:public\.)?([a-z_]+)\s*\(").unwrap();
        let actual = migrator
            .iter()
            .flat_map(|migration| table_name.captures_iter(&migration.sql))
            .map(|capture| capture[1].to_owned())
            .collect::<std::collections::BTreeSet<_>>();
        let mut covered = TABLES
            .iter()
            .map(|table| (*table).to_owned())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(covered.len(), TABLES.len());
        // `engine_installations` held the retired Python NeonGammon's host
        // path; it was never archived and migration 0113 drops it.
        covered.extend(["engine_installations".into(), "benchmark_machine".into()]);
        covered.extend(
            super::DERIVED_TABLES
                .iter()
                .map(|table| (*table).to_owned()),
        );
        assert_eq!(actual, covered);
    }

    #[tokio::test]
    async fn restore_signal_wakes_open_subscribers_and_stays_reusable() {
        let access = super::Access::default();
        let mut rx = access.subscribe_restore();
        assert!(!rx.has_changed().unwrap());

        access.notify_restore_started();
        assert!(rx.has_changed().unwrap());
        rx.changed().await.unwrap();
        assert_eq!(*rx.borrow(), 1);

        // Subscribers created after a restore do not see prior notifications as pending.
        let later = access.subscribe_restore();
        assert!(!later.has_changed().unwrap());
    }
}
