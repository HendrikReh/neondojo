use super::*;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;

fn claimed(report_id: Uuid) -> Claimed {
    Claimed {
        id: Uuid::new_v4(),
        report_id,
        report_version: 1,
        language: "en".into(),
        model: "test-model".into(),
        provider_base_url: "https://example.invalid/v1".into(),
        reasoning_effort: None,
    }
}

/// Inserts a job claimed with `token`; `expired` puts its lease in the past.
async fn running_job(pool: &PgPool, token: Uuid, expired: bool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO match_assessments
            (id,report_id,report_version,language,prompt_version,model,status,
             lease_token,lease_until)
         VALUES ($1,$2,1,'en',$3,'test-model','running',$4,
             now()+make_interval(secs=>$5))",
    )
    .bind(id)
    .bind(Uuid::new_v4())
    .bind(PROMPT_VERSION)
    .bind(token)
    .bind(if expired { -60.0 } else { 600.0 })
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn job_row(pool: &PgPool, id: Uuid) -> (String, Option<String>, Option<Uuid>, bool) {
    sqlx::query_as(
        "SELECT status,error_code,lease_token,result IS NOT NULL
         FROM match_assessments WHERE id=$1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn assessment() -> Assessment {
    Assessment {
        summary: "Saved".into(),
        next_match_focus: "Focus".into(),
        topics: vec![],
        key_decisions: vec![],
        training: vec![],
        limitations: vec![],
    }
}

#[tokio::test]
async fn an_unreachable_database_requeues_instead_of_failing_the_source() {
    // Nothing listens on port 1: acquiring a connection fails like a dropped server.
    let unreachable = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(300))
        .connect_lazy("postgres://neondojo:unused@127.0.0.1:1/postgres")
        .unwrap();
    match load_source(&unreachable, &claimed(Uuid::new_v4())).await {
        Source::Retry(error) => assert!(crate::jobs::transient(&error), "{error}"),
        Source::Failed(code) => panic!("transient error failed the job with {code}"),
        Source::Ready(..) => panic!("loaded a report from an unreachable database"),
    }
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_missing_report_still_fails_the_job(pool: PgPool) {
    assert!(matches!(
        load_source(&pool, &claimed(Uuid::new_v4())).await,
        Source::Failed("source_unavailable")
    ));
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn requeue_releases_only_the_current_claim(pool: PgPool) {
    let token = Uuid::new_v4();
    let id = running_job(&pool, token, false).await;
    assert!(!requeue(&pool, id, Uuid::new_v4()).await.unwrap());
    assert_eq!(job_row(&pool, id).await.0, "running");
    assert!(requeue(&pool, id, token).await.unwrap());
    assert_eq!(
        job_row(&pool, id).await,
        ("queued".into(), None, None, false)
    );
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_paid_result_waits_out_a_busy_pool(pool: PgPool) {
    let token = Uuid::new_v4();
    let id = running_job(&pool, token, false).await;
    // One connection with a short acquire timeout: holding it makes every
    // write attempt fail with `PoolTimedOut` until it is released.
    let options = pool.connect_options().as_ref().clone();
    let busy = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_millis(200))
        .connect_with(options)
        .await
        .unwrap();
    let held = busy.acquire().await.unwrap();
    let release = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(held);
    });
    let output = assessment();
    let saved = save(&busy, id, token, "completed", Some(&output), None).await;
    release.await.unwrap();
    assert!(saved.unwrap());
    assert_eq!(
        job_row(&pool, id).await,
        ("completed".into(), None, None, true)
    );
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn a_result_after_the_lease_is_saved_until_another_worker_acts(pool: PgPool) {
    let token = Uuid::new_v4();
    let late = running_job(&pool, token, true).await;
    let output = assessment();
    assert!(
        save(&pool, late, token, "completed", Some(&output), None)
            .await
            .unwrap()
    );
    assert_eq!(job_row(&pool, late).await.0, "completed");

    // Once expiry handling marked the job interrupted, the stale claim is gone.
    let swept = running_job(&pool, token, true).await;
    sqlx::query(
        "UPDATE match_assessments SET status='failed',error_code='interrupted',
             lease_token=NULL,lease_until=NULL WHERE id=$1",
    )
    .bind(swept)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        !save(&pool, swept, token, "completed", Some(&output), None)
            .await
            .unwrap()
    );
    assert_eq!(
        job_row(&pool, swept).await,
        ("failed".into(), Some("interrupted".into()), None, false)
    );
}
