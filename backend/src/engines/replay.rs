//! The immutable replay shared by every game checkpoint of an in-process engine.
use crate::import::{
    ImportedPosition,
    sgf::{SourceMove, parse_sgf_events},
};
use crate::match_analysis::{
    AnalyzedGame, Decision, NativePlayerStatistics, close_cube, evaluated_equities,
    requires_cube_analysis,
};
use anyhow::{Context, Result, ensure};

pub(crate) enum MatchEvaluator<'a> {
    Gnubg(&'a crate::engine::Engine, String),
    NeonGammon(&'a super::NeonGammonEngine, PreparedMatch),
    TachiAi(&'a super::TachiEngine, PreparedMatch),
    PureTd(&'a super::PureTdEngine, PreparedMatch),
}

impl<'a> MatchEvaluator<'a> {
    pub(crate) async fn prepare(engine: &'a super::AnalysisEngine, source: String) -> Result<Self> {
        Ok(match engine {
            super::AnalysisEngine::Gnubg(engine) => Self::Gnubg(engine, source),
            super::AnalysisEngine::NeonGammon(engine) => {
                let replay =
                    tokio::task::spawn_blocking(move || PreparedMatch::parse(&source)).await??;
                Self::NeonGammon(engine, replay)
            }
            super::AnalysisEngine::TachiAi(engine) => {
                let replay =
                    tokio::task::spawn_blocking(move || PreparedMatch::parse(&source)).await??;
                Self::TachiAi(engine, replay)
            }
            super::AnalysisEngine::PureTd(engine) => {
                let replay =
                    tokio::task::spawn_blocking(move || PreparedMatch::parse(&source)).await??;
                Self::PureTd(engine, replay)
            }
        })
    }

    pub(crate) async fn analyze_game(
        &self,
        game_no: i32,
        plies: i32,
        timeout: Option<std::time::Duration>,
    ) -> Result<crate::match_analysis::AnalyzedGame> {
        match self {
            Self::Gnubg(engine, source) => {
                engine
                    .analyze_game_with_limit(source, game_no, plies, timeout)
                    .await
            }
            Self::NeonGammon(engine, replay) => {
                engine
                    .analyze_prepared_game(replay, game_no, plies, timeout)
                    .await
            }
            Self::TachiAi(engine, replay) => {
                engine
                    .analyze_prepared_game(replay, game_no, plies, timeout)
                    .await
            }
            Self::PureTd(engine, replay) => {
                engine
                    .analyze_prepared_game(replay, game_no, plies, timeout)
                    .await
            }
        }
    }
}

pub(crate) struct PreparedMatch(Vec<PreparedGame>);

pub(super) struct PreparedGame {
    pub(super) game_no: i32,
    pub(super) cube_rule: crate::import::EvaluationCubeRule,
    cubeless_money: bool,
    pub(super) positions: Vec<ImportedPosition>,
    pub(super) events: Vec<SourceMove>,
    /// Counts from the source, before each engine's search filters candidates.
    counts: [NativePlayerStatistics; 2],
}

impl PreparedMatch {
    pub(crate) fn parse(source: &str) -> Result<Self> {
        let (imported, contexts, moves) = parse_sgf_events(source)?;
        let mut games: Vec<_> = imported
            .games
            .iter()
            .zip(contexts)
            .map(|(game, context)| PreparedGame {
                game_no: game.game_no,
                cube_rule: context.evaluation_cube_rule(imported.max_cube_value),
                cubeless_money: context.length == 0 && !context.jacoby,
                positions: Vec::new(),
                events: Vec::new(),
                counts: Default::default(),
            })
            .collect();
        for position in imported.positions {
            let game = &mut games[(position.game_no - 1) as usize];
            let count = &mut game.counts[position.player as usize];
            count.total_checker_moves += 1;
            count.total_cube_decisions += i32::from(requires_cube_analysis(&position)?);
            game.positions.push(position);
        }
        for event in moves {
            let game = &mut games[(event.game_no - 1) as usize];
            let count = &mut game.counts[event.player as usize];
            match event.kind {
                "checker" if event.board != event.after_board => {
                    // Two dice orders can produce the same end board. Only a
                    // different legal result makes the recorded play a choice.
                    let board = event
                        .board
                        .as_slice()
                        .try_into()
                        .context("Invalid source board")?;
                    let paths = crate::backgammon::checker_paths(board, event.player, event.dice)?;
                    count.unforced_checker_moves += i32::from(
                        paths
                            .iter()
                            .any(|path| path.board.as_slice() != event.after_board),
                    );
                }
                "cube" => count.total_cube_decisions += 1,
                _ => {}
            }
            game.events.push(event);
        }
        Ok(Self(games))
    }

    pub(super) fn game(&self, number: i32) -> Result<&PreparedGame> {
        let index = usize::try_from(number).ok().and_then(|n| n.checked_sub(1));
        index
            .and_then(|i| self.0.get(i))
            .context("Game number outside match")
    }
}

impl PreparedGame {
    pub(super) fn analyzed(
        &self,
        engine: String,
        mut decisions: Vec<Decision>,
    ) -> Result<AnalyzedGame> {
        for (index, decision) in decisions.iter_mut().enumerate() {
            decision.decision_no = i32::try_from(index + 1)?;
        }
        Ok(AnalyzedGame {
            cube_enabled: self.cube_rule.native_cube_enabled()?,
            engine,
            game_no: self.game_no,
            statistics: self.statistics(&decisions),
            decisions,
        })
    }

    fn statistics(&self, decisions: &[Decision]) -> Option<[NativePlayerStatistics; 2]> {
        let mut stats = self.counts.clone();
        let mut seen = [[0_i32; 2]; 2];
        for decision in decisions {
            let player = decision.player as usize;
            let totals = stats.get_mut(player)?;
            match decision.kind.as_str() {
                "checker" => {
                    seen[player][0] += 1;
                    if decision.evaluation_status == "forced" && decision.equity_loss == 0.0 {
                        continue;
                    }
                    evaluated_equities(decision)?;
                }
                "cube" => {
                    seen[player][1] += 1;
                    let (_, optimal) = evaluated_equities(decision)?;
                    let cube = decision.cube_evaluation.as_ref()?;
                    if decision.played != "no double" || close_cube(optimal, cube.double_take) {
                        totals.close_cube_decisions += 1;
                    }
                }
                _ => return None,
            }
            totals.normalized_equity_loss += decision.equity_loss;
        }
        stats
            .iter()
            .zip(seen)
            .all(|(p, counts)| counts == [p.total_checker_moves, p.total_cube_decisions])
            .then_some(stats)
    }

    pub(super) fn supports_cubeless_money(&self) -> bool {
        self.cubeless_money
    }

    pub(super) fn position(&self, event: &SourceMove) -> Result<&ImportedPosition> {
        let ply = event.checker_ply.context("Missing checker ply")?;
        let position = usize::try_from(ply)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| self.positions.get(i))
            .context("Missing imported checker context")?;
        ensure!(
            position.ply == ply && event.game_no == self.game_no,
            "Mismatched checker context"
        );
        Ok(position)
    }
}

#[cfg(test)]
mod recorded_cube;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_rating_ignores_forced_and_equivalent_checker_paths() {
        for (setup, notation, pass) in [
            ("AW[c]AB[x]PL[W];W[52cz]", "3/off", false),
            ("AW[y]AB[s][s]PL[W];W[66]", "Cannot move", true),
        ] {
            let replay =
                PreparedMatch::parse(&format!("(;GM[6]RU[NoCube]AE[a:y]{setup})")).unwrap();
            let game = replay.game(1).unwrap();
            let d = crate::match_analysis::decision(
                0,
                "checker",
                notation,
                notation,
                (!pass).then_some((0.3, 0.3)),
            );
            let stats = game.statistics(&[d]).unwrap();
            assert_eq!(stats[0].total_checker_moves, 1);
            assert_eq!(stats[0].unforced_checker_moves, 0);
            assert_eq!(stats[0].total_cube_decisions, 0);
        }
    }

    #[test]
    fn standalone_rating_distinguishes_close_no_doubles_and_rejects_partial_games() {
        use crate::match_analysis::{decision, evaluated_cube_decision, unavailable_decision};
        let replay = PreparedMatch::parse("(;GM[6]MI[length:7];W[31hefe];B[42qusu])").unwrap();
        let game = replay.game(1).unwrap();
        let mut decisions = [
            decision(0, "checker", "8/5 6/5", "8/5 6/5", Some((0.3, 0.3))),
            evaluated_cube_decision(1, "no double", 0.5, 0.0, 1.0).unwrap(),
            decision(1, "checker", "8/4 6/4", "8/4 6/4", Some((0.1, 0.1))),
        ];
        let stats = game.statistics(&decisions).unwrap();
        assert_eq!(stats[0].unforced_checker_moves, 1);
        assert_eq!(stats[1].unforced_checker_moves, 1);
        assert_eq!(stats[1].close_cube_decisions, 0);
        decisions[1] = evaluated_cube_decision(1, "no double", 0.5, 0.4, 1.0).unwrap();
        assert_eq!(
            game.statistics(&decisions).unwrap()[1].close_cube_decisions,
            1
        );
        assert!(game.statistics(&decisions[..2]).is_none());
        decisions[1] = unavailable_decision(1, "cube", "no double");
        assert!(game.statistics(&decisions).is_none());
    }

    #[tokio::test]
    #[ignore = "requires NeonGammon, PureTD and BGBlitz assets"]
    async fn standalone_rating_counts_checker_offer_and_response_across_engines() {
        use crate::engines::{
            AnalysisEngine, NeonGammonEngine, PureTdEngine, PureTdSnapshot, TachiEngine,
            TachiSnapshot,
        };
        let workers = crate::engines::hold_workers().await;
        let engines = [
            AnalysisEngine::NeonGammon(
                NeonGammonEngine::new(NeonGammonEngine::probe(1, 2).await.unwrap()).unwrap(),
            ),
            AnalysisEngine::PureTd(PureTdEngine::new(PureTdSnapshot::probe(2).await.unwrap())),
            AnalysisEngine::TachiAi(TachiEngine::new(TachiSnapshot::probe(2).await.unwrap())),
        ];
        let sgf = include_str!("../../../docs/user-guide/first-game.sgf");
        for engine in engines {
            let game = engine.analyze_game(sgf, 1, 1).await.unwrap();
            let [white, black] = game.statistics.expect("complete game needs PR statistics");
            assert_eq!(white.unforced_checker_moves, 1);
            assert_eq!(white.close_cube_decisions, 1);
            assert_eq!(black.unforced_checker_moves, 0);
            assert_eq!(black.close_cube_decisions, 1);
            assert_eq!(
                white.normalized_equity_loss,
                game.decisions[0].equity_loss + game.decisions[2].equity_loss
            );
            assert_eq!(black.normalized_equity_loss, game.decisions[1].equity_loss);
        }
        workers.release().await;
    }

    #[test]
    fn wc2014_replay_indexes_every_checker_and_retains_event_order() {
        let replay = PreparedMatch::parse(crate::benchmarks::REFERENCE_SGF).unwrap();
        let mut lookups = 0;
        for game_no in 1..=10 {
            let game = replay.game(game_no).unwrap();
            for (index, event) in game.events.iter().enumerate() {
                assert_eq!(event.move_no as usize, index + 1);
                if event.kind == "checker" {
                    let position = game.position(event).unwrap();
                    assert_eq!(
                        (&position.position_id, &position.match_id),
                        (&event.position_id, &event.match_id)
                    );
                    lookups += 1;
                }
            }
        }
        assert_eq!(lookups, 460);
        assert!(replay.game(0).is_err());
        assert!(replay.game(11).is_err());
    }
}

#[cfg(test)]
#[tokio::test]
#[ignore = "requires a locked NeonGammon installation"]
async fn native_neongammon_nocube_checker_game() {
    let engine =
        super::NeonGammonEngine::new(super::NeonGammonEngine::probe(1, 2).await.unwrap()).unwrap();
    for (rule, expected_cubes) in [("RU[NoCube]", 0), ("", 1)] {
        let source = format!("(;GM[6]MI[length:0]{rule};W[31hefe];B[42qusu])");
        let result = engine.analyze_game(&source, 1, 1).await.unwrap();
        assert_eq!(
            result
                .decisions
                .iter()
                .filter(|d| d.kind == "checker")
                .count(),
            2
        );
        assert_eq!(
            result.decisions.iter().filter(|d| d.kind == "cube").count(),
            expected_cubes
        );
    }
}
