//! Durable per-game checkpoints. All writes are fenced by the worker lease.
use crate::{api::AppState, jobs::JobStore, match_analysis::AnalyzedGame, model::*};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};
use std::time::Instant;
use uuid::Uuid;

#[cfg(test)]
mod checkpoint_tests;
pub(crate) mod sqlite;
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "postgres-reference"))]
const CHECKPOINT_BATCH_SIZE: usize = 500;

pub(crate) async fn execute(
    state: &AppState,
    job: &Job,
    token: Uuid,
    engine: &crate::engines::AnalysisEngine,
) -> Result<Value> {
    let mut job = job.clone();
    let (source, total_moves, completed) = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let job = job.clone();
            library.read(move |db| sqlite::source(db, &job)).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => source_on_postgres(pool, &job).await?,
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
    let store = JobStore::of(state);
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

#[cfg(any(test, feature = "postgres-reference"))]
/// The source of a match job, the checker moves in its scope and the games
/// it has checkpointed.
async fn source_on_postgres(pool: &PgPool, job: &Job) -> Result<(String, i32, Vec<i32>)> {
    let match_id = job.match_uuid.context("Match job has no match target")?;
    let source: String = sqlx::query_scalar("SELECT sgf FROM matches WHERE id=$1")
        .bind(match_id)
        .fetch_one(pool)
        .await?;
    let total_moves: i32 = sqlx::query_scalar("SELECT count(*)::integer FROM positions WHERE match_uuid=$1 AND ($2::integer IS NULL OR game_no=$2)")
        .bind(match_id).bind(job.game_no)
        .fetch_one(pool)
        .await?;
    let completed: Vec<i32> = sqlx::query_scalar(
        "SELECT game_no FROM match_analysis_games WHERE job_id=$1 ORDER BY game_no",
    )
    .bind(job.id)
    .fetch_all(pool)
    .await?;
    Ok((source, total_moves, completed))
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn assert_lease(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    token: Uuid,
) -> Result<()> {
    let owns: Option<Uuid> = sqlx::query_scalar("SELECT id FROM jobs WHERE id=$1 AND lease_token=$2 AND status='running' AND lease_until>now() FOR UPDATE")
        .bind(id).bind(token).fetch_optional(&mut **tx).await?;
    ensure!(owns.is_some(), "Job lease was lost");
    Ok(())
}

pub(crate) async fn checkpoint<'a>(
    store: impl Into<JobStore<'a>>,
    job: &Job,
    token: Uuid,
    game: &AnalyzedGame,
    summary: &mut MatchAnalysisSummary,
    started: Option<Instant>,
) -> Result<()> {
    let provider =
        crate::engines::EngineId::require(&job.engine_snapshot.engine_id)?.display_name();
    ensure!(
        game.game_no == job.game_no.unwrap_or(summary.completed_games + 1)
            && summary.completed_games < job.total_games,
        "Unexpected analyzed game order"
    );
    let store = store.into();
    let positions: Vec<Position> = match store {
        JobStore::Library(library) => {
            let (match_id, game_no) = (
                job.match_uuid.context("Match job has no match target")?,
                game.game_no,
            );
            library
                .read(move |db| sqlite::game_positions(db, match_id, game_no))
                .await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => {
            sqlx::query_as(
                "SELECT * FROM positions WHERE match_uuid=$1 AND game_no=$2 ORDER BY ordinal",
            )
            .bind(job.match_uuid)
            .bind(game.game_no)
            .fetch_all(pool)
            .await?
        }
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
    accumulate_performance_rating(&mut next, game);
    next.engine = if summary.completed_games > 0 && summary.engine != game.engine {
        job.engine_snapshot.neongammon.as_ref().map_or_else(
            || game.engine.clone(),
            |neongammon| neongammon.describe("source cube rules"),
        )
    } else {
        game.engine.clone()
    };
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
    };
    accumulate_performance_rating(&mut game_summary, game);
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
    match store {
        JobStore::Library(library) => sqlite::write_checkpoint(library, checkpoint).await?,
        #[cfg(any(test, feature = "postgres-reference"))]
        JobStore::Postgres(pool) => write_checkpoint_on_postgres(pool, job, checkpoint).await?,
    }
    *summary = next;
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn write_checkpoint_on_postgres(
    pool: &PgPool,
    job: &Job,
    checkpoint: sqlite::Checkpoint,
) -> Result<()> {
    let sqlite::Checkpoint {
        job_id,
        token,
        game_no,
        rows,
        game_summary,
        confirmed,
        completed_games,
        progress,
        result,
        event,
        ..
    } = checkpoint;
    let mut inserts = Vec::new();
    for batch in rows.chunks(CHECKPOINT_BATCH_SIZE) {
        let mut insert = QueryBuilder::<Postgres>::new(
            "INSERT INTO move_analyses(job_id,position_uuid,game_no,decision_no,player,kind,equity_loss,data) ",
        );
        insert.push_values(batch, |mut row, decision| {
            row.push_bind(job_id)
                .push_bind(decision.position_uuid)
                .push_bind(game_no)
                .push_bind(decision.decision_no)
                .push_bind(decision.player)
                .push_bind(&decision.kind)
                .push_bind(decision.equity_loss)
                .push_bind(&decision.data);
        });
        inserts.push(insert);
    }
    let mut tx = pool.begin().await?;
    assert_lease(&mut tx, job_id, token).await?;
    for insert in &mut inserts {
        // Variable row counts produce different SQL and would churn the cache.
        insert.build().persistent(false).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO match_analysis_games(job_id,game_no,summary) VALUES($1,$2,$3)")
        .bind(job_id)
        .bind(game_no)
        .bind(game_summary)
        .execute(&mut *tx)
        .await?;
    if let Some((moves, elapsed_ms)) = confirmed {
        crate::analysis_timing::confirm_game(&mut tx, job, token, moves, elapsed_ms).await?;
    } else {
        sqlx::query(
            "UPDATE match_analysis_timing SET attempt=1 WHERE job_id=$1 AND lease_token=$2",
        )
        .bind(job_id)
        .bind(token)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE jobs SET completed_games=$3,progress=$4,result=$5,attempts=1,updated_at=now(),lease_until=now()+make_interval(secs=>$6) WHERE id=$1 AND lease_token=$2")
        .bind(job_id)
        .bind(token)
        .bind(completed_games)
        .bind(progress)
        .bind(result)
        .bind(crate::jobs::LEASE.as_secs_f64())
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO job_events(job_id,event,data) VALUES($1,'progress',$2)")
        .bind(job_id)
        .bind(event)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

fn accumulate_performance_rating(summary: &mut MatchAnalysisSummary, game: &AnalyzedGame) {
    // Without per-game native denominators, match PR cannot be accumulated.
    let Some(statistics) = &game.statistics else {
        summary.performance_rating = None;
        return;
    };
    let cubeful = crate::match_analysis::performance_rating_profile(&game.engine, summary.plies);
    let source_rules =
        crate::match_analysis::rule_aware_rating_profile(&game.engine, summary.plies);
    if summary.completed_games == 0 {
        summary.performance_rating = Some(PerformanceRatingSummary {
            method: crate::match_analysis::PERFORMANCE_RATING_METHOD.into(),
            profile: cubeful.clone(),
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
    if rating.games != summary.completed_games
        || rating.method != crate::match_analysis::PERFORMANCE_RATING_METHOD
        || (rating.profile != cubeful && rating.profile != source_rules)
    {
        summary.performance_rating = None;
        return;
    }
    if !game.cube_enabled {
        rating.profile = source_rules;
    }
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
