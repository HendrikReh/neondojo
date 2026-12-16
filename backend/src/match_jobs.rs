//! Durable per-game checkpoints. All writes are fenced by the worker lease.
use crate::{
    api::AppState,
    match_analysis::{AnalyzedGame, RatingMethod},
    model::*,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::Instant;
use uuid::Uuid;

pub(crate) mod sqlite;
#[cfg(test)]
mod tests;

pub(crate) async fn execute(
    state: &AppState,
    job: &Job,
    token: Uuid,
    engine: &crate::engines::AnalysisEngine,
) -> Result<Value> {
    let mut job = job.clone();
    let (source, total_moves, completed) = {
        let job = job.clone();
        state
            .library()
            .read(move |db| sqlite::source(db, &job))
            .await?
    };
    let mut summary: MatchAnalysisSummary = if let Some(value) = &job.result {
        serde_json::from_value(value.clone()).context("Invalid saved match checkpoint")?
    } else {
        MatchAnalysisSummary {
            // A submitted job already owns its immutable identity. Initialize
            // waiting timing before the gate; each native call still validates it.
            engine: match engine.saved_version() {
                Some(version) => version.to_owned(),
                None => engine.version().await?,
            },
            plies: job.plies,
            total_games: job.total_games,
            completed_games: 0,
            total_moves,
            analyzed_moves: 0,
            performance_rating: None,
            xg_counts_v1: None,
            players: [
                PlayerAnalysisSummary::default(),
                PlayerAnalysisSummary {
                    player: 1,
                    ..Default::default()
                },
            ],
        }
    };
    let game_numbers: Vec<i32> = if let Some(game_no) = job.game_no {
        vec![game_no]
    } else {
        (1..=job.total_games).collect()
    };
    let (prior, remaining) = game_numbers
        .split_at_checked(usize::try_from(job.completed_games)?)
        .context("Invalid completed game count")?;
    ensure!(
        completed == prior && summary.completed_games == job.completed_games,
        "Inconsistent match analysis checkpoint"
    );
    let store = state.library();
    crate::analysis_timing::initialize(
        store,
        &job,
        token,
        engine,
        engine.saved_version().unwrap_or(&summary.engine),
        total_moves,
        summary.analyzed_moves,
    )
    .await?;
    state.notify_job_progress(job.id);
    if !remaining.is_empty() {
        let prepared = crate::engines::replay::MatchEvaluator::prepare(engine, source).await?;
        for &game_no in remaining {
            // Keep the per-game analysis and checkpoint state out of the gate future.
            let game = Box::pin(async {
                crate::analysis_timing::start_game(store, &job, token).await?;
                state.notify_job_progress(job.id);
                let started = Instant::now();
                let work = async {
                    let analyzed = prepared
                        .analyze_game(game_no, job.plies, Some(crate::engines::GAME_TIMEOUT))
                        .await
                        .with_context(|| {
                            format!(
                                "{} analysis failed in game {game_no}/{}",
                                engine.id().display_name(),
                                job.total_games
                            )
                        })?;
                    checkpoint(store, &job, token, &analyzed, &mut summary, Some(started)).await?;
                    state.notify_job_progress(job.id);
                    Ok(())
                };
                let samples = crate::analysis_timing::sample_until_lease_lost(
                    store,
                    &job,
                    token,
                    started,
                    std::time::Duration::from_secs(2),
                );
                tokio::select! {
                    result = work => result,
                    result = samples => result,
                }
            });
            crate::engine::with_shared_access(game).await?;
            // Each committed game checkpoint resets attempts to 1 in the database.
            job.attempts = 1;
        }
    }
    ensure!(
        summary.analyzed_moves == total_moves,
        "{} analyzed {} of {total_moves} checker moves",
        engine.id().display_name(),
        summary.analyzed_moves
    );
    Ok(serde_json::to_value(summary)?)
}

pub(crate) async fn checkpoint(
    store: &crate::sqlite_store::Store,
    job: &Job,
    token: Uuid,
    game: &AnalyzedGame,
    summary: &mut MatchAnalysisSummary,
    started: Option<Instant>,
) -> Result<()> {
    let engine = crate::engines::EngineId::require(&job.engine_snapshot.engine_id)?;
    let provider = engine.display_name();
    let method = RatingMethod::for_engine(engine);
    ensure!(
        game.game_no == job.game_no.unwrap_or(summary.completed_games + 1)
            && summary.completed_games < job.total_games,
        "Unexpected analyzed game order"
    );

    let positions: Vec<Position> = {
        let (match_id, game_no) = (
            job.match_uuid.context("Match job has no match target")?,
            game.game_no,
        );
        store
            .read(move |db| sqlite::game_positions(db, match_id, game_no))
            .await?
    };
    let checkers: Vec<_> = game
        .decisions
        .iter()
        .filter(|d| d.kind == "checker")
        .collect();
    ensure!(
        checkers.len() == positions.len(),
        "Game {}: {provider} returned {} of {} checker decisions",
        game.game_no,
        checkers.len(),
        positions.len()
    );
    for (index, (decision, position)) in checkers.iter().zip(&positions).enumerate() {
        ensure!(
            decision.checker_no == Some(index as i32 + 1)
                && decision.player == position.player
                && decision.dice == Some([position.dice[0], position.dice[1]]),
            "Game {}: {provider} checker decision {} does not match the imported game",
            game.game_no,
            index + 1
        );
    }
    let mut next = summary.clone();
    next.engine = if summary.completed_games > 0 && summary.engine != game.engine {
        job.engine_snapshot.neongammon.as_ref().map_or_else(
            || game.engine.clone(),
            |neongammon| neongammon.describe("source cube rules"),
        )
    } else {
        game.engine.clone()
    };
    // Only NeonGammon describes cubeless and cubeful games differently
    // within the same engine snapshot. Otherwise require an exact match.
    let previous_engine = if job.engine_snapshot.neongammon.is_some() {
        &summary.engine
    } else {
        &game.engine
    };
    let counts = crate::match_analysis::xg::Counts::from_decisions(&game.decisions);
    next.xg_counts_v1 = if summary.completed_games == 0 {
        counts
    } else {
        summary
            .xg_counts_v1
            .zip(counts)
            .and_then(|(prior, current)| prior.merge(current))
    };
    accumulate_performance_rating(&mut next, game, method, previous_engine);
    next.completed_games += 1;
    next.analyzed_moves += positions.len() as i32;
    let mut game_summary = MatchAnalysisSummary {
        engine: game.engine.clone(),
        plies: job.plies,
        total_games: 1,
        completed_games: 0,
        total_moves: positions.len() as i32,
        analyzed_moves: positions.len() as i32,
        players: [
            PlayerAnalysisSummary::default(),
            PlayerAnalysisSummary {
                player: 1,
                ..Default::default()
            },
        ],
        performance_rating: None,
        xg_counts_v1: None,
    };
    accumulate_performance_rating(&mut game_summary, game, method, &game.engine);
    game_summary.xg_counts_v1 = counts;
    game_summary.completed_games = 1;
    // Validate and encode the game before locking the lease row. Heartbeats
    // only have to wait for the transaction that publishes the checkpoint.
    let mut rows = Vec::with_capacity(game.decisions.len());
    for (index, decision) in game.decisions.iter().enumerate() {
        ensure!(
            decision.decision_no == index as i32 + 1 && (0..=1).contains(&decision.player),
            "Invalid {provider} decision order/player"
        );
        ensure!(
            decision.equity_loss.is_finite() && decision.equity_loss >= 0.0,
            "Invalid equity loss"
        );
        let position_uuid = if decision.kind == "checker" {
            Some(positions[decision.checker_no.context("Missing checker index")? as usize - 1].id)
        } else {
            None
        };
        crate::match_analysis::accumulate_decision(&mut next.players, decision)?;
        crate::match_analysis::accumulate_decision(&mut game_summary.players, decision)?;
        rows.push(sqlite::MoveRow {
            position_uuid,
            decision_no: decision.decision_no,
            player: decision.player,
            kind: decision.kind.clone(),
            equity_loss: decision.equity_loss,
            data: serde_json::to_value(decision)?,
        });
    }
    let mut game_summary = serde_json::to_value(game_summary)?;
    if !game.cube_enabled {
        game_summary["cube_enabled"] = Value::Bool(false);
    }
    let result = serde_json::to_value(&next)?;
    let progress = next.completed_games * 100 / job.total_games;
    let progress_event = json!({
        "status": "running",
        "progress": progress,
        "total_games": job.total_games,
        "completed_games": next.completed_games,
    });
    let confirmed = started.map(|started| {
        (
            positions.len() as i64,
            started.elapsed().as_secs_f64() * 1000.0,
        )
    });
    let checkpoint = sqlite::Checkpoint {
        job_id: job.id,
        token,
        attempts: job.attempts,
        game_no: game.game_no,
        rows,
        game_summary,
        confirmed,
        completed_games: next.completed_games,
        progress,
        result,
        event: progress_event,
    };
    sqlite::write_checkpoint(store, checkpoint).await?;
    *summary = next;
    Ok(())
}

fn accumulate_performance_rating(
    summary: &mut MatchAnalysisSummary,
    game: &AnalyzedGame,
    method: RatingMethod,
    previous_engine: &str,
) {
    // Without per-game native denominators, match PR cannot be accumulated.
    let Some(statistics) = &game.statistics else {
        summary.performance_rating = None;
        return;
    };
    if summary.completed_games == 0 {
        summary.performance_rating = Some(PerformanceRatingSummary {
            multiplier: 1.0,
            method: method.id().into(),
            profile: method.profile(previous_engine, summary.plies, true),
            games: 0,
            players: [
                PlayerPerformanceRating::default(),
                PlayerPerformanceRating {
                    player: 1,
                    ..Default::default()
                },
            ],
        });
    }
    let Some(rating) = &mut summary.performance_rating else {
        return;
    };
    let cubeful = rating.profile == method.profile(previous_engine, summary.plies, true);
    if rating.games != summary.completed_games
        || rating.method != method.id()
        || (!cubeful && rating.profile != method.profile(previous_engine, summary.plies, false))
    {
        summary.performance_rating = None;
        return;
    }
    rating.profile = method.profile(&summary.engine, summary.plies, cubeful && game.cube_enabled);
    for (player, native) in rating.players.iter_mut().zip(statistics) {
        player.normalized_equity_loss += native.normalized_equity_loss;
        player.unforced_checker_moves += native.unforced_checker_moves;
        player.close_cube_decisions += native.close_cube_decisions;
        let decisions = player.unforced_checker_moves + player.close_cube_decisions;
        player.value = crate::match_analysis::performance_rating_value(
            player.normalized_equity_loss,
            i64::from(decisions),
        );
    }
    rating.games += 1;
}
