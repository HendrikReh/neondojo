use neondojo::engine::Engine;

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
