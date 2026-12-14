mod anki_schedule;
mod annotation_tags;
mod assessments;
mod checker_turns;
mod engine_installation;
mod game_plan_rules;
mod game_results;
mod mat_corpus;
mod match_database;
mod match_reads;
mod neongammon;
mod ogxm_import;
mod player_directory;
mod position_editor;
mod saved_filters;
mod similar_practice;
mod similar_sources;

use neondojo::{
    api::AppState, engine::Engine, facade::BackendFacade, library::Library,
    match_assessment::AssessmentProvider,
};

async fn open_library() -> (tempfile::TempDir, Library, BackendFacade) {
    let directory = tempfile::tempdir().unwrap();
    let library = Library::create_new(directory.path().join("test.sqlite3"))
        .await
        .unwrap();
    let state = AppState::on_library(
        library.clone(),
        Engine::new("/missing/gnubg".into()),
        AssessmentProvider::unavailable(),
        None,
    )
    .await
    .unwrap();
    (directory, library, BackendFacade::new(state))
}
