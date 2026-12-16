use super::*;

#[tokio::test]
#[ignore = "requires NeonGammon assets"]
async fn standalone_rating_reaches_match_library_and_player_history_without_gnubg() -> Result<()> {
    use crate::library::test_support::{MISSING_GNUBG, OnLibrary};
    let workers = crate::engines::hold_workers().await;
    let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let facade = &app.facade;
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/user-guide/first-game.sgf");
    let id = facade.import_match_path(&path, None).await?.r#match.id;
    for game_no in [Some(1), None] {
        let job = facade
            .create_match_analysis(
                id,
                crate::api::MatchAnalysisRequest {
                    game_no,
                    engine_id: Some(crate::api::MatchAnalysisEngine::NeonGammonNative),
                    plies: Some(1),
                },
            )
            .await?;
        assert!(Box::pin(crate::jobs::run_one(facade.state())).await?);
        assert_eq!(facade.get_job(job.id).await?.status, "completed");
        facade
            .select_displayed_analysis(id, Some(format!("job:{}", job.id)))
            .await?;
        let row = facade
            .search_matches(Default::default())
            .await?
            .items
            .pop()
            .unwrap();
        let white = facade
            .get_player_summary(row.white_player_id.unwrap())
            .await?;
        if game_no.is_some() {
            assert!(row.white_pr.is_none() && row.black_pr.is_none());
            assert!(white.rating_history.is_empty());
        } else {
            assert_eq!(row.pr_method.as_deref(), Some("neondojo_emg_500_v1"));
            assert!(row.black_pr.is_some());
            assert_eq!(white.rating_history.len(), 1);
            assert_eq!(white.rating_history[0].decisions, 2);
            assert_eq!(row.white_pr, Some(white.rating_history[0].value));
            assert_eq!(
                row.pr_profile.as_ref(),
                Some(&white.rating_history[0].profile)
            );
            // Switching reporting methods must propagate through all three
            // surfaces without invoking an engine or replacing its result.
            use crate::configuration::{PrMethod, UpdateConfiguration};
            let before = facade.get_job(job.id).await?.result;
            for (method, label) in [
                (PrMethod::Xg, "neondojo_xg_v1"),
                (PrMethod::Classic, "neondojo_emg_500_v1"),
            ] {
                let state = facade.get_configuration().await?;
                let mut configuration = state.current_configuration;
                configuration.analysis.pr_method = method;
                facade
                    .save_configuration(UpdateConfiguration {
                        expected_revision: state.revision,
                        configuration,
                    })
                    .await?;
                let item = facade
                    .search_matches(Default::default())
                    .await?
                    .items
                    .pop()
                    .unwrap();
                assert_eq!(item.pr_method.as_deref(), Some(label));
                let player = facade
                    .get_player_summary(item.white_player_id.unwrap())
                    .await?;
                let stats = facade.get_match_statistics(id, Default::default()).await?;
                let rating = stats.summary.unwrap().performance_rating.unwrap();
                assert_eq!(rating.method, label);
                assert_eq!(rating.players[0].value, item.white_pr);
                assert_eq!(player.rating_history[0].profile, rating.profile);
                assert_eq!(Some(player.rating_history[0].value), item.white_pr);
                assert_eq!(
                    stats.games[0]
                        .summary
                        .as_ref()
                        .unwrap()
                        .performance_rating
                        .as_ref()
                        .unwrap()
                        .method,
                    label
                );
                assert_eq!(facade.get_job(job.id).await?.result, before);
            }
        }
    }
    app.close().await;
    workers.release().await;
    Ok(())
}

fn accumulate_gnubg(summary: &mut MatchAnalysisSummary, game: &AnalyzedGame) {
    accumulate_performance_rating(summary, game, RatingMethod::Gnubg, &game.engine)
}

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
        xg_counts_v1: None,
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
fn standalone_rating_profiles_keep_native_results_separate_from_gnubg() {
    let mut summary = rating_summary();
    summary.total_games = 1;
    summary.engine = "PureTD (test)".into();
    summary.plies = 4;
    let mut game = rated_game([0.04, 0.02], [1, 0], [1, 1]);
    game.engine = summary.engine.clone();
    accumulate_performance_rating(&mut summary, &game, RatingMethod::NeonDojo, &game.engine);
    summary.completed_games = 1;
    let result = serde_json::to_value(summary).unwrap();
    let rating = crate::match_analysis::match_performance_rating(&result).unwrap();
    assert_eq!(rating.method, "neondojo_emg_500_v1");
    assert_eq!(rating.players[0].value, Some(10.0));
    assert!(rating.profile.contains("3-ply checker"));
    let mut wrong = result.clone();
    wrong["performance_rating"]["method"] = json!("gnubg_emg_500_v1");
    assert!(crate::match_analysis::match_performance_rating(&wrong).is_none());
}

#[test]
fn performance_rating_weights_native_decisions_and_keeps_zero_denominator_null() {
    let mut summary = rating_summary();
    accumulate_gnubg(&mut summary, &rated_game([0.04, 0.0], [1, 0], [0, 0]));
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
    accumulate_gnubg(&mut summary, &rated_game([0.06, 0.03], [8, 0], [1, 2]));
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
    accumulate_gnubg(&mut legacy, &rated_game([0.0, 0.0], [2, 2], [0, 0]));
    assert!(legacy.performance_rating.is_none());

    let mut summary = rating_summary();
    accumulate_gnubg(&mut summary, &rated_game([0.0, 0.0], [1, 1], [0, 0]));
    summary.completed_games = 1;
    let mut missing = rated_game([0.0, 0.0], [1, 1], [0, 0]);
    missing.statistics = None;
    accumulate_gnubg(&mut summary, &missing);
    assert!(summary.performance_rating.is_none());
    summary.completed_games = 2;
    accumulate_gnubg(&mut summary, &rated_game([0.0, 0.0], [1, 1], [0, 0]));
    assert!(summary.performance_rating.is_none());
}

#[test]
fn performance_rating_helper_requires_complete_consistent_evaluation() {
    let mut summary = rating_summary();
    summary.total_games = 1;
    accumulate_gnubg(&mut summary, &rated_game([0.0, 0.0], [0, 0], [0, 0]));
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
