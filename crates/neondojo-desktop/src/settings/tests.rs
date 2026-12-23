use super::*;
use gpui_kit::{BorrowAppContext, Role, TestAppContext, WindowOptions, test::TestWindowExt};
use neondojo::configuration::{ConfigurationBookProvider, ConfigurationEngine, ConfigurationScope};
use neondojo_i18n::Locale;

#[test]
fn every_sound_pair_has_a_localized_name_and_description() {
    for pair in neondojo_board::audio::SoundPair::ALL {
        for locale in neondojo_i18n::Locale::LANGUAGES {
            for group in ["sound-pair", "sound-character"] {
                assert!(
                    I18n::try_t(locale, group, pair.id).is_some(),
                    "{locale} {group} {}",
                    pair.id
                );
            }
        }
    }
}

fn open_settings(
    cx: &mut TestAppContext,
    category: SettingsCategory,
) -> (gpui_kit::AnyWindowHandle, Entity<SettingsDialogView>) {
    open_settings_with_state(cx, category, LocalUiState::default())
}

fn open_settings_with_state(
    cx: &mut TestAppContext,
    category: SettingsCategory,
    state: LocalUiState,
) -> (gpui_kit::AnyWindowHandle, Entity<SettingsDialogView>) {
    open_settings_with_state_and_themes(cx, category, state, None)
}

fn open_settings_with_state_and_themes(
    cx: &mut TestAppContext,
    category: SettingsCategory,
    state: LocalUiState,
    themes_dir: Option<PathBuf>,
) -> (gpui_kit::AnyWindowHandle, Entity<SettingsDialogView>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(state, false, cx);
        if let Some(directory) = themes_dir {
            cx.update_global::<DesktopAppContext, _>(|app, _| {
                app.bootstrap.custom_themes_dir = Some(directory.clone());
                app.board_atlas = Arc::new(Mutex::new(ThemeAtlasCache::new(Some(directory), 4)));
            });
        }
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                SettingsDialogView::new(
                    category,
                    None,
                    None,
                    ModalBusyLock::new_entity(false, cx),
                    None,
                    window,
                    cx,
                )
            })
        })
        .unwrap()
    })
}

#[gpui_kit::test]
fn window_size_input_and_apply_are_local_and_guarded(cx: &mut TestAppContext) {
    use crate::window_size::{Preset, WindowSizePref};
    let pref = WindowSizePref {
        preset: Preset::Desktop27,
        custom: None,
    };
    let (handle, settings) = open_settings_with_state(
        cx,
        SettingsCategory::Appearance,
        LocalUiState {
            window_size: pref,
            ..Default::default()
        },
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("ui-state.json");
    cx.update_window(handle, |_, window, cx| {
        settings.update(cx, |view, _| view.persist_path = Some(path.clone()));
        window.render_frame(cx);
        let width = settings.read(cx).window_inputs[0].clone();
        assert_eq!(width.read(cx).value().as_ref(), "1920");
        width.update(cx, |input, cx| input.focus(window, cx));
        window.render_frame(cx);
        window.press("up", cx);
        window.press("shift-down", cx);
        assert_eq!(width.read(cx).value().as_ref(), "1911");
        assert!(settings.read(cx).has_unsaved_changes());
        assert_eq!(cx.global::<LocalUiState>().window_size, pref);
        window.press("cmd-a", cx);
        window.input("1920.5", cx);
        assert_eq!(width.read(cx).value().as_ref(), "1920.5");
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        assert!(!settings.read(cx).draft.can_apply(false));
        settings.update(cx, |view, cx| view.apply_draft(None, window, cx));
        assert_eq!(cx.global::<LocalUiState>().window_size, pref);
        window.press("cmd-a", cx);
        window.input("1800", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let destinations = settings.read(cx).draft.dirty_destinations();
        assert!(destinations.window_size);
        assert!(!destinations.backend());
        assert!(settings.read(cx).draft.can_apply(false));
        window.render_frame(cx);
        window.click("settings-modal-apply", cx);
        assert!(!settings.read(cx).is_dirty());
        let next = cx.global::<LocalUiState>().window_size;
        assert_eq!(next.preset, Preset::Custom);
        assert_eq!(next.limits(), [Some(1800), Some(1080)]);
    })
    .unwrap();
    LocalUiState::flush_pending_saves();
    assert_eq!(
        LocalUiState::load_or_default(&path).window_size.limits(),
        [Some(1800), Some(1080)]
    );
}

#[gpui_kit::test]
fn board_previews_fill_their_selection_buttons(cx: &mut TestAppContext) {
    let (window, _) = open_settings(cx, SettingsCategory::Board);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        for id in ["forest", "slate", "walnut"] {
            let tile = format!("board-gallery-{id}");
            let button = format!("settings-board-tile-wrap-{id}");
            assert_eq!(
                window.find(SharedString::from(tile)).bounds().size.width,
                window.find(SharedString::from(button)).bounds().size.width,
                "{id} preview width"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn board_artwork_search_preserves_independent_draft_choices(cx: &mut TestAppContext) {
    let (window, settings) = open_settings(cx, SettingsCategory::Board);
    for (picker, query) in [
        ("settings-picker-checkers", "Walnut"),
        ("settings-picker-cube", "Slate"),
        ("settings-picker-dice", "Match checkers"),
    ] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(picker, cx);
            window.input(query, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(picker).value(), Some(query));
        })
        .unwrap();
    }
    cx.update_window(window, |_, window, cx| {
        let draft = &settings.read(cx).draft;
        assert_ne!(
            draft.saved_config.appearance.checker_theme.as_deref(),
            Some("walnut")
        );
        window.click("settings-modal-apply", cx);
        let saved = &settings.read(cx).draft.saved_config.appearance;
        assert_eq!(saved.checker_theme.as_deref(), Some("walnut"));
        assert_eq!(saved.cube_theme.as_deref(), Some("slate"));
        assert_eq!(saved.dice_theme, None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn my_profile_radios_apply_the_selected_library_id(cx: &mut TestAppContext) {
    use neondojo::player_directory::PlayerAlias;

    let (window, settings) = open_settings(cx, SettingsCategory::General);
    cx.update_window(window, |_, window, cx| {
        let group = "settings-my-profile-group";
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("None").checked(),
            Some(true)
        );

        let alex = Uuid::new_v4();
        let sam = Uuid::new_v4();
        settings.update(cx, |view, cx| {
            view.virtual_profiles = [(alex, "Alex"), (sam, "Sam")]
                .map(|(id, name)| VirtualPlayerProfile {
                    id,
                    name: name.into(),
                    is_me: id == sam,
                    version: 1,
                    member_count: 0,
                    match_count: 0,
                    rateable_match_count: 0,
                    game_count: 0,
                })
                .to_vec();
            view.draft.saved_my_player_profile = Some(sam);
            view.draft.draft_my_player_profile = Some(sam);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Sam").checked(),
            Some(true)
        );
        assert_eq!(
            window.find("settings-my-profile-members").label(),
            Some("Included player profiles")
        );
        assert_eq!(
            window.find("settings-my-profile-members-status").label(),
            Some("No player profiles included.")
        );
        window.within(group).click(1usize, cx);
        let draft = &settings.read(cx).draft;
        assert_eq!(draft.draft_my_player_profile, Some(alex));
        assert_eq!(draft.saved_my_player_profile, Some(sam));
        settings.update(cx, |view, cx| {
            view.my_profile_members = Some((
                alex,
                Ok(vec![VirtualPlayerMember {
                    id: Uuid::new_v4(),
                    display_name: "Alex Rivera".into(),
                    aliases: vec![PlayerAlias {
                        platform: "neondojo".into(),
                        name: "Alex".into(),
                    }],
                    match_count: 0,
                }]),
            ));
            cx.notify();
        });
        window.render_frame(cx);
        assert!(
            window
                .within("settings-my-profile-members")
                .find_by_label("Alex Rivera")
                .visible()
        );
        assert!(
            window
                .within("settings-my-profile-members")
                .find_by_label("Alex · NeonDojo")
                .visible()
        );
        window.click("settings-modal-apply", cx);
        assert_eq!(settings.read(cx).draft.saved_my_player_profile, Some(alex));
        window.within(group).click(0usize, cx);
        window.render_frame(cx);
        assert!(window.try_find("settings-my-profile-members").is_none());
        window.click("settings-modal-apply", cx);
        assert_eq!(settings.read(cx).draft.saved_my_player_profile, None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn opening_book_provider_radios_keep_changes_local_until_save(cx: &mut TestAppContext) {
    let (window, settings) = open_settings(cx, SettingsCategory::Analysis);
    cx.update_window(window, |_, window, cx| {
        let group = "book-provider-group";
        settings.update(cx, |view, cx| {
            let mut profile = view.draft.saved_config.clone();
            profile.opening_book.provider = ConfigurationBookProvider::Xg;
            view.draft.rebase_profile(profile, 2);
            view.continue_to(GuardedDestination::OpeningBook, window, cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("XG").checked(),
            Some(true)
        );
        for (index, label) in ["Automatic", "BackgammonDB", "XG", "Off"]
            .into_iter()
            .enumerate()
        {
            window.within(group).click(index, cx);
            assert_eq!(
                window.within(group).find_by_label(label).checked(),
                Some(true)
            );
        }
        window.click("book-dialog-cancel", cx);
        settings.update(cx, |view, cx| {
            view.continue_to(GuardedDestination::OpeningBook, window, cx)
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("XG").checked(),
            Some(true)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn concurrency_radios_edit_host_limits_and_restore_defaults(cx: &mut TestAppContext) {
    let (window, settings) = open_settings(cx, SettingsCategory::Engines);
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.draft.saved_host.gnubg_threads = Some(3);
            view.draft.saved_host.neongammon_threads = Some(32);
            view.draft.draft_host = view.draft.saved_host.clone();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window
                .within("gnubg-analysis-threads")
                .find_by_label("3")
                .checked(),
            Some(true)
        );
        let old_limit = window
            .within("neongammon-analysis-threads")
            .find_by_label("32");
        assert_eq!(old_limit.checked(), Some(true));
        assert_eq!(old_limit.disabled(), Some(true));
        let groups = [
            ("gnubg-analysis-threads", "1"),
            ("gnubg-play-threads", "1"),
            ("neongammon-analysis-threads", "2"),
            ("neongammon-play-threads", "2"),
            ("parallel-analysis-jobs", "1"),
        ];
        for (group, first_count) in groups {
            window.within(group).click(1usize, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label(first_count).checked(),
                Some(true)
            );
        }
        let draft = &settings.read(cx).draft;
        assert_eq!(draft.saved_host.gnubg_threads, Some(3));
        assert_eq!(draft.saved_host.parallel_analysis_jobs, None);
        window.click("settings-modal-apply", cx);
        let host = &settings.read(cx).draft.saved_host;
        assert_eq!(host.gnubg_threads, Some(1));
        assert_eq!(host.gnubg_play_threads, Some(1));
        assert_eq!(host.neongammon_threads, Some(2));
        assert_eq!(host.neongammon_play_threads, Some(2));
        assert_eq!(host.parallel_analysis_jobs, Some(1));

        window.render_frame(cx);
        window.within("parallel-analysis-jobs").click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .within("parallel-analysis-jobs")
                .find_by_label("Default (1)")
                .checked(),
            Some(true)
        );
        assert_eq!(
            settings.read(cx).draft.saved_host.parallel_analysis_jobs,
            Some(1)
        );
        window.click("settings-modal-apply", cx);
        assert_eq!(
            settings.read(cx).draft.saved_host.parallel_analysis_jobs,
            None
        );
        assert!(!settings.read(cx).draft.is_dirty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn sound_pairs_preview_discard_and_apply_locally_even_when_muted(cx: &mut TestAppContext) {
    let (handle, settings) = open_settings_with_state(
        cx,
        SettingsCategory::Sounds,
        LocalUiState {
            play_sounds: false,
            play_sound_pair: "spielsaal".into(),
            ..Default::default()
        },
    );
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("ui-state.json");
    cx.update_window(handle, |_, window, cx| {
        settings.update(cx, |view, _| view.persist_path = Some(path.clone()));
        window.render_frame(cx);
        assert_eq!(window.find("settings-play-sounds").checked(), Some(false));
        assert_eq!(window.find("sound-select-spielsaal").checked(), Some(true));
        assert_eq!(
            window
                .within("sound-pairs")
                .find_all_by_role(Role::RadioButton)
                .len(),
            11
        );
        window.click("sound-preview-esche", cx);
        assert!(settings.read(cx).sound_preview.is_some());
        assert!(!settings.read(cx).is_dirty());

        window.click("sound-select-filz", cx);
        window.render_frame(cx);
        assert_eq!(window.find("sound-select-filz").checked(), Some(true));
        assert_eq!(LocalUiState::sound_pair(cx).id, "spielsaal");
        window.click("settings-cat-play", cx);
        window.render_frame(cx);
        assert!(settings.read(cx).sound_preview.is_none());
        window.click("settings-cat-sounds", cx);
        window.render_frame(cx);
        assert_eq!(window.find("sound-select-filz").checked(), Some(true));
        settings.update(cx, |view, cx| {
            view.draft.discard();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find("sound-select-spielsaal").checked(), Some(true));
        assert!(!settings.read(cx).is_dirty());

        window.click("sound-select-original", cx);
        window.render_frame(cx);
        let destinations = settings.read(cx).draft.dirty_destinations();
        assert!(destinations.sound_pair);
        assert!(!destinations.backend());
        window.click("sound-preview-esche", cx);
        window.click("settings-modal-apply", cx);
        assert_eq!(LocalUiState::sound_pair(cx).id, "original");
        assert!(!settings.read(cx).is_dirty());
        window.click("settings-modal-done", cx);
        assert!(settings.read(cx).sound_preview.is_none());
    })
    .unwrap();
    LocalUiState::flush_pending_saves();
    let saved = LocalUiState::load_or_default(&path);
    assert_eq!(saved.play_sound_pair, "original");
    assert!(!saved.play_sounds);
}

#[gpui_kit::test]
fn playing_and_sounds_switches_share_the_profile_draft(cx: &mut TestAppContext) {
    let (window, settings) = open_settings(cx, SettingsCategory::Play);
    cx.update_window(window, |_, window, cx| {
        let sounds = "settings-play-sounds";
        let automatic = "settings-play-auto-analysis";
        settings.update(cx, |view, cx| {
            let mut profile = view.draft.saved_config.clone();
            profile.general.play_sounds = false;
            profile.play.training_auto_analysis = true;
            view.draft.rebase_profile(profile, 2);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(sounds).is_none());
        assert_eq!(window.find(automatic).checked(), Some(true));
        window.click("settings-cat-sounds", cx);
        window.render_frame(cx);
        assert!(window.try_find(automatic).is_none());
        assert_eq!(window.find(sounds).checked(), Some(false));
        window.click(sounds, cx);
        window.render_frame(cx);
        assert_eq!(window.find(sounds).checked(), Some(true));
        window.click("sound-select-walnuss", cx);
        window.click("settings-cat-play", cx);
        window.render_frame(cx);
        assert_eq!(window.find(automatic).checked(), Some(true));
        window.click(automatic, cx);
        window.render_frame(cx);
        assert_eq!(window.find(automatic).checked(), Some(false));
        let draft = &settings.read(cx).draft;
        assert!(!draft.saved_config.general.play_sounds);
        assert!(draft.saved_config.play.training_auto_analysis);
        window.click("settings-modal-apply", cx);
        let draft = &settings.read(cx).draft;
        assert!(draft.saved_config.general.play_sounds);
        assert_eq!(LocalUiState::sound_pair(cx).id, "walnuss");
        assert!(!draft.saved_config.play.training_auto_analysis);
        assert!(!draft.is_dirty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn bearoff_radios_follow_the_saved_direction_and_apply(cx: &mut TestAppContext) {
    use ConfigurationDirection::{Left, Right};
    let (window, settings) = open_settings(cx, SettingsCategory::Play);
    cx.update_window(window, |_, window, cx| {
        let group = "settings-bearoff-direction-group";
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Right →").checked(),
            Some(true)
        );
        settings.update(cx, |view, cx| {
            let mut profile = view.draft.saved_config.clone();
            profile.appearance.bearoff_direction = Left;
            view.draft.rebase_profile(profile, 2);
            cx.notify();
        });
        window.render_frame(cx);
        let radios = window.within(group).find_all_by_role(Role::RadioButton);
        assert_eq!(radios.len(), 2);
        for (radio, (label, checked)) in radios.iter().zip([("← Left", true), ("Right →", false)])
        {
            assert!(radio.visible());
            assert_eq!(radio.label(), Some(label));
            assert_eq!(radio.checked(), Some(checked));
        }
        window.within(group).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Right →").checked(),
            Some(true)
        );
        let draft = &settings.read(cx).draft;
        assert_eq!(draft.draft_config.appearance.bearoff_direction, Right);
        assert_eq!(draft.saved_config.appearance.bearoff_direction, Left);
        window.click("settings-modal-apply", cx);
        assert_eq!(
            settings
                .read(cx)
                .draft
                .saved_config
                .appearance
                .bearoff_direction,
            Right
        );
        window.within(group).click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("← Left").checked(),
            Some(true)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn analysis_default_radios_follow_engine_capabilities_and_apply(cx: &mut TestAppContext) {
    let (window, settings) = open_settings(cx, SettingsCategory::Analysis);
    cx.update_window(window, |_, window, cx| {
        let engines = "settings-analysis-engine-group";
        let depths = "settings-analysis-depth-group";
        settings.update(cx, |view, cx| {
            view.engines.push(EngineInfo {
                id: "neongammon".into(),
                name: "NeonGammon".into(),
                available: true,
                version: None,
                fork: None,
                plies: vec![2, 4],
                max_parallel_threads: None,
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(engines).find_by_label("GNUbg").checked(),
            Some(true)
        );
        assert_eq!(
            window.within(depths).find_by_label("3-ply").checked(),
            Some(true)
        );
        let method = "settings-analysis-pr-method";
        assert_eq!(
            window.within(method).find_by_label("Classic").checked(),
            Some(true)
        );
        window.within(method).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(method).find_by_label("XG-style").checked(),
            Some(true)
        );
        assert_eq!(
            settings.read(cx).draft.saved_config.analysis.pr_method,
            neondojo::configuration::PrMethod::Classic
        );
        let scope = "settings-analysis-scope-group";
        assert_eq!(
            window
                .within(scope)
                .find_by_label("Game analysis")
                .checked(),
            Some(true)
        );
        window.within(scope).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(scope).find_by_label("Entire match").checked(),
            Some(true)
        );
        assert_eq!(
            settings.read(cx).draft.saved_config.analysis.scope,
            ConfigurationScope::Game
        );
        window.within(depths).click(4usize, cx);
        assert_eq!(settings.read(cx).draft.draft_config.analysis.plies, 5);
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        let radios = window.within(depths).find_all_by_role(Role::RadioButton);
        assert_eq!(
            radios
                .iter()
                .map(|r| (r.label(), r.checked()))
                .collect::<Vec<_>>(),
            [(Some("2-ply"), Some(true)), (Some("4-ply"), Some(false))]
        );
        assert_eq!(
            window.within(engines).find_by_label("NeonGammon").checked(),
            Some(true)
        );
        window.within(depths).click(1usize, cx);
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(depths).find_by_label("4-ply").checked(),
            Some(true)
        );
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        let draft = &settings.read(cx).draft;
        assert_eq!(
            draft.saved_config.analysis.engine,
            ConfigurationEngine::Gnubg
        );
        assert_eq!(draft.saved_config.analysis.plies, 3);
        window.click("settings-modal-apply", cx);
        let draft = &settings.read(cx).draft;
        assert_eq!(
            draft.saved_config.analysis.engine,
            ConfigurationEngine::NeonGammonNative
        );
        assert_eq!(draft.saved_config.analysis.plies, 4);
        assert_eq!(draft.saved_config.analysis.scope, ConfigurationScope::Match);
        assert_eq!(
            draft.saved_config.analysis.pr_method,
            neondojo::configuration::PrMethod::Xg
        );
        assert!(!draft.is_dirty());

        settings.update(cx, |view, cx| {
            view.engines[0].plies.clear();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.within(engines).find(1usize).disabled(), Some(true));
        assert!(
            window
                .within("settings-modal-body")
                .find_all_by_role(Role::RadioButton)
                .iter()
                .all(|radio| !radio.label().is_some_and(|label| label.ends_with("-ply")))
        );
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        window.within(engines).click(1usize, cx);
        assert_eq!(
            settings.read(cx).draft.draft_config.analysis.engine,
            ConfigurationEngine::Gnubg
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn default_play_mode_radios_show_selected_help_and_apply(cx: &mut TestAppContext) {
    use crate::ui::play_mode::PLAY_MODES;
    use neondojo::play::PlayMode;

    let (window, settings) = open_settings(cx, SettingsCategory::Play);
    cx.update_window(window, |_, window, cx| {
        let group = "settings-play-mode-group";
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Coach").checked(),
            Some(true)
        );
        for locale in Locale::LANGUAGES {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            for (index, &(selected, _, _)) in PLAY_MODES.iter().enumerate() {
                window.within(group).click(index, cx);
                window.render_frame(cx);
                let radios = window.within(group).find_all_by_role(Role::RadioButton);
                assert_eq!(radios.len(), 4);
                for (radio, &(mode, key, help)) in radios.iter().zip(PLAY_MODES) {
                    assert!(radio.visible());
                    assert_eq!(radio.label(), Some(I18n::t(locale, "play-mode", key)));
                    assert_eq!(radio.checked(), Some(mode == selected));
                    assert_eq!(
                        radio.description(),
                        Some(I18n::t(locale, "play-mode", help))
                    );
                    assert_eq!(
                        window.try_find(help).is_some_and(|el| el.visible()),
                        mode == selected
                    );
                }
                let draft = &settings.read(cx).draft;
                assert_eq!(draft.draft_config.play.default_mode, selected);
                assert_eq!(draft.saved_config.play.default_mode, PlayMode::Coach);
            }
        }
        window.click("settings-modal-apply", cx);
        let draft = &settings.read(cx).draft;
        assert_eq!(draft.saved_config.play.default_mode, PlayMode::Tutor);
        assert!(!draft.is_dirty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn keyboard_strength_edits_can_be_applied_and_discarded(cx: &mut TestAppContext) {
    for locale in ["en", "de"] {
        let (window, settings) = open_settings_with_state(
            cx,
            SettingsCategory::Play,
            LocalUiState {
                locale: locale.into(),
                ..Default::default()
            },
        );
        cx.update_window(window, |_, window, cx| {
            window.resize(gpui_kit::size(px(1710.), px(1112.)));
            window.render_frame(cx);
            let group = "settings-play-strength-group";
            for _ in 0..64 {
                if window.within(group).find(0usize).focused() == Some(true) {
                    break;
                }
                window.focus_next(cx);
                window.render_frame(cx);
            }
            assert_eq!(window.within(group).find(0usize).focused(), Some(true));
            window.press("left", cx);
            assert_eq!(window.within(group).find(2usize).checked(), Some(true));
            window.click("settings-modal-apply", cx);
            assert_eq!(settings.read(cx).draft.saved_config.play.plies, 3);

            window.within(group).click(1usize, cx);
            settings.update(cx, |view, cx| view.request_close(window, cx));
            window.render_frame(cx);
            window.click("draft-guard-discard", cx);
            assert_eq!(settings.read(cx).draft.draft_config.play.plies, 3);
            assert!(!settings.read(cx).has_unsaved_changes());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn playing_strength_radios_follow_engine_capabilities_and_apply(cx: &mut TestAppContext) {
    let (window, settings) = open_settings(cx, SettingsCategory::Play);
    cx.update_window(window, |_, window, cx| {
        let engines = "settings-play-engine-group";
        let strengths = "settings-play-strength-group";
        let top_two = "2-ply + Top-2 re-evaluation (10 mEq)";
        let assert_strengths = |window: &mut Window, expected: &[&str], selected: &str| {
            let radios = window.within(strengths).find_all_by_role(Role::RadioButton);
            assert_eq!(radios.len(), expected.len());
            for (radio, &label) in radios.iter().zip(expected) {
                assert_eq!(radio.label(), Some(label));
                assert_eq!(radio.checked(), Some(label == selected));
            }
        };

        settings.update(cx, |view, cx| {
            view.engines.push(EngineInfo {
                id: "neongammon".into(),
                name: "NeonGammon".into(),
                available: true,
                version: None,
                fork: None,
                plies: vec![1, 2, 3, 4],
                max_parallel_threads: None,
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert_strengths(window, &["1-ply", "2-ply", "3-ply"], "1-ply");
        window.within(strengths).click(0usize, cx);
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &["1-ply", "2-ply", top_two], "1-ply");
        window.within(strengths).click(2usize, cx);
        window.render_frame(cx);
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &["1-ply", "2-ply", top_two], top_two);
        assert_eq!(
            settings.read(cx).draft.saved_config.play.engine,
            ConfigurationEngine::Gnubg
        );
        window.click("settings-modal-apply", cx);
        let saved = &settings.read(cx).draft.saved_config.play;
        assert_eq!(saved.engine, ConfigurationEngine::NeonGammonNative);
        assert_eq!((saved.plies, saved.top_two), (2, true));

        window.within(strengths).click(1usize, cx);
        let play = &settings.read(cx).draft.draft_config.play;
        assert_eq!((play.plies, play.top_two), (2, false));
        window.within(strengths).click(2usize, cx);
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &["1-ply", "2-ply", "3-ply"], "2-ply");

        settings.update(cx, |view, cx| {
            view.engines[0].plies = vec![2, 3, 4];
            cx.notify();
        });
        window.render_frame(cx);
        window.within(strengths).click(2usize, cx);
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &["2-ply", top_two], "2-ply");
        settings.update(cx, |view, cx| {
            view.engines[0].plies = vec![1, 4];
            cx.notify();
        });
        window.render_frame(cx);
        assert_strengths(window, &["1-ply"], "");
        window.within(engines).click(0usize, cx);
        settings.update(cx, |view, cx| {
            view.engines[0].plies = vec![4];
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.within(engines).find(1usize).disabled(), Some(true));
        window.within(engines).click(1usize, cx);
        assert_eq!(
            settings.read(cx).draft.draft_config.play.engine,
            ConfigurationEngine::Gnubg
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn board_import_installs_valid_selection_and_keeps_existing_files(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let installed = tmp.path().join("installed");
    let good =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-board.zip");
    let invalid = tmp.path().join("broken.zip");
    std::fs::write(&invalid, b"not a theme").unwrap();
    let state = LocalUiState {
        board_theme: "bgblitz:synthetic-board".into(),
        ..LocalUiState::default()
    };
    let (window, settings) = open_settings_with_state_and_themes(
        cx,
        SettingsCategory::Board,
        state,
        Some(installed.clone()),
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Forest")
        );
        assert_eq!(
            settings.read(cx).draft.draft_config.appearance.board_theme,
            "bgblitz:synthetic-board"
        );
        assert!(!settings.read(cx).is_dirty());
        window.click("settings-import-themes", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && options.multiple);
        Some(vec![invalid, good.clone(), good.clone()])
    });
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Synthetic")
        );
        let view = settings.read(cx);
        assert!(
            view.bgblitz_themes
                .iter()
                .any(|t| t.id == "bgblitz:synthetic-board")
        );
        let status = view.theme_file_status.as_ref().unwrap();
        assert!(
            status.contains("broken.zip") && status.contains("already installed"),
            "{status}"
        );
        assert!(
            window
                .find("settings-board-tile-wrap-bgblitz:synthetic-board")
                .visible()
        );
    })
    .unwrap();
    assert_eq!(std::fs::read_dir(&installed).unwrap().count(), 1);
    assert_eq!(
        std::fs::read(installed.join("synthetic-board.zip")).unwrap(),
        std::fs::read(good).unwrap()
    );
    assert_eq!(
        discover_bgblitz_themes(&installed).unwrap().entries[0].id,
        "bgblitz:synthetic-board"
    );
}

#[gpui_kit::test]
async fn board_settings_keeps_valid_bgblitz_theme_and_shows_warning_on_corrupt_zip(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let themes_dir = tmp.path().join("themes");
    std::fs::create_dir_all(&themes_dir).unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-board.zip");
    std::fs::copy(&fixture, themes_dir.join("synthetic-board.zip")).unwrap();
    std::fs::write(themes_dir.join("aaa_corrupt.zip"), b"not a zip").unwrap();

    let (window, settings) = open_settings_with_state_and_themes(
        cx,
        SettingsCategory::Board,
        LocalUiState::default(),
        Some(themes_dir),
    );

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let view = settings.read(cx);
        assert_eq!(view.bgblitz_themes.len(), 1);
        assert_eq!(view.bgblitz_themes[0].id, "bgblitz:synthetic-board");
        assert_eq!(view.bgblitz_scan_warnings.len(), 1);
        assert_eq!(view.bgblitz_scan_warnings[0].filename, "aaa_corrupt.zip");
        assert!(window.find("settings-board-scan-warnings").visible());

        window.scroll(
            "settings-board-gallery-scroll",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1800.))),
            cx,
        );
        window.render_frame(cx);
        assert!(
            window
                .find("settings-board-tile-wrap-bgblitz:synthetic-board")
                .visible()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn theme_removal_checks_usage_and_confirmation_and_allows_reimport(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let installed = tmp.path().join("installed");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/synthetic-board.zip");
    let entry = neondojo_board::import_bgblitz_theme(&source, &installed).unwrap();
    let id = entry.id.clone();
    let (window, settings) = open_settings_with_state_and_themes(
        cx,
        SettingsCategory::Board,
        LocalUiState::default(),
        Some(installed.clone()),
    );
    cx.update(|cx| {
        settings.update(cx, |v, cx| {
            v.draft.saved_config.appearance.dice_theme = Some(id.clone());
            cx.notify();
        });
    });
    let remove = "settings-remove-bgblitz:synthetic-board";
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.scroll(
            "settings-board-gallery-scroll",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1800.))),
            cx,
        );
        window.render_frame(cx);
        window.click(remove, cx);
        assert!(
            settings
                .read(cx)
                .theme_file_status
                .as_ref()
                .unwrap()
                .contains("Apply")
        );
        settings.update(cx, |v, cx| {
            v.draft.saved_config.appearance.dice_theme = None;
            cx.notify();
        });
        window.render_frame(cx);
        window.scroll(
            "settings-board-gallery-scroll",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1800.))),
            cx,
        );
        window.render_frame(cx);
        window.click(remove, cx);
    })
    .unwrap();
    assert!(
        cx.pending_prompt()
            .unwrap()
            .1
            .contains("synthetic-board.zip")
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(entry.zip_path.exists());
    let trash = tmp.path().join("test-trash.zip");
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |v, cx| {
            v.remove_theme(id.clone(), window, cx, move |path| {
                std::fs::rename(path, trash)?;
                Ok(())
            })
        });
    })
    .unwrap();
    cx.simulate_prompt_answer("Move to Trash");
    cx.run_until_parked();
    assert!(!entry.zip_path.exists());
    assert!(source.exists());
    cx.update(|cx| {
        assert!(settings.read(cx).bgblitz_themes.is_empty());
        let mut atlas = cx.global::<DesktopAppContext>().board_atlas.lock().unwrap();
        atlas.merge_bgblitz_entries(vec![entry]);
        assert!(atlas.bgblitz_entry(&id).is_none());
        atlas.install_bgblitz_entry(
            neondojo_board::import_bgblitz_theme(&source, &installed).unwrap(),
        );
        assert!(atlas.bgblitz_entry(&id).is_some());
    });
}

#[gpui_kit::test]
async fn provider_key_is_masked_and_save_and_remove_update_the_running_backend(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let credential_path = tmp.path().join("assessment-provider.json");
    let (window, settings) = open_settings(cx, SettingsCategory::AiProvider);
    let facade = cx.update(|cx| {
        TokioBridge::init(cx).unwrap();
        crate::app_context::closed_test_facade(cx)
    });
    let fallback_model = facade.state().assessment_model();
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.facade = Some(facade.clone());
            view.provider.credentials_path = Some(credential_path.clone());
            cx.notify();
        });
        window.render_frame(cx);
        window.click("assessment-provider-model", cx);
        window.press("cmd-a", cx);
        window.input("my-assessment-model", cx);
        let efforts = "assessment-provider-effort-group";
        let radios = window.within(efforts).find_all_by_role(Role::RadioButton);
        assert_eq!(radios.len(), 5);
        assert_eq!(
            window.within(efforts).find_by_label("High").checked(),
            Some(true)
        );
        window.within(efforts).click(3usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(efforts).find_by_label("Very high").checked(),
            Some(true)
        );
        window.click("assessment-provider-key", cx);
        window.input("test.value", cx);
        assert_eq!(
            window.find("assessment-provider-key").role(),
            Some(Role::PasswordInput)
        );
        assert_eq!(window.find("assessment-provider-key").value(), None);
        window.click("save-assessment-provider", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = facade.state().desktop_assessment_provider().unwrap();
    assert!(saved.configured());
    assert_eq!(saved.base_url(), neondojo::match_assessment::OMLX_BASE_URL);
    assert_eq!(saved.model(), "my-assessment-model");
    assert_eq!(saved.reasoning_effort(), None);
    assert_eq!(
        saved.configured_reasoning_effort(),
        neondojo::match_assessment::ReasoningEffort::Xhigh
    );
    assert_eq!(facade.state().assessment_model(), saved.model());
    let restored = super::provider::load_credentials(&credential_path)
        .unwrap()
        .unwrap();
    assert!(restored.configured());
    assert_eq!(restored.model(), saved.model());
    assert_eq!(restored.base_url(), saved.base_url());
    assert_eq!(restored.reasoning_effort(), saved.reasoning_effort());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let permissions = std::fs::metadata(&credential_path).unwrap().permissions();
        assert_eq!(permissions.mode() & 0o777, 0o600);
    }
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("remove-assessment-provider", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(facade.state().desktop_assessment_provider().is_none());
    assert_eq!(facade.state().assessment_model(), fallback_model);
    assert_eq!(
        settings.read_with(cx, |view, _| view.provider.effort),
        facade.state().assessment_reasoning_effort()
    );
    assert!(!credential_path.exists());
    assert!(
        super::provider::load_credentials(&credential_path)
            .unwrap()
            .is_none()
    );
}

#[gpui_kit::test]
fn applying_host_settings_refreshes_analysis_without_assuming_gnubg_is_ready(
    cx: &mut TestAppContext,
) {
    let (window, settings) = open_settings(cx, SettingsCategory::Engines);
    let updates = Rc::new(std::cell::RefCell::new(Vec::new()));
    let _subscription = cx.update(|cx| {
        let updates = updates.clone();
        cx.subscribe(&settings, move |_, update: &EngineSettingsUpdated, _| {
            updates.borrow_mut().push(update.gnubg_available);
        })
    });

    let mut host = settings.read_with(cx, |view, _| view.draft.saved_host.clone());
    let apply = |cx: &mut TestAppContext, host| {
        let outcome = ApplyDraftOutcome {
            saved_host: Some(host),
            ..Default::default()
        };
        cx.update_window(window, |_, window, cx| {
            settings.update(cx, |view, cx| {
                view.apply_draft_outcome(outcome, None, window, cx);
            });
        })
        .unwrap();
    };
    host.parallel_analysis_jobs = Some(2);
    apply(cx, host.clone());
    assert_eq!(*updates.borrow(), [None]);

    host.gnubg_path = "/verified/gnubg".into();
    apply(cx, host);
    assert_eq!(*updates.borrow(), [None, Some(true)]);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn only_checks_of_the_saved_gnubg_installation_update_health(cx: &mut TestAppContext) {
    use std::{cell::Cell, os::unix::fs::PermissionsExt};

    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("gnubg");
    std::fs::write(
        &binary,
        "#!/bin/sh
echo 'GNU Backgammon fixture'
if [ \"$1\" = --version ]; then exit 0; fi
echo '    1. Cubeful 0-ply    8/5 6/5                      Eq.: +0.219'
echo '       0.551 0.174 0.013 - 0.449 0.124 0.005'
",
    )
    .unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();

    let (window, settings) = open_settings(cx, SettingsCategory::Engines);
    let checked = Rc::new(Cell::new(None));
    let _subscription = cx.update(|cx| {
        cx.background_executor().allow_parking();
        TokioBridge::init(cx).unwrap();
        let facade = crate::app_context::closed_test_facade(cx);
        settings.update(cx, |view, _| {
            view.facade = Some(facade);
            view.draft.draft_host.gnubg_path = binary.to_str().unwrap().into();
        });
        let checked = checked.clone();
        cx.subscribe(&settings, move |_, update: &EngineSettingsUpdated, _| {
            checked.set(update.gnubg_available);
        })
    });

    for saved in [false, true] {
        let task = cx
            .update_window(window, |_, window, cx| {
                settings.update(cx, |view, cx| {
                    if saved {
                        view.draft.saved_host = view.draft.draft_host.clone();
                    }
                    view.check_gnubg(window, cx);
                    view._gnubg_check_task.take().unwrap()
                })
            })
            .unwrap();
        task.await;
        cx.update(|cx| {
            assert_eq!(
                settings.read(cx).draft.gnubg_checked_version.as_deref(),
                Some("GNU Backgammon fixture")
            );
            assert_eq!(checked.get(), saved.then_some(true));
        });
    }
    std::fs::rename(&binary, dir.path().join("moved")).unwrap();
    let task = cx
        .update_window(window, |_, window, cx| {
            settings.update(cx, |view, cx| {
                view.check_gnubg(window, cx);
                view._gnubg_check_task.take().unwrap()
            })
        })
        .unwrap();
    task.await;
    assert_eq!(checked.get(), Some(false));
}

/// Backend stand-in that keeps the version rules of the real stores: a
/// profile save that changes a copied default (here the player name) raises
/// the host settings version, and `save_settings` refuses an older version.
struct FakeSettingsStore {
    revision: std::cell::Cell<i64>,
    host: std::cell::RefCell<neondojo::settings::AppSettings>,
    host_versions_sent: std::cell::RefCell<Vec<i64>>,
}

/// Runs the Apply steps the way `apply_draft` does, against `store`.
async fn apply_against(
    cx: &mut TestAppContext,
    window: gpui_kit::AnyWindowHandle,
    settings: &Entity<SettingsDialogView>,
    store: &Rc<FakeSettingsStore>,
) -> ApplyDraftOutcome {
    use chrono::Utc;
    use neondojo::configuration::{ConfigurationProfile, ConfigurationState};
    use neondojo::domain_error::DomainError;

    let (update_cfg, host_payload, saved_host) = settings.read_with(cx, |view, _| {
        let destinations = view.draft.dirty_destinations();
        (
            destinations.profile_config.then(|| UpdateConfiguration {
                expected_revision: view.draft.config_revision,
                configuration: view.draft.draft_config.clone(),
            }),
            destinations
                .host_engines
                .then(|| view.draft.host_settings_payload()),
            view.draft.saved_host.clone(),
        )
    });
    let (cfg_store, load_store, host_store) = (store.clone(), store.clone(), store.clone());
    let outcome = execute_apply_draft_steps(
        update_cfg,
        host_payload,
        saved_host,
        None,
        move |input| async move {
            if input.expected_revision != cfg_store.revision.get() {
                return Err(DomainError::conflict("revision conflict"));
            }
            let revision = cfg_store.revision.get() + 1;
            cfg_store.revision.set(revision);
            let mut host = cfg_store.host.borrow_mut();
            if host.player_name != input.configuration.general.player_name {
                host.player_name = input.configuration.general.player_name.clone();
                host.version += 1;
            }
            let now = Utc::now();
            Ok(ConfigurationState {
                revision,
                active_profile: ConfigurationProfile {
                    id: Uuid::nil(),
                    name: "Standard".into(),
                    revision,
                    configuration: input.configuration.clone(),
                    created_at: now,
                    updated_at: now,
                },
                current_configuration: input.configuration,
                dirty: false,
                differences: vec![],
                profile: None,
            })
        },
        move || async move { Ok(load_store.host.borrow().clone()) },
        move |payload| async move {
            host_store
                .host_versions_sent
                .borrow_mut()
                .push(payload.version);
            let mut host = host_store.host.borrow_mut();
            if payload.version != host.version {
                return Err(DomainError::conflict("settings changed"));
            }
            if payload.gnubg_path == "/invalid/gnubg" {
                return Err(DomainError::invalid("GNUbg binary not found"));
            }
            host.gnubg_path = payload.gnubg_path;
            host.gnubg_threads = payload.gnubg_threads;
            host.version += 1;
            Ok(host.clone())
        },
        |_| async { unreachable!("My player profile is unchanged") },
    )
    .await;
    let failed_step = outcome.failed_step;
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.apply_draft_outcome(outcome, None, window, cx);
        });
    })
    .unwrap();
    ApplyDraftOutcome {
        failed_step,
        ..Default::default()
    }
}

#[gpui_kit::test]
async fn apply_keeps_saved_steps_and_never_reports_its_own_profile_save_as_a_conflict(
    cx: &mut TestAppContext,
) {
    use neondojo::configuration::ConfigurationLocale;
    use std::cell::RefCell;

    let applied_events: Rc<RefCell<Vec<AppliedSettingsEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let applied_capture = Rc::clone(&applied_events);
    let (window, settings) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| {
                SettingsDialogView::new(
                    SettingsCategory::General,
                    None,
                    None,
                    ModalBusyLock::new_entity(false, cx),
                    Some(Rc::new(move |ev, _, _| {
                        applied_capture.borrow_mut().push(ev);
                    })),
                    window,
                    cx,
                )
            })
        })
        .unwrap()
    });
    let store = settings.read_with(cx, |view, _| {
        let mut host = view.draft.saved_host.clone();
        host.player_name = view.draft.saved_config.general.player_name.clone();
        Rc::new(FakeSettingsStore {
            revision: std::cell::Cell::new(view.draft.config_revision),
            host: std::cell::RefCell::new(host),
            host_versions_sent: RefCell::new(Vec::new()),
        })
    });
    let edit = |cx: &mut TestAppContext, f: &dyn Fn(&mut SettingsDraft)| {
        settings.update(cx, |view, _| f(&mut view.draft));
    };

    // 1. The profile saves, then the GNUbg path is refused. The refusal is the
    //    path error, not a conflict caused by Apply's own profile save.
    let start_revision = store.revision.get();
    edit(cx, &|draft| {
        draft.draft_config.general.player_name = "Alice".into();
        draft.draft_config.general.locale = ConfigurationLocale::De;
        draft.draft_host.gnubg_path = "/invalid/gnubg".into();
    });
    let outcome = apply_against(cx, window, &settings, &store).await;
    assert_eq!(outcome.failed_step, Some(ApplyDraftStep::HostSettings));
    settings.read_with(cx, |view, _| {
        assert_eq!(view.draft.config_revision, start_revision + 1);
        assert_eq!(view.draft.saved_config.general.player_name, "Alice");
        assert!(!view.draft.dirty_destinations().profile_config);
        assert!(view.draft.dirty_destinations().host_engines);
        assert!(!view.conflict, "{:?}", view.save_error);
        assert!(view.save_error.is_some());
        assert_eq!(view.draft.saved_host.version, store.host.borrow().version);
    });
    assert_eq!(applied_events.borrow().len(), 1);
    assert_eq!(
        applied_events.borrow()[0].play_defaults.revision,
        start_revision + 1
    );
    assert_eq!(cx.read(current_locale), Locale::De);

    // 2. Retrying with a valid path and another profile edit saves both.
    edit(cx, &|draft| {
        draft.draft_host.gnubg_path = "/valid/gnubg".into();
        draft.draft_config.general.play_sounds = false;
    });
    let outcome = apply_against(cx, window, &settings, &store).await;
    assert_eq!(outcome.failed_step, None);
    settings.read_with(cx, |view, _| {
        assert!(!view.conflict);
        assert!(view.save_error.is_none());
        assert!(!view.draft.is_dirty());
        assert_eq!(view.draft.config_revision, start_revision + 2);
        assert_eq!(view.draft.saved_host.gnubg_path, "/valid/gnubg");
    });

    // 3. A profile-only Apply followed by a host-only Apply: the second one
    //    used to send the version from before the profile save.
    edit(cx, &|draft| {
        draft.draft_config.general.player_name = "Bob".into()
    });
    assert_eq!(
        apply_against(cx, window, &settings, &store)
            .await
            .failed_step,
        None
    );
    edit(cx, &|draft| draft.draft_host.gnubg_threads = Some(2));
    let outcome = apply_against(cx, window, &settings, &store).await;
    assert_eq!(outcome.failed_step, None);
    settings.read_with(cx, |view, _| {
        assert!(!view.conflict, "{:?}", view.save_error);
        assert!(!view.draft.is_dirty());
    });
    assert_eq!(store.host.borrow().gnubg_threads, Some(2));

    // 4. A host field changed elsewhere is still a conflict, and the unapplied
    //    host edit stays in the draft.
    {
        let mut host = store.host.borrow_mut();
        host.gnubg_path = "/elsewhere/gnubg".into();
        host.version += 1;
    }
    edit(cx, &|draft| {
        draft.draft_config.general.player_name = "Carol".into();
        draft.draft_host.gnubg_threads = Some(4);
    });
    let outcome = apply_against(cx, window, &settings, &store).await;
    assert_eq!(outcome.failed_step, Some(ApplyDraftStep::HostSettings));
    settings.read_with(cx, |view, _| {
        assert!(view.conflict);
        assert_eq!(view.draft.saved_config.general.player_name, "Carol");
        assert_eq!(view.draft.draft_host.gnubg_threads, Some(4));
        assert_eq!(view.draft.saved_host.gnubg_path, "/valid/gnubg");
    });
    assert_eq!(store.host.borrow().gnubg_threads, Some(2));
    let sent = store.host_versions_sent.borrow();
    assert_eq!(sent.len(), 4, "host saves in steps 1, 2, 3 and 4");
}

#[gpui_kit::test]
async fn settings_busy_locks_recover_after_tokio_join_errors(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};

    let (window, settings) = open_settings(cx, SettingsCategory::Engines);
    cx.update(|cx| {
        cx.background_executor().allow_parking();
        TokioBridge::init(cx).unwrap();
    });
    let interrupted = I18n::t(Locale::En, "app", "error.taskInterrupted");

    // 1. run_profile_mutation clears `saving` and `busy` when its Tokio task panics.
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.run_profile_mutation(window, cx, async move {
                panic!("simulated profile mutation panic");
            });
            assert!(view.saving);
            assert!(view.busy.is_busy_cx(cx));
        });
    })
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    while settings.read_with(cx, |view, cx| view.saving || view.busy.is_busy_cx(cx)) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for profile mutation busy lock to clear after an interruption"
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    settings.read_with(cx, |view, _| {
        assert_eq!(view.profile_error.as_deref(), Some(interrupted));
    });

    // 2. check_gnubg clears `checking_gnubg` on an interruption.
    let gnubg_task = cx
        .update_window(window, |_, window, cx| {
            settings.update(cx, |view, cx| {
                view.gnubg_check_generation = view.gnubg_check_generation.wrapping_add(1);
                let generation = view.gnubg_check_generation;
                view.checking_gnubg = true;
                let panicking = TokioBridge::spawn_read(cx, async move {
                    panic!("simulated gnubg check panic");
                });
                view.observe_check_gnubg(
                    generation,
                    view.draft.draft_host.gnubg_path.clone(),
                    view.draft.draft_host.gnubg_threads,
                    panicking,
                    window,
                    cx,
                );
                view._gnubg_check_task.take().unwrap()
            })
        })
        .unwrap();
    gnubg_task.await;
    settings.read_with(cx, |view, _| {
        assert!(!view.checking_gnubg);
    });

    // 3. load_from_backend clears `loading` on an interruption.
    let load_task = cx
        .update_window(window, |_, window, cx| {
            settings.update(cx, |view, cx| {
                view.load_generation = view.load_generation.wrapping_add(1);
                let generation = view.load_generation;
                view.loading = true;
                let panicking = TokioBridge::spawn_read(cx, async move {
                    panic!("simulated settings load panic");
                });
                view.observe_load_from_backend(generation, panicking, window, cx);
                view._load_task.take().unwrap()
            })
        })
        .unwrap();
    load_task.await;
    settings.read_with(cx, |view, _| {
        assert!(!view.loading);
    });

    // 4. apply_draft clears `saving` and `busy` and reports the failure on an interruption.
    let apply_task = cx
        .update_window(window, |_, window, cx| {
            settings.update(cx, |view, cx| {
                view.saving = true;
                view.busy.set_busy_cx(true, cx);
                view.conflict = true;
                let panicking = TokioBridge::spawn_write(cx, async move {
                    panic!("simulated settings apply panic");
                });
                view.observe_apply_draft(panicking, Some(GuardedDestination::Close), window, cx)
            })
        })
        .unwrap();
    apply_task.await;
    settings.read_with(cx, |view, cx| {
        assert!(!view.saving);
        assert!(!view.busy.is_busy_cx(cx));
        assert!(!view.conflict);
        assert_eq!(view.save_error.as_deref(), Some(interrupted));
    });
}

#[gpui_kit::test]
async fn board_settings_updates_move_preview_arrow_color_and_opacity(cx: &mut TestAppContext) {
    let (window, settings) =
        open_settings_with_state(cx, SettingsCategory::Board, LocalUiState::default());

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let view = settings.read(cx);
        assert_eq!(
            view.draft.draft_config.appearance.move_preview_arrow_color,
            "orange"
        );
        assert_eq!(
            view.draft
                .draft_config
                .appearance
                .move_preview_arrow_opacity,
            100
        );
        assert!(window.find("settings-arrow-color-orange").visible());
        assert!(window.find("settings-arrow-color-blue").visible());
        assert_eq!(
            window.find("settings-arrow-opacity-value").label(),
            Some("100%")
        );

        // Selecting a preset color swatch updates the draft and marks Settings dirty.
        window.click("settings-arrow-color-blue", cx);
        window.render_frame(cx);
        let view = settings.read(cx);
        assert_eq!(
            view.draft.draft_config.appearance.move_preview_arrow_color,
            "blue"
        );
        assert!(view.is_dirty());

        // Adjusting the opacity slider updates the draft and percentage readout live.
        let slider = view.arrow_opacity_slider.clone();
        slider.update(cx, |s, cx| {
            s.set_value(60.0, window, cx);
            cx.emit(gpui_kit::component::slider::SliderEvent::Change(
                gpui_kit::component::slider::SliderValue::Single(60.0),
            ));
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            settings
                .read(cx)
                .draft
                .draft_config
                .appearance
                .move_preview_arrow_opacity,
            60
        );
        assert_eq!(
            window.find("settings-arrow-opacity-value").label(),
            Some("60%")
        );
    })
    .unwrap();
}

fn open_settings_in_root(
    cx: &mut TestAppContext,
    category: SettingsCategory,
    state: LocalUiState,
    persist_path: Option<PathBuf>,
) -> (gpui_kit::AnyWindowHandle, Entity<SettingsDialogView>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(state, false, cx);
        let mut settings_entity = None;
        let window = gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let view = cx.new(|cx| {
                SettingsDialogView::new(
                    category,
                    None,
                    persist_path,
                    ModalBusyLock::new_entity(false, cx),
                    None,
                    window,
                    cx,
                )
            });
            settings_entity = Some(view.clone());
            cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
        })
        .unwrap()
        .0;
        (window, settings_entity.unwrap())
    })
}

#[gpui_kit::test]
async fn saved_board_theme_captures_all_four_slots_validates_name_and_restores_on_click(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let persist_path = dir.path().join("ui-state.json");
    let (window, settings) = open_settings_in_root(
        cx,
        SettingsCategory::Board,
        LocalUiState::default(),
        Some(persist_path.clone()),
    );

    // Customize board, checkers, cube, and dice independently.
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |v, cx| {
            let a = &mut v.draft.draft_config.appearance;
            a.board_theme = "walnut".into();
            a.checker_theme = Some("ion".into());
            a.cube_theme = Some("slate".into());
            a.dice_theme = Some("terra-rossa".into());
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Walnut")
        );
        window.click("settings-save-board-theme", cx);
        window.render_frame(cx);
        assert!(window.find("board-theme-name-input").visible());

        // Blank name is rejected and keeps the modal open.
        window.click("board-theme-name-confirm", cx);
        window.render_frame(cx);
        assert!(window.find("board-theme-name-error").visible());
        assert!(window.find("board-theme-name-input").visible());

        // Enter a valid name and confirm.
        window.click("board-theme-name-input", cx);
        window.input("Club Night", cx);
        window.render_frame(cx);
        window.click("board-theme-name-confirm", cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    let saved_id = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let view = settings.read(cx);
            assert_eq!(view.saved_board_themes.len(), 1);
            let saved = &view.saved_board_themes[0];
            assert_eq!(saved.name, "Club Night");
            assert_eq!(saved.board_theme, "walnut");
            assert_eq!(saved.checker_theme.as_deref(), Some("ion"));
            assert_eq!(saved.cube_theme.as_deref(), Some("slate"));
            assert_eq!(saved.dice_theme.as_deref(), Some("terra-rossa"));
            assert_eq!(
                window.find("settings-board-preview-pane").label(),
                Some("Preview: Club Night")
            );
            let tile_id = format!("settings-saved-board-tile-wrap-{}", saved.id);
            assert!(window.find(SharedString::from(tile_id)).visible());
            saved.id
        })
        .unwrap();

    // Verify atomic persistence to ui-state.json.
    LocalUiState::flush_pending_saves();
    let loaded = LocalUiState::load_or_default(&persist_path);
    assert_eq!(loaded.saved_board_themes.len(), 1);
    assert_eq!(loaded.saved_board_themes[0].id, saved_id);
    assert_eq!(loaded.saved_board_themes[0].name, "Club Night");

    // Duplicate case-insensitive name is rejected.
    cx.update_window(window, |_, window, cx| {
        window.click("settings-save-board-theme", cx);
        window.render_frame(cx);
        window.click("board-theme-name-input", cx);
        window.input("club night", cx);
        window.render_frame(cx);
        window.click("board-theme-name-confirm", cx);
        window.render_frame(cx);
        assert!(window.find("board-theme-name-error").visible());
        window.click("board-theme-name-cancel", cx);
        window.render_frame(cx);

        // Switch away to a completely different combination.
        settings.update(cx, |v, cx| {
            let a = &mut v.draft.draft_config.appearance;
            a.board_theme = "forest".into();
            a.checker_theme = Some("carbon".into());
            a.cube_theme = None;
            a.dice_theme = Some("match-board".into());
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Forest")
        );

        // Clicking the saved theme tile restores all four slots and updates the preview.
        let tile_id = format!("settings-saved-board-tile-wrap-{saved_id}");
        window.click(SharedString::from(tile_id), cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Club Night")
        );
        let a = &settings.read(cx).draft.draft_config.appearance;
        assert_eq!(a.board_theme, "walnut");
        assert_eq!(a.checker_theme.as_deref(), Some("ion"));
        assert_eq!(a.cube_theme.as_deref(), Some("slate"));
        assert_eq!(a.dice_theme.as_deref(), Some("terra-rossa"));

        // Apply commits the restored combination into saved_config.
        window.click("settings-modal-apply", cx);
        let committed = &settings.read(cx).draft.saved_config.appearance;
        assert_eq!(committed.board_theme, "walnut");
        assert_eq!(committed.checker_theme.as_deref(), Some("ion"));
        assert_eq!(committed.cube_theme.as_deref(), Some("slate"));
        assert_eq!(committed.dice_theme.as_deref(), Some("terra-rossa"));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn saved_board_theme_supports_update_rename_and_delete_without_changing_active_draft(
    cx: &mut TestAppContext,
) {
    let club_id = Uuid::new_v4();
    let match_id = Uuid::new_v4();
    let state = LocalUiState {
        saved_board_themes: vec![
            SavedBoardTheme {
                id: club_id,
                name: "Club Night".into(),
                board_theme: "walnut".into(),
                checker_theme: Some("ion".into()),
                cube_theme: None,
                dice_theme: Some("match-board".into()),
            },
            SavedBoardTheme {
                id: match_id,
                name: "Match Day".into(),
                board_theme: "slate".into(),
                checker_theme: None,
                cube_theme: None,
                dice_theme: Some("match-board".into()),
            },
        ],
        ..LocalUiState::default()
    };
    let (window, settings) = open_settings_in_root(cx, SettingsCategory::Board, state, None);

    // Update "Club Night" with a new customized combination.
    cx.update_window(window, |_, window, cx| {
        settings.update(cx, |v, cx| {
            let a = &mut v.draft.draft_config.appearance;
            a.board_theme = "viridian".into();
            a.checker_theme = Some("pelagic".into());
            a.cube_theme = Some("carbon".into());
            a.dice_theme = None;
            cx.notify();
        });
        window.render_frame(cx);
        window.click(
            SharedString::from(format!("settings-saved-board-update-{club_id}")),
            cx,
        );
        window.render_frame(cx);
        window.click("board-theme-confirm-action", cx);
        window.render_frame(cx);

        let updated = settings
            .read(cx)
            .saved_board_themes
            .iter()
            .find(|t| t.id == club_id)
            .unwrap();
        assert_eq!(updated.board_theme, "viridian");
        assert_eq!(updated.checker_theme.as_deref(), Some("pelagic"));
        assert_eq!(updated.cube_theme.as_deref(), Some("carbon"));
        assert_eq!(updated.dice_theme, None);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Club Night")
        );

        // Rename "Club Night": rejecting duplicate name "match day", then accepting "Tournament Set".
        window.click(
            SharedString::from(format!("settings-saved-board-rename-{club_id}")),
            cx,
        );
        window.render_frame(cx);
        window.click("board-theme-name-input", cx);
        window.press("cmd-a", cx);
        window.input("match day", cx);
        window.render_frame(cx);
        window.click("board-theme-name-confirm", cx);
        window.render_frame(cx);
        assert!(window.find("board-theme-name-error").visible());

        window.click("board-theme-name-input", cx);
        window.press("cmd-a", cx);
        window.input("Tournament Set", cx);
        window.render_frame(cx);
        window.click("board-theme-name-confirm", cx);
        window.render_frame(cx);

        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Tournament Set")
        );
        assert_eq!(
            settings
                .read(cx)
                .saved_board_themes
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Match Day", "Tournament Set"]
        );

        // Delete "Tournament Set" and verify current draft settings remain intact.
        window.click(
            SharedString::from(format!("settings-saved-board-delete-{club_id}")),
            cx,
        );
        window.render_frame(cx);
        window.click("board-theme-confirm-action", cx);
        window.render_frame(cx);

        let view = settings.read(cx);
        assert_eq!(view.saved_board_themes.len(), 1);
        assert_eq!(view.saved_board_themes[0].id, match_id);
        let a = &view.draft.draft_config.appearance;
        assert_eq!(a.board_theme, "viridian");
        assert_eq!(a.checker_theme.as_deref(), Some("pelagic"));
        assert_eq!(a.cube_theme.as_deref(), Some("carbon"));
        assert_eq!(a.dice_theme, None);
        assert_eq!(
            window.find("settings-board-preview-pane").label(),
            Some("Preview: Viridian")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn prompt_editor_keeps_drafts_and_applies_the_selected_entry_without_a_key(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assessment-prompts.json");
    let (handle, settings) = open_settings(cx, SettingsCategory::AiProvider);
    let facade = cx.update(|cx| {
        TokioBridge::init(cx).unwrap();
        crate::app_context::closed_test_facade(cx)
    });
    let picker = "assessment-prompt-picker";
    cx.update_window(handle, |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.facade = Some(facade.clone());
            view.provider.credentials_path = Some(dir.path().join("assessment-provider.json"));
            cx.notify();
        });
        window.render_frame(cx);
        window.click("provider-prompts-tab", cx);
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("Match coach"));
        window.click(picker, cx);
        window.input("Quick review", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.update_window(handle, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("Quick review"));
        assert!(settings.read(cx).draft.can_apply(false));
        window.click("assessment-prompt-copy", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("assessment-prompt-name").value(),
            Some("Quick review 2")
        );
        window.click("assessment-prompt-delete", cx);
    })
    .unwrap();
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("assessment-prompt-new", cx);
        window.render_frame(cx);
        assert!(!settings.read(cx).draft.can_apply(false));
        window.click("assessment-prompt-name", cx);
        window.input("My coach", cx);
        window.click("assessment-prompt-editor", cx);
        window.input("Focus on the cube.", cx);
        window.press("enter", cx);
        window.input("Use short sentences.", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(settings.read(cx).draft.can_apply(false));
        assert_eq!(facade.state().assessment_prompts().unwrap().selected, 0);
        assert!(!path.exists());
        window.click("provider-connection-tab", cx);
        window.render_frame(cx);
        window.click("provider-prompts-tab", cx);
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("My coach"));
        window.click("settings-modal-apply", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = provider::load_prompts(&path).unwrap();
    assert_eq!(saved.entries.len(), 4);
    assert_eq!(saved.active().unwrap().name, "My coach");
    assert_eq!(
        saved.active().unwrap().text,
        "Focus on the cube.\nUse short sentences."
    );
    assert!(facade.state().assessment_prompts().as_deref() == Some(&saved));
    assert!(!dir.path().join("assessment-provider.json").exists());
    cx.update_window(handle, |_, window, cx| {
        assert!(!settings.read(cx).has_unsaved_changes());
        window.render_frame(cx);
        window.click("assessment-prompt-editor", cx);
        window.press("cmd-a", cx);
        window.input("Revised", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.provider.credentials_path = None;
            view.apply_draft(None, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        let view = settings.read(cx);
        assert!(view.save_error.is_some());
        assert!(view.has_unsaved_changes());
        assert!(!view.saving);
        assert!(facade.state().assessment_prompts().as_deref() == Some(&saved));
        settings.update(cx, |view, cx| {
            view.draft.discard();
            view.sync_inputs_from_draft(window, cx);
            assert!(!view.has_unsaved_changes());
        });
    })
    .unwrap();
}

#[test]
fn old_prompt_files_get_stable_ids_and_renames_keep_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assessment-prompts.json");
    std::fs::write(&path, r#"{"selected":0,"entries":[{"name":"Match coach","text":"Original"},{"name":"My coach","text":"Custom"}]}"#).unwrap();
    let mut prompts = provider::load_prompts(&path).unwrap();
    assert!(prompts == provider::load_prompts(&path).unwrap());
    assert_eq!(
        prompts.entries[0].id,
        provider::load_prompts(&dir.path().join("missing"))
            .unwrap()
            .entries[0]
            .id
    );
    let id = prompts.entries[1].id;
    prompts.entries[1].name = "Renamed".into();
    provider::write_local_file(&path, &prompts).unwrap();
    assert_eq!(provider::load_prompts(&path).unwrap().entries[1].id, id);
    prompts.entries[0].id = id;
    assert!(!prompts.valid());
}

#[test]
fn prompt_file_distinguishes_first_run_empty_and_invalid_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assessment-prompts.json");
    let mut prompts = provider::load_prompts(&path).unwrap();
    assert!(prompts.valid());
    assert_eq!(prompts.entries.len(), 3);
    prompts.entries[1].name = " MATCH COACH ".into();
    assert!(!prompts.valid());
    prompts.entries[1].name = "My own".into();
    prompts.entries[1].text = " \n\t".into();
    assert!(!prompts.valid());
    prompts.entries[1].text = "ü".repeat(16_001);
    assert!(!prompts.valid());
    prompts.entries.clear();
    provider::write_local_file(&path, &prompts).unwrap();
    assert!(provider::load_prompts(&path).unwrap().active().is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    prompts.selected = 1;
    provider::write_local_file(&path, &prompts).unwrap();
    assert!(provider::load_prompts(&path).is_err());
    std::fs::write(&path, b"broken").unwrap();
    assert!(provider::load_prompts(&path).is_err());
}

#[gpui_kit::test]
fn enhanced_can_be_saved_independently_for_analysis_and_play(cx: &mut TestAppContext) {
    for (category, group, depths, play) in [
        (
            SettingsCategory::Analysis,
            "settings-analysis-engine-group",
            "settings-analysis-depth-group",
            false,
        ),
        (
            SettingsCategory::Play,
            "settings-play-engine-group",
            "settings-play-strength-group",
            true,
        ),
    ] {
        let (window, settings) = open_settings(cx, category);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let choices = window.within(group).find_all_by_role(Role::RadioButton);
            let index = choices
                .iter()
                .position(|choice| choice.label() == Some("TachiAI Enhanced"))
                .unwrap();
            assert!(choices[index].visible());
            window.within(group).click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label("TachiAI").checked(),
                Some(false)
            );
            assert_eq!(
                window
                    .within(group)
                    .find_by_label("TachiAI Enhanced")
                    .checked(),
                Some(true)
            );
            window.within(depths).click(2usize, cx);
            window.render_frame(cx);
            window.click("settings-modal-apply", cx);
            let config = &settings.read(cx).draft.saved_config;
            let (engine, depth) = if play {
                (&config.play.engine, config.play.plies)
            } else {
                (&config.analysis.engine, config.analysis.plies)
            };
            assert_eq!((engine, depth), (&ConfigurationEngine::TachiAiEnhanced, 3));
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn an_interrupted_opening_book_call_unlocks_the_dialog(cx: &mut gpui_kit::TestAppContext) {
    use super::analysis::OpeningBookDialogView;

    let (window, facade) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(Default::default(), false, cx);
        crate::i18n::set_locale(Locale::De, cx);
        let (window, _) =
            gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| gpui_kit::Empty))
                .unwrap();
        (
            window,
            crate::app_context::connect_interrupted_test_backend(cx),
        )
    });
    let message = I18n::t(Locale::De, "app", "error.taskInterrupted");
    let (view, busy) = cx
        .update_window(window, |_, window, cx| {
            let busy = ModalBusyLock::new_entity(false, cx);
            let lock = busy.clone();
            let view = cx.new(|cx| {
                let empty = String::new;
                OpeningBookDialogView::new(
                    Some(facade),
                    empty(),
                    empty(),
                    empty(),
                    lock,
                    window,
                    cx,
                )
            });
            (view, busy)
        })
        .unwrap();
    type Action = fn(&mut OpeningBookDialogView, &mut Window, &mut Context<OpeningBookDialogView>);
    let actions: [(&str, Action); 4] = [
        ("load", |_, _, _| {}),
        ("check GNUbg book", |view, window, cx| {
            view.check_bgdb(window, cx)
        }),
        ("check XG book", |view, window, cx| {
            view.check_xg(window, cx)
        }),
        ("save", |view, window, cx| view.save(window, cx)),
    ];
    for (name, action) in actions {
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.error_message = None;
                action(view, window, cx);
            });
            assert!(busy.is_busy_cx(cx), "{name}");
        })
        .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            assert!(!busy.is_busy_cx(cx), "{name}");
            assert_eq!(
                view.read(cx).error_message.as_deref(),
                Some(message),
                "{name}"
            );
            assert!(!view.read(cx).conflict, "{name}");
        });
    }
}
