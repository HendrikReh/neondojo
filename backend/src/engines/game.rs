use super::{
    NeonGammonEngine,
    neongammon::{CheckerScope, CubeScope},
    process::CubeRequest,
    replay::{PreparedGame, PreparedMatch},
};
use crate::engine::CubeEquities;
use crate::import::sgf::SourceMove;
use crate::match_analysis::{
    AnalyzedGame, Decision, decision, evaluated_cube_decision_with_cash, requires_cube_analysis,
};
use anyhow::{Context, Result, ensure};
use std::time::Duration;

pub(crate) const GAME_TIMEOUT: Duration = Duration::from_secs(600);

/// The index of the played move among `plays` (best first). On an exact tie
/// with the best, the played move ranks first, so that `decision.best` and the
/// first candidate agree with the player's move.
pub(super) fn promote_tied_played<T>(
    plays: &mut [T],
    is_played: impl Fn(&T) -> bool,
    equity: impl Fn(&T) -> f64,
) -> Option<usize> {
    let played = plays.iter().position(is_played)?;
    if played > 0 && equity(&plays[played]) == equity(&plays[0]) {
        plays[..=played].rotate_right(1);
        return Some(0);
    }
    Some(played)
}

/// The recorded checker play graded by its `(played, best)` equities; a play
/// that leaves the board unchanged is forced and stays ungraded.
pub(super) fn checker_decision(event: &SourceMove, best: &str, equities: (f64, f64)) -> Decision {
    let forced = event.board == event.after_board;
    let mut result = decision(
        event.player,
        "checker",
        &event.notation,
        best,
        (!forced).then_some(equities),
    );
    result.checker_no = event.checker_ply;
    result.dice = Some(event.dice);
    result
}

/// The cube action `event` records: a checker play implies no double.
pub(super) fn cube_action(event: &SourceMove) -> String {
    if event.kind == "checker" {
        "no double".into()
    } else {
        event.notation.to_ascii_lowercase()
    }
}

/// The recorded cube action graded by `cube`, which is from the doubler's
/// view. The answer to a double takes the responder's view.
pub(super) fn cube_decision(event: &SourceMove, cube: &CubeEquities) -> Result<Decision> {
    let played = cube_action(event);
    let response = matches!(played.as_str(), "take" | "drop");
    let sign = if response { -1.0 } else { 1.0 };
    let mut result = evaluated_cube_decision_with_cash(
        event.player,
        &played,
        sign * cube.no_double,
        sign * cube.take,
        sign * cube.pass,
        if response { None } else { cube.jacoby_cash },
    )?;
    if let Some(evaluation) = &mut result.cube_evaluation {
        evaluation.probabilities = if response {
            cube.probabilities.map(crate::engine::flip_probabilities)
        } else {
            cube.probabilities
        };
    }
    if event.kind == "checker" {
        result.checker_no = event.checker_ply;
    }
    Ok(result)
}

impl NeonGammonEngine {
    pub async fn analyze_game(&self, sgf: &str, game_no: i32, plies: i32) -> Result<AnalyzedGame> {
        self.analyze_game_with_limit(sgf, game_no, plies, Some(GAME_TIMEOUT))
            .await
    }

    pub async fn analyze_game_with_limit(
        &self,
        sgf: &str,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        let replay = PreparedMatch::prepare(sgf.to_owned()).await?;
        self.analyze_prepared_game(&replay, game_no, plies, limit)
            .await
    }

    pub(crate) async fn analyze_prepared_game(
        &self,
        replay: &PreparedMatch,
        game_no: i32,
        plies: i32,
        limit: Option<Duration>,
    ) -> Result<AnalyzedGame> {
        self.check_depth(plies)?;
        let game = replay.game(game_no)?;
        let cubeless_engine;
        let evaluator = if game.cube_rule.native_cube_enabled()? {
            ensure!(
                !self.snapshot.cubeless,
                "Cubeless profile cannot analyze a cube-enabled game"
            );
            self
        } else {
            cubeless_engine = self.for_cubeless_checker(game.supports_cubeless_money())?;
            &cubeless_engine
        };
        crate::engine::with_shared_access(async {
            let work = async {
                let mut batch = super::process::VerifiedBatch::begin(&evaluator.snapshot).await?;
                let game = evaluator.game(game, Some(&mut batch)).await?;
                // Provisional decisions never leave this scope or reach persistence
                // until the final package/RECORD/model verification succeeds.
                batch.finish().await?;
                Ok(game)
            };
            match limit {
                Some(limit) => tokio::time::timeout(limit, work)
                    .await
                    .context("NeonGammon game analysis timed out; active worker terminated")?,
                None => work.await,
            }
        })
        .await
    }

    async fn game(
        &self,
        game: &PreparedGame,
        mut batch: Option<&mut super::process::VerifiedBatch<'_>>,
    ) -> Result<AnalyzedGame> {
        let cube_enabled = game.cube_rule.native_cube_enabled()?;
        // Record the SGF decision order while collecting independent engine rows.
        let mut order = Vec::new();
        let mut checkers = Vec::new();
        let mut checker_players = Vec::new();
        let mut cubes = Vec::new();
        for event in &game.events {
            if event.kind == "resign" {
                continue;
            }
            let checker = event.kind == "checker";
            let needs_cube = if checker {
                requires_cube_analysis(game.position(event)?)?
            } else {
                ensure!(cube_enabled, "Unexpected cube action in cubeless game");
                true
            };
            if needs_cube {
                let ctx = self.cube_context(&event.match_id)?;
                let board = ctx.board(&event.position_id, &event.match_id)?;
                cubes.push(CubeRequest {
                    board,
                    context: ctx,
                    scope: CubeScope::Evaluation,
                });
                order.push((event, None));
            }
            if checker {
                let after = event
                    .after_board
                    .as_slice()
                    .try_into()
                    .context("Invalid played board")?;
                let (row, player) = Self::checker_request(
                    &event.position_id,
                    &event.match_id,
                    None,
                    CheckerScope::Played(after),
                )?;
                checkers.push(row);
                checker_players.push(player);
                order.push((event, Some(after)));
            }
        }
        ensure!(
            checkers.len() == game.positions.len(),
            "Incomplete NeonGammon game coverage"
        );
        let mut checker_results = self
            .evaluate_checker_rows(&checkers, batch.as_deref_mut())
            .await?
            .into_iter()
            .zip(checker_players);
        let mut cube_results = self.evaluate_cube_rows(&cubes, batch).await?.into_iter();
        let mut decisions = Vec::with_capacity(order.len());
        for (event, checker) in order {
            if let Some(after) = checker {
                let (row, player) = checker_results
                    .next()
                    .context("Missing NeonGammon checker row")?;
                let mut candidates = Self::absolute_candidates(row, player)?;
                let played = promote_tied_played(
                    &mut candidates,
                    |candidate| candidate.board == after,
                    |candidate| candidate.equity,
                )
                .context("NeonGammon omitted played checker move")?;
                let best = &candidates[0];
                let equities = (candidates[played].equity, best.equity);
                let mut result = checker_decision(event, &best.notation, equities);
                if result.played_equity.is_some() {
                    result.checker_candidates = self.ranked_candidates(candidates);
                }
                decisions.push(result);
            } else {
                let cube = cube_results.next().context("Missing NeonGammon cube row")?;
                decisions.push(cube_decision(event, &cube.into())?);
            }
        }
        game.analyzed(self.version.clone(), decisions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn response_uses_negated_original_offer_units() {
        use crate::match_analysis::evaluated_cube_decision;
        let take = evaluated_cube_decision(1, "take", -1.0, -2.0, -1.0).unwrap();
        assert_eq!(take.best, "drop");
        assert_eq!(take.played_equity, Some(-2.0));
        assert_eq!(take.equity_loss, 1.0);
        let drop = evaluated_cube_decision(1, "drop", -1.0, -2.0, -1.0).unwrap();
        assert_eq!(drop.equity_loss, 0.0);
    }

    #[test]
    fn exact_zero_loss_tie_prefers_played_candidate_as_best() {
        let mut hit = [0; 26];
        hit[1] = 1;
        let mut bearoff = [0; 26];
        bearoff[2] = 1;
        let mut weaker = [0; 26];
        weaker[3] = 1;
        let make = |board, notation: &str, equity| super::super::NeonGammonCheckerCandidate {
            board,
            notation: notation.into(),
            equity,
            probabilities: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        };
        let promote = |plays: &mut [super::super::NeonGammonCheckerCandidate], after| {
            promote_tied_played(plays, |play| play.board == after, |play| play.equity)
        };

        let mut tied = vec![
            make(hit, "3/1* 1/off", 1.0),
            make(bearoff, "3/off", 1.0),
            make(weaker, "3/2 2/1", 0.8),
        ];
        assert_eq!(promote(&mut tied, bearoff), Some(0));
        assert_eq!(tied[0].notation, "3/off");
        assert_eq!(tied[1].notation, "3/1* 1/off");
        assert_eq!(tied[2].notation, "3/2 2/1");

        // A strictly lower equity played move must never displace the best candidate.
        let mut untied = vec![
            make(hit, "3/1* 1/off", 1.0),
            make(bearoff, "3/off", 1.0),
            make(weaker, "3/2 2/1", 0.8),
        ];
        assert_eq!(promote(&mut untied, weaker), Some(2));
        assert_eq!(untied[0].notation, "3/1* 1/off");
        assert_eq!(untied[2].notation, "3/2 2/1");
    }

    #[tokio::test]
    #[ignore = "requires locked native NeonGammon; no database"]
    async fn native_opening_analysis_retains_all_ranked_checker_candidates() {
        // Stage 13 (6.0.0) searches the 1-ply filter survivors (plus the played
        // move) at full depth at 2–4 ply and drops lower-ply entries.
        for plies in [2, 4] {
            let profile = NeonGammonEngine::probe(plies, 4).await.unwrap();
            let engine = NeonGammonEngine::new(profile).unwrap();
            let game = engine
                .analyze_game("(;GM[6]MI[length:21];B[63lolr])", 1, plies)
                .await
                .unwrap();
            let decision = &game.decisions[0];
            let candidates = &decision.checker_candidates;
            assert!(
                (2..=6).contains(&candidates.len()),
                "{plies}-ply: got {} candidates",
                candidates.len()
            );
            assert_eq!(candidates[0].notation, decision.best);
            assert_eq!(Some(candidates[0].equity), decision.best_equity);
            assert!(
                candidates
                    .iter()
                    .any(|candidate| Some(candidate.equity) == decision.played_equity)
            );
            assert!(
                candidates
                    .iter()
                    .all(|candidate| candidate.plies == Some(plies)
                        && candidate.probabilities.len() == 6)
            );
        }
    }

    fn assert_json_approx_eq(
        left: &serde_json::Value,
        right: &serde_json::Value,
        eps: f64,
        path: &str,
    ) {
        match (left, right) {
            (serde_json::Value::Number(a), serde_json::Value::Number(b)) => {
                if let (Some(fa), Some(fb)) = (a.as_f64(), b.as_f64()) {
                    assert!(
                        (fa - fb).abs() <= eps,
                        "{path}: numeric mismatch {fa} vs {fb} (diff {})",
                        (fa - fb).abs()
                    );
                } else {
                    assert_eq!(a, b, "{path}");
                }
            }
            (serde_json::Value::Array(a), serde_json::Value::Array(b)) => {
                assert_eq!(a.len(), b.len(), "{path}: array len mismatch");
                for (i, (va, vb)) in a.iter().zip(b.iter()).enumerate() {
                    assert_json_approx_eq(va, vb, eps, &format!("{path}[{i}]"));
                }
            }
            (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
                assert_eq!(a.len(), b.len(), "{path}: object len mismatch");
                for (k, va) in a {
                    let vb = b.get(k).unwrap_or_else(|| panic!("{path}.{k} missing"));
                    assert_json_approx_eq(va, vb, eps, &format!("{path}.{k}"));
                }
            }
            _ => assert_eq!(left, right, "{path}"),
        }
    }

    #[tokio::test]
    #[ignore = "requires locked native NeonGammon; compares all WC2014 decisions; no database"]
    async fn native_atomic_games_match_individual_requests() {
        let engine = NeonGammonEngine::new(NeonGammonEngine::probe(2, 4).await.unwrap()).unwrap();
        let source = crate::benchmarks::REFERENCE_SGF;
        let replay = PreparedMatch::parse(source).unwrap();
        let mut checkers = 0;
        let mut cubes = 0;
        for game_no in 1..=10 {
            // Same authoritative game mapping, but the established ordinary
            // transport verifies each request before and after evaluation.
            // Stage 13's lock-free multi-threaded 2-ply endpoint memo can
            // produce 1-ULP float32 (~1e-7) differences across thread scheduling.
            let individual = engine
                .game(replay.game(game_no).unwrap(), None)
                .await
                .unwrap();
            let atomic = engine
                .analyze_prepared_game(&replay, game_no, 2, Some(GAME_TIMEOUT))
                .await
                .unwrap();
            assert_json_approx_eq(
                &serde_json::to_value(&individual).unwrap(),
                &serde_json::to_value(&atomic).unwrap(),
                1e-6,
                &format!("game {game_no}"),
            );
            checkers += atomic
                .decisions
                .iter()
                .filter(|d| d.kind == "checker")
                .count();
            cubes += atomic.decisions.iter().filter(|d| d.kind == "cube").count();
        }
        assert_eq!((checkers, cubes), (460, 278));
    }
}
