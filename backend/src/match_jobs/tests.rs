use super::*;
use crate::{engine::Engine, import, jobs, store};


fn rating_summary() -> MatchAnalysisSummary {
    MatchAnalysisSummary {
        engine: "GNU Backgammon test".into(),
        plies: 1,
        total_games: 2,
        completed_games: 0,
        total_moves: 0,
        analyzed_moves: 0,
        players: [
            PlayerAnalysisSummary::default(),
            PlayerAnalysisSummary {
                player: 1,
                ..Default::default()
            },
        ],
        performance_rating: None,
    }
}

fn rated_game(loss: [f64; 2], checker: [i32; 2], cube: [i32; 2]) -> AnalyzedGame {
    AnalyzedGame {
        cube_enabled: true,
        engine: "GNU Backgammon test".into(),
        game_no: 1,
        decisions: Vec::new(),
        statistics: Some(std::array::from_fn(|p| {
            crate::match_analysis::NativePlayerStatistics {
                total_checker_moves: checker[p],
                total_cube_decisions: cube[p],
                unforced_checker_moves: checker[p],
                close_cube_decisions: cube[p],
                normalized_equity_loss: loss[p],
            }
        })),
    }
}

#[test]
fn performance_rating_weights_native_decisions_and_keeps_zero_denominator_null() {
    let mut summary = rating_summary();
    accumulate_performance_rating(&mut summary, &rated_game([0.04, 0.0], [1, 0], [0, 0]));
    let first = summary.performance_rating.as_ref().unwrap();
    assert_eq!(first.players[0].value, Some(20.0));
    assert_eq!(first.players[1].value, None);
    summary.completed_games = 1;
    // A persisted checkpoint must retain native sums and counts, not an average PR.
    let mut summary: MatchAnalysisSummary =
        serde_json::from_value(serde_json::to_value(summary).unwrap()).unwrap();
    assert!(
        crate::match_analysis::match_performance_rating(&serde_json::to_value(&summary).unwrap())
            .is_none()
    );
    accumulate_performance_rating(&mut summary, &rated_game([0.06, 0.03], [8, 0], [1, 2]));
    summary.completed_games = 2;
    let complete =
        crate::match_analysis::match_performance_rating(&serde_json::to_value(&summary).unwrap())
            .unwrap();
    assert_eq!(complete.games, 2);
    assert_eq!(complete.players[0].value, Some(5.0));
    assert_eq!(complete.players[0].unforced_checker_moves, 9);
    assert_eq!(complete.players[0].close_cube_decisions, 1);
    assert_eq!(complete.players[1].value, Some(7.5));
}

#[test]
fn performance_rating_never_fills_legacy_or_missing_checkpoint_statistics() {
    let mut legacy = serde_json::to_value(rating_summary()).unwrap();
    legacy.as_object_mut().unwrap().remove("performance_rating");
    legacy["completed_games"] = json!(1);
    legacy["players"][0]["checker_equity_loss"] = json!(12.0);
    let mut legacy: MatchAnalysisSummary = serde_json::from_value(legacy).unwrap();
    accumulate_performance_rating(&mut legacy, &rated_game([0.0, 0.0], [2, 2], [0, 0]));
    assert!(legacy.performance_rating.is_none());

    let mut summary = rating_summary();
    accumulate_performance_rating(&mut summary, &rated_game([0.0, 0.0], [1, 1], [0, 0]));
    summary.completed_games = 1;
    let mut missing = rated_game([0.0, 0.0], [1, 1], [0, 0]);
    missing.statistics = None;
    accumulate_performance_rating(&mut summary, &missing);
    assert!(summary.performance_rating.is_none());
    summary.completed_games = 2;
    accumulate_performance_rating(&mut summary, &rated_game([0.0, 0.0], [1, 1], [0, 0]));
    assert!(summary.performance_rating.is_none());
}

#[test]
fn performance_rating_helper_requires_complete_consistent_evaluation() {
    let mut summary = rating_summary();
    summary.total_games = 1;
    accumulate_performance_rating(&mut summary, &rated_game([0.0, 0.0], [0, 0], [0, 0]));
    summary.completed_games = 1;
    let valid = serde_json::to_value(summary).unwrap();
    let rating = crate::match_analysis::match_performance_rating(&valid).unwrap();
    assert!(rating.players.iter().all(|p| p.value.is_none()));
    for (pointer, value) in [
        ("/completed_games", json!(0)),
        ("/analyzed_moves", json!(1)),
        ("/players/0/unavailable", json!(1)),
        ("/performance_rating/games", json!(0)),
        ("/performance_rating/method", json!("xg")),
        ("/performance_rating/profile", json!("unknown")),
        ("/performance_rating/players/0/value", json!(0.0)),
        (
            "/performance_rating/players/0/unforced_checker_moves",
            json!(-1),
        ),
    ] {
        let mut invalid = valid.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        assert!(
            crate::match_analysis::match_performance_rating(&invalid).is_none(),
            "{invalid}"
        );
    }
}



