//! The single integration test target. Every file in this directory is one
//! module here, so all integration tests link into one binary. Cargo does
//! not discover test targets on its own (`autotests = false`); add a module
//! line for each new test file. `every_test_file_is_a_module` checks that.

mod position_rollouts;
mod profile_support;
mod support;

mod analysis_catalog;
mod analysis_remaining_time;
mod analysis_statistics;
mod analysis_time_estimate;
mod anki_package_import;
mod annotations;
mod api_errors;
mod benchmarks;
mod card_search;
mod checker_turns;
mod configuration;
mod database_backup;
mod databases;
mod deck_management;
mod duplicate_matches;
mod game_move_annotations;
mod game_plan_rules;
mod game_plans;
mod game_results;
mod game_selection;
mod import_api;
mod import_corpus;
mod imported_analysis;
mod learning;
mod library_occurrences;
mod library_sorting;
mod local_origin;
mod mat_corpus;
mod match_analysis;
mod match_metadata;
mod move_assessments;
mod neongammon;
mod neongammon_play;
mod neongammon_settings;
mod ogxm_import;
mod play;
mod play_history;
mod player_directory;
mod position_bookmarks;
mod position_browser;
mod position_decks;
mod position_learning;
mod profiles;
mod recurring_mistakes;
mod recurring_mistakes_imported;
mod recurring_mistakes_native;
mod review_decisions;
mod saved_position_retention;
mod schema_migrations;
mod search_performance;
mod settings;
mod study_reports;
mod tachiai_play;
mod virtual_players;
mod workflow;

/// The modules next to the root file `root` that it does not declare.
fn undeclared_modules(directory: &std::path::Path, root: &str) -> Vec<std::path::PathBuf> {
    let source = std::fs::read_to_string(directory.join(root)).unwrap();
    let mut missing = vec![];
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let is_directory = path.join("mod.rs").is_file();
        if !is_directory && path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        if path.file_name().is_some_and(|name| name == root) {
            continue;
        }
        if is_directory {
            missing.extend(undeclared_modules(&path, "mod.rs"));
        }
        if !source.lines().any(|line| line == format!("mod {stem};")) {
            missing.push(path);
        }
    }
    missing
}

#[test]
fn every_test_file_is_a_module() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let missing = undeclared_modules(&directory, "integration.rs");
    assert!(
        missing.is_empty(),
        "add these modules to integration.rs or their directory's mod.rs: {missing:?}"
    );
}
