use neondojo::engines::{SUPPORTED_SAGE_PACKAGE_VERSIONS, SageEngine, SageSnapshot};

fn snapshot() -> SageSnapshot {
    SageSnapshot {
        python: "/missing/python".into(),
        package_version: "3.0.0".into(),
        artifact_fingerprint: "a".repeat(64),
        threads: 2,
        plies: 2,
        adapter_version: 1,
        one_ply_verified: false,
        rollouts: None,
        cubeless: false,
        native: false,
    }
}

#[test]
fn unsupported_profiles_are_rejected_before_starting_processes() {
    for (plies, threads) in [(0, 2), (5, 2), (2, 0), (2, 1)] {
        let mut value = snapshot();
        value.plies = plies;
        value.threads = threads;
        assert!(SageEngine::new(value).is_err());
    }
    let mut value = snapshot();
    value.artifact_fingerprint.clear();
    assert!(SageEngine::new(value).is_err());
}

#[test]
fn custom_thread_count_is_part_of_the_sage_profile() {
    let mut profile = snapshot();
    profile.threads = 64;
    let engine = SageEngine::new(profile).unwrap();
    assert_eq!(engine.snapshot().threads, 64);
    assert!(engine.saved_version().unwrap().contains("threads 64"));
}

#[tokio::test]
async fn missing_interpreter_fails_explicitly() {
    let error = SageEngine::probe("/missing/python".into(), 2)
        .await
        .unwrap_err();
    assert!(!error.to_string().is_empty());
}

#[tokio::test]
#[ignore = "requires the locked native macOS ARM64 NeonGammon installation; no database"]
async fn native_checker_cube_and_match_analysis() {
    let python = std::env::var("NEONDOJO_SAGE_PYTHON")
        .expect("Set NEONDOJO_SAGE_PYTHON to the locked venv interpreter");
    for (depth, threads) in [(1, 2), (2, 6)] {
        let profile = SageEngine::probe_profile(python.clone(), depth, threads)
            .await
            .unwrap();
        assert!(SUPPORTED_SAGE_PACKAGE_VERSIONS.contains(&profile.package_version.as_str()));
        assert_eq!(profile.threads, threads);
        let engine = SageEngine::new(profile).unwrap();
        let version = engine.version().await.unwrap();
        assert!(
            version.contains(&format!("{depth}ply"))
                && version.contains(&engine.snapshot().artifact_fingerprint)
        );
        let analysis = engine
            .analyze("4HPwATDgc/ABMA", "cAkHAAAAAAAE", depth, Some([3, 1]))
            .await
            .unwrap();
        assert_eq!(analysis.candidates[0].notation, "8/5 6/5");
        assert_eq!(analysis.candidates[0].probabilities.len(), 6);
        let game = engine
            .analyze_game("(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])", 1, depth)
            .await
            .unwrap();
        assert_eq!(game.decisions.len(), 1);
        assert!(game.statistics.is_none());
        assert!(game.decisions[0].played_equity.is_some());
        let cube = engine.cube("4HPwATDgc/ABMA", "cAkHAAAAAAAE").await.unwrap();
        assert!(cube.no_double.is_finite() && cube.take.is_finite() && cube.pass.is_finite());
        // The decision alone skips the probability search, not the cube tree.
        for (position, match_id) in [
            ("4HPwATDgc/ABMA", "cAkHAAAAAAAE"),
            ("4HPwATDgc/ABMA", "cAmvAgAAAAAE"),
        ] {
            let full = engine.cube(position, match_id).await.unwrap();
            let (decision, cost) = engine
                .cube_decision_costed(position, match_id)
                .await
                .unwrap();
            assert!(cost.is_some());
            for (alone, evaluated) in [
                (decision.no_double, full.no_double),
                (decision.take, full.take),
                (decision.pass, full.pass),
            ] {
                assert!((alone - evaluated).abs() < 1e-9, "{depth}-ply {match_id}");
            }
        }
    }
}

#[tokio::test]
#[ignore = "requires a locked NeonGammon installation"]
async fn native_long_match_evaluates_only_games_with_supported_away_scores() {
    let python = std::env::var("NEONDOJO_SAGE_PYTHON").unwrap();
    let engine = SageEngine::new(SageEngine::probe(python, 2).await.unwrap()).unwrap();
    let source = concat!(
        "(;GM[6]MI[length:31][ws:5][bs:5]RE[W+1R];W[31hefe])",
        "(;GM[6]MI[length:31][ws:6][bs:5]RE[B+1R];W[31hefe])",
        "(;GM[6]MI[length:31][ws:6][bs:6];W[31hefe])",
    );
    let imported = neondojo::import::parse_sgf(source).unwrap();
    assert_eq!(imported.match_length, 31);
    assert_eq!(imported.games.len(), 3);
    for (game, scores) in [(1, "26-away vs 26-away"), (2, "25-away vs 26-away")] {
        let error = engine.analyze_game(source, game, 2).await.unwrap_err();
        assert!(format!("{error:#}").contains(scores), "{error:#}");
    }
    let supported = engine.analyze_game(source, 3, 2).await.unwrap();
    let equity = supported.decisions[0].played_equity.unwrap();
    assert!(equity.is_finite() && equity.abs() > 0.001, "{equity}");
}

#[tokio::test]
#[ignore = "requires locked native NeonGammon; no database"]
async fn native_reference_game_five_full_coverage() {
    let python = std::env::var("NEONDOJO_SAGE_PYTHON").unwrap();
    let engine = SageEngine::new(SageEngine::probe(python, 4).await.unwrap()).unwrap();
    let source = neondojo::benchmarks::REFERENCE_SGF;
    let result = engine.analyze_game(source, 5, 2).await.unwrap();
    assert!(!result.decisions.is_empty());
}

#[test]
fn one_ply_snapshot_preserves_its_exact_depth() {
    let mut profile = snapshot();
    profile.plies = 1;
    profile.one_ply_verified = true;
    let engine = SageEngine::new(profile).unwrap();
    assert_eq!(engine.snapshot().plies, 1);
    assert!(engine.saved_version().unwrap().contains("1ply"));
}

#[test]
fn legacy_snapshot_does_not_authorize_one_ply() {
    let legacy = snapshot();
    let mut value = serde_json::to_value(&legacy).unwrap();
    value["plies"] = serde_json::json!(1);
    let profile = serde_json::from_value(value).unwrap();
    assert!(SageEngine::new(profile).is_err());
}
