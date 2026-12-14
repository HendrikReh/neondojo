//! Typed in-process backend facade for native desktop clients (GPUI).
//!
//! Normal requests hold a shared guard. Restore takes the exclusive guard after
//! in-flight requests finish. Backup operations coordinate through `state.backup`.

mod analysis;
mod extras;
mod library;
mod library_jobs;
pub use library_jobs::{LibraryJobScope, LibraryJobSnapshot};
mod play;
mod players;
mod positions;
mod settings;
mod study;

use crate::{
    api::{self, AppState, Health, JobStatusBatch, VersionInfo},
    domain_error::DomainError,
    match_assessment::AssessmentUpdate,
    model::{Job, JobEvent},
};
use futures_util::Stream;
use std::{future::Future, pin::Pin, sync::Arc};
use tokio::sync::{OwnedRwLockReadGuard, broadcast};
use uuid::Uuid;

/// Sendable future returned by in-process desktop operations.
pub type FacadeFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

/// Explicit `Send + 'static` job-event stream returned by
/// [`BackendFacade::watch_job_events`].
pub type JobEventStream = Pin<Box<dyn Stream<Item = JobEvent> + Send + 'static>>;

#[derive(Clone)]
pub struct BackendFacade {
    state: AppState,
}

impl BackendFacade {
    pub fn new(state: AppState) -> Self {
        Self { state }
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// The stable root of this facade's main SQLite library, across restore generations.
    pub fn library_root(&self) -> Option<&std::path::Path> {
        Some(self.state.library_handle().root())
    }

    /// Acquires a non-blocking shared read guard against active database
    /// restores. Mirrors Axum's `database_access` middleware.
    pub fn db_access_guard(&self) -> Result<OwnedRwLockReadGuard<()>, DomainError> {
        Arc::clone(&self.state.backup.requests)
            .try_read_owned()
            .map_err(|_| DomainError::restore_in_progress())
    }

    pub fn version(&self) -> VersionInfo {
        api::version_info()
    }

    pub fn health(&self) -> FacadeFuture<'_, Health> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            Ok(api::check_health(&self.state).await.1)
        })
    }

    pub fn get_job(&self, id: Uuid) -> FacadeFuture<'_, Job> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_job_by_id(&self.state, id).await
        })
    }

    pub fn cancel_job(&self, id: Uuid) -> FacadeFuture<'_, Job> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::cancel_job_by_id(&self.state, id).await
        })
    }

    pub fn job_status_batch(&self, ids: Vec<Uuid>) -> FacadeFuture<'_, JobStatusBatch> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            api::get_job_status_batch(&self.state, ids).await
        })
    }

    pub fn watch_job_events(&self, id: Uuid, after: i64) -> FacadeFuture<'_, JobEventStream> {
        Box::pin(async move {
            let _guard = self.db_access_guard()?;
            let stream = api::watch_job_events_checked(&self.state, id, after).await?;
            Ok(Box::pin(stream) as JobEventStream)
        })
    }

    pub fn subscribe_benchmark_updates(&self) -> broadcast::Receiver<Uuid> {
        self.state.subscribe_benchmark_updates()
    }

    pub fn subscribe_engine_match_updates(&self) -> broadcast::Receiver<Uuid> {
        self.state.subscribe_engine_match_updates()
    }

    /// Job progress, saved results and changes to the shared provider or prompts.
    pub fn subscribe_assessment_updates(&self) -> broadcast::Receiver<AssessmentUpdate> {
        self.state.subscribe_assessment_updates()
    }

    pub fn subscribe_anki_sync_updates(&self) -> broadcast::Receiver<Option<Uuid>> {
        self.state.subscribe_anki_sync_updates()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        analysis_catalog::AnalysisCatalogQuery,
        annotations::AnnotationKind,
        databases::LibraryQuery,
        domain_error::ErrorKind,
        learning::CardQuery,
        player_directory::PlayerQuery,
        position_browser::PositionFilterDefinition,
        position_rollouts::{CreateRolloutRequest, RolloutSubject, RolloutTargetQuery},
        recurring_mistakes::MistakesQuery,
        runtime::{CoreConfig, CoreRuntime},
        similar_positions::SimilarQuery,
        study::ReportQuery,
    };
    use std::path::Path;

    #[tokio::test]
    async fn version_returns_package_release() {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        let info = facade.version();
        assert_eq!(info.release, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.commit, env!("NEONDOJO_GIT_COMMIT"));
    }

    #[tokio::test]
    async fn db_access_guard_rejects_calls_while_restore_holds_write_lock() {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        assert!(facade.db_access_guard().is_ok());

        let restore_lock = facade.state().backup.requests.write().await;
        let err = facade.db_access_guard().unwrap_err();
        assert_eq!(err.kind, ErrorKind::ServiceUnavailable);
        assert_eq!(err.body.error, "Database restoration is in progress");

        // Every DB-backed domain facade method must fail fast with 503 during restore.
        let id = Uuid::new_v4();
        for result in [
            facade.get_configuration().await.err(),
            facade.get_settings().await.err(),
            facade.list_profiles().await.err(),
            facade.get_opening_book().await.err(),
            facade.list_databases().await.err(),
            facade.search_matches(LibraryQuery::default()).await.err(),
            facade.list_players(PlayerQuery::default()).await.err(),
            facade.list_virtual_profiles().await.err(),
            facade.list_benchmarks().await.err(),
            facade.benchmark_status().await.err(),
            facade.list_engine_matches(None).await.err(),
            facade.backup_target_counts().await.err(),
            // Analysis facade
            facade.match_games(id).await.err(),
            facade
                .list_analysis_catalog(id, AnalysisCatalogQuery::default())
                .await
                .err(),
            facade
                .rollout_target(RolloutTargetQuery {
                    position_id: Some(id),
                    move_id: None,
                    subject: Some(RolloutSubject::Checker),
                })
                .await
                .err(),
            facade
                .create_rollout(CreateRolloutRequest {
                    position_id: Some(id),
                    move_id: None,
                    subject: RolloutSubject::Checker,
                    boards: Vec::new(),
                    decision_plies: None,
                    trials: 36,
                    truncation_plies: None,
                    seed: 1,
                    engine: None,
                    cubeful: None,
                })
                .await
                .err(),
            facade
                .get_annotations(AnnotationKind::Match, id)
                .await
                .err(),
            // Play facade
            facade.list_play_sessions().await.err(),
            facade.get_play_session(id).await.err(),
            // Positions facade
            facade
                .search_saved_positions(PositionFilterDefinition::default(), None, None, None)
                .await
                .err(),
            facade.list_saved_searches().await.err(),
            facade
                .find_similar_positions(id, SimilarQuery::default())
                .await
                .err(),
            // Study / Learning / Anki facade
            facade.study_overview().await.err(),
            facade
                .list_study_reports(ReportQuery::default())
                .await
                .err(),
            facade
                .list_recurring_mistakes(MistakesQuery::default())
                .await
                .err(),
            facade.list_decks().await.err(),
            facade.search_cards(None, CardQuery::default()).await.err(),
            facade.anki_sync_overview().await.err(),
            facade
                .get_anki_card_face_parts(id, crate::learning::Side::Front)
                .await
                .err(),
            facade.get_anki_card_face_html(id, "front").await.err(),
            facade.get_anki_media_blob("pkg", "img.png").await.err(),
        ] {
            let err = result.expect("call must be rejected during restore");
            assert_eq!(err.kind, ErrorKind::ServiceUnavailable);
            assert_eq!(err.body.error, "Database restoration is in progress");
        }

        drop(restore_lock);
        assert!(facade.db_access_guard().is_ok());
    }

    #[tokio::test]
    async fn push_broadcast_channels_deliver_updates() {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        let mut bench_rx = facade.subscribe_benchmark_updates();
        let mut duel_rx = facade.subscribe_engine_match_updates();
        let mut assess_rx = facade.subscribe_assessment_updates();
        let mut anki_rx = facade.subscribe_anki_sync_updates();

        let id = Uuid::new_v4();
        facade.state().notify_benchmark_update(id);
        facade.state().notify_engine_match_update(id);
        facade
            .state()
            .notify_assessment_update(AssessmentUpdate::JobChanged(id));
        facade
            .state()
            .notify_assessment_update(AssessmentUpdate::Saved(id));
        facade.state().notify_anki_sync_update(Some(id));
        facade.state().notify_anki_sync_update(None);

        assert_eq!(bench_rx.recv().await.unwrap(), id);
        assert_eq!(duel_rx.recv().await.unwrap(), id);
        assert_eq!(
            assess_rx.recv().await.unwrap(),
            AssessmentUpdate::JobChanged(id)
        );
        assert_eq!(assess_rx.recv().await.unwrap(), AssessmentUpdate::Saved(id));
        facade.state().set_desktop_assessment_provider(None);
        assert_eq!(
            assess_rx.recv().await.unwrap(),
            AssessmentUpdate::SettingsChanged
        );
        assert_eq!(anki_rx.recv().await.unwrap(), Some(id));
        assert_eq!(anki_rx.recv().await.unwrap(), None);
    }

    #[tokio::test]
    async fn path_based_import_and_backup_validate_inputs_without_http() {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        let missing = Path::new("/nonexistent/neondojo-missing-file.sgf");
        assert_eq!(
            facade
                .import_match_path(missing, None)
                .await
                .unwrap_err()
                .kind,
            ErrorKind::NotFound
        );
        assert_eq!(
            facade.check_backup_path(missing).await.unwrap_err().kind,
            ErrorKind::NotFound
        );
        assert_eq!(
            facade
                .restore_backup_path(missing, false)
                .await
                .unwrap_err()
                .kind,
            ErrorKind::UnprocessableEntity
        );
        assert_eq!(
            facade
                .import_deck_apkg_from_path(Uuid::new_v4(), missing)
                .await
                .unwrap_err()
                .kind,
            ErrorKind::NotFound
        );
        assert_eq!(
            facade
                .import_anki_package_from_path(missing)
                .await
                .unwrap_err()
                .kind,
            ErrorKind::NotFound
        );
        assert_eq!(
            facade
                .get_anki_card_face_html(Uuid::new_v4(), "sideways")
                .await
                .unwrap_err()
                .kind,
            ErrorKind::UnprocessableEntity
        );
    }

    #[tokio::test]
    async fn synchronous_domain_helpers_work_without_database() {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        let board = crate::backgammon::initial_board();
        let plans = facade.classify_game_plans(&board).unwrap();
        assert_eq!(plans.white, crate::game_plan::GamePlan::Opening);
        assert_eq!(plans.black, crate::game_plan::GamePlan::Opening);

        let turns = facade.checker_turns(&board, 0, [3, 1]).unwrap();
        assert!(!turns.is_empty());

        let match_id = crate::backgammon::ids::match_id(7, [0, 0], 1, -1, false, false, 0, [0, 0]);
        let cube = facade.get_cube_context(&match_id, 0).unwrap();
        assert_eq!(cube.match_length, 7);
        assert_eq!(cube.cube_value, 1);
    }

    #[tokio::test]
    async fn facade_and_core_runtime_futures_are_send() {
        fn assert_send<T: Send>(_: &T) {}

        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        let id = Uuid::new_v4();
        let ids = [id];
        let path = Path::new("/tmp/match.sgf");
        let scope = LibraryJobScope {
            rows: vec![id],
            bulk: Vec::new(),
            pending: false,
        };
        let (tx, _rx) = tokio::sync::mpsc::channel(1);

        assert_send(&CoreRuntime::start(CoreConfig::on_library(
            "library.sqlite3".into(),
        )));
        assert_send(&facade.health());
        assert_send(&facade.get_job(id));
        assert_send(&facade.watch_job_events(id, 0));
        assert_send(&facade.search_matches(LibraryQuery::default()));
        assert_send(&facade.library_analysis_statuses(&ids, None));
        assert_send(&facade.follow_library_jobs(&scope, tx));
        assert_send(&facade.import_match_path(path, None));
        assert_send(&facade.match_games(id));
        assert_send(&facade.delete_analysis_entry(id, "native:1", 1));
        assert_send(&facade.rollout_target(RolloutTargetQuery {
            position_id: Some(id),
            move_id: None,
            subject: Some(RolloutSubject::Checker),
        }));
        assert_send(&facade.create_rollout(CreateRolloutRequest {
            position_id: Some(id),
            move_id: None,
            subject: RolloutSubject::Checker,
            boards: Vec::new(),
            decision_plies: None,
            trials: 36,
            truncation_plies: None,
            seed: 1,
            engine: None,
            cubeful: None,
        }));
        assert_send(&facade.list_play_sessions());
        assert_send(&facade.list_players(PlayerQuery::default()));
        assert_send(&facade.search_saved_positions(
            PositionFilterDefinition::default(),
            None,
            None,
            None,
        ));
        assert_send(&facade.get_configuration());
        assert_send(&facade.study_overview());
        assert_send(&facade.anki_connect_status());
        assert_send(&facade.get_anki_card_face_parts(id, crate::learning::Side::Front));
        assert_send(&facade.get_anki_card_face_html(id, "front"));
        assert_send(&facade.get_anki_media_blob("pkg", "img.png"));
        assert_send(&facade.list_benchmarks());
        assert_send(&facade.restore_backup_path(path, false));
    }

    #[tokio::test]
    async fn import_match_path_rejects_unsupported_extension_and_oversized_sparse_file_before_read()
    {
        let library =
            crate::library::test_support::OnLibrary::open("/missing/gnubg", |state| state).await;
        let facade = &library.facade;
        let dir = tempfile::tempdir().unwrap();

        // Unsupported extension is rejected immediately without opening the file.
        let unsupported = dir.path().join("huge-archive.bin");
        let err = facade
            .import_match_path(&unsupported, None)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::UnprocessableEntity);
        assert!(err.body.error.contains("Supported formats"), "{err:?}");

        // A directory with a valid extension is rejected as non-file.
        let directory = dir.path().join("folder.sgf");
        std::fs::create_dir(&directory).unwrap();
        let err = facade
            .import_match_path(&directory, None)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::UnprocessableEntity);

        // An oversized sparse file (64 MiB logical length, 0 data blocks) is rejected
        // immediately via metadata check without reading the file into memory.
        let sparse_path = dir.path().join("oversized.sgf");
        let sparse = std::fs::File::create(&sparse_path).unwrap();
        sparse.set_len(64 * 1024 * 1024).unwrap();
        drop(sparse);
        let err = facade
            .import_match_path(&sparse_path, None)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::PayloadTooLarge);
        assert!(err.body.error.contains("32 MiB"), "{err:?}");
    }
}
