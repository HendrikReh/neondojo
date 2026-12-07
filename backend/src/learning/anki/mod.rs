//! Anki packages, rendered cards, and local AnkiConnect integration.
mod apkg;
mod audio;
pub(super) mod auto_sync;
pub(super) mod collection_file;
pub(super) mod connect;
mod deck_export;
mod deck_options;
pub mod flashcards;
pub(super) mod import;
mod native_package;
pub(crate) mod ndeck;
pub(super) mod review_sync;
mod scheduling;
pub(super) use scheduling::day_start as study_day_start;
mod source_model;
mod sqlite;
mod template;

pub(super) use deck_export::build_deck_package;

use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Clone)]
pub(crate) struct OperationLimits {
    decision_imports: Arc<Semaphore>,
    package_import: Arc<Semaphore>,
    exports: Arc<Semaphore>,
    connect: Arc<Semaphore>,
}

impl Default for OperationLimits {
    fn default() -> Self {
        Self {
            decision_imports: Arc::new(Semaphore::new(2)),
            package_import: Arc::new(Semaphore::new(1)),
            exports: Arc::new(Semaphore::new(2)),
            connect: Arc::new(Semaphore::new(1)),
        }
    }
}

fn valid_media_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.contains(['/', '\\'])
        && name != "."
        && name != ".."
        && !name.chars().any(char::is_control)
}

pub(super) mod xg2anki;
