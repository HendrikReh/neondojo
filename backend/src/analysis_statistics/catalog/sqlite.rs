//! Statistics of a match's chosen analysis on the SQLite library.
//!
//! A match whose move or imported-analysis catalogs are missing has them
//! catalogued from its stored source first; PostgreSQL answers 503 until its
//! browse-index worker has catalogued them.

use super::{
    CatalogStatisticsQuery, ImportedStatsInputs, MatchAnalysisStatistics, POSITION_LIMIT,
    no_statistics, summarize_imported_entry, summarize_native_entry, supported_positions,
};
use crate::{
    analysis_catalog::{SelectedAnalysis, sqlite::resolve_selection},
    api::AppState,
    domain_error::DomainError,
    move_catalog::sqlite::review_blocked,
    review_decisions::sqlite::all_review,
    sqlite_store::{Store, codec::Id},
    store::matches_sqlite::{
        POSITION, ensure_imported_catalog, ensure_source_catalogs, game_catalog, position,
    },
};
use rusqlite::params;
use uuid::Uuid;

/// [`load_match_statistics`](super::load_match_statistics) on a library,
/// after its query checks.
pub(super) async fn match_statistics(
    state: &AppState,
    library: &Store,
    id: Uuid,
    query: CatalogStatisticsQuery,
) -> Result<MatchAnalysisStatistics, DomainError> {
    let found = library
        .read(move |db| {
            let found: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if found {
                review_blocked(db, id)?;
            }
            Ok::<_, DomainError>(found)
        })
        .await?;
    if !found {
        return Err(DomainError::missing());
    }
    ensure_imported_catalog(library, id).await?;
    let requested = query.analysis_id.clone();
    let selected = library
        .read(move |db| resolve_selection(db, id, requested.as_deref()))
        .await?;
    let analysis_id = selected.as_ref().map(|s| s.id());
    if let Some(SelectedAnalysis::Job(job)) = &selected
        && job.kind == "match"
    {
        return Ok(summarize_native_entry(state, job.id, analysis_id, query.game_no).await?);
    }
    // A single-position result has no match statistics, even if it contains a loss.
    if !matches!(selected, Some(SelectedAnalysis::Imported { .. })) {
        return Ok(no_statistics(analysis_id));
    }
    let key = analysis_id.clone().ok_or_else(DomainError::missing)?;
    ensure_source_catalogs(library, id).await?;
    let source_games = game_catalog(library, id)
        .await?
        .ok_or_else(DomainError::missing)?;
    if source_games.is_empty() {
        return Err(crate::browse_indexes::preparing(state, "The match game catalog").into());
    }
    let game_no = query.game_no;
    if game_no.is_some_and(|n| !source_games.iter().any(|g| g.game_no == n)) {
        return Err(DomainError::missing());
    }
    let inputs = library
        .read(move |db| -> Result<ImportedStatsInputs, DomainError> {
            let rows = all_review(db, id, &key, game_no, None)?;
            let positions = db
                .prepare(&format!(
                    "SELECT {POSITION} FROM positions p
                     WHERE p.match_uuid = ?1 AND (?2 IS NULL OR p.game_no = ?2)
                     ORDER BY p.ordinal LIMIT ?3"
                ))?
                .query_map(params![Id(id), game_no, POSITION_LIMIT as i64 + 1], |row| {
                    position(row, 0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            supported_positions(positions.len())?;
            let explicit_cubes = db
                .prepare(
                    "SELECT game_no, count(*) FROM match_moves
                     WHERE match_uuid = ?1 AND kind = 'cube' AND (?2 IS NULL OR game_no = ?2)
                     GROUP BY game_no",
                )?
                .query_map(params![Id(id), game_no], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(ImportedStatsInputs {
                rows,
                source_games: source_games
                    .into_iter()
                    .filter(|g| game_no.is_none_or(|n| n == g.game_no))
                    .collect(),
                positions,
                explicit_cubes,
            })
        })
        .await?;
    let data = tokio::task::spawn_blocking(move || summarize_imported_entry(analysis_id, inputs))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(data)
}
