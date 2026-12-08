use super::*;
use crate::{
    domain_error::ErrorKind,
    library::test_support::{MISSING_GNUBG, OnLibrary},
    settings::EngineSnapshot,
};

#[tokio::test]
async fn restore_request_timeout_leaves_running_analysis_untouched() -> Result<()> {
    let library = OnLibrary::open(MISSING_GNUBG, |state| {
        state.with_restore_waits(Duration::from_millis(50), Duration::from_millis(100))
    })
    .await;
    let facade = &library.facade;
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/analysis-game1.sgf");
    facade.import_match_path(&source, None).await?;
    let backup_dir = tempfile::tempdir()?;
    let path = facade.export_backup_to_path(backup_dir.path()).await?;

    let position_id = library
        .store()
        .read(|db| {
            Ok::<_, anyhow::Error>(
                db.query_row("SELECT id FROM positions LIMIT 1", [], |row| {
                    row.get::<_, crate::sqlite_store::codec::Id>(0)
                })?
                .0,
            )
        })
        .await?;
    let job = sqlite::create_position_job(
        library.store(),
        position_id,
        "analysis",
        1,
        EngineSnapshot::gnubg(MISSING_GNUBG),
    )
    .await?;
    let state = facade.state().clone();
    let access = state.backup.try_job().context("job admission")?;
    let claimed = claim(&state).await?.context("queued analysis")?;
    assert_eq!(claimed.job.id, job.id);
    let token = claimed.token;
    let (started, ready) = tokio::sync::oneshot::channel();
    let running = tokio::spawn(async move {
        let _access = access;
        run_claimed_with(&state, &claimed.job, token, async move {
            started
                .send(())
                .map_err(|_| anyhow::anyhow!("job test abandoned"))?;
            std::future::pending().await
        })
        .await
    });
    tokio::time::timeout(Duration::from_secs(5), ready).await??;

    let request = facade.db_access_guard()?;
    let active_path = library.store().path();
    let error = facade.restore_backup_path(&path, true).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict);
    assert!(error.body.error.contains("retry the restore"));
    assert_eq!(library.store().path(), active_path);
    drop(request);
    let unchanged = facade.get_job(job.id).await?;
    assert_eq!(unchanged.status, "running");
    assert_eq!(unchanged.attempts, 1);
    assert_eq!(unchanged.error, None);
    assert!(sqlite::renew(library.store(), job.id, token).await?);
    assert!(!running.is_finished());

    // If activation fails after it starts draining jobs, the old library
    // can claim this job again without losing an attempt or accepting stale writes.
    let drain = facade.state().running_jobs.drain_for_restore();
    assert_eq!(drain.interrupted, 1);
    tokio::time::timeout(Duration::from_secs(5), running).await???;
    drop(drain);
    let queued = facade.get_job(job.id).await?;
    assert_eq!(queued.status, "queued");
    assert_eq!(queued.attempts, 0);
    assert_eq!(queued.error, None);
    assert!(!sqlite::renew(library.store(), job.id, token).await?);
    library.close().await;
    Ok(())
}

#[tokio::test]
async fn heartbeat_interval_defaults_and_must_fit_into_half_the_lease() {
    let library =
        crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
    let state = || library.facade.state().clone();
    assert_eq!(state().job_heartbeat, DEFAULT_HEARTBEAT);
    assert_eq!(
        state().with_job_heartbeat(LEASE / 2).job_heartbeat,
        LEASE / 2
    );
    for invalid in [Duration::ZERO, LEASE / 2 + Duration::from_millis(1)] {
        let state = state();
        let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.with_job_heartbeat(invalid)
        }));
        assert!(rejected.is_err(), "{invalid:?}");
    }
}

#[test]
fn busy_and_locked_writes_are_retryable() {
    for code in [rusqlite::ffi::SQLITE_BUSY, rusqlite::ffi::SQLITE_LOCKED] {
        let err = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None);
        assert!(is_transient_error(&anyhow::Error::new(err)));
    }
    assert!(!is_transient_error(&anyhow::Error::new(
        rusqlite::Error::QueryReturnedNoRows
    )));
    assert!(!is_transient_error(&anyhow::anyhow!("Job lease was lost")));
}

#[test]
fn an_expired_claim_cannot_unregister_its_successor() {
    let jobs = RunningJobs::default();
    let id = Uuid::new_v4();
    let expired = Uuid::new_v4();
    let successor = jobs.register(id, Uuid::new_v4());
    // The earlier worker starts late, discovers its lease has expired and exits.
    drop(jobs.register(id, expired));
    jobs.cancel(id);
    assert!(successor.stop.token.is_cancelled());
}

#[test]
fn a_job_registering_during_a_drain_is_stopped_until_the_drain_ends() {
    let jobs = RunningJobs::default();
    let drain = jobs.drain_for_restore();
    assert_eq!(drain.interrupted, 0);
    let late = jobs.register(Uuid::new_v4(), Uuid::new_v4());
    assert!(late.stop.token.is_cancelled());
    assert_eq!(late.stop.reason.get(), Some(&StopReason::Restore));
    drop(drain);
    let after = jobs.register(Uuid::new_v4(), Uuid::new_v4());
    assert!(!after.stop.token.is_cancelled());
}

#[test]
fn renewals_are_retried_only_while_the_next_attempt_fits_into_the_lease() {
    let interval = DEFAULT_HEARTBEAT;
    assert!(may_retry_renewal(Duration::ZERO, interval));
    assert!(may_retry_renewal(
        LEASE - interval - Duration::from_millis(1),
        interval
    ));
    assert!(!may_retry_renewal(LEASE - interval, interval));
    assert!(!may_retry_renewal(LEASE, interval));
}
