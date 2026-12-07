//! The worker's store steps on the store a state runs on, for parity tests
//! that drive them without an engine.

use super::{LiveProgress, checkpoint, progress, runner, sqlite};
use crate::{api::AppState, jobs::JobStore};
use anyhow::Result;
use serde_json::json;
use uuid::Uuid;

/// Claim the next series for `token`; its id.
pub(crate) async fn claim(state: &AppState, token: Uuid) -> Option<Uuid> {
    runner::claim_in(JobStore::of(state), token)
        .await
        .unwrap()
        .map(|(series, _)| series.id)
}

/// Fail the series `id` for `token`; whether the lease held.
pub(crate) async fn fail(state: &AppState, id: Uuid, token: Uuid, message: &str) -> bool {
    runner::fail_in(JobStore::of(state), id, token, message)
        .await
        .unwrap()
}

/// Save game `game` of unit `index`, whose SGF grew from `previous` to `sgf`.
pub(crate) async fn save_checkpoint(
    state: &AppState,
    id: Uuid,
    token: Uuid,
    index: i32,
    (previous, sgf): (&str, &str),
    game: i32,
    scores: [i32; 2],
) -> Result<()> {
    let state_of_game = serde_json::from_value(json!({
        "progress": {"completed_games": game, "scores": scores, "unit_finished": false},
        "native_id": "native",
        "outcomes": null,
        "costs": [null, null],
        "evaluations": [],
    }))?;
    checkpoint::save(
        JobStore::of(state),
        id,
        token,
        index,
        previous,
        sgf,
        &state_of_game,
    )
    .await
}

/// The SGF and game number of unit `index`'s latest saved game.
pub(crate) async fn load_checkpoint(
    state: &AppState,
    id: Uuid,
    index: i32,
) -> Result<Option<(String, i32)>> {
    Ok(checkpoint::load_in(JobStore::of(state), id, index)
        .await?
        .map(|saved| (saved.sgf, saved.state.progress.completed_games)))
}

/// Show `shown` for the unit `token` plays; whether the lease held.
pub(crate) async fn store_progress(
    state: &AppState,
    id: Uuid,
    token: Uuid,
    shown: LiveProgress,
) -> bool {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::store_progress(library, id, token, shown)
                .await
                .unwrap()
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            progress::write_on_postgres(pool, id, token, shown)
                .await
                .unwrap()
        }
    }
}

/// Commit unit `index` of the series `id`, played from `source`, for `token`.
pub(crate) async fn commit(
    state: &AppState,
    id: Uuid,
    token: Uuid,
    index: i32,
    source: &str,
    result: runner::UnitResult,
) -> Result<()> {
    let series = super::series_details(state, id, 0).await?.series;
    let archive = runner::prepare_archive(&series, index, source).await?;
    let prepared = archive.prepare().await?;
    runner::commit_in(
        JobStore::of(state),
        id,
        token,
        index,
        prepared,
        archive.sgf(),
        result,
    )
    .await
}

/// A finished unit's result in A/B order.
pub(crate) fn result(
    seed: Uuid,
    scores: [i32; 2],
    games: i32,
    costs: [Option<(i64, i64, i32)>; 2],
    outcomes: Option<Vec<i32>>,
) -> runner::UnitResult {
    runner::UnitResult {
        seed,
        scores,
        games,
        costs,
        outcomes,
    }
}

/// Run the queued series on the store `state` runs on, with `gnubg` as the
/// default engine path; whether one ran.
pub(crate) async fn run_one(state: &AppState, gnubg: &str) -> Result<bool> {
    runner::run_one_with_updates(JobStore::of(state), gnubg, None).await
}

/// Watch the lease `token` holds on the series `id` until it is lost.
pub(crate) async fn watch(state: &AppState, id: Uuid, token: Uuid) -> Result<()> {
    let owner = crate::worker_lease::Owner::EngineDuel;
    let renewed = tokio::time::Instant::now();
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            crate::worker_lease::watch_library(owner, library, id, token, renewed).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            crate::worker_lease::watch(owner, pool, id, token, renewed).await
        }
    }
}
