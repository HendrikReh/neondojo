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




