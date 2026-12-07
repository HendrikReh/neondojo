use super::*;

#[tokio::test]
async fn heartbeat_interval_defaults_and_must_fit_into_half_the_lease() {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
        .unwrap();
    let state = || AppState::new(pool.clone(), crate::engine::Engine::new("/unused".into()));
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
fn transient_error_matches_pool_timeout_and_io_only() {
    assert!(is_transient_error(&anyhow::Error::from(
        sqlx::Error::PoolTimedOut
    )));
    assert!(is_transient_error(&anyhow::Error::from(sqlx::Error::Io(
        std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset"),
    ))));
    assert!(!is_transient_error(&anyhow::anyhow!("Job lease was lost")));
    assert!(!is_transient_error(&anyhow::Error::from(
        sqlx::Error::RowNotFound
    )));
}

async fn queued_position_job(pool: &PgPool, binary: &str) -> Uuid {
    let sgf = "(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:7][game:0][ws:0][bs:0];W[31hefe])";
    let imported = store::import_match(
        pool,
        "cancel.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &crate::import::parse_sgf(sgf).unwrap(),
    )
    .await
    .unwrap();
    let position: Uuid = sqlx::query_scalar("SELECT id FROM positions WHERE match_uuid=$1 LIMIT 1")
        .bind(imported.r#match.id)
        .fetch_one(pool)
        .await
        .unwrap();
    let id = Uuid::new_v4();
    let snapshot = crate::settings::EngineSnapshot::gnubg(binary);
    sqlx::query(
        "INSERT INTO jobs(id,position_uuid,kind,plies,status,engine_config,engine_snapshot) VALUES($1,$2,'analysis',1,'queued',$3,$4)",
    )
    .bind(id)
    .bind(position)
    .bind(snapshot.fingerprint())
    .bind(sqlx::types::Json(&snapshot))
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn status(pool: &PgPool, id: Uuid) -> (String, Option<String>, Option<Uuid>) {
    sqlx::query_as("SELECT status,error,lease_token FROM jobs WHERE id=$1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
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



/// A stand-in GNUbg that records its process id and never answers.
struct SleepingEngine {
    directory: tempfile::TempDir,
}

impl SleepingEngine {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let engine = directory.path().join("gnubg");
        std::fs::write(
            &engine,
            format!(
                "#!/bin/sh\necho $$ > '{}'\nexec sleep 60\n",
                directory.path().join("engine.pid").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { directory }
    }

    fn engine(&self) -> crate::engine::Engine {
        crate::engine::Engine::new(self.directory.path().join("gnubg").display().to_string())
    }

    async fn pid(&self) -> i32 {
        let file = self.directory.path().join("engine.pid");
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Ok(pid) = std::fs::read_to_string(&file)
                    && let Ok(pid) = pid.trim().parse::<i32>()
                {
                    return pid;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the stand-in engine must start")
    }
}

async fn terminated(pid: i32) {
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        while alive() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the engine process must be terminated");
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
    assert!(transient(&sqlx::Error::PoolTimedOut));
    assert!(transient(&sqlx::Error::Io(
        std::io::ErrorKind::BrokenPipe.into()
    )));
    assert!(!transient(&sqlx::Error::RowNotFound));
    assert!(!transient(&sqlx::Error::PoolClosed));
}


async fn event_names(pool: &PgPool, id: Uuid) -> Vec<String> {
    sqlx::query_scalar("SELECT event FROM job_events WHERE job_id=$1 ORDER BY id")
        .bind(id)
        .fetch_all(pool)
        .await
        .unwrap()
}


