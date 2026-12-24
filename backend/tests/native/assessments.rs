use super::open_library;
use neondojo::{
    api::AppState,
    configuration::ConfigurationLocale::{De, En},
    domain_error::ErrorKind,
    engine::Engine,
    facade::BackendFacade,
    library::Library,
    match_assessment::{AssessmentPrompts, AssessmentProvider, AssessmentStatus, Failure},
    sqlite_store::codec::Id,
};
use uuid::Uuid;

#[tokio::test]
async fn independent_prompt_results_survive_reopening_without_a_provider_or_prompts()
-> anyhow::Result<()> {
    let (dir, library, facade) = open_library().await;
    let report = Uuid::from_u128(0x57);
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO play_sessions(id,gnubg_path,native_id,created_at,updated_at,state,sgf)
             VALUES(?1,'unused','fixture',0,1,?2,'')",
                (
                    Id(report),
                    include_str!("../fixtures/assessment-report.json"),
                ),
            )?;
            Ok(())
        })
        .await?;
    // No worker or network. Exercise the real submission path and seed provider results locally.
    facade
        .state()
        .set_desktop_assessment_provider(AssessmentProvider::from_settings(
            "https://example.invalid/v1",
            "test",
            Default::default(),
            "test".into(),
        ));
    let mut prompts = AssessmentPrompts::default();
    let start = |id| facade.start_match_assessment(report, En, 1, id);
    assert_eq!(
        start(Uuid::new_v4()).await.unwrap_err().kind,
        ErrorKind::Conflict
    );
    for prompt in &prompts.entries {
        let queued = start(prompt.id).await?;
        let id = prompt.id;
        let text = library
            .store()
            .read(move |db| -> anyhow::Result<String> {
                Ok(db.query_row(
                    "SELECT prompt_text FROM match_assessments WHERE prompt_id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )?)
            })
            .await?;
        assert_eq!(text, prompt.text);
        assert!(queued.jobs.iter().any(
            |job| job.prompt_id == prompt.id && matches!(job.status, AssessmentStatus::Queued)
        ));
    }
    assert_eq!(start(prompts.entries[1].id).await?.jobs.len(), 3);
    // Cancel one queued prompt. The others stay queued, and it can start again.
    let unwanted = prompts.entries[2].id;
    let cancelled = facade
        .cancel_match_assessment(report, En, 1, unwanted)
        .await?;
    for job in &cancelled.jobs {
        if job.prompt_id == unwanted {
            assert!(matches!(job.error, Some(Failure::Cancelled)));
        } else {
            assert!(matches!(job.status, AssessmentStatus::Queued));
        }
    }
    let restarted = start(unwanted).await?;
    assert_eq!(restarted.jobs.len(), 3);
    assert!(restarted.jobs.iter().all(|job| job.error.is_none()));
    assert!(
        facade
            .get_match_assessment(report, De)
            .await?
            .jobs
            .is_empty()
    );
    assert_eq!(facade.state().assessment_prompts().unwrap().selected, 0);
    library.store().write(|tx| -> anyhow::Result<()> {
        assert_eq!(tx.execute(
            "UPDATE match_assessments SET status='completed', prompt_text=NULL,
                result=json_object('summary',prompt_name,'next_match_focus','Focus','topics',json_array(),
                   'key_decisions',json_array(),'training',json_array(),'limitations',json_array())",
            [],
        )?, 3);
        Ok(())
    }).await?;
    let already_saved = start(prompts.entries[0].id).await?;
    assert!(already_saved.jobs.iter().all(|job| job.result.is_some()));
    let mut edited = prompts.clone();
    edited.entries[0].name = "New name".into();
    edited.entries[0].text = "Changed instructions".into();
    edited.entries.reverse();
    facade.state().set_assessment_prompts(Some(edited));
    let after_edit = start(prompts.entries[0].id).await?;
    assert_eq!(after_edit.jobs.len(), 3);
    assert!(after_edit.jobs.iter().all(|job| job.result.is_some()));
    library.close().await?;

    let reopened = Library::open_existing(dir.path().join("test.sqlite3")).await?;
    let state = AppState::on_library(
        reopened.clone(),
        Engine::new("/missing/gnubg".into()),
        AssessmentProvider::unavailable(),
        None,
    )
    .await?;
    state.set_assessment_prompts(None);
    let facade = BackendFacade::new(state);
    let saved = facade.get_match_assessment(report, En).await?;
    assert!(saved.prompts.is_empty());
    assert_eq!(saved.jobs.len(), 3);
    for prompt in &prompts.entries {
        let job = saved
            .jobs
            .iter()
            .find(|job| job.prompt_id == prompt.id)
            .unwrap();
        assert_eq!(job.prompt_name.as_ref(), Some(&prompt.name));
        assert_eq!(job.result.as_ref().unwrap().summary, prompt.name);
    }
    let mut duplicate = prompts.entries[0].clone();
    duplicate.id = Uuid::new_v4();
    duplicate.name.push_str(" 2");
    let id = duplicate.id;
    prompts.entries.push(duplicate);
    facade.state().set_assessment_prompts(Some(prompts));
    facade
        .state()
        .set_desktop_assessment_provider(AssessmentProvider::from_settings(
            "https://example.invalid/v1",
            "test",
            Default::default(),
            "test".into(),
        ));
    let variation = facade.start_match_assessment(report, En, 1, id).await?;
    assert_eq!(variation.jobs.len(), 4);
    assert_eq!(
        variation.jobs.iter().filter(|j| j.result.is_some()).count(),
        3
    );
    reopened.close().await
}
