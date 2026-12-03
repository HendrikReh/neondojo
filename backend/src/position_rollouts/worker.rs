use super::*;
use crate::engines::{AnalysisEngine, context};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};

impl LocalRolloutResult {
    pub(super) fn set_gap(&mut self) {
        match (self.subject, self.lines.as_slice()) {
            (RolloutSubject::Checker, [a, b]) => {
                let gap = a.equity - b.equity;
                self.gap = Some(gap);
                // Marginal errors suffice only for these independently seeded runs.
                self.gap_interval = a.standard_error.zip(b.standard_error).map(|(x, y)| {
                    let width = 1.96 * x.hypot(y);
                    [gap - width, gap + width]
                });
            }
            (RolloutSubject::Cube, [nd, dt, dp, extra @ ..]) => {
                self.gap = Some(if self.responder {
                    extra
                        .first()
                        .map_or(dt.equity, |db| dt.equity.max(db.equity))
                        - dp.equity
                } else {
                    extra
                        .first()
                        .map_or(dt.equity, |db| dt.equity.min(db.equity))
                        .min(dp.equity)
                        - nd.equity
                });
                // ND and DT share dice. The wheel does not expose their covariance.
                self.gap_interval = None;
            }
            _ => {}
        }
    }
}

fn next_rollout_progress_percent(
    last_percent: &mut Option<i32>,
    index: usize,
    operations: usize,
    trials: i32,
    completed: u32,
) -> Option<i32> {
    let percent = (index as i32 * trials + completed as i32) * 100 / (operations as i32 * trials);
    // Only a validated, persisted checkpoint is allowed to finish a line.
    let limit = ((index + 1) * 100 / operations - 1) as i32;
    let clamped = percent.min(limit);
    if *last_percent == Some(clamped) {
        return None;
    }
    *last_percent = Some(clamped);
    Some(clamped)
}

pub(crate) async fn execute(
    state: &AppState,
    job: &Job,
    token: Uuid,
    engine: AnalysisEngine,
) -> Result<Value> {
    let AnalysisEngine::OpenSage(engine) = engine else {
        anyhow::bail!("Rollouts require NeonGammon");
    };
    let mut saved: LocalRolloutResult =
        serde_json::from_value(job.result.clone().context("Missing rollout snapshot")?)?;
    let context = context::Context::decode(&saved.evaluation_match_id)?;
    let checker = saved.subject == RolloutSubject::Checker;
    let operations = if checker { 2 } else { 1 };
    ensure!(
        saved.stream_seeds.len() == operations
            && (!checker || saved.choices.len() == 2)
            && saved.checker_plies == saved.cube_plies,
        "Invalid saved rollout settings"
    );
    let finished = match saved.lines.len() {
        n if checker && n <= 2 => n,
        0 => 0,
        3 | 4 if !checker => 1,
        _ => anyhow::bail!("Invalid saved rollout checkpoint"),
    };
    let mut last_percent = None;
    for index in finished..operations {
        let absolute = if checker {
            &saved.choices[index].board
        } else {
            &saved.before_board
        };
        let board = context::to_sage(
            crate::backgammon::board::validate_slice(absolute)?,
            context.player,
        );
        let request = json!({"operation": if checker {"rollout_checker"} else {"rollout_cube"}, "board":board,
            "context":context,"cube_enabled":saved.cube_enabled,"beaver":saved.beaver,"max_cube_value":saved.max_cube_value,
            "decision_plies": saved.checker_plies, "bearoff_db": saved.bearoff_db,
            "trials":saved.trials,"truncation_plies":saved.truncation_plies.unwrap_or(0),"seed":saved.stream_seeds[index]});
        let trials = saved.trials;
        let output = engine
            .rollout(request, |n| {
                let next =
                    next_rollout_progress_percent(&mut last_percent, index, operations, trials, n);
                async move {
                    if let Some(percent) = next {
                        crate::jobs::progress(state, job.id, token, percent).await
                    } else {
                        Ok(())
                    }
                }
            })
            .await?;
        if checker {
            let choice = &saved.choices[index];
            saved.lines.push(RolloutLine {
                label: choice.notation.clone(),
                board: Some(choice.board.clone()),
                trials: i32::try_from(output.trials)?,
                equity: output.equities[0],
                standard_error: output.errors[0],
                probabilities: Some(output.probabilities),
            });
        } else {
            // Pass wins the current stake for the doubler: exactly +1 in basis-cube
            // units. The native match-equity normalization may round that constant.
            ensure!(
                (output.equities[2] - 1.).abs() <= 1e-4,
                "Unexpected normalized pass equity"
            );
            let sign = if saved.responder { -1. } else { 1. };
            let mut probabilities = output.probabilities;
            if saved.responder {
                probabilities.rotate_left(3);
            }
            saved.pre_roll_probabilities = Some(probabilities);
            for (i, label) in ["no_double", "double_take", "double_pass", "double_beaver"]
                .into_iter()
                .take(output.equities.len())
                .enumerate()
            {
                saved.lines.push(RolloutLine {
                    label: label.into(),
                    board: None,
                    trials: if i == 2 { 0 } else { trials },
                    equity: if i == 2 {
                        sign
                    } else {
                        sign * output.equities[i]
                    },
                    standard_error: output.errors[i],
                    probabilities: None,
                });
            }
        }
        saved.set_gap();
        let percent = (((index + 1) * 100 / operations) as i32).min(99);
        let mut tx = state.pool.begin().await?;
        let update = sqlx::query("UPDATE jobs SET result=$3,progress=$4,updated_at=now() WHERE id=$1 AND lease_token=$2 AND status='running' AND lease_until>now()")
            .bind(job.id).bind(token).bind(sqlx::types::Json(&saved)).bind(percent).execute(&mut *tx).await?;
        ensure!(update.rows_affected() == 1, "Job lease was lost");
        sqlx::query("INSERT INTO job_events(job_id,event,data) VALUES($1,'progress',$2)")
            .bind(job.id)
            .bind(json!({"status":"running","progress":percent}))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        state.notify_job_progress(job.id);
        last_percent = Some(percent);
    }
    Ok(serde_json::to_value(saved)?)
}

#[cfg(test)]
mod tests {
    use super::next_rollout_progress_percent;

    #[test]
    fn rollout_progress_deduplicates_unchanged_percentages_across_1296_trials() {
        for operations in [1usize, 2usize] {
            let trials = 1296i32;
            let mut last_percent = None;
            let mut emitted = Vec::new();
            for index in 0..operations {
                for completed in 0..=trials as u32 {
                    if let Some(percent) = next_rollout_progress_percent(
                        &mut last_percent,
                        index,
                        operations,
                        trials,
                        completed,
                    ) {
                        emitted.push(percent);
                    }
                }
                let checkpoint = (((index + 1) * 100 / operations) as i32).min(99);
                last_percent = Some(checkpoint);
            }
            assert!(
                emitted.len() <= 100,
                "expected <= 100 progress writes for {operations} operations, got {}",
                emitted.len()
            );
            assert!(emitted.windows(2).all(|w| w[0] < w[1]));
        }
    }
}
