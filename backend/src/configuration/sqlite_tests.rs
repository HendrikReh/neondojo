//! Settings and profiles through [`BackendFacade`] on temporary SQLite libraries.

use super::*;
use crate::{
    domain_error::{DomainError, ErrorKind},
    facade::BackendFacade,
    library::test_support::{self, MISSING_GNUBG, Transcript},
    opening_book::BookConfigWrite,
    profiles::{
        ActivateConfigurationProfile, CreateConfigurationProfile,
        CreateDefaultConfigurationProfile, DeleteConfigurationProfile, ProfileSourceAction,
        RenameConfigurationProfile, SaveConfigurationProfile, ValidateConfigurationProfile,
    },
    settings::{self, AppSettings},
};

fn base() -> ProfileConfiguration {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/configuration-normalization.json"
    ))
    .unwrap();
    validation::normalize(serde_json::from_value(fixture["base"].clone()).unwrap()).unwrap()
}

fn code(error: &DomainError) -> Option<&str> {
    error.body.code.as_deref()
}

fn update(expected_revision: i64, configuration: &ProfileConfiguration) -> UpdateConfiguration {
    UpdateConfiguration {
        expected_revision,
        configuration: configuration.clone(),
    }
}

/// Save `configuration` onto the seeded Standard profile, preserving current
/// settings and opening book so scenarios start with a clean profile.
async fn initialized(
    facade: &BackendFacade,
    t: &mut Transcript,
    mut configuration: ProfileConfiguration,
) -> ConfigurationState {
    let settings = facade.get_settings().await.unwrap();
    let book = facade.get_opening_book().await.unwrap().config;
    super::store::ProfileSettings::from(&settings).apply(&mut configuration);
    configuration.opening_book = ConfigurationBook::from(&book);
    let current = facade.get_configuration().await.unwrap();
    t.step(
        "initialize",
        facade
            .save_profile_snapshot(
                current.active_profile.id,
                SaveConfigurationProfile {
                    expected_state_revision: current.revision,
                    expected_profile_revision: current.active_profile.revision,
                    configuration,
                },
            )
            .await,
    )
    .unwrap()
}

/// Seeded configuration, saves, the settings that follow them, and the engine
/// and book checks, with a GNUbg that cannot be started.
async fn configuration_scenario(facade: &BackendFacade, t: &mut Transcript) {
    // Select the missing engine explicitly, even when both bundled engines are installed.
    facade.state().library().write(|tx| -> anyhow::Result<()> {
        tx.execute_batch(
            "UPDATE app_settings SET analysis_engine = 'gnubg';
             UPDATE configuration_state SET current_configuration = json_set(current_configuration, '$.analysis.engine', 'gnubg');
             UPDATE configuration_profiles SET configuration = json_set(configuration, '$.analysis.engine', 'gnubg');"
        )?;
        Ok(())
    }).await.unwrap();
    let seeded = t
        .step("seeded configuration", facade.get_configuration().await)
        .unwrap();
    assert_eq!(seeded.revision, 1);
    assert_eq!(seeded.active_profile.name, "Standard");
    assert!(!seeded.dirty);
    let settings = t.step("settings", facade.get_settings().await).unwrap();
    assert_eq!(settings.gnubg_path, MISSING_GNUBG);
    let book = t
        .step("opening book", facade.get_opening_book().await)
        .unwrap()
        .config;
    let off = |version| BookConfigWrite {
        version,
        provider: "off".into(),
        path: book.path.clone(),
        xg_path: None,
    };
    let saved_book = t
        .step(
            "opening book off",
            facade.save_opening_book(off(book.version)).await,
        )
        .unwrap()
        .config;
    assert_eq!(saved_book.version, book.version + 1);
    assert_eq!(saved_book.provider, "off");
    assert_eq!(saved_book.xg_path, book.xg_path);
    let stale = t
        .step(
            "stale opening book",
            facade.save_opening_book(off(book.version)).await,
        )
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);

    let state = initialized(facade, t, base()).await;
    assert_eq!(state.active_profile.name, "Standard");
    assert!(!state.dirty);
    assert_eq!(state.current_configuration.learning.deck_id, "__all__");
    assert_eq!(
        state.current_configuration.opening_book.path,
        saved_book.path
    );

    let mut config = state.current_configuration.clone();
    config.general.player_name = "Ada".into();
    config.play.tutor_threshold = 0.125;
    config.appearance.bearoff_direction = ConfigurationDirection::Left;
    let saved = t
        .step(
            "save",
            facade
                .save_configuration(update(state.revision, &config))
                .await,
        )
        .unwrap();
    assert_eq!(saved.revision, state.revision + 1);
    assert!(saved.dirty);
    assert_eq!(saved.differences.len(), 3);
    let followed = t
        .step(
            "settings follow the configuration",
            facade.get_settings().await,
        )
        .unwrap();
    assert_eq!(followed.player_name, "Ada");
    assert_eq!(followed.tutor_threshold, 0.125);
    assert_eq!(followed.bearoff_direction, "left");
    assert_eq!(followed.version, settings.version + 1);
    let stale = t
        .step(
            "stale save",
            facade
                .save_configuration(update(state.revision, &config))
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    let same = t
        .step(
            "save without a change",
            facade
                .save_configuration(update(saved.revision, &config))
                .await,
        )
        .unwrap();
    assert_eq!(same.revision, saved.revision);

    let mut deeper = config.clone();
    deeper.analysis.plies = 2;
    let unavailable = t
        .step(
            "another depth needs the engine",
            facade
                .save_configuration(update(saved.revision, &deeper))
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&unavailable), Some("unavailable_resources"));
    let issues = unavailable.body.issues.unwrap();
    assert_eq!(issues[0].code, "engine_unavailable");
    let mut invalid = config.clone();
    invalid.play.tutor_threshold = 2.0;
    let refused = t
        .step(
            "invalid value",
            facade
                .save_configuration(update(saved.revision, &invalid))
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&refused), Some("invalid_configuration"));
    let availability = t
        .step("availability", facade.configuration_availability().await)
        .unwrap();
    assert!(!availability.valid);
    assert_eq!(availability.revision, saved.revision);
    let restore = |expected_state_revision| RestoreConfiguration {
        expected_state_revision,
        expected_profile_revision: saved.active_profile.revision,
    };
    let stale = t
        .step(
            "stale restore",
            facade.restore_configuration(restore(state.revision)).await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    let unavailable = t
        .step(
            "restore needs the engine",
            facade.restore_configuration(restore(saved.revision)).await,
        )
        .unwrap_err();
    assert_eq!(code(&unavailable), Some("unavailable_resources"));

    // An opening-book save is a configuration change, once.
    let other = |version| BookConfigWrite {
        version,
        provider: "backgammondb".into(),
        path: "/books/other.sqlite".into(),
        xg_path: Some("/books/other.ob".into()),
    };
    let changed_book = t
        .step(
            "another opening book",
            facade.save_opening_book(other(saved_book.version)).await,
        )
        .unwrap()
        .config;
    let after = t
        .step(
            "configuration follows the book",
            facade.get_configuration().await,
        )
        .unwrap();
    assert_eq!(after.revision, saved.revision + 1);
    assert_eq!(
        after.current_configuration.opening_book.path,
        "/books/other.sqlite"
    );
    let repeated = t
        .step(
            "the same opening book again",
            facade.save_opening_book(other(changed_book.version)).await,
        )
        .unwrap()
        .config;
    assert_eq!(repeated.version, changed_book.version + 1);
    let unchanged = t
        .step(
            "configuration keeps its revision",
            facade.get_configuration().await,
        )
        .unwrap();
    assert_eq!(unchanged.revision, after.revision);

    t.step("engines", facade.list_engines().await).unwrap();
    let health = t.step("health", facade.health().await).unwrap();
    assert!(health.database);
    let profiles = t.step("profiles", facade.list_profiles().await).unwrap();
    assert_eq!(profiles.len(), 1);
    let unknown = t
        .step("unknown profile", facade.get_profile(Uuid::nil()).await)
        .unwrap_err();
    assert_eq!(code(&unknown), Some("profile_not_found"));

    // Two saves from the same revision: one wins, the other must reload.
    let mut first = unchanged.current_configuration.clone();
    first.general.player_name = "First".into();
    let mut second = unchanged.current_configuration.clone();
    second.general.player_name = "Second".into();
    let (first, second) = tokio::join!(
        facade.save_configuration(update(unchanged.revision, &first)),
        facade.save_configuration(update(unchanged.revision, &second)),
    );
    let (won, lost) = match (first, second) {
        (Ok(won), Err(lost)) | (Err(lost), Ok(won)) => (won, lost),
        other => panic!("exactly one save must win: {other:?}"),
    };
    assert_eq!(won.revision, unchanged.revision + 1);
    assert_eq!(code(&lost), Some("revision_conflict"));
    let settled = facade.get_settings().await.unwrap();
    assert_eq!(
        settled.player_name,
        won.current_configuration.general.player_name
    );
}

/// Named profiles: create, rename, snapshot, activate, restore, validate and
/// delete, with every revision check.
async fn profiles_scenario(facade: &BackendFacade, t: &mut Transcript) {
    let state = initialized(facade, t, base()).await;
    let standard = state.active_profile.clone();
    let mut training = state.current_configuration.clone();
    training.general.player_name = "Training".into();
    training.analysis.plies = 2;
    training.appearance.mode = ConfigurationMode::Dark;
    let create = |name: &str, expected_state_revision| CreateConfigurationProfile {
        name: name.into(),
        expected_state_revision,
        configuration: training.clone(),
    };
    let created = t
        .step(
            "create",
            facade
                .create_profile(create(" Training ", state.revision))
                .await,
        )
        .unwrap();
    let practice = created.profile.clone().unwrap();
    assert_eq!(practice.name, "Training");
    assert_eq!(created.active_profile.id, practice.id);
    assert_eq!(created.revision, state.revision + 1);
    assert!(!created.dirty);
    let followed = t
        .step(
            "settings follow the new profile",
            facade.get_settings().await,
        )
        .unwrap();
    assert_eq!(followed.player_name, "Training");
    assert_eq!(followed.analysis_plies, 2);

    let stale = t
        .step(
            "create from a stale state",
            facade.create_profile(create("Other", state.revision)).await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    let long = "n".repeat(81);
    for (step, name) in [
        ("empty name", "  "),
        ("control character", "Tab\tbed"),
        ("long name", long.as_str()),
    ] {
        let refused = t
            .step(
                step,
                facade.create_profile(create(name, created.revision)).await,
            )
            .unwrap_err();
        assert_eq!(code(&refused), Some("invalid_configuration"), "{step}");
    }
    let duplicate = t
        .step(
            "same name in another case",
            facade
                .create_profile(create("TRAINING", created.revision))
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&duplicate), Some("duplicate_name"));
    let school = t
        .step(
            "name beyond ASCII",
            facade
                .create_profile(create("École", created.revision))
                .await,
        )
        .unwrap();
    let school_profile = school.profile.clone().unwrap();
    // Decomposed and in capitals, it is still the same name.
    let duplicate = t
        .step(
            "same name in another form",
            facade
                .create_profile(create("E\u{301}COLE", school.revision))
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&duplicate), Some("duplicate_name"));

    let rename = |name: &str, expected_state_revision, expected_profile_revision| {
        RenameConfigurationProfile {
            name: name.into(),
            expected_state_revision,
            expected_profile_revision,
        }
    };
    let stale = t
        .step(
            "rename a stale profile",
            facade
                .update_profile(
                    practice.id,
                    rename("Practice", school.revision, practice.revision + 1),
                )
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    let renamed = t
        .step(
            "rename",
            facade
                .update_profile(
                    practice.id,
                    rename("Practice", school.revision, practice.revision),
                )
                .await,
        )
        .unwrap();
    let practice = renamed.profile.clone().unwrap();
    assert_eq!(practice.name, "Practice");
    assert_eq!(practice.revision, 2);
    assert_eq!(renamed.revision, school.revision + 1);
    let same = t
        .step(
            "rename to the same name",
            facade
                .update_profile(
                    practice.id,
                    rename(" Practice ", renamed.revision, practice.revision),
                )
                .await,
        )
        .unwrap();
    assert_eq!(same.revision, renamed.revision);
    let taken = t
        .step(
            "rename to a taken name",
            facade
                .update_profile(
                    practice.id,
                    rename("école", renamed.revision, practice.revision),
                )
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&taken), Some("duplicate_name"));

    // Saving the draft into another profile keeps the active profile.
    let mut quiet = training.clone();
    quiet.general.play_sounds = !quiet.general.play_sounds;
    let snapshot = t
        .step(
            "save into an inactive profile",
            facade
                .save_profile_snapshot(
                    practice.id,
                    SaveConfigurationProfile {
                        expected_state_revision: renamed.revision,
                        expected_profile_revision: practice.revision,
                        configuration: quiet.clone(),
                    },
                )
                .await,
        )
        .unwrap();
    let practice = snapshot.profile.clone().unwrap();
    assert_eq!(snapshot.active_profile.id, school_profile.id);
    assert_eq!(
        practice.configuration.general.play_sounds,
        quiet.general.play_sounds
    );
    assert!(snapshot.dirty);

    let activate = |state: &ConfigurationState,
                    target: &ConfigurationProfile,
                    source_action: ProfileSourceAction| {
        ActivateConfigurationProfile {
            expected_state_revision: state.revision,
            expected_target_revision: target.revision,
            expected_source_revision: state.active_profile.revision,
            source_action,
            current_configuration: state.current_configuration.clone(),
        }
    };
    let back = t
        .step(
            "activate and drop the draft",
            facade
                .activate_profile(
                    standard.id,
                    activate(&snapshot, &standard, ProfileSourceAction::Keep),
                )
                .await,
        )
        .unwrap();
    assert_eq!(back.active_profile.id, standard.id);
    assert!(!back.dirty);
    let kept = t
        .step(
            "the source keeps its snapshot",
            facade.get_profile(school_profile.id).await,
        )
        .unwrap();
    assert_eq!(kept.revision, school_profile.revision);
    let same = t
        .step(
            "activate the active profile",
            facade
                .activate_profile(
                    standard.id,
                    activate(&back, &standard, ProfileSourceAction::Keep),
                )
                .await,
        )
        .unwrap();
    assert_eq!(same.revision, back.revision);

    let mut draft = back.current_configuration.clone();
    draft.general.player_name = "Draft".into();
    let dirty = t
        .step(
            "edit the draft",
            facade
                .save_configuration(update(back.revision, &draft))
                .await,
        )
        .unwrap();
    assert!(dirty.dirty);
    let stale = t
        .step(
            "activate a stale target",
            facade
                .activate_profile(
                    practice.id,
                    ActivateConfigurationProfile {
                        expected_target_revision: practice.revision + 1,
                        ..activate(&dirty, &practice, ProfileSourceAction::SaveCurrent)
                    },
                )
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    let switched = t
        .step(
            "activate and save the draft",
            facade
                .activate_profile(
                    practice.id,
                    activate(&dirty, &practice, ProfileSourceAction::SaveCurrent),
                )
                .await,
        )
        .unwrap();
    assert_eq!(switched.active_profile.id, practice.id);
    assert!(!switched.dirty);
    let standard = t
        .step(
            "the source got the draft",
            facade.get_profile(standard.id).await,
        )
        .unwrap();
    assert_eq!(standard.configuration.general.player_name, "Draft");
    assert_eq!(standard.revision, 3);

    let mut draft = switched.current_configuration.clone();
    draft.appearance.mode = ConfigurationMode::Light;
    let dirty = t
        .step(
            "edit the draft again",
            facade
                .save_configuration(update(switched.revision, &draft))
                .await,
        )
        .unwrap();
    let restored = t
        .step(
            "restore the profile",
            facade
                .restore_configuration(RestoreConfiguration {
                    expected_state_revision: dirty.revision,
                    expected_profile_revision: dirty.active_profile.revision,
                })
                .await,
        )
        .unwrap();
    assert!(!restored.dirty);
    assert_eq!(restored.revision, dirty.revision + 1);

    let validate = |expected_profile_revision| ValidateConfigurationProfile {
        expected_profile_revision,
    };
    let stale = t
        .step(
            "validate a stale profile",
            facade
                .validate_profile(standard.id, validate(standard.revision + 1))
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    let validation = t
        .step(
            "validate",
            facade
                .validate_profile(standard.id, validate(standard.revision))
                .await,
        )
        .unwrap();
    assert!(validation.valid);

    let delete = |profile: &ConfigurationProfile| DeleteConfigurationProfile {
        expected_state_revision: restored.revision,
        expected_profile_revision: profile.revision,
    };
    let active = t
        .step(
            "delete the active profile",
            facade.delete_profile(practice.id, delete(&practice)).await,
        )
        .unwrap_err();
    assert_eq!(code(&active), Some("active_profile"));
    let unknown = t
        .step(
            "delete an unknown profile",
            facade.delete_profile(Uuid::nil(), delete(&practice)).await,
        )
        .unwrap_err();
    assert_eq!(code(&unknown), Some("profile_not_found"));
    let deleted = t
        .step(
            "delete",
            facade.delete_profile(standard.id, delete(&standard)).await,
        )
        .unwrap();
    assert_eq!(deleted.revision, restored.revision + 1);
    let names: Vec<String> = t
        .step("profiles by name", facade.list_profiles().await)
        .unwrap()
        .into_iter()
        .map(|profile| profile.name)
        .collect();
    // Both stores order the name keys by their bytes.
    assert_eq!(names, ["Practice", "École"]);
}

/// What a settings save and an installation check store once their engine
/// checks have passed.
async fn host_settings_scenario(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    let current = t.step("settings", facade.get_settings().await).unwrap();
    let store = async |settings: AppSettings| {
        settings::store_settings(state, settings, Some("GNU Backgammon 1.08.003".into())).await
    };
    let host = AppSettings {
        gnubg_path: "/opt/gnubg".into(),
        gnubg_threads: Some(2),
        gnubg_play_threads: Some(1),
        neongammon_threads: Some(4),
        neongammon_play_threads: Some(2),
        parallel_analysis_jobs: Some(3),
        player_name: "Grace".into(),
        analysis_plies: 2,
        ..current.clone()
    };
    let saved = t
        .step(
            "save before a configuration exists",
            store(host.clone()).await,
        )
        .unwrap();
    assert_eq!(saved.version, current.version + 1);
    assert_eq!(saved.gnubg_path, "/opt/gnubg");
    assert_eq!(saved.parallel_analysis_jobs, Some(3));
    let stale = t.step("stale save", store(host).await).unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);
    let snapshot = t
        .step(
            "the saved version stands in for an engine that does not start",
            settings::snapshot_for(state, "gnubg", "/opt/gnubg", None, 4, 2)
                .await
                .map_err(DomainError::from),
        )
        .unwrap();
    assert_eq!(
        snapshot.engine_version.as_deref(),
        Some("GNU Backgammon 1.08.003")
    );

    // Saved profile settings are reflected immediately in the configuration.
    let configuration = t
        .step(
            "configuration after settings",
            facade.get_configuration().await,
        )
        .unwrap();
    assert_eq!(
        configuration.current_configuration.general.player_name,
        "Grace"
    );
    assert_eq!(configuration.current_configuration.analysis.plies, 2);

    let profile_settings = AppSettings {
        default_play_mode: crate::play::PlayMode::Tutor,
        tutor_threshold: 0.08,
        bearoff_direction: "left".into(),
        ..saved.clone()
    };
    let saved = t
        .step(
            "a profile setting changes the configuration",
            store(profile_settings).await,
        )
        .unwrap();
    let followed = t
        .step(
            "configuration follows the settings",
            facade.get_configuration().await,
        )
        .unwrap();
    assert_eq!(followed.revision, configuration.revision + 1);
    assert!(followed.dirty);
    assert_eq!(followed.current_configuration.play.tutor_threshold, 0.08);
    let saved = t
        .step(
            "a host setting does not",
            store(AppSettings {
                gnubg_threads: Some(3),
                ..saved
            })
            .await,
        )
        .unwrap();
    assert_eq!(saved.gnubg_threads, Some(3));
    let kept = t
        .step(
            "configuration keeps its revision",
            facade.get_configuration().await,
        )
        .unwrap();
    assert_eq!(kept.revision, followed.revision);

    let play = async || {
        settings::load_play_settings(state)
            .await
            .map_err(DomainError::from)
    };
    let (_, thresholds) = t.step("play settings", play().await).unwrap();
    assert_eq!(thresholds, ErrorThresholds::default());
    let mut graded = kept.current_configuration.clone();
    graded.analysis.error_thresholds = ErrorThresholds {
        questionable: 0.03,
        error: 0.06,
        blunder: 0.12,
        large_blunder: 0.24,
    };
    facade
        .save_configuration(update(kept.revision, &graded))
        .await
        .unwrap();
    let (play_settings, thresholds) = t
        .step("play settings with saved thresholds", play().await)
        .unwrap();
    assert_eq!(thresholds, graded.analysis.error_thresholds);
    assert_eq!(
        play_settings.default_play_mode,
        crate::play::PlayMode::Tutor
    );
}

/// A save whose second projection fails leaves the configuration and the
/// settings as they were.
async fn rollback_scenario(facade: &BackendFacade, t: &mut Transcript) {
    initialized(facade, t, base()).await;
    let state = facade.get_configuration().await.unwrap();
    let settings = facade.get_settings().await.unwrap();
    facade
        .state()
        .library()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "CREATE TRIGGER reject_book BEFORE UPDATE ON opening_book_settings
                 BEGIN SELECT RAISE(ABORT, 'injected second projection failure'); END",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let mut config = state.current_configuration.clone();
    config.general.player_name = "Must roll back".into();
    config.opening_book.path = "/new/book/path".into();
    let failed = facade
        .save_configuration(update(state.revision, &config))
        .await
        .unwrap_err();
    assert_eq!(failed.kind, ErrorKind::Internal);
    let after = facade.get_configuration().await.unwrap();
    assert_eq!(
        serde_json::to_value(&after).unwrap(),
        serde_json::to_value(&state).unwrap()
    );
    let settings_after = facade.get_settings().await.unwrap();
    assert_eq!(settings_after.player_name, settings.player_name);
    assert_eq!(settings_after.version, settings.version);
}

#[tokio::test]
async fn a_failed_projection_rolls_back_on_a_library() {
    test_support::on_library(
        MISSING_GNUBG,
        AppState::assuming_resources,
        rollback_scenario,
    )
    .await;
}

#[tokio::test]
async fn configuration_on_a_library() {
    test_support::on_library(MISSING_GNUBG, |state| state, configuration_scenario).await;
}

#[tokio::test]
async fn profiles_on_a_library() {
    test_support::on_library(
        MISSING_GNUBG,
        AppState::assuming_resources,
        profiles_scenario,
    )
    .await;
}

#[tokio::test]
async fn startup_reads_saved_profiles_that_predate_top_two() {
    let library = test_support::OnLibrary::open(MISSING_GNUBG, |state| state).await;
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute_batch(
                "INSERT INTO configuration_profiles
                 (id, name, name_key, configuration, created_at, updated_at)
                 SELECT X'00000000000040008000000000000001', 'Legacy', 'legacy',
                        json_remove(json_set(configuration, '$.play.match_length', 9),
                                    '$.play.top_two'), created_at, updated_at
                 FROM configuration_profiles WHERE name_key = 'standard';
                 UPDATE configuration_profiles
                 SET configuration = json_set(configuration, '$.play.plies', 2,
                                              '$.play.top_two', json('true'))
                 WHERE name_key = 'standard';
                 UPDATE configuration_state
                 SET current_configuration = json_set(current_configuration, '$.play.plies', 2,
                                                      '$.play.top_two', json('true'));",
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let (state, profiles) = tokio::try_join!(
        library.facade.get_configuration(),
        library.facade.list_profiles()
    )
    .unwrap();
    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0].name, "Legacy");
    assert_eq!(profiles[0].configuration.play.match_length, 9);
    assert!(!profiles[0].configuration.play.top_two);
    assert!(state.active_profile.configuration.play.top_two);
    assert!(state.current_configuration.play.top_two);
    library.close().await;
}

#[tokio::test]
async fn host_settings_on_a_library() {
    test_support::on_library(MISSING_GNUBG, |state| state, host_settings_scenario).await;
}

/// The profile scenario with the real engine checks, and a settings save
/// through the facade.
async fn native_scenario(facade: &BackendFacade, t: &mut Transcript) {
    let current = t.step("settings", facade.get_settings().await).unwrap();
    let saved = t
        .step(
            "save settings",
            facade
                .save_settings(AppSettings {
                    player_name: "Native".into(),
                    parallel_analysis_jobs: Some(2),
                    ..current.clone()
                })
                .await,
        )
        .unwrap();
    assert_eq!(saved.version, current.version + 1);
    let stale = t
        .step("stale settings", facade.save_settings(current).await)
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);
    Box::pin(profiles_scenario(facade, t)).await;
    let availability = t
        .step("availability", facade.configuration_availability().await)
        .unwrap();
    assert!(availability.valid, "{:?}", availability.issues);
}

#[tokio::test]
#[ignore = "requires a configured GNUbg installation"]
async fn native_profile_checks_on_a_library() {
    let path = std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into());
    test_support::on_library(&path, |state| state, native_scenario).await;
}

async fn default_profile_creation_scenario(facade: &BackendFacade, t: &mut Transcript) {
    let seeded = t
        .step("seeded configuration", facade.get_configuration().await)
        .unwrap();
    let standard_id = seeded.active_profile.id;
    assert_eq!(seeded.active_profile.name, "Standard");
    assert!(!seeded.dirty);

    // Existing name validation rules apply to startup default-profile creation.
    let long = "x".repeat(81);
    for (step, bad_name) in [
        ("empty", "   "),
        ("control", "Bad\nName"),
        ("too long", long.as_str()),
    ] {
        let err = t
            .step(
                step,
                facade
                    .create_default_profile(CreateDefaultConfigurationProfile {
                        name: bad_name.into(),
                        expected_state_revision: seeded.revision,
                        expected_source_revision: seeded.active_profile.revision,
                        source_action: ProfileSourceAction::Keep,
                        current_configuration: seeded.current_configuration.clone(),
                    })
                    .await,
            )
            .unwrap_err();
        assert_eq!(code(&err), Some("invalid_configuration"), "{step}");
    }

    // Duplicate check against seeded Standard (case-insensitive).
    let dup = t
        .step(
            "duplicate standard",
            facade
                .create_default_profile(CreateDefaultConfigurationProfile {
                    name: "STANDARD".into(),
                    expected_state_revision: seeded.revision,
                    expected_source_revision: seeded.active_profile.revision,
                    source_action: ProfileSourceAction::Keep,
                    current_configuration: seeded.current_configuration.clone(),
                })
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&dup), Some("duplicate_name"));

    // Modify Standard, then create a new default profile with SaveCurrent ("Save and switch").
    let mut modified = seeded.current_configuration.clone();
    modified.general.player_name = "Alice".into();
    modified.appearance.mode = ConfigurationMode::Dark;
    let dirty = t
        .step(
            "modify standard",
            facade
                .save_configuration(update(seeded.revision, &modified))
                .await,
        )
        .unwrap();
    assert!(dirty.dirty);

    // Failed duplicate attempt must NOT save modified settings onto Standard.
    let dup_while_dirty = t
        .step(
            "duplicate while dirty rolls back source save",
            facade
                .create_default_profile(CreateDefaultConfigurationProfile {
                    name: "standard".into(),
                    expected_state_revision: dirty.revision,
                    expected_source_revision: dirty.active_profile.revision,
                    source_action: ProfileSourceAction::SaveCurrent,
                    current_configuration: dirty.current_configuration.clone(),
                })
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&dup_while_dirty), Some("duplicate_name"));
    let still_dirty = facade.get_configuration().await.unwrap();
    assert!(still_dirty.dirty);
    assert_eq!(
        still_dirty.active_profile.configuration.general.player_name,
        ""
    );

    // Stale revision fails cleanly without creating a profile.
    let stale = t
        .step(
            "stale state revision",
            facade
                .create_default_profile(CreateDefaultConfigurationProfile {
                    name: "Tournament".into(),
                    expected_state_revision: seeded.revision,
                    expected_source_revision: dirty.active_profile.revision,
                    source_action: ProfileSourceAction::SaveCurrent,
                    current_configuration: dirty.current_configuration.clone(),
                })
                .await,
        )
        .unwrap_err();
    assert_eq!(code(&stale), Some("revision_conflict"));
    assert_eq!(facade.list_profiles().await.unwrap().len(), 1);

    // Save and switch to a newly created default profile.
    let created = t
        .step(
            "create default with save_current",
            facade
                .create_default_profile(CreateDefaultConfigurationProfile {
                    name: " Tournament ".into(),
                    expected_state_revision: dirty.revision,
                    expected_source_revision: dirty.active_profile.revision,
                    source_action: ProfileSourceAction::SaveCurrent,
                    current_configuration: dirty.current_configuration.clone(),
                })
                .await,
        )
        .unwrap();
    assert_eq!(created.active_profile.name, "Tournament");
    assert!(!created.dirty);
    // The new profile starts from app defaults, not Standard's modified settings.
    assert_eq!(created.current_configuration.general.player_name, "");
    assert_eq!(
        created.current_configuration.appearance.mode,
        ConfigurationMode::System
    );
    // Standard received the saved modifications.
    let saved_standard = facade.get_profile(standard_id).await.unwrap();
    assert_eq!(saved_standard.configuration.general.player_name, "Alice");
    assert_eq!(
        saved_standard.configuration.appearance.mode,
        ConfigurationMode::Dark
    );

    // Modify Tournament, then create another default profile with Keep ("Discard and switch").
    let mut mod2 = created.current_configuration.clone();
    mod2.general.player_name = "Temp".into();
    let dirty2 = t
        .step(
            "modify tournament",
            facade
                .save_configuration(update(created.revision, &mod2))
                .await,
        )
        .unwrap();
    assert!(dirty2.dirty);
    let created2 = t
        .step(
            "create default with keep",
            facade
                .create_default_profile(CreateDefaultConfigurationProfile {
                    name: "Study".into(),
                    expected_state_revision: dirty2.revision,
                    expected_source_revision: dirty2.active_profile.revision,
                    source_action: ProfileSourceAction::Keep,
                    current_configuration: dirty2.current_configuration.clone(),
                })
                .await,
        )
        .unwrap();
    assert_eq!(created2.active_profile.name, "Study");
    assert!(!created2.dirty);
    assert_eq!(created2.current_configuration.general.player_name, "");
    // Tournament kept its original saved snapshot.
    let kept_tournament = facade.get_profile(created.active_profile.id).await.unwrap();
    assert_eq!(kept_tournament.configuration.general.player_name, "");

    let names: Vec<String> = facade
        .list_profiles()
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["Standard", "Study", "Tournament"]);
}

#[tokio::test]
async fn create_default_profile_on_a_fresh_library() {
    test_support::on_library(
        MISSING_GNUBG,
        |state| state,
        default_profile_creation_scenario,
    )
    .await;
}
