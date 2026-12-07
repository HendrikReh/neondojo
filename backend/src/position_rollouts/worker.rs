use super::*;
use crate::engines::{
    AnalysisEngine, NeonGammonRolloutRequest, PureTdEngine, PureTdRollout, PureTdRolloutLine,
    PureTdRolloutLines, TachiEngine, TachiRollout, TachiRolloutLine, TachiRolloutLines, context,
};
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
#[cfg(any(test, feature = "postgres-reference"))]
use serde_json::json;

impl LocalRolloutResult {
    pub(super) fn set_gap(&mut self) {
        match (self.subject, self.lines.as_slice()) {
            (RolloutSubject::Checker, [a, b]) => {
                let gap = a.equity - b.equity;
                self.gap = Some(gap);
                // Marginal errors suffice only for independently seeded runs:
                // plays rolled out on the same dice (TachiAI, PureTD) get the
                // interval of their paired difference from the engine.
                let independent = self.stream_seeds.first() != self.stream_seeds.get(1);
                self.gap_interval = a
                    .standard_error
                    .zip(b.standard_error)
                    .filter(|_| independent)
                    .map(|(x, y)| {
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
    let mut saved: LocalRolloutResult =
        serde_json::from_value(job.result.clone().context("Missing rollout snapshot")?)?;
    let engine = match engine {
        AnalysisEngine::NeonGammon(engine) => engine,
        AnalysisEngine::TachiAi(engine) => {
            return execute_tachiai(state, job, token, &engine, saved).await;
        }
        AnalysisEngine::PureTd(engine) => {
            return execute_puretd(state, job, token, &engine, saved).await;
        }
        AnalysisEngine::Gnubg(_) => {
            anyhow::bail!("Rollouts require NeonGammon, TachiAI or PureTD")
        }
    };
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
        let board = context::to_neongammon(
            crate::backgammon::board::validate_slice(absolute)?,
            context.player,
        );
        let request = NeonGammonRolloutRequest {
            checker,
            board,
            context: context.clone(),
            cube_enabled: saved.cube_enabled,
            beaver: saved.beaver,
            max_cube_value: saved.max_cube_value,
            decision_plies: saved.checker_plies,
            bearoff_db: saved.bearoff_db,
            trials: u32::try_from(saved.trials)?,
            truncation_plies: saved.truncation_plies.unwrap_or(0),
            seed: saved.stream_seeds[index],
        };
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
        checkpoint(state, job.id, token, &saved, percent).await?;
        state.notify_job_progress(job.id);
        last_percent = Some(percent);
    }
    Ok(serde_json::to_value(saved)?)
}

/// Save the finished lines of a NeonGammon rollout, fenced by the lease: on
/// PostgreSQL by its token and expiry, on a library by its token alone (see
/// [`super::sqlite::checkpoint`]).
async fn checkpoint(
    state: &AppState,
    id: Uuid,
    token: Uuid,
    saved: &LocalRolloutResult,
    percent: i32,
) -> Result<()> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            super::sqlite::checkpoint(library, id, token, serde_json::to_value(saved)?, percent)
                .await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = pool.begin().await?;
            let update = sqlx::query("UPDATE jobs SET result=$3,progress=$4,updated_at=now() WHERE id=$1 AND lease_token=$2 AND status='running' AND lease_until>now()")
        .bind(id).bind(token).bind(sqlx::types::Json(saved)).bind(percent).execute(&mut *tx).await?;
            ensure!(update.rows_affected() == 1, "Job lease was lost");
            sqlx::query("INSERT INTO job_events(job_id,event,data) VALUES($1,'progress',$2)")
                .bind(id)
                .bind(json!({"status":"running","progress":percent}))
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(())
        }
    }
}

/// A TachiAI rollout: BGBlitz's, in one engine call. The plays share their
/// dice, so the interval of their gap comes from their difference trial by
/// trial; nothing is saved before the call ends.
async fn execute_tachiai(
    state: &AppState,
    job: &Job,
    token: Uuid,
    engine: &TachiEngine,
    mut saved: LocalRolloutResult,
) -> Result<Value> {
    let request = tachiai_request(&saved)?;
    let lines = u32::try_from(request.after.len().max(1))?;
    let trials = saved.trials;
    let mut last_percent = None;
    let output = engine
        .rollout(request, |done| {
            let next = next_rollout_progress_percent(&mut last_percent, 0, 1, trials, done / lines);
            async move {
                if let Some(percent) = next {
                    crate::jobs::progress(state, job.id, token, percent).await
                } else {
                    Ok(())
                }
            }
        })
        .await?;
    add_tachiai_lines(&mut saved, output)?;
    Ok(serde_json::to_value(saved)?)
}

/// The engine call of a saved TachiAI rollout.
fn tachiai_request(saved: &LocalRolloutResult) -> Result<TachiRollout> {
    let checker = saved.subject == RolloutSubject::Checker;
    let seed = *saved.stream_seeds.first().context("Missing rollout seed")?;
    ensure!(
        saved.stream_seeds.iter().all(|&other| other == seed)
            && saved.stream_seeds.len() == if checker { 2 } else { 1 }
            && saved.choices.len() == if checker { 2 } else { 0 }
            && saved.checker_plies == saved.cube_plies
            && !saved.beaver
            && saved.bearoff_db
            && !(saved.variance_reduction && saved.cube_enabled)
            && (checker || saved.cube_enabled),
        "Invalid saved TachiAI rollout settings"
    );
    Ok(TachiRollout {
        match_id: saved.evaluation_match_id.clone(),
        before: *crate::backgammon::board::validate_slice(&saved.before_board)?,
        after: saved
            .choices
            .iter()
            .map(|choice| crate::backgammon::board::validate_slice(&choice.board).copied())
            .collect::<Result<_>>()?,
        plies: saved.checker_plies,
        trials: u32::try_from(saved.trials)?,
        truncation: saved.truncation_plies.map(u32::try_from).transpose()?,
        seed: i32::try_from(seed)?,
        cubeful: saved.cube_enabled,
        variance_reduction: saved.variance_reduction,
    })
}

/// TachiAI's result as the lines of the saved rollout.
fn add_tachiai_lines(saved: &mut LocalRolloutResult, output: TachiRolloutLines) -> Result<()> {
    let trials = i32::try_from(output.trials)?;
    saved.lines.clear();
    if saved.subject == RolloutSubject::Checker {
        ensure!(
            output.lines.len() == saved.choices.len(),
            "TachiAI rolled out other plays"
        );
        for (choice, line) in saved.choices.iter().zip(output.lines) {
            saved.lines.push(RolloutLine {
                label: choice.notation.clone(),
                board: Some(choice.board.clone()),
                trials,
                equity: line.equity,
                standard_error: Some(line.standard_error),
                probabilities: Some(line.probabilities),
            });
        }
        saved.set_gap();
        saved.gap_interval = saved.gap.zip(output.gap_error).map(|(gap, error)| {
            let width = 1.96 * error;
            [gap - width, gap + width]
        });
    } else {
        let [no_double, double_take] = <[TachiRolloutLine; 2]>::try_from(output.lines)
            .ok()
            .context("TachiAI rolled out no cube decision")?;
        let sign = if saved.responder { -1. } else { 1. };
        let mut probabilities = no_double.probabilities.clone();
        if saved.responder {
            probabilities.rotate_left(3);
        }
        saved.pre_roll_probabilities = Some(probabilities);
        for (label, line) in [("no_double", no_double), ("double_take", double_take)] {
            saved.lines.push(RolloutLine {
                label: label.into(),
                board: None,
                trials,
                equity: sign * line.equity,
                standard_error: Some(line.standard_error),
                probabilities: None,
            });
        }
        // A pass wins the current stake for the doubler.
        saved.lines.push(RolloutLine {
            label: "double_pass".into(),
            board: None,
            trials: 0,
            equity: sign,
            standard_error: None,
            probabilities: None,
        });
        saved.set_gap();
    }
    Ok(())
}

/// A PureTD rollout: stratified common-dice VR rollout in one engine call
/// across all physical cores; nothing is saved before the call ends.
async fn execute_puretd(
    state: &AppState,
    job: &Job,
    token: Uuid,
    engine: &PureTdEngine,
    mut saved: LocalRolloutResult,
) -> Result<Value> {
    let request = puretd_request(&saved)?;
    let trials = saved.trials;
    let mut last_percent = None;
    let output = engine
        .rollout(request, |done| {
            let next = next_rollout_progress_percent(&mut last_percent, 0, 1, trials, done);
            async move {
                if let Some(percent) = next {
                    crate::jobs::progress(state, job.id, token, percent).await
                } else {
                    Ok(())
                }
            }
        })
        .await?;
    add_puretd_lines(&mut saved, output)?;
    Ok(serde_json::to_value(saved)?)
}

/// The engine call of a saved PureTD rollout.
fn puretd_request(saved: &LocalRolloutResult) -> Result<PureTdRollout> {
    let checker = saved.subject == RolloutSubject::Checker;
    let seed = *saved.stream_seeds.first().context("Missing rollout seed")?;
    ensure!(
        saved.stream_seeds.iter().all(|&other| other == seed)
            && saved.stream_seeds.len() == if checker { 2 } else { 1 }
            && saved.choices.len() == if checker { 2 } else { 0 }
            && saved.checker_plies == saved.cube_plies
            && !saved.beaver
            && saved.bearoff_db
            && (checker || saved.cube_enabled),
        "Invalid saved PureTD rollout settings"
    );
    Ok(PureTdRollout {
        match_id: saved.evaluation_match_id.clone(),
        before: *crate::backgammon::board::validate_slice(&saved.before_board)?,
        after: saved
            .choices
            .iter()
            .map(|choice| crate::backgammon::board::validate_slice(&choice.board).copied())
            .collect::<Result<_>>()?,
        plies: saved.checker_plies,
        trials: u32::try_from(saved.trials)?,
        truncation: saved.truncation_plies.map(u32::try_from).transpose()?,
        seed,
        cubeful: saved.cube_enabled,
        variance_reduction: saved.variance_reduction,
    })
}

/// PureTD's result as the lines of the saved rollout.
fn add_puretd_lines(saved: &mut LocalRolloutResult, output: PureTdRolloutLines) -> Result<()> {
    let trials = i32::try_from(output.trials)?;
    saved.lines.clear();
    if saved.subject == RolloutSubject::Checker {
        ensure!(
            output.lines.len() == saved.choices.len(),
            "PureTD rolled out other plays"
        );
        for (choice, line) in saved.choices.iter().zip(output.lines) {
            saved.lines.push(RolloutLine {
                label: choice.notation.clone(),
                board: Some(choice.board.clone()),
                trials,
                equity: line.equity,
                standard_error: Some(line.standard_error),
                probabilities: Some(line.probabilities),
            });
        }
        saved.set_gap();
        saved.gap_interval = saved.gap.zip(output.gap_error).map(|(gap, error)| {
            let width = 1.96 * error;
            [gap - width, gap + width]
        });
    } else {
        let [no_double, double_take] = <[PureTdRolloutLine; 2]>::try_from(output.lines)
            .ok()
            .context("PureTD rolled out no cube decision")?;
        let sign = if saved.responder { -1. } else { 1. };
        let mut probabilities = no_double.probabilities.clone();
        if saved.responder {
            probabilities.rotate_left(3);
        }
        saved.pre_roll_probabilities = Some(probabilities);
        for (label, line) in [("no_double", no_double), ("double_take", double_take)] {
            saved.lines.push(RolloutLine {
                label: label.into(),
                board: None,
                trials,
                equity: sign * line.equity,
                standard_error: Some(line.standard_error),
                probabilities: None,
            });
        }
        // A pass wins the current stake for the doubler.
        saved.lines.push(RolloutLine {
            label: "double_pass".into(),
            board: None,
            trials: 0,
            equity: sign,
            standard_error: None,
            probabilities: None,
        });
        saved.set_gap();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(subject: RolloutSubject) -> LocalRolloutResult {
        let checker = subject == RolloutSubject::Checker;
        LocalRolloutResult {
            subject,
            occurrence_id: Uuid::nil(),
            match_uuid: Uuid::nil(),
            source_revision: 1,
            game_no: 1,
            source_action: String::new(),
            gnubg_match_id: "cIgAAAAAAAAA".into(),
            evaluation_match_id: "cIgAAAAAAAAA".into(),
            before_board: crate::backgammon::initial_board().to_vec(),
            choices: if checker {
                vec![choice(24, 23), choice(13, 11)]
            } else {
                Vec::new()
            },
            player: 0,
            responder: false,
            trials: 1296,
            truncation_plies: Some(7),
            seed: 42,
            stream_seeds: if checker { vec![9, 9] } else { vec![9] },
            checker_plies: 2,
            cube_plies: 2,
            bearoff_db: true,
            cube_enabled: true,
            beaver: false,
            max_cube_value: 64,
            variance_reduction: false,
            equity_unit: "cubeful_equity".into(),
            lines: Vec::new(),
            pre_roll_probabilities: None,
            gap: None,
            gap_interval: None,
        }
    }

    fn choice(from: usize, to: usize) -> RolloutChoice {
        let mut board = crate::backgammon::initial_board();
        board[from] -= 1;
        board[to] += 1;
        RolloutChoice {
            notation: format!("{from}/{to}"),
            board: board.to_vec(),
            played: false,
        }
    }

    fn line(equity: f64, standard_error: f64, win: f64) -> TachiRolloutLine {
        TachiRolloutLine {
            equity,
            standard_error,
            probabilities: vec![win, 0.2, 0.01, 1. - win, 0.1, 0.0],
        }
    }

    #[test]
    fn a_tachiai_request_carries_the_saved_settings() {
        let checker = saved(RolloutSubject::Checker);
        let request = tachiai_request(&checker).unwrap();
        assert_eq!(request.match_id, checker.evaluation_match_id);
        assert_eq!(request.before, crate::backgammon::initial_board());
        assert_eq!(
            request.after.iter().map(|b| b.to_vec()).collect::<Vec<_>>(),
            [
                checker.choices[0].board.clone(),
                checker.choices[1].board.clone()
            ]
        );
        assert_eq!(
            (
                request.plies,
                request.trials,
                request.truncation,
                request.seed
            ),
            (2, 1296, Some(7), 9)
        );
        assert!(request.cubeful && !request.variance_reduction);
        let mut cubeless = checker.clone();
        cubeless.cube_enabled = false;
        cubeless.variance_reduction = true;
        cubeless.truncation_plies = None;
        let request = tachiai_request(&cubeless).unwrap();
        assert!(!request.cubeful && request.variance_reduction);
        assert_eq!(request.truncation, None);
        let cube = tachiai_request(&saved(RolloutSubject::Cube)).unwrap();
        assert!(cube.after.is_empty() && cube.cubeful);
        // Settings BGBlitz's rollouts do not have, and plays on other dice.
        for broken in [
            LocalRolloutResult {
                beaver: true,
                ..checker.clone()
            },
            LocalRolloutResult {
                bearoff_db: false,
                ..checker.clone()
            },
            LocalRolloutResult {
                variance_reduction: true,
                ..checker.clone()
            },
            LocalRolloutResult {
                stream_seeds: vec![9, 10],
                ..checker.clone()
            },
            LocalRolloutResult {
                choices: Vec::new(),
                ..checker.clone()
            },
            LocalRolloutResult {
                cube_enabled: false,
                ..saved(RolloutSubject::Cube)
            },
        ] {
            assert!(tachiai_request(&broken).is_err());
        }
    }

    #[test]
    fn tachiai_plays_get_the_interval_of_their_paired_difference() {
        let mut checker = saved(RolloutSubject::Checker);
        let output = TachiRolloutLines {
            trials: 1296,
            lines: vec![line(0.25, 0.07, 0.6), line(0.1, 0.08, 0.55)],
            gap_error: Some(0.01),
        };
        add_tachiai_lines(&mut checker, output.clone()).unwrap();
        assert_eq!(
            checker
                .lines
                .iter()
                .map(|l| (l.label.as_str(), l.board.clone(), l.trials, l.equity))
                .collect::<Vec<_>>(),
            [
                ("24/23", Some(checker.choices[0].board.clone()), 1296, 0.25),
                ("13/11", Some(checker.choices[1].board.clone()), 1296, 0.1),
            ]
        );
        assert_eq!(checker.lines[0].standard_error, Some(0.07));
        assert_eq!(
            checker.lines[1].probabilities,
            Some(output.lines[1].probabilities.clone())
        );
        let gap = checker.gap.unwrap();
        let [low, high] = checker.gap_interval.unwrap();
        assert!((gap - 0.15).abs() < 1e-12);
        // Far narrower than the lines' own errors would give.
        assert!((low - (gap - 0.0196)).abs() < 1e-12 && (high - (gap + 0.0196)).abs() < 1e-12);
        // A second run replaces the lines.
        add_tachiai_lines(&mut checker, output.clone()).unwrap();
        assert_eq!(checker.lines.len(), 2);
        let mut one = output;
        one.lines.pop();
        assert!(add_tachiai_lines(&mut checker, one).is_err());
    }

    #[test]
    fn a_tachiai_cube_decision_gains_the_pass_line() {
        let output = TachiRolloutLines {
            trials: 360,
            lines: vec![line(0.5, 0.02, 0.6), line(0.7, 0.05, 0.62)],
            gap_error: None,
        };
        let mut cube = saved(RolloutSubject::Cube);
        add_tachiai_lines(&mut cube, output.clone()).unwrap();
        let lines: Vec<_> = cube
            .lines
            .iter()
            .map(|l| (l.label.as_str(), l.trials, l.equity, l.standard_error))
            .collect();
        assert_eq!(
            lines,
            [
                ("no_double", 360, 0.5, Some(0.02)),
                ("double_take", 360, 0.7, Some(0.05)),
                ("double_pass", 0, 1., None),
            ]
        );
        assert_eq!(
            cube.pre_roll_probabilities,
            Some(output.lines[0].probabilities.clone())
        );
        assert!((cube.gap.unwrap() - 0.2).abs() < 1e-12);
        assert_eq!(cube.gap_interval, None);
        // The responder sees the doubler's lines from the other side.
        let mut response = saved(RolloutSubject::Cube);
        response.responder = true;
        add_tachiai_lines(&mut response, output).unwrap();
        assert_eq!(
            response.lines.iter().map(|l| l.equity).collect::<Vec<_>>(),
            [-0.5, -0.7, -1.]
        );
        assert_eq!(
            response.pre_roll_probabilities,
            Some(vec![0.4, 0.1, 0.0, 0.6, 0.2, 0.01])
        );
        assert!((response.gap.unwrap() - 0.3).abs() < 1e-12);
    }

    #[test]
    fn a_puretd_request_allows_cubeful_with_vr_and_rejects_beaver() {
        let mut checker = saved(RolloutSubject::Checker);
        checker.variance_reduction = true;
        let req = puretd_request(&checker).unwrap();
        assert!(req.cubeful && req.variance_reduction);
        assert_eq!(
            (req.plies, req.trials, req.truncation, req.seed),
            (2, 1296, Some(7), 9)
        );
        let mut cube = saved(RolloutSubject::Cube);
        cube.variance_reduction = true;
        let cube_req = puretd_request(&cube).unwrap();
        assert!(cube_req.after.is_empty() && cube_req.cubeful && cube_req.variance_reduction);
        for broken in [
            LocalRolloutResult {
                beaver: true,
                ..checker.clone()
            },
            LocalRolloutResult {
                bearoff_db: false,
                ..checker.clone()
            },
            LocalRolloutResult {
                stream_seeds: vec![9, 10],
                ..checker.clone()
            },
            LocalRolloutResult {
                cube_enabled: false,
                ..cube
            },
        ] {
            assert!(puretd_request(&broken).is_err());
        }
    }

    #[test]
    fn puretd_checker_and_cube_lines_map_paired_interval_and_responder_view() {
        let p_line = |equity, standard_error, win| PureTdRolloutLine {
            equity,
            standard_error,
            probabilities: vec![win, 0.2, 0.01, 1. - win, 0.1, 0.0],
        };
        let mut checker = saved(RolloutSubject::Checker);
        checker.variance_reduction = true;
        let output = PureTdRolloutLines {
            trials: 1296,
            lines: vec![p_line(0.25, 0.01, 0.6), p_line(0.1, 0.01, 0.55)],
            gap_error: Some(0.004),
        };
        add_puretd_lines(&mut checker, output).unwrap();
        let gap = checker.gap.unwrap();
        let [low, high] = checker.gap_interval.unwrap();
        assert!((gap - 0.15).abs() < 1e-12);
        assert!((low - (gap - 1.96 * 0.004)).abs() < 1e-12);
        assert!((high - (gap + 1.96 * 0.004)).abs() < 1e-12);

        let cube_output = PureTdRolloutLines {
            trials: 360,
            lines: vec![p_line(0.5, 0.01, 0.6), p_line(0.7, 0.02, 0.62)],
            gap_error: None,
        };
        let mut response = saved(RolloutSubject::Cube);
        response.responder = true;
        add_puretd_lines(&mut response, cube_output).unwrap();
        assert_eq!(
            response.lines.iter().map(|l| l.equity).collect::<Vec<_>>(),
            [-0.5, -0.7, -1.]
        );
        assert_eq!(
            response.pre_roll_probabilities,
            Some(vec![0.4, 0.1, 0.0, 0.6, 0.2, 0.01])
        );
        assert!((response.gap.unwrap() - 0.3).abs() < 1e-12);
    }

    #[test]
    fn plays_on_the_same_dice_get_no_interval_from_their_own_errors() {
        let line = |equity| RolloutLine {
            label: String::new(),
            board: None,
            trials: 36,
            equity,
            standard_error: Some(0.01),
            probabilities: None,
        };
        let mut result = saved(RolloutSubject::Checker);
        result.lines = vec![line(0.25), line(0.1)];
        result.set_gap();
        assert!((result.gap.unwrap() - 0.15).abs() < 1e-12);
        assert_eq!(result.gap_interval, None);
        result.stream_seeds = vec![9, 10];
        result.set_gap();
        assert!(result.gap_interval.is_some());
    }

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
