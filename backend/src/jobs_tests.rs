use super::*;
use crate::{
    domain_error::ErrorKind,
    library::test_support::{MISSING_GNUBG, OnLibrary},
    settings::EngineSnapshot,
};

async fn import_job_position(library: &OnLibrary) -> Result<Uuid> {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/analysis-game1.sgf");
    library.facade.import_match_path(&source, None).await?;
    library
        .store()
        .read(|db| {
            Ok(db
                .query_row("SELECT id FROM positions ORDER BY id LIMIT 1", [], |row| {
                    row.get::<_, crate::sqlite_store::codec::Id>(0)
                })?
                .0)
        })
        .await
}

#[tokio::test]
async fn worker_keeps_a_live_lease_until_its_task_exits() -> Result<()> {
    use crate::sqlite_store::codec::{Id, Micros};

    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let state = library.facade.state().clone();
    library
        .store()
        .write(|tx| -> Result<_> {
            tx.execute(
                "UPDATE app_settings SET parallel_analysis_jobs = 2 WHERE singleton = 1",
                [],
            )?;
            Ok(())
        })
        .await?;
    assert_eq!(
        crate::settings::load_analysis_job_slots_in(&state).await?,
        2
    );
    let position = import_job_position(&library).await?;
    let engine = EngineSnapshot::gnubg(MISSING_GNUBG);
    let first =
        sqlite::create_position_job(library.store(), position, "analysis", 1, engine.clone())
            .await?;

    let (reused, created) =
        sqlite::submit_position_job(library.store(), position, "analysis", 1, engine.clone())
            .await?;
    assert_eq!(first.id, reused.id);
    assert!(
        !created,
        "A batch must not claim ownership of a previously queued job"
    );

    let (claims, mut claimed) = tokio::sync::mpsc::unbounded_channel();
    let stop = CancellationToken::new();
    let worker = tokio::spawn(worker_with(state.clone(), stop.clone(), move |_, claim| {
        let claims = claims.clone();
        async move {
            let (finish, finished) = tokio::sync::oneshot::channel::<()>();
            claims
                .send((claim.job.id, claim.token, finish))
                .map_err(|_| anyhow::anyhow!("claim receiver dropped"))?;
            finished.await?;
            Ok(false)
        }
    }));
    let (id, first_token, finish_first) =
        tokio::time::timeout(Duration::from_secs(5), claimed.recv())
            .await?
            .context("worker's first claim")?;
    assert_eq!(id, first.id);

    // Advance the persisted lease boundary without waiting for the real lease to expire.
    library
        .store()
        .write(move |tx| -> Result<_> {
            assert_eq!(
                tx.execute(
                    "UPDATE jobs SET lease_until = ?1 WHERE id = ?2 AND lease_token = ?3",
                    rusqlite::params![
                        Micros(tx.now() - chrono::Duration::seconds(1)),
                        Id(id),
                        Id(first_token)
                    ],
                )?,
                1,
            );
            Ok(())
        })
        .await?;

    let second = sqlite::create_position_job(library.store(), position, "dice", 1, engine).await?;
    state.wake.notify_one();
    let (next_id, _, _finish_second) = tokio::time::timeout(Duration::from_secs(5), claimed.recv())
        .await?
        .context("worker's second claim")?;
    assert_eq!(
        next_id, second.id,
        "claiming a new job must keep the first task's lease"
    );
    let still_running = library.facade.get_job(first.id).await?;
    assert_eq!(still_running.status, "running");
    assert_eq!(still_running.attempts, 1);
    sqlite::claimed_engine_snapshot(library.store(), first.id, first_token).await?;

    finish_first.send(()).expect("finish the first worker task");
    let (recovered, recovered_token, _finish_recovered) =
        tokio::time::timeout(Duration::from_secs(5), claimed.recv())
            .await?
            .context("worker recovers the expired lease after its owner exits")?;
    assert_eq!(recovered, first.id);
    assert_ne!(recovered_token, first_token);
    assert_eq!(library.facade.get_job(first.id).await?.attempts, 2);

    stop.cancel();
    tokio::time::timeout(Duration::from_secs(5), worker).await??;
    library.close().await;
    Ok(())
}

#[tokio::test]
async fn restore_request_timeout_leaves_running_analysis_untouched() -> Result<()> {
    let library = OnLibrary::open(MISSING_GNUBG, |state| {
        state.with_restore_waits(Duration::from_millis(50), Duration::from_millis(100))
    })
    .await;
    let facade = &library.facade;
    let position_id = import_job_position(&library).await?;
    let backup_dir = tempfile::tempdir()?;
    let path = facade.export_backup_to_path(backup_dir.path()).await?;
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

#[test]
fn unsupported_neongammon_profiles_store_a_recognizable_job_error() {
    let profile = || crate::engines::UnsupportedNeonGammonProfile {
        package_version: "5.0.0".into(),
    };
    // The engine is built from the saved snapshot; context may wrap the error.
    let bare = anyhow::Error::new(profile());
    let wrapped = anyhow::Error::new(profile()).context("Could not start the job");
    for error in [bare, wrapped] {
        assert_eq!(
            super::failure_text(&error),
            super::NEONGAMMON_PROFILE_UNSUPPORTED_ERROR
        );
    }
    assert!(super::NEONGAMMON_PROFILE_UNSUPPORTED_ERROR.contains("NeonDojo 2.x"));

    // Every other failure keeps its full error chain.
    let other = anyhow::anyhow!("engine crashed").context("Analysis failed");
    assert_eq!(
        super::failure_text(&other),
        "Analysis failed: engine crashed"
    );
}

#[tokio::test]
async fn a_queued_neongammon_5_job_fails_with_the_recognizable_error() -> Result<()> {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let position_id = import_job_position(&library).await?;
    // A job NeonDojo 2.x queued for NeonGammon 5.0.0.
    let saved_by_2x = EngineSnapshot {
        engine_id: "neongammon".into(),
        neongammon: Some(crate::engines::NeonGammonSnapshot {
            package_version: "5.0.0".into(),
            ..crate::engines::NeonGammonSnapshot::native(2, 4)
        }),
        ..EngineSnapshot::gnubg(MISSING_GNUBG)
    };
    let job = sqlite::create_position_job(library.store(), position_id, "analysis", 1, saved_by_2x)
        .await?;
    let state = facade.state().clone();
    let claimed = claim(&state).await?.context("queued analysis")?;
    assert_eq!(claimed.job.id, job.id);
    run_claimed(&state, claimed).await?;

    let failed = facade.get_job(job.id).await?;
    assert_eq!(failed.status, "failed");
    assert_eq!(
        failed.error.as_deref(),
        Some(NEONGAMMON_PROFILE_UNSUPPORTED_ERROR)
    );
    library.close().await;
    Ok(())
}
