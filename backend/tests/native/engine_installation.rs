use neondojo::engine::Engine;

/// Exercise the same installation probes and metadata as About NeonDojo.
#[tokio::test]
#[ignore = "requires both bundled engine asset directories"]
async fn bundled_engines_report_release_versions() {
    let (_directory, _library, facade) = super::open_library().await;
    let engines = facade.list_engines().await.unwrap();
    let puretd = engines.iter().find(|e| e.id == "puretd").unwrap();
    assert!(puretd.available, "PureTD failed its opening probe");
    assert_eq!(puretd.version.as_deref(), Some("PureTD (0.1.8)"));

    let native = engines.iter().find(|e| e.id == "neongammon").unwrap();
    assert!(native.available, "NeonGammon failed its opening probe");
    let version = native.version.as_deref().unwrap();
    assert!(version.starts_with("NeonGammon 6.0.0;"), "{version}");
    let fork = native.fork.as_ref().unwrap();
    assert_eq!(fork.repository, "HendrikReh/neongammon");
    assert_eq!(fork.revision, "912ddcd09910e435c551923c7634f79216aeca1e");
}

/// Run this release-mode integration binary outside the app, without overrides.
/// A checkout containing development weights must not mask missing bundle data.
#[tokio::test]
#[ignore = "requires a release binary outside the bundle with both asset overrides unset"]
async fn release_without_bundled_assets_reports_both_engines_unavailable() {
    let (_directory, _library, facade) = super::open_library().await;
    let engines = facade.list_engines().await.unwrap();
    for id in ["puretd", "neongammon"] {
        let info = engines.iter().find(|e| e.id == id).unwrap();
        assert!(!info.available, "{id} loaded external assets");
        assert!(info.version.is_none());
        assert!(info.fork.is_none());
    }
    let error = neondojo::engines::NeonGammonEngine::probe(2, 2)
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("NeonGammon assets are missing"),
        "{error:#}"
    );
}

fn fixture_engine(script: &str) -> (tempfile::TempDir, Engine) {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("fixture-gnubg");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let engine = Engine::new(path.to_string_lossy().into_owned());
    (temp, engine)
}

fn versioned_fixture_engine(change_during_evaluation: bool) -> (tempfile::TempDir, Engine) {
    let change = if change_during_evaluation {
        "printf 'GNU Backgammon fixture-B\\n' >\"$(dirname \"$0\")/version\"\n"
    } else {
        ""
    };
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then cat \"$(dirname \"$0\")/version\"; exit 0; fi\n{change}cat <<'HINTS'\nGNU Backgammon fixture-A\n    1. Cubeful 0-ply    8/5 6/5                      Eq.: +0.219\n       0.551 0.174 0.013 - 0.449 0.124 0.005\nHINTS\n"
    );
    let (temp, engine) = fixture_engine(&script);
    std::fs::write(temp.path().join("version"), "GNU Backgammon fixture-A\n").unwrap();
    (temp, engine)
}

#[tokio::test]
async fn installation_check_rejects_an_executable_without_evaluation_data() {
    let (_temp, engine) = fixture_engine(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'GNU Backgammon fixture'; exit 0; fi\necho 'No evaluation weights found'\n",
    );
    assert_eq!(engine.version().await.unwrap(), "GNU Backgammon fixture");
    assert!(engine.check_installation().await.is_err());
}

#[tokio::test]
async fn snapshot_rejects_output_if_the_version_changes_during_evaluation() {
    let (_temp, engine) = versioned_fixture_engine(true);
    let snapshot = neondojo::settings::EngineSnapshot {
        gnubg_threads: None,
        gnubg_move_filter: None,
        neongammon: None,
        tachiai: None,
        puretd: None,
        engine_id: "gnubg".into(),
        gnubg_path: engine.binary().into(),
        engine_version: Some(engine.version().await.unwrap()),
    };
    let result = snapshot
        .engine()
        .unwrap()
        .analyze("4HPwATDgc/ABMA", "cInlAAAAAAAE", 1, None)
        .await;
    assert!(
        result.is_err(),
        "an output spanning a version change must be discarded"
    );
    let error = format!("{:#}", result.unwrap_err());
    assert!(error.contains("version changed"), "{error}");
}
