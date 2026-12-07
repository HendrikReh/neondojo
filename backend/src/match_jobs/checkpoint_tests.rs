use super::*;
use crate::{engine::Engine, import, match_analysis::Decision, store};

async fn import_source(pool: &PgPool, sgf: &str) -> Result<Uuid> {
    let imported = store::import_match(
        pool,
        "checkpoint.sgf",
        "sgf",
        sgf.as_bytes(),
        sgf,
        &import::parse_sgf(sgf)?,
    )
    .await?;
    Ok(imported.r#match.id)
}

async fn running_job(pool: &PgPool, match_id: Uuid, game_no: i32) -> Result<(Job, Uuid)> {
    let snapshot = crate::settings::EngineSnapshot::gnubg("/unused");
    let job =
        store::create_match_job_scoped(pool, match_id, 1, 1, Some(game_no), &snapshot).await?;
    let token = Uuid::new_v4();
    let job = sqlx::query_as(
        "UPDATE jobs SET status='running', attempts=1, lease_token=$2,
            lease_until=now()+interval '120 seconds' WHERE id=$1 RETURNING *",
    )
    .bind(job.id)
    .bind(token)
    .fetch_one(pool)
    .await?;
    Ok((job, token))
}

fn summary(game: &AnalyzedGame) -> MatchAnalysisSummary {
    MatchAnalysisSummary {
        engine: game.engine.clone(),
        plies: 1,
        total_games: 1,
        completed_games: 0,
        total_moves: game
            .decisions
            .iter()
            .filter(|d| d.kind == "checker")
            .count() as i32,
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
}





