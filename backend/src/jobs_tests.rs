use super::*;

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
    let drain = jobs.drain(RESTORE_INTERRUPTED_ERROR);
    assert_eq!(drain.interrupted, 0);
    let late = jobs.register(Uuid::new_v4(), Uuid::new_v4());
    assert!(late.stop.token.is_cancelled());
    assert_eq!(late.stop.reason.get(), Some(&RESTORE_INTERRUPTED_ERROR));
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
