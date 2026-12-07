mod analysis;
mod jobs;
mod matches;

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use analysis::move_analyses_with_thresholds;
#[cfg(any(test, feature = "postgres-reference"))]
pub use analysis::{latest_match_job_scoped, match_analysis_jobs_for_scope, move_analyses};
pub(crate) use jobs::JobReviewStatus;
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use jobs::{claimed_job_engine, jobs_with_review_status};
#[cfg(any(test, feature = "postgres-reference"))]
pub use jobs::{create_job, create_match_job, create_match_job_scoped, events, get_job};
pub(crate) use matches::{
    MatchImport, game_catalog_on, get_match_on, import_source, sqlite as matches_sqlite,
};
#[cfg(any(test, feature = "postgres-reference"))]
pub use matches::{
    dice_stats_scoped, game_catalog, get_match, get_position, import_match,
    import_match_in_database, import_source_in_database, import_warnings, match_games, matches,
    positions, positions_scoped_in_database,
};
#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) use matches::{
    evaluation_cube_rule, insert_match_import, library_match_by_source, match_games_on,
};
