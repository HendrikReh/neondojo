use super::{
    DERIVED_TABLES, TABLES, archive::Prepared, columns, relation, schema, schema_mismatch,
    sequences, transfer_settings, validate_sequences,
};
use crate::api::{ApiError, ApiResult, AppState};
use anyhow::{Context, Result};
use axum::http::StatusCode;
use tokio::{fs::File, io::AsyncReadExt};
use uuid::Uuid;

fn rejected() -> ApiError {
    ApiError::invalid("Backup contains data that cannot be restored")
}

/// Insert triggers that are disabled while their table is copied. Each one
/// derives data the archive already holds (the player catalog in
/// `match_players`, `matches.played_record_fingerprint`), derives a revision
/// table that [`rebuild_analysis_revisions`] fills once after the copy, or
/// announces job events, which are history in a backup. The statements run
/// in the restore transaction, so a failed restore rolls them back with the
/// data. Foreign key and other constraint triggers stay enabled throughout.
const COPY_SUSPENDED_TRIGGERS: &[(&str, &str)] = &[
    ("matches", "catalog_match_players"),
    ("positions", "positions_played_record_insert"),
    ("imported_analyses", "imported_analyses_revision_insert"),
    ("job_events", "job_events_notify"),
    (
        "match_analysis_games",
        "match_analysis_games_revision_insert",
    ),
    ("move_analyses", "move_analyses_revision_insert"),
];







#[cfg(test)]
mod tests {
    #[test]
    fn suspended_triggers_belong_to_copied_tables() {
        for (table, _) in super::COPY_SUSPENDED_TRIGGERS {
            assert!(super::TABLES.contains(table), "{table}");
        }
    }
}
