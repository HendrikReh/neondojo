//! Runs one scenario through [`BackendFacade`] on PostgreSQL and on a new
//! SQLite library, and compares what the two stores answered.
//!
//! A scenario records each answer in a [`Transcript`] and asserts what it
//! expects. On its own it tests the library; [`compare`] also requires the
//! PostgreSQL transcript to be the same, which is the parity check an area
//! needs before it switches.

use super::Library;
use crate::{
    api::AppState, domain_error::DomainError, engine::Engine, facade::BackendFacade,
    match_assessment::AssessmentProvider,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// An executable path that cannot be started.
pub(crate) const MISSING_GNUBG: &str = "/missing/gnubg";

/// Selects the unavailable GNUbg engine in `app_settings` so parity tests
/// that verify behavior without a live engine do not fall back to the
/// built-in NeonGammon default introduced by migration 0113.
pub(crate) async fn use_missing_gnubg(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO app_settings (singleton, gnubg_path, analysis_engine, play_engine)
         VALUES (true, $1, 'gnubg', 'gnubg')
         ON CONFLICT (singleton) DO UPDATE
         SET gnubg_path = EXCLUDED.gnubg_path,
             analysis_engine = EXCLUDED.analysis_engine,
             play_engine = EXCLUDED.play_engine",
    )
    .bind(MISSING_GNUBG)
    .execute(pool)
    .await
    .unwrap();
}

/// What a scenario was answered, step by step, without the values that
/// legitimately differ between two runs: new ids are numbered in the order
/// they appear, and times are blanked.
#[derive(Default)]
pub(crate) struct Transcript {
    steps: Vec<Value>,
    ids: Vec<String>,
}

impl Transcript {
    /// Record `outcome` under `name` and hand it back.
    pub(crate) fn step<T: Serialize>(
        &mut self,
        name: &str,
        outcome: Result<T, DomainError>,
    ) -> Result<T, DomainError> {
        let mut answer = match &outcome {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": format!("{:?}", error.kind), "body": error.body }),
        };
        self.neutralize(&mut answer);
        self.steps.push(json!({ "step": name, "answer": answer }));
        outcome
    }

    /// The recorded steps, for a scenario's coverage checks.
    pub(crate) fn steps(&self) -> &[Value] {
        &self.steps
    }

    fn neutralize(&mut self, value: &mut Value) {
        match value {
            Value::String(text) if Uuid::try_parse(text).is_ok() => {
                // The ids a new library starts with are the same everywhere.
                if text.starts_with("00000000-0000-0000-0000-") {
                    return;
                }
                let known = self.ids.iter().position(|id| id == text);
                let number = known.unwrap_or_else(|| {
                    self.ids.push(text.clone());
                    self.ids.len() - 1
                });
                *text = format!("id {}", number + 1);
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.neutralize(item)),
            Value::Object(fields) => {
                // Ids are numbered in key order: with serde_json's
                // `preserve_order`, which the workspace build enables, a
                // stored object keeps the order it was written in, while
                // PostgreSQL's jsonb reorders its keys.
                let mut keys: Vec<String> = fields.keys().cloned().collect();
                keys.sort();
                for key in keys {
                    let field = fields.get_mut(&key).expect("a key of this object");
                    if matches!(key.as_str(), "created_at" | "updated_at" | "saved_at")
                        && field.is_string()
                    {
                        *field = json!("time");
                    } else {
                        self.neutralize(field);
                    }
                }
            }
            _ => {}
        }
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

    /// A facade on a library transferred from the PostgreSQL database `pool`.
    pub(crate) async fn transferred(
        pool: &PgPool,
        gnubg: &str,
        configure: impl FnOnce(AppState) -> AppState,
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.neondojo-sqlite");
        super::transfer::transfer(pool, &path, |_| {})
            .await
            .unwrap();
        let library = Library::open(path).await.unwrap();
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

/// Run `scenario` on PostgreSQL and on a new library, and require the same
/// answers from both.
pub(crate) async fn compare(
    pool: PgPool,
    gnubg: &str,
    configure: impl Fn(AppState) -> AppState,
    scenario: impl AsyncFn(&BackendFacade, &mut Transcript),
) {
    let postgres = BackendFacade::new(configure(AppState::new(pool, Engine::new(gnubg.into()))));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected)).await;

    let library = OnLibrary::open(gnubg, configure).await;
    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found)).await;
    library.close().await;
    require_same(&found, &expected);
}

/// Transfer the PostgreSQL database `pool` into a new library, run
/// `scenario` on both, and require the same answers from both. Rows the
/// caller seeded arrive in the library with their ids.
pub(crate) async fn compare_transferred(
    pool: PgPool,
    gnubg: &str,
    configure: impl Fn(AppState) -> AppState,
    scenario: impl AsyncFn(&BackendFacade, &mut Transcript),
) {
    let library = OnLibrary::transferred(&pool, gnubg, &configure).await;
    let postgres = BackendFacade::new(configure(AppState::new(pool, Engine::new(gnubg.into()))));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected)).await;

    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found)).await;
    library.close().await;
    require_same(&found, &expected);
}

/// Require `found` to hold the answers of `expected`, step by step.
pub(crate) fn require_same(found: &Transcript, expected: &Transcript) {
    assert_eq!(found.steps.len(), expected.steps.len());
    for (found, expected) in found.steps.iter().zip(&expected.steps) {
        assert_eq!(
            found, expected,
            "the library (left) answered differently from PostgreSQL (right)"
        );
    }
}
