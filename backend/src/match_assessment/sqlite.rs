//! The AI assessment queue on the SQLite library.
//!
//! The same states and leases as on PostgreSQL. The library has one writer,
//! so a claim needs no `FOR UPDATE SKIP LOCKED`: it marks expired jobs
//! interrupted and takes the oldest queued job inside one write. Every
//! transition of a claimed job fences on `(id, lease_token)`.

use super::{AssessmentJob, JobRow};
use super::{Claimed, LEASE_SECONDS, PROMPT_VERSION, ReasoningEffort};
use crate::sqlite_store::{
    Store,
    codec::{Id, Json, Micros},
};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

/// Read all saved and pending assessments, including prompts no longer in Settings.
pub(super) async fn jobs(
    library: &Store,
    id: Uuid,
    version: i64,
    language: &str,
) -> Result<Vec<AssessmentJob>> {
    let language = language.to_owned();
    library
        .read(move |db| {
            let mut query = db.prepare(
                "SELECT prompt_id, prompt_name, status, model, reasoning_effort, error_code, result
                 FROM match_assessments
                 WHERE report_id = ?1 AND report_version = ?2 AND language = ?3
                   AND prompt_version = ?4
                 ORDER BY created_at DESC, id DESC",
            )?;
            let rows =
                query.query_map(params![Id(id), version, language, PROMPT_VERSION], |row| {
                    Ok(AssessmentJob::from(JobRow {
                        prompt_id: row.get::<_, Id>(0)?.0,
                        prompt_name: row.get(1)?,
                        status: row.get(2)?,
                        model: row.get(3)?,
                        reasoning_effort: row
                            .get::<_, Option<String>>(4)?
                            .as_deref()
                            .and_then(ReasoningEffort::parse),
                        error_code: row.get(5)?,
                        result: row.get::<_, Option<Json<_>>>(6)?.map(|result| result.0),
                    }))
                })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// What a new job records about its provider.
pub(super) struct Request {
    pub(super) report_id: Uuid,
    pub(super) report_version: i64,
    pub(super) language: String,
    pub(super) model: String,
    pub(super) base_url: String,
    pub(super) prompt: super::AssessmentPrompt,
    pub(super) reasoning_effort: Option<ReasoningEffort>,
}

/// Queue a job for `request`, or queue its failed job again. A queued,
/// running or completed job is kept as it is.
pub(super) async fn queue(library: &Store, request: Request) -> Result<()> {
    library
        .write(move |tx| {
            let now = tx.now();
            tx.execute(
                "INSERT INTO match_assessments
                    (id, report_id, report_version, language, prompt_version, model,
                     provider_base_url, reasoning_effort, status, created_at, prompt_id, prompt_name, prompt_text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'queued', ?9, ?10, ?11, ?12)
                 ON CONFLICT (report_id, report_version, language, prompt_version, prompt_id) DO UPDATE
                    SET status = 'queued', error_code = NULL, model = excluded.model,
                        provider_base_url = excluded.provider_base_url,
                        reasoning_effort = excluded.reasoning_effort,
                        prompt_name = excluded.prompt_name, prompt_text = excluded.prompt_text,
                        created_at = excluded.created_at
                 WHERE match_assessments.status = 'failed'",
                params![
                    Id(Uuid::new_v4()),
                    Id(request.report_id),
                    request.report_version,
                    request.language,
                    PROMPT_VERSION,
                    request.model,
                    request.base_url,
                    request.reasoning_effort.map(ReasoningEffort::as_str),
                    Micros(now),
                    Id(request.prompt.id),
                    request.prompt.name.trim(),
                    request.prompt.text,
                ],
            )?;
            Ok(())
        })
        .await
}

/// Mark running jobs whose lease ran out interrupted, then claim the oldest
/// queued job with `token`.
pub(super) async fn claim(library: &Store, token: Uuid) -> Result<Option<Claimed>> {
    library
        .write_background(move |tx| {
            let now = tx.now();
            // Repeat the partial index predicate for match_assessments_queue in both worker queries.
            // An expired request may already have been billed. Retry only on
            // explicit user action.
            tx.prepare_cached(
                "UPDATE match_assessments SET status = 'failed', error_code = 'interrupted', prompt_text = NULL,
                     lease_token = NULL, lease_until = NULL
                 WHERE status IN ('queued', 'running') AND status = 'running' AND lease_until <= ?1",
            )?.execute([Micros(now)])?;
            Ok(tx
                .prepare_cached(
                    "UPDATE match_assessments SET status = 'running', lease_token = ?1,
                         lease_until = ?2
                     WHERE id = (SELECT id FROM match_assessments
                                 WHERE status IN ('queued', 'running') AND status = 'queued'
                                 ORDER BY created_at, id LIMIT 1)
                     RETURNING id, report_id, report_version, language, model,
                         provider_base_url, reasoning_effort, prompt_text",
                )?
                .query_row(
                    params![
                        Id(token),
                        Micros(now + chrono::Duration::seconds(LEASE_SECONDS.into())),
                    ],
                    |row| {
                        Ok(Claimed {
                            id: row.get::<_, Id>(0)?.0,
                            report_id: row.get::<_, Id>(1)?.0,
                            report_version: row.get(2)?,
                            language: row.get(3)?,
                            model: row.get(4)?,
                            provider_base_url: row.get(5)?,
                            prompt: row.get(7)?,
                            reasoning_effort: row
                                .get::<_, Option<String>>(6)?
                                .as_deref()
                                .and_then(ReasoningEffort::parse),
                        })
                    },
                )
                .optional()?)
        })
        .await
}

/// Extend the lease of the job `id` claimed with `token`, even one that ran
/// out while the renewal waited. Returns `false` if the claim is gone.
pub(super) async fn renew(library: &Store, id: Uuid, token: Uuid) -> Result<bool> {
    library
        .write(move |tx| {
            let until = tx.now() + chrono::Duration::seconds(LEASE_SECONDS.into());
            Ok(tx.execute(
                "UPDATE match_assessments SET lease_until = ?3
                 WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                params![Id(id), Id(token), Micros(until)],
            )? == 1)
        })
        .await
}

/// Cancel the queued or running job of a prompt. Returns `false` without one.
/// The worker's token goes with it, so a result that still arrives is dropped.
pub(super) async fn cancel(
    library: &Store,
    report_id: Uuid,
    report_version: i64,
    language: String,
    prompt_id: Uuid,
) -> Result<bool> {
    library
        .write(move |tx| {
            Ok(tx.execute(
                "UPDATE match_assessments SET status = 'failed', error_code = 'cancelled',
                     prompt_text = NULL, lease_token = NULL, lease_until = NULL
                 WHERE report_id = ?1 AND report_version = ?2 AND language = ?3
                   AND prompt_version = ?4 AND prompt_id = ?5
                   AND status IN ('queued', 'running')",
                params![
                    Id(report_id),
                    report_version,
                    language,
                    PROMPT_VERSION,
                    Id(prompt_id)
                ],
            )? == 1)
        })
        .await
}

/// Record the outcome of the job `id` claimed with `token`. Returns `false`
/// if the claim was lost; as on PostgreSQL, a result that arrives after the
/// lease ran out is still saved until another worker acts on the job.
pub(super) async fn save(
    library: &Store,
    id: Uuid,
    token: Uuid,
    status: &'static str,
    result: Option<&super::Assessment>,
    error: Option<&'static str>,
) -> Result<bool> {
    let result = result.map(serde_json::to_value).transpose()?;
    library
        .write_background(move |tx| {
            Ok(tx.execute(
                "UPDATE match_assessments SET status = ?3, result = ?4, error_code = ?5, prompt_text = NULL,
                     lease_token = NULL, lease_until = NULL
                 WHERE id = ?1 AND lease_token = ?2 AND status = 'running'",
                params![Id(id), Id(token), status, result.as_ref().map(Json), error],
            )? == 1)
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;

    async fn library() -> (Library, tempfile::TempDir) {
        let folder = tempfile::tempdir().unwrap();
        let library = Library::open(folder.path().join("library.sqlite3"))
            .await
            .unwrap();
        (library, folder)
    }

    #[tokio::test]
    async fn sqlite_work_idle_assessment_claim_skips_completed_history() {
        use crate::library::query_tests::{benchmark, check_writer_work};

        let (library, _folder) = library().await;
        let store = library.store();
        store
            .write(|tx| {
                tx.execute(
                    "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < ?1)
                 INSERT INTO match_assessments(id,report_id,report_version,language,prompt_version,
                                               model,status,result,created_at)
                 SELECT unhex(printf('%032x',i)),unhex(printf('%032x',i)),1,'en',1,'model',
                        'completed','{}',i FROM n",
                    [if benchmark() { 5_000 } else { 100 }],
                )?;
                anyhow::Ok(())
            })
            .await
            .unwrap();
        check_writer_work(store, "idle assessment claim", async || {
            assert!(claim(store, Uuid::new_v4()).await.unwrap().is_none());
        })
        .await;
        library.close().await.unwrap();
    }

    fn assessment() -> super::super::Assessment {
        super::super::Assessment {
            summary: "Saved".into(),
            next_match_focus: "Focus".into(),
            topics: vec![],
            key_decisions: vec![],
            training: vec![],
            limitations: vec![],
        }
    }

    fn request(report_id: Uuid) -> Request {
        Request {
            report_id,
            report_version: 1,
            language: "en".into(),
            model: "test-model".into(),
            prompt: crate::match_assessment::AssessmentPrompt {
                id: Uuid::from_u128(1),
                name: "Test".into(),
                text: "Original instructions".into(),
            },
            base_url: "https://example.invalid/v1".into(),
            reasoning_effort: None,
        }
    }

    async fn status(store: &Store, id: Uuid) -> (String, Option<String>, bool, bool) {
        store
            .read(move |db| -> Result<_> {
                Ok(db.query_row(
                    "SELECT status, error_code, lease_token IS NOT NULL, result IS NOT NULL
                     FROM match_assessments WHERE id = ?1",
                    [Id(id)],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?)
            })
            .await
            .unwrap()
    }

    /// Let the lease of the running job `id` run out.
    async fn expire(store: &Store, id: Uuid) {
        store
            .write(move |tx| -> Result<()> {
                tx.execute(
                    "UPDATE match_assessments SET lease_until = 0 WHERE id = ?1",
                    [Id(id)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_result_after_the_lease_is_saved_until_another_worker_acts() {
        let (library, _folder) = library().await;
        let store = library.store();
        let output = assessment();

        queue(store, request(Uuid::new_v4())).await.unwrap();
        let token = Uuid::new_v4();
        let late = claim(store, token).await.unwrap().unwrap();
        expire(store, late.id).await;
        assert!(
            !save(
                store,
                late.id,
                Uuid::new_v4(),
                "completed",
                Some(&output),
                None
            )
            .await
            .unwrap()
        );
        assert!(
            save(store, late.id, token, "completed", Some(&output), None)
                .await
                .unwrap()
        );
        assert_eq!(
            status(store, late.id).await,
            ("completed".into(), None, false, true)
        );

        // Once the next claim marked the job interrupted, the stale claim is gone.
        queue(store, request(Uuid::new_v4())).await.unwrap();
        let swept = claim(store, token).await.unwrap().unwrap();
        expire(store, swept.id).await;
        assert!(claim(store, Uuid::new_v4()).await.unwrap().is_none());
        assert!(
            !save(store, swept.id, token, "completed", Some(&output), None)
                .await
                .unwrap()
        );
        assert_eq!(
            status(store, swept.id).await,
            ("failed".into(), Some("interrupted".into()), false, false)
        );
        library.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_cancelled_job_loses_its_claim_and_can_be_queued_again() {
        let (library, _folder) = library().await;
        let store = library.store();
        let report = Uuid::new_v4();
        let prompt = request(report).prompt.id;
        let stop = || cancel(store, report, 1, "en".into(), prompt);
        assert!(!stop().await.unwrap());

        // A queued job never reaches the worker.
        queue(store, request(report)).await.unwrap();
        assert!(stop().await.unwrap());
        assert!(!stop().await.unwrap());
        let token = Uuid::new_v4();
        assert!(claim(store, token).await.unwrap().is_none());

        // A running job keeps its claim even after the lease ran out, until
        // it is cancelled. Then its late result is dropped.
        queue(store, request(report)).await.unwrap();
        let job = claim(store, token).await.unwrap().unwrap();
        expire(store, job.id).await;
        assert!(renew(store, job.id, token).await.unwrap());
        assert!(claim(store, Uuid::new_v4()).await.unwrap().is_none());
        assert!(!renew(store, job.id, Uuid::new_v4()).await.unwrap());
        assert!(!cancel(store, report, 1, "de".into(), prompt).await.unwrap());
        assert!(stop().await.unwrap());
        assert!(!renew(store, job.id, token).await.unwrap());
        let output = assessment();
        assert!(
            !save(store, job.id, token, "completed", Some(&output), None)
                .await
                .unwrap()
        );
        assert_eq!(
            status(store, job.id).await,
            ("failed".into(), Some("cancelled".into()), false, false)
        );

        // A finished job keeps its result.
        queue(store, request(report)).await.unwrap();
        let job = claim(store, token).await.unwrap().unwrap();
        assert!(
            save(store, job.id, token, "completed", Some(&output), None)
                .await
                .unwrap()
        );
        assert!(!stop().await.unwrap());
        assert_eq!(
            status(store, job.id).await,
            ("completed".into(), None, false, true)
        );
        library.close().await.unwrap();
    }

    #[tokio::test]
    async fn queued_prompt_is_frozen_until_an_explicit_retry() {
        use crate::{
            configuration::ConfigurationLocale::En,
            library::test_support::{MISSING_GNUBG, OnLibrary},
            match_assessment::{AssessmentPrompts, AssessmentProvider, Availability},
        };
        use serde_json::json;

        // A real facade on a disposable library, with no background worker or HTTP.
        let library = OnLibrary::open(MISSING_GNUBG, |state| {
            state.set_desktop_assessment_provider(Some(AssessmentProvider::with_key("test")));
            state
        })
        .await;
        let store = library.store();
        let report = Uuid::new_v4();
        store.write(move |tx| -> Result<()> {
            let play = crate::match_analysis::decision(0, "checker", "8/5 6/5", "8/5 6/5", Some((0.1, 0.1)));
            let state = crate::play::test_session_json(report, json!({
                "phase":"match_over", "scores":[5,0], "winner":0,
                "review":{"analysis_plies":1,"assisted":false,"first_attempt_loss":0.0,
                    "final_choice_loss":0.0,"first_attempt_count":1,"retry_count":0,
                    "first_attempt_rating_decisions":0,"first_attempt_rating_method":"test",
                    "first_attempt_rating_profile":"test","independent_first_attempt_count":1,
                    "assisted_first_attempt_count":0,
                    "games":[{"engine":"test","game_no":1,"decisions":[play]}]}
            }));
            tx.execute(
                "INSERT INTO play_sessions (id, gnubg_path, native_id, created_at, updated_at, state, sgf)
                 VALUES (?1, '/missing/gnubg', 'fixture', 0, 1, ?2, '')",
                params![Id(report), Json(&state)],
            )?;
            Ok(())
        }).await.unwrap();
        let facade = &library.facade;
        let mut prompts = AssessmentPrompts {
            selected: 1,
            ..Default::default()
        };
        let prompt_id = prompts.entries[1].id;
        let start = || facade.start_match_assessment(report, En, 1, prompt_id);
        prompts.entries[1].text = "Original instructions".into();
        facade.state().set_assessment_prompts(Some(prompts.clone()));
        start().await.unwrap();
        prompts.entries[1].text = "Revised instructions".into();
        facade.state().set_assessment_prompts(Some(prompts));
        start().await.unwrap();
        let token = Uuid::new_v4();
        let first = claim(store, token).await.unwrap().unwrap();
        assert_eq!(first.prompt, "Original instructions");
        assert!(
            save(store, first.id, token, "failed", None, Some("provider"))
                .await
                .unwrap()
        );

        start().await.unwrap();
        let retry = claim(store, token).await.unwrap().unwrap();
        assert_eq!(retry.prompt, "Revised instructions");
        assert!(
            save(
                store,
                retry.id,
                token,
                "completed",
                Some(&assessment()),
                None
            )
            .await
            .unwrap()
        );
        facade
            .state()
            .set_assessment_prompts(Some(AssessmentPrompts {
                selected: 0,
                entries: vec![],
            }));
        let saved = start().await.unwrap();
        assert!(matches!(saved.availability, Availability::NotConfigured));
        assert_eq!(saved.jobs.len(), 1);
        assert_eq!(saved.jobs[0].result.as_ref().unwrap().summary, "Saved");
        assert!(claim(store, token).await.unwrap().is_none());
        let cleared = store
            .read(|db| -> Result<bool> {
                Ok(db.query_row(
                    "SELECT prompt_text IS NULL FROM match_assessments",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        assert!(cleared);
        library.close().await;
    }

    #[tokio::test]
    async fn a_running_job_is_not_queued_again() {
        let (library, _folder) = library().await;
        let store = library.store();
        let report = Uuid::new_v4();
        queue(store, request(report)).await.unwrap();
        let token = Uuid::new_v4();
        let job = claim(store, token).await.unwrap().unwrap();
        queue(store, request(report)).await.unwrap();
        // Another claim leaves a job whose lease still runs alone.
        assert!(claim(store, Uuid::new_v4()).await.unwrap().is_none());
        assert_eq!(
            status(store, job.id).await,
            ("running".into(), None, true, false)
        );
        library.close().await.unwrap();
    }
}
