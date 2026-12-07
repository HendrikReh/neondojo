#[cfg(any(test, feature = "postgres-reference"))]
mod advisory_locks;
pub mod api;
mod async_temp_dir;
pub use neondojo_rules::backgammon;
pub mod cube_context;
mod cursor;
#[cfg(any(test, feature = "postgres-reference"))]
mod database_pool;
pub mod domain_error;
pub mod engine;
pub mod engines;
mod export_file;
pub mod facade;
pub mod game_plan;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../tests/support/historical_schema.rs"]
mod historical_schema;
pub mod import;
pub mod jobs;
mod json_errors;
#[cfg(any(test, feature = "postgres-reference"))]
mod local_origin;
pub mod match_analysis;
pub mod model;
pub mod store;

mod job_events;
mod match_jobs;

pub mod annotations;
pub mod learning;

pub mod configuration;
pub mod profiles;
pub mod settings;

pub mod database_backup;
pub mod databases;
pub mod duplicate_matches;
pub mod move_catalog;
pub mod move_explanation;
pub mod player_directory;
mod player_scope;

pub mod opening_book;

pub mod imported_analysis;

pub use crate::opening_book::xg_book;

pub mod analysis_statistics;
pub mod move_assessments;
pub mod position_browser;

pub mod position_bookmarks;

mod position_retention;

pub mod play;

mod game_result;

pub mod benchmarks;

pub mod match_assessment;
pub mod study;

pub mod recurring_mistakes;

pub mod browse_indexes;
mod position_game_plans;

pub mod analysis_timing;
pub mod position_rollouts;
pub mod practice;
mod search;
pub mod similar_positions;
mod untrusted_sqlite;

pub mod engine_matches;
mod engine_process;

pub mod review_decisions;

pub mod runtime;
#[cfg(any(test, feature = "postgres-reference"))]
#[path = "../tests/fixtures/postgres/reference_migrations.rs"]
pub mod schema_migrations;

pub mod analysis_catalog;

pub mod decision_library;
pub mod library;
pub mod sqlite_store;
mod worker_lease;
