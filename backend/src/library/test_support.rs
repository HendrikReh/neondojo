use super::Library;
use crate::{
    api::AppState, domain_error::DomainError, engine::Engine, facade::BackendFacade,
    match_assessment::AssessmentProvider,
};
use serde::Serialize;
use serde_json::{Value, json};
/// An executable path that cannot be started.
pub(crate) const MISSING_GNUBG: &str = "/missing/gnubg";

#[derive(Default)]
pub(crate) struct Transcript {
    steps: Vec<Value>,
}

impl Transcript {
    /// Record `outcome` under `name` and hand it back.
    pub(crate) fn step<T: Serialize>(
        &mut self,
        name: &str,
        outcome: Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let answer = match &outcome {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": format!("{:?}", error.kind), "body": error.body }),
        };
        self.steps.push(json!({ "step": name, "answer": answer }));
        outcome
    }

    /// The recorded steps, for a scenario's coverage checks.
    pub(crate) fn steps(&self) -> &[Value] {
        &self.steps
    }
}

/// A facade on a new library in a temporary folder.
pub(crate) struct OnLibrary {
    pub(crate) facade: BackendFacade,
    library: Library,
    _folder: tempfile::TempDir,
}

impl OnLibrary {
    pub(crate) async fn open(gnubg: &str, configure: impl FnOnce(AppState) -> AppState) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let library = Library::open(folder.path().join("library.sqlite3"))
            .await
            .unwrap();
        let state = AppState::on_library(
            library.clone(),
            Engine::new(gnubg.into()),
            AssessmentProvider::from_env(&[]),
            None,
            None,
        )
        .await
        .unwrap();
        Self {
            facade: BackendFacade::new(configure(state)),
            library,
            _folder: folder,
        }
    }

    pub(crate) fn store(&self) -> &crate::sqlite_store::Store {
        self.library.store()
    }

    pub(crate) async fn close(self) {
        self.library.close().await.unwrap();
    }
}

/// Run `scenario` on a new library alone. `gnubg` is the engine path a new
/// installation starts with.
pub(crate) async fn on_library(
    gnubg: &str,
    configure: impl FnOnce(AppState) -> AppState,
    scenario: impl AsyncFn(&BackendFacade, &mut Transcript),
) {
    let library = OnLibrary::open(gnubg, configure).await;
    // A scenario keeps many configurations alive: too large for the test stack.
    Box::pin(scenario(&library.facade, &mut Transcript::default())).await;
    library.close().await;
}
