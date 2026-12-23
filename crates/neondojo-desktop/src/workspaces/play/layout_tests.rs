//! Exercise painted board geometry, pointer dispatch, and dialog clipping in a desktop viewport.
use super::*;
use crate::keybindings::register_keybindings;
use crate::theme::{NeonPaletteId, ThemeMode};
use crate::ui::play_mode::PLAY_MODES;
use gpui_kit::{
    AnyWindowHandle, Bounds, TestAppContext, WindowBounds, WindowOptions, size, test::TestWindowExt,
};
use neondojo::api::MatchAnalysisEngine;
use neondojo::engines::NeonGammonDifficulty;
use neondojo_i18n::Locale;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

struct Frame(Entity<PlayWorkspace>);

impl Render for Frame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Leave room for the application header and footer around our isolated workspace.
        div()
            .v_flex()
            .size_full()
            .pt(px(76.))
            .pb(px(42.))
            .child(self.0.clone())
    }
}

fn open_play(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<PlayWorkspace>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Light, false, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Default::default(),
                size(px(1440.), px(900.)),
            ))),
            ..Default::default()
        };
        let (window, frame) = gpui_kit::open_window(opts, cx, |window, cx| {
            let play = cx.new(|cx| PlayWorkspace::new_for_test(window, cx));
            cx.new(|_| Frame(play))
        })
        .unwrap();
        (window, frame.read(cx).0.clone())
    })
}

/// Leaving Competition warns about the rating only once the player has decided
/// something. Before that, returning to Competition keeps the match rated.
#[gpui_kit::test]
fn leaving_competition_warns_only_after_the_first_decision(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
    for played in [false, true] {
        if played {
            let mut own_move = session.history[0].clone();
            own_move.player = session.human_player;
            session.history.push(own_move);
        }
        cx.update_window(window, |_, window, cx| {
            play.update(cx, |ws, cx| {
                ws.session_entity.update(cx, |se, cx| {
                    se.set_session_for_test(session.clone(), false, cx)
                });
                ws.switch_mode(PlayMode::Coach, window, cx);
            });
        })
        .unwrap();
        assert_eq!(cx.has_pending_prompt(), played);
    }
    cx.simulate_prompt_answer("Stay in Competition");
}

fn neongammon_with_presets() -> EngineInfo {
    EngineInfo {
        id: "neongammon".into(),
        name: "NeonGammon".into(),
        plies: vec![1, 2, 3, 4],
        available: true,
        version: None,
        fork: None,
        max_parallel_threads: None,
    }
}

#[gpui_kit::test]
fn retention_checker_hover_sweep_reuses_play_workspace(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let board = cx.update(|cx| {
        let session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
        play.read(cx)
            .session_entity()
            .clone()
            .update(cx, |se, cx| se.set_session_for_test(session, false, cx));
        play.read(cx).board_stage.read(cx).board_view().clone()
    });
    cx.run_until_parked();
    let before = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.reset_layout_stats();
            play.read(cx).render_count()
        })
        .unwrap();
    for point in [Some(8), Some(6), None] {
        cx.update(|cx| {
            board.update(cx, |_, cx| {
                cx.emit(neondojo_board::BoardEvent::SourceHovered(point))
            })
        });
        cx.update_window(window, |_, window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(play.read(cx).board_stage.read(cx).hovered_source(), point);
        })
        .unwrap();
    }
    cx.update_window(window, |_, window, cx| {
        assert!(window.layout_stats().views_reused > 0);
        assert_eq!(
            play.read(cx).render_count(),
            before,
            "hover rebuilt PlayWorkspace"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_match_radios_offer_only_supported_strengths(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        let engines = "play-setup-engine-group";
        let strengths = "play-setup-strength-group";
        let top_two = "2-ply + Top-2 re-evaluation (10 mEq)";
        let full = "Full Strength · 3-ply checkers / 2-ply cube · ≈ 0.3 PR";
        let assert_strengths = |window: &mut Window, labels: &[&str], checked: &str| {
            let radios = window
                .within(strengths)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), labels.len());
            for (radio, &label) in radios.iter().zip(labels) {
                assert_eq!(radio.label(), Some(label));
                assert_eq!(radio.checked(), Some(label == checked));
            }
        };
        play.update(cx, |ws, cx| {
            ws.engines = vec![neongammon_with_presets()];
            cx.notify();
        });
        window.render_frame(cx);
        assert_strengths(window, &["1-ply", "2-ply", "3-ply"], "1-ply");
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        let all_strengths = [
            "1-ply",
            "2-ply",
            top_two,
            "Beginner · ≈ 25.8 PR",
            "Casual · ≈ 15.9 PR",
            "Intermediate · ≈ 7.6 PR",
            full,
        ];
        assert_strengths(window, &all_strengths, "2-ply");
        window.resize(size(px(1710.), px(1112.)));
        window.render_frame(cx);
        for _ in 0..64 {
            if window.within(strengths).find(1usize).focused() == Some(true) {
                break;
            }
            window.focus_next(cx);
            window.render_frame(cx);
        }
        assert_eq!(window.within(strengths).find(1usize).focused(), Some(true));
        for locale in [Locale::De, Locale::En] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            for (key, index) in [
                ("home", 0usize),
                ("right", 1),
                ("right", 2),
                ("down", 3),
                ("end", 6),
                ("right", 0),
                ("up", 6),
            ] {
                window.press(key, cx);
                let radio = window.within(strengths).find(index);
                assert_eq!(radio.checked(), Some(true));
                assert_eq!(radio.focused(), Some(true));
            }
        }
        for (index, preset) in [
            NeonGammonDifficulty::Beginner,
            NeonGammonDifficulty::Casual,
            NeonGammonDifficulty::Intermediate,
            NeonGammonDifficulty::FullStrength,
        ]
        .into_iter()
        .enumerate()
        {
            window.within(strengths).click(index + 3, cx);
            window.render_frame(cx);
            assert_strengths(window, &all_strengths, all_strengths[index + 3]);
            let ws = play.read(cx);
            let req = ws.setup_choices.to_create_request(&ws.engines).unwrap();
            assert_eq!(req.play_engine.as_deref(), Some("neongammon"));
            assert_eq!(
                (req.play_difficulty, req.play_plies, req.play_top_two),
                (Some(preset), None, None)
            );
        }
        window.within(engines).click(1usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &all_strengths, full);
        window.within(strengths).click(2usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &all_strengths, top_two);
        let ws = play.read(cx);
        let req = ws.setup_choices.to_create_request(&ws.engines).unwrap();
        assert_eq!(
            (req.play_plies, req.play_top_two, req.play_difficulty),
            (Some(2), Some(true), None)
        );

        play.update(cx, |ws, cx| {
            ws.engines[0].available = false;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.within(engines).find(1usize).disabled(), Some(true));
        assert!(
            window
                .within("play-setup-form")
                .find_all_by_role(gpui_kit::Role::RadioButton)
                .iter()
                .all(|radio| !radio.path().contains(&strengths.into()))
        );
        let ws = play.read(cx);
        assert!(ws.setup_choices.to_create_request(&ws.engines).is_none());
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        assert_strengths(window, &["1-ply", "2-ply", "3-ply"], "1-ply");
    })
    .unwrap();
}

#[gpui_kit::test]
fn reopening_new_match_restores_the_latest_applied_strength(cx: &mut TestAppContext) {
    use crate::ui::engine_choices::PlyStrength;

    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        let group = "play-setup-strength-group";
        let saved = SavedPlayDefaults {
            engine: MatchAnalysisEngine::NeonGammonNative,
            strength: PlyStrength::TopTwo,
            revision: 2,
            ..SavedPlayDefaults::default()
        };
        play.update(cx, |ws, cx| {
            ws.engines = vec![neongammon_with_presets()];
            ws.set_play_defaults(saved, cx);
        });
        window.render_frame(cx);
        assert_eq!(window.within(group).find(2usize).checked(), Some(true));

        window.within(group).click(3usize, cx);
        play.update(cx, |ws, cx| {
            // A settings change applies to the next match. Keep this draft's preset.
            ws.set_play_defaults(
                SavedPlayDefaults {
                    revision: 3,
                    ..saved
                },
                cx,
            );
            ws.set_play_defaults(SavedPlayDefaults::default(), cx);
        });
        window.render_frame(cx);
        assert_eq!(window.within(group).find(3usize).checked(), Some(true));
        play.update(cx, |ws, cx| {
            ws.setup_open = false;
            ws.open_new_match_setup(window, cx);
        });
        window.render_frame(cx);
        assert_eq!(window.within(group).find(2usize).checked(), Some(true));
        let ws = play.read(cx);
        let request = ws.setup_choices.to_create_request(&ws.engines).unwrap();
        assert_eq!(
            (
                request.play_plies,
                request.play_top_two,
                request.play_difficulty
            ),
            (Some(2), Some(true), None)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_match_length_radios_set_the_requested_length(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        let group = "play-setup-length-group";
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("5 points").checked(),
            Some(true)
        );
        for (index, length) in [0, 1, 3, 5, 7, 9, 11, 15, 21, 25].into_iter().enumerate() {
            window.within(group).click(index, cx);
            window.render_frame(cx);
            let radios = window
                .within(group)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 10);
            for (i, radio) in radios.iter().enumerate() {
                assert!(radio.visible());
                assert_eq!(radio.checked(), Some(i == index));
            }
            let ws = play.read(cx);
            assert_eq!(
                ws.setup_choices
                    .to_create_request(&ws.engines)
                    .unwrap()
                    .match_length,
                length
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_match_radios_open_with_the_saved_checker_color_and_length(cx: &mut TestAppContext) {
    use crate::shell::{AppShell, WorkspaceId};
    let (window, shell) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AppShell::new(None, window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_settings_modal_at(SettingsCategory::Play, window, cx)
        });
        window.render_frame(cx);
        let settings_lengths = "settings-play-length-group";
        let radios = window
            .within(settings_lengths)
            .find_all_by_role(gpui_kit::Role::RadioButton);
        let labels = [
            "Money game",
            "3 points",
            "5 points",
            "7 points",
            "9 points",
            "11 points",
        ];
        assert_eq!(radios.len(), labels.len());
        for (radio, label) in radios.iter().zip(labels) {
            assert!(radio.visible());
            assert_eq!(radio.label(), Some(label));
            assert_eq!(radio.checked(), Some(label == "7 points"));
        }
        window.within(settings_lengths).click(0usize, cx);
        let settings_colors = "settings-play-color-group";
        assert_eq!(
            window
                .within(settings_colors)
                .find_by_label("White")
                .checked(),
            Some(true)
        );
        window.within(settings_colors).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .within(settings_colors)
                .find_by_label("Black")
                .checked(),
            Some(true)
        );
        let settings = shell.read(cx).active_settings_view().unwrap();
        let draft = settings.read(cx).draft();
        assert_eq!(draft.draft_config.play.match_length, 0);
        assert_eq!(draft.saved_config.play.match_length, 7);
        assert_eq!(draft.draft_config.play.human_player, 1);
        assert_eq!(draft.saved_config.play.human_player, 0);
        window.click("settings-modal-apply", cx);
        window.click("settings-modal-done", cx);
        shell.update(cx, |shell, cx| {
            shell.select_workspace(WorkspaceId::Play, window, cx)
        });
        let play = shell.read(cx).play_workspace().unwrap();
        let colors = "play-setup-color-group";
        let assert_color = |window: &mut Window, cx: &mut App, side: i32| {
            window.render_frame(cx);
            let radios = window
                .within(colors)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 2);
            for (radio, (value, label)) in radios.iter().zip([(0, "White"), (1, "Black")]) {
                assert!(radio.visible());
                assert_eq!(radio.label(), Some(label));
                assert_eq!(radio.checked(), Some(side == value));
            }
            let ws = play.read(cx);
            assert_eq!(
                ws.setup_choices
                    .to_create_request(&ws.engines)
                    .unwrap()
                    .human_player,
                side
            );
        };
        assert_color(window, cx, 1);
        let lengths = "play-setup-length-group";
        assert_eq!(
            window.within(lengths).find_by_label("Money game").checked(),
            Some(true)
        );
        window.within(lengths).click(9usize, cx);
        window.within(colors).click(0usize, cx);
        assert_color(window, cx, 0);
        window.within(colors).click(1usize, cx);
        assert_color(window, cx, 1);
        window.within(colors).click(0usize, cx);
        play.update(cx, |ws, cx| {
            let saved = ws.setup_choices.saved.unwrap();
            ws.set_play_defaults(
                SavedPlayDefaults {
                    revision: saved.revision + 1,
                    ..saved
                },
                cx,
            );
        });
        assert_color(window, cx, 0);
        assert_eq!(
            window.within(lengths).find_by_label("25 points").checked(),
            Some(true)
        );
        window.click("play-setup-dialog-close", cx);
        window.render_frame(cx);
        window.click("play-empty-new-match", cx);
        assert_color(window, cx, 1);
        assert_eq!(
            window.within(lengths).find_by_label("Money game").checked(),
            Some(true)
        );
        let ws = play.read(cx);
        assert_eq!(
            ws.setup_choices
                .to_create_request(&ws.engines)
                .unwrap()
                .match_length,
            0
        );

        // An existing profile can hold a point count outside either preset list.
        play.update(cx, |ws, cx| {
            let saved = ws.setup_choices.saved.unwrap();
            ws.set_play_defaults(
                SavedPlayDefaults {
                    match_length: 13,
                    revision: saved.revision + 1,
                    ..saved
                },
                cx,
            );
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(lengths).find_by_label("13 points").checked(),
            Some(true)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_match_uses_the_applied_play_mode_until_the_player_selects_one(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        let group = "play-setup-mode-group";
        play.update(cx, |ws, cx| {
            ws.set_play_defaults(
                SavedPlayDefaults {
                    mode: PlayMode::Training,
                    revision: 2,
                    ..SavedPlayDefaults::default()
                },
                cx,
            );
            // A setup metadata read started before Apply can finish afterwards.
            ws.set_play_defaults(
                SavedPlayDefaults {
                    mode: PlayMode::Coach,
                    revision: 1,
                    ..SavedPlayDefaults::default()
                },
                cx,
            );
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Training").checked(),
            Some(true)
        );
        let ws = play.read(cx);
        assert_eq!(
            ws.setup_choices
                .to_create_request(&ws.engines)
                .unwrap()
                .play_mode,
            None
        );

        window.within(group).click("tutorHelp", cx);
        play.update(cx, |ws, cx| {
            ws.set_play_defaults(
                SavedPlayDefaults {
                    mode: PlayMode::Competition,
                    revision: 3,
                    ..SavedPlayDefaults::default()
                },
                cx,
            )
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Tutor").checked(),
            Some(true)
        );
        let ws = play.read(cx);
        assert_eq!(
            ws.setup_choices
                .to_create_request(&ws.engines)
                .unwrap()
                .play_mode,
            Some(PlayMode::Tutor)
        );

        play.update(cx, |ws, cx| {
            ws.setup_open = false;
            ws.open_new_match_setup(window, cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Competition").checked(),
            Some(true)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_match_training_switch_overrides_only_this_match(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        let modes = "play-setup-mode-group";
        let switch = "play-setup-training-auto";
        let requested = |cx: &App| {
            let ws = play.read(cx);
            ws.setup_choices
                .to_create_request(&ws.engines)
                .unwrap()
                .training_auto_analysis
        };
        for saved in [false, true] {
            play.update(cx, |ws, cx| {
                ws.set_play_defaults(
                    SavedPlayDefaults {
                        mode: PlayMode::Training,
                        training_auto_analysis: saved,
                        ..SavedPlayDefaults::default()
                    },
                    cx,
                )
            });
            window.render_frame(cx);
            assert_eq!(window.find(switch).checked(), Some(saved));
            assert_eq!(requested(cx), None);
            window.click(switch, cx);
            window.render_frame(cx);
            assert_eq!(window.find(switch).checked(), Some(!saved));
            assert_eq!(requested(cx), Some(!saved));
            window.within(modes).click("coachHelp", cx);
            window.render_frame(cx);
            assert!(window.try_find(switch).is_none());
            window.within(modes).click("trainingHelp", cx);
            window.render_frame(cx);
            assert_eq!(window.find(switch).checked(), Some(!saved));
            window.click("play-setup-dialog-close", cx);
            window.render_frame(cx);
            window.click("play-empty-new-match", cx);
            window.render_frame(cx);
            assert_eq!(window.find(switch).checked(), Some(saved));
            assert_eq!(requested(cx), None);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_match_mode_radios_select_from_their_visible_descriptions(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let group = "play-setup-mode-group";
    cx.update_window(window, |_, window, cx| {
        for locale in Locale::LANGUAGES {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            for &(selected, _, help_key) in PLAY_MODES {
                window.within(group).click(help_key, cx);
                window.render_frame(cx);
                let radios = window
                    .within(group)
                    .find_all_by_role(gpui_kit::Role::RadioButton);
                assert_eq!(radios.len(), 4);
                for (radio, &(mode, key, help)) in radios.iter().zip(PLAY_MODES) {
                    assert_eq!(radio.label(), Some(I18n::t(locale, "play-mode", key)));
                    assert_eq!(
                        radio.description(),
                        Some(I18n::t(locale, "play-mode", help))
                    );
                    assert!(window.within(group).find(help).visible());
                    let description = window.within(group).find(help).bounds();
                    let form = window.find("play-setup-form").bounds();
                    assert!(
                        description.right() <= form.right(),
                        "{help}: {description:?} extends past {form:?}"
                    );
                    assert_eq!(radio.checked(), Some(mode == selected));
                }
                let ws = play.read(cx);
                let request = ws.setup_choices.to_create_request(&ws.engines).unwrap();
                assert_eq!(request.play_mode, Some(selected));
                assert_eq!(
                    window.try_find("play-setup-training-auto").is_some(),
                    selected == PlayMode::Training
                );
            }
        }
        play.update(cx, |ws, cx| {
            ws.session_entity.update(cx, |session, _| {
                assert!(session.acquire_test_mutation_lock())
            });
            cx.notify();
        });
        window.render_frame(cx);
        for radio in window
            .within(group)
            .find_all_by_role(gpui_kit::Role::RadioButton)
        {
            assert_eq!(radio.disabled(), Some(true));
        }
        window.within(group).click("competitionHelp", cx);
        assert_eq!(play.read(cx).setup_choices.mode(), PlayMode::Tutor);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn new_match_explains_unavailable_engine_and_accepts_supported_strengths(
    cx: &mut TestAppContext,
) {
    use neondojo::engines::NeonGammonDifficulty;

    let (window, play) = open_play(cx);
    for locale in Locale::LANGUAGES {
        let unavailable = match locale {
            Locale::En => "NeonGammon is unavailable because its networks are missing.",
            Locale::De => "NeonGammon ist nicht verfügbar, weil seine Netze fehlen.",
        };
        for (available, depths, explanation, beginner, full) in [
            (false, vec![], Some(unavailable), false, false),
            (true, vec![1, 2, 3, 4], None, true, true),
        ] {
            let top_two_supported = available && depths.contains(&2);
            cx.update_window(window, |_, window, cx| {
                crate::i18n::set_locale(locale, cx);
                play.update(cx, |ws, cx| {
                    ws.setup_choices.bot_engine = MatchAnalysisEngine::NeonGammonNative;
                    ws.engines = vec![EngineInfo {
                        id: "neongammon".into(),
                        name: "NeonGammon".into(),
                        available,
                        version: None,
                        fork: None,
                        plies: depths,
                        max_parallel_threads: None,
                    }];
                    cx.notify();
                });
                window.render_frame(cx);
                let note = window.try_find("play-setup-preset-explanation");
                if let Some(expected) = explanation {
                    let note = note.expect("disabled presets should have an explanation");
                    assert!(note.visible());
                    assert!(
                        note.label().unwrap().contains(expected),
                        "{:?}",
                        note.label()
                    );
                } else {
                    assert!(note.is_none());
                }
                use super::setup_dialog::MatchStrength;
                use crate::ui::engine_choices::PlyStrength;
                let strengths = "play-setup-strength-group";
                let radios: Vec<_> = window
                    .within("play-setup-form")
                    .find_all_by_role(gpui_kit::Role::RadioButton)
                    .into_iter()
                    .filter(|radio| radio.path().contains(&strengths.into()))
                    .collect();
                for (key, preset, supported) in [
                    ("beginner", NeonGammonDifficulty::Beginner, beginner),
                    ("full_strength", NeonGammonDifficulty::FullStrength, full),
                ] {
                    let label = I18n::t(locale, "play", key);
                    let index = radios
                        .iter()
                        .position(|r| r.label().is_some_and(|s| s.starts_with(label)));
                    assert_eq!(index.is_some(), supported);
                    if let Some(index) = index {
                        window.within(strengths).click(index, cx);
                        assert_eq!(
                            play.read(cx).setup_choices.strength,
                            MatchStrength::Preset(preset)
                        );
                    }
                }
                if top_two_supported {
                    let index = radios
                        .iter()
                        .position(|r| r.label() == Some(PlyStrength::TopTwo.label(locale).as_str()))
                        .unwrap();
                    window.within(strengths).click(index, cx);
                    assert_eq!(
                        play.read(cx).setup_choices.strength,
                        MatchStrength::Depth(PlyStrength::TopTwo)
                    );
                }
            })
            .unwrap();
        }
    }
}

#[gpui_kit::test]
async fn new_match_shows_all_settings_and_keeps_actions_visible_when_resized(
    cx: &mut TestAppContext,
) {
    let (window, play) = open_play(cx);
    cx.update(|cx| play.update(cx, |ws, _| ws.engines = vec![neongammon_with_presets()]));
    for locale in Locale::LANGUAGES {
        for engine in [
            MatchAnalysisEngine::Gnubg,
            MatchAnalysisEngine::NeonGammonNative,
        ] {
            for mode in [PlayMode::Training, PlayMode::Tutor] {
                cx.update_window(window, |_, window, cx| {
                    crate::i18n::set_locale(locale, cx);
                    play.update(cx, |ws, cx| {
                        ws.setup_choices.select_engine(engine, &ws.engines);
                        ws.setup_choices.mode_override = Some(mode);
                        cx.notify();
                    });
                    window.render_frame(cx);
                    let content = window.find("play-setup-form").bounds();
                    let body = window.find("play-setup-dialog-body").bounds();
                    let start = window.find("play-setup-start").bounds();
                    let workspace = window.find("play-workspace").bounds();
                    assert!(
                        content.bottom() <= body.bottom() + px(1.),
                        "{locale:?} {engine:?} {mode:?}: body {body:?}, content {content:?}"
                    );
                    assert!(start.top() >= body.bottom() && start.bottom() <= workspace.bottom());
                })
                .unwrap();
            }
        }
    }
    let started = Rc::new(Cell::new(false));
    let observed = started.clone();
    cx.update(|cx| {
        cx.observe_keystrokes(move |event, _, _| {
            if event
                .action
                .as_ref()
                .is_some_and(|action| action.partial_eq(&StartPlayMatch))
            {
                observed.set(true);
            }
        })
        .detach()
    });
    cx.simulate_window_resize(window, size(px(680.), px(520.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let content = window.find("play-setup-form").bounds();
        let body = window.find("play-setup-dialog-body").bounds();
        let card = window.find("play-setup-dialog").bounds();
        let workspace = window.find("play-workspace").bounds();
        let start = window.find("play-setup-start").bounds();
        assert!(card.top() >= workspace.top() && card.bottom() <= workspace.bottom());
        assert!(content.size.height > body.size.height && body.size.height > px(80.));
        assert!(start.top() >= body.bottom() && start.bottom() <= card.bottom());
        window.scroll(
            "play-setup-dialog-body",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.0), px(-300.0))),
            cx,
        );
        assert!(window.find("play-setup-form").bounds().top() < content.top());
        assert_eq!(window.find("play-setup-start").bounds(), start);
        play.update(cx, |ws, cx| ws.open_new_match_setup(window, cx));
        window.press("cmd-enter", cx);
    })
    .unwrap();
    assert!(
        started.get(),
        "the focused compact dialog should handle the Start shortcut"
    );
}

#[gpui_kit::test]
async fn painted_sources_complete_a_checker_turn_across_a_resize(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let board = cx.update(|cx| play.read(cx).board_stage.read(cx).board_view().clone());
    cx.update_window(window, |_, window, cx| {
        window.click("play-setup-dialog-close", cx);
        window.render_frame(cx);
        let idle = board.read(cx).last_hitboxes().board_bounds;
        assert!(
            idle.size.width > px(600.) && idle.size.height > px(400.),
            "{idle:?}"
        );
    })
    .unwrap();

    let confirmed = Rc::new(Cell::new(None));
    cx.update(|cx| {
        let observed = confirmed.clone();
        cx.subscribe(&play.read(cx).board_stage.clone(), move |_, event, _| {
            if let PlayStageEvent::Confirm(index) = event {
                observed.set(Some(*index));
            }
        })
        .detach();
        let session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
        play.read(cx).session_entity().clone().update(cx, |se, cx| {
            se.set_session_for_test(session, false, cx);
        });
    });

    let animation = cx.update(|cx| play.read(cx).animation_entity().clone());
    for (source, width, height) in [(8, 1440., 900.), (6, 1024., 720.)] {
        cx.simulate_window_resize(window, size(px(width), px(height)));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let hits = board.read(cx).last_hitboxes();
            let target = hits
                .point_targets
                .iter()
                .find(|(n, _)| *n == source)
                .unwrap()
                .1;
            assert!(
                hits.board_bounds.size.width > px(420.) && target.size.width > px(18.),
                "{width}×{height}: {:?}, {target:?}",
                hits.board_bounds
            );
            assert_eq!(hits.hit_test_point(target.center()), Some(source));
            let origin = window.find("play-live-board").bounds().origin;
            window.click_at("play-live-board", target.center() - origin, cx);
        })
        .unwrap();
        cx.update_window(window, |_, window, cx| {
            let before = animation.read(cx).tick_count();
            window.simulate_next_frame(cx);
            assert!(
                animation.read(cx).tick_count() > before,
                "a source click must schedule its own frame"
            );
            // Finish this flight deterministically, without sleeping the UI thread.
            animation.update(cx, |a, cx| {
                a.sample_at(Instant::now() + Duration::from_secs(1), cx)
            });
        })
        .unwrap();
    }
    cx.update_window(window, |_, window, cx| {
        assert_eq!(
            play.read(cx).turn_entity().read(cx).checker().step_pairs(),
            [(8, 5), (6, 5)]
        );
        window.click("play-action-confirm", cx);
    })
    .unwrap();
    assert_eq!(confirmed.get(), Some(0));
}

#[gpui_kit::test]
fn more_actions_dismisses_and_opens_forfeit_confirmation(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        window.click("play-setup-dialog-close", cx);
        let session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
        play.read(cx).session_entity().clone().update(cx, |se, cx| {
            se.set_session_for_test(session, false, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("play-header-more", cx);
        window.render_frame(cx);
        assert!(window.find("play-menu-new-match").visible());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!play.read(cx).more_menu_open);
        window.click("play-header-more", cx);
        window.click("play-menu-forfeit", cx);
        assert!(play.read(cx).forfeit_open);
        assert!(!play.read(cx).more_menu_open);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn keyboard_move_menu_stages_the_selected_step_in_live_play(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update_window(window, |_, window, cx| {
        window.click("play-setup-dialog-close", cx);
        let session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
        play.read(cx).session_entity().clone().update(cx, |se, cx| {
            se.set_session_for_test(session, false, cx);
        });
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        for _ in 0..64 {
            if window.find("board-move-chooser").focused() == Some(true) {
                break;
            }
            window.focus_next(cx);
            window.render_frame(cx);
        }
        assert_eq!(window.find("board-move-chooser").focused(), Some(true));
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(
            window
                .within("popup-menu")
                .find_by_label("Move from 6 to 5")
                .visible()
        );
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.update(|cx| {
        let turn = play.read(cx).turn_entity().read(cx);
        assert_eq!(turn.checker().step_pairs(), [(6, 5)]);
        assert_eq!(turn.checker().steps()[0].die, 1);
        assert_eq!(turn.completed_move_index(true), None);
    });
}

#[gpui_kit::test]
async fn coach_dice_continue_the_pending_move_and_details_allow_a_retry(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
    let mut decision = super::tests::make_pending_decision("move", false, "very_bad");
    decision.loss = Some(0.3);
    decision.first_loss = decision.loss;
    session.pending_decision = Some(decision.clone());

    let enter_presses = Rc::new(Cell::new(0));
    cx.update(|cx| {
        let observed = enter_presses.clone();
        cx.observe_keystrokes(move |event, _, _| {
            if event
                .action
                .as_ref()
                .is_some_and(|a| a.partial_eq(&PrimaryPlayStep))
            {
                observed.set(observed.get() + 1);
            }
        })
        .detach();
    });
    let continuations = Rc::new(Cell::new(0));
    let (board, sessions) = cx.update(|cx| {
        let stage = play.read(cx).board_stage.clone();
        let observed = continuations.clone();
        cx.subscribe(&stage, move |_, event, _| {
            if matches!(event, PlayStageEvent::ContinueDecision) {
                observed.set(observed.get() + 1);
            }
        })
        .detach();
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| {
            se.set_session_for_test(session.clone(), false, cx)
        });
        (stage.read(cx).board_view().clone(), sessions)
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("play-coach-continue").label(), Some("Continue"));
        window.press("enter", cx);
        let hits = board.read(cx).last_hitboxes();
        let origin = window.find("play-live-board").bounds().origin;
        window.click_at(
            "play-live-board",
            hits.dice_pair_bounds.unwrap().center() - origin,
            cx,
        );
    })
    .unwrap();
    assert_eq!(continuations.get(), 1);
    assert_eq!(
        enter_presses.get(),
        1,
        "Enter continues inline Coach feedback"
    );
    // Details is a stage event; it reaches the workspace once the update ends.
    cx.update_window(window, |_, window, cx| {
        window.click("play-coach-details", cx)
    })
    .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-coach-details-dialog").visible());
        assert!(window.try_find("play-feedback-continue").is_none());
        window.press("enter", cx);
        assert_eq!(
            window.find("play-feedback-retry").label(),
            Some("Try again")
        );
        window.click("play-feedback-retry", cx);
        // The test has no backend. Details stays open until a retry response arrives.
        assert!(window.find("play-coach-details-dialog").visible());
    })
    .unwrap();
    assert_eq!(
        enter_presses.get(),
        1,
        "Enter in Details must not submit the move"
    );
    decision.action = None;
    decision.move_index = None;
    decision.retry_count = 1;
    session.pending_decision = Some(decision);
    session.version += 1;
    cx.update(|cx| sessions.update(cx, |se, cx| se.set_session_for_test(session, false, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-coach-details-dialog").is_none());
        assert!(window.try_find("play-coach-panel").is_none());
        assert_eq!(
            window.find("play-action-confirm").label(),
            Some("Confirm turn")
        );
        assert!(
            !board
                .read(cx)
                .last_hitboxes()
                .source_hover_targets
                .is_empty()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn coach_feedback_replaces_the_turn_toolbar_without_resizing_the_board(
    cx: &mut TestAppContext,
) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
    let sessions = cx.update(|cx| {
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| {
            se.set_session_for_test(session.clone(), false, cx)
        });
        sessions
    });
    let before = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-board-toolbar").visible());
            assert!(window.try_find("play-coach-panel").is_none());
            (
                window.find("play-live-board").bounds(),
                window.find("play-board-toolbar").bounds(),
            )
        })
        .unwrap();

    let mut decision = super::tests::make_pending_decision("move", false, "very_bad");
    decision.loss = Some(0.3);
    session.pending_decision = Some(decision);
    session.version += 1;
    cx.update(|cx| sessions.update(cx, |se, cx| se.set_session_for_test(session, false, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-board-toolbar").is_none());
        let panel = window.find("play-coach-panel").bounds();
        assert_eq!(window.find("play-live-board").bounds(), before.0);
        assert_eq!(panel.origin.x, before.1.origin.x);
        assert_eq!(panel.size.width, before.1.size.width);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn side_column_shows_both_players_and_keeps_the_board_size_on_the_bot_turn(
    cx: &mut TestAppContext,
) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Roll, PlayMode::Coach);
    session.scores = [1, 2];
    let sessions = cx.update(|cx| {
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| {
            se.set_session_for_test(session.clone(), false, cx)
        });
        sessions
    });
    let board = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("play-player-card-human").label(),
                Some("Alice, 167 pips · 0 off")
            );
            let opponent = window.find("play-player-card-opponent");
            let opponent = opponent.label().unwrap();
            assert!(opponent.ends_with(", 167 pips · 0 off, GNUbg · 1-ply"));
            assert!(window.find("play-match-info").visible());

            // The scoreboard shows your score left of the match length and
            // the points each side still needs.
            let scoreboard = window.find("play-scoreboard");
            let label = scoreboard.label().unwrap();
            assert!(
                label.starts_with("Match to 5 points. Alice 1, needs 4. "),
                "{label}"
            );
            assert!(label.ends_with(" 2, needs 3. Game 1"), "{label}");
            let human_score = window.find("play-scoreboard-human").bounds();
            let length = window.find("play-scoreboard-length").bounds();
            let opponent_score = window.find("play-scoreboard-opponent").bounds();
            assert!(human_score.right() <= length.left());
            assert!(length.right() <= opponent_score.left());
            let column = window.find("play-side-column").bounds();
            assert!(scoreboard.bounds().right() <= column.right());
            assert!(window.find("play-board-toolbar").visible());
            let human = window.find("play-player-card-human").bounds();
            let opponent = window.find("play-player-card-opponent").bounds();
            assert!(
                opponent.origin.y < human.origin.y,
                "opponent card sits on top"
            );
            window.find("play-live-board").bounds()
        })
        .unwrap();

    // The turn toolbar leaves on the bot's turn, but the column and board stay.
    session.position.player = 1;
    session.phase = PlayPhase::Move;
    session.version += 1;
    cx.update(|cx| sessions.update(cx, |se, cx| se.set_session_for_test(session, false, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-board-toolbar").is_none());
        assert!(window.find("play-side-column").visible());
        assert_eq!(window.find("play-live-board").bounds(), board);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn player_cards_line_up_with_the_drawn_board_and_the_chooser_sits_in_the_toolbar(
    cx: &mut TestAppContext,
) {
    let (window, play) = open_play(cx);
    let session = super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
    let board = cx.update(|cx| {
        play.read(cx)
            .session_entity()
            .clone()
            .update(cx, |se, cx| se.set_session_for_test(session, false, cx));
        play.read(cx).board_stage.read(cx).board_view().clone()
    });
    // The first frame measures the drawn board; the column follows on the next.
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .within("play-board-toolbar")
                .find("board-move-chooser")
                .visible()
        );
        let canvas = window.find("play-live-board").bounds();
        let [top, bottom] = board.read(cx).fit_insets();
        let opponent = window.find("play-player-card-opponent").bounds();
        let human = window.find("play-player-card-human").bounds();
        let drawn_top = f32::from(canvas.top() + top);
        let drawn_bottom = f32::from(canvas.bottom() - bottom);
        assert!((f32::from(opponent.top()) - drawn_top).abs() < 1.0);
        assert!((f32::from(human.bottom()) - drawn_bottom).abs() < 1.0);

        // The turn status and toolbar sit midway between the player cards.
        let panel = window.find("play-side-turn-panel").bounds();
        let gap_above = f32::from(panel.top() - opponent.bottom());
        let gap_below = f32::from(human.top() - panel.bottom());
        assert!(
            gap_above > 16.0,
            "panel leaves the opponent card: {gap_above}"
        );
        assert!(
            (gap_above - gap_below).abs() < 1.0,
            "panel is centered: {gap_above} above, {gap_below} below"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn coach_cube_feedback_continues_from_the_dice_or_the_cube(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Roll, PlayMode::Coach);
    let mut decision = super::tests::make_pending_decision("roll", false, "bad");
    decision.move_index = None;
    decision.loss = Some(0.08);
    session.pending_decision = Some(decision.clone());

    let events = Rc::new(std::cell::RefCell::new(Vec::new()));
    let (board, sessions) = cx.update(|cx| {
        let stage = play.read(cx).board_stage.clone();
        let observed = events.clone();
        cx.subscribe(&stage, move |_, event, _| {
            observed.borrow_mut().push(*event)
        })
        .detach();
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| {
            se.set_session_for_test(session.clone(), false, cx)
        });
        (stage.read(cx).board_view().clone(), sessions)
    });
    let click_board = |window: &mut Window, cx: &mut App, target: &str| {
        let hits = board.read(cx).last_hitboxes();
        let bounds = match target {
            "dice" => hits.dice_pair_bounds,
            _ => hits.cube_bounds,
        };
        let origin = window.find("play-live-board").bounds().origin;
        window.click_at("play-live-board", bounds.unwrap().center() - origin, cx);
    };

    // A skipped double continues (and rolls) from the bot's dice, not from the cube.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-coach-continue").visible());
        click_board(window, cx, "cube");
        assert!(
            events.borrow().is_empty(),
            "the cube must not roll or double"
        );
        click_board(window, cx, "dice");
    })
    .unwrap();
    assert_eq!(*events.borrow(), [PlayStageEvent::ContinueDecision]);

    // A double, take or drop continues from the cube.
    events.borrow_mut().clear();
    decision.action = Some("double".to_string());
    session.pending_decision = Some(decision);
    session.version += 1;
    cx.update(|cx| sessions.update(cx, |se, cx| se.set_session_for_test(session, false, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-coach-continue").visible());
        click_board(window, cx, "cube");
    })
    .unwrap();
    assert_eq!(*events.borrow(), [PlayStageEvent::ContinueDecision]);
}

#[gpui_kit::test]
async fn training_feedback_keeps_continue_visible_with_many_alternatives(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update(|cx| {
        let mut decision = super::tests::make_pending_decision("move", false, "bad");
        decision.alternatives = (0..24)
            .map(|index| neondojo::play::PlayAlternative {
                jacoby_cash: None,
                action: "move".into(),
                notation: "8/5 6/5".into(),
                move_index: Some(index),
                loss: index as f64 * 0.001,
                equity: None,
                probabilities: None,
                rating_decisions: 0,
            })
            .collect();
        let mut session = super::tests::make_session(PlayPhase::Move, PlayMode::Training);
        session.pending_decision = Some(decision);
        play.read(cx).session_entity().clone().update(cx, |se, cx| {
            se.set_session_for_test(session, false, cx);
        });
    });
    for (width, height) in [(1440., 900.), (1024., 720.)] {
        cx.simulate_window_resize(window, size(px(width), px(height)));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let body = window.find("play-feedback-dialog-body").bounds();
            let button = window.find("play-feedback-continue").bounds();
            assert!(button.top() >= body.top() && button.bottom() <= body.bottom());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn tutor_threshold_keeps_the_draft_until_commit(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let session = super::tests::make_session(PlayPhase::Move, PlayMode::Tutor);
    let commits = Rc::new(std::cell::RefCell::new(Vec::new()));
    let sessions = cx.update(|cx| {
        let observed = commits.clone();
        cx.subscribe(
            &play.read(cx).tutor_threshold_input.clone(),
            move |_, event: &DecimalInputCommit, _| {
                observed.borrow_mut().push(event.0.clone());
            },
        )
        .detach();
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| {
            se.set_session_for_test(session.clone(), false, cx)
        });
        sessions
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("play-live-tutor-threshold", cx);
        window.press("cmd-a", cx);
        window.input("0.07", cx);
    })
    .unwrap();

    // A turn checkpoint can arrive while the last digit is still being typed.
    cx.update(|cx| sessions.update(cx, |se, cx| se.set_session_for_test(session, true, cx)));
    assert!(commits.borrow().is_empty());
    cx.update_window(window, |_, window, cx| {
        window.input("5", cx);
        window.press("enter", cx);
        window.press("tab", cx);
    })
    .unwrap();
    assert_eq!(commits.borrow().as_slice(), ["0.075"]);
}

#[gpui_kit::test]
async fn space_swaps_dice_and_preserves_hover_preview_chain(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
    session.position.dice = vec![5, 3];
    let board_arr = crate::workspaces::play::interruption::board_array(&session.position.board);
    session.legal_turns = Some(crate::workspaces::play::turn::synchronous_checker_turns(
        &board_arr,
        0,
        [5, 3],
    ));

    let (board, focus) = cx.update(|cx| {
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| se.set_session_for_test(session, false, cx));
        (
            play.read(cx).board_stage.read(cx).board_view().clone(),
            play.read(cx).focus_handle(cx),
        )
    });

    cx.update_window(window, |_, window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
        board.update(cx, |_, cx| {
            cx.emit(neondojo_board::BoardEvent::SourceHovered(Some(13)));
        });
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            play.read(cx).board_stage.read(cx).hovered_source(),
            Some(13)
        );
        assert_eq!(
            play.read(cx).turn_entity().read(cx).checker().dice(),
            vec![5, 3]
        );
        assert_eq!(
            play.read(cx)
                .turn_entity()
                .read(cx)
                .checker()
                .preview_chain_for(13),
            vec![(13, 8), (8, 5)]
        );

        // Pressing Space swaps dice order and keeps the hovered source so arrows flip live.
        window.press("space", cx);
    })
    .unwrap();
    cx.run_until_parked();

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            play.read(cx).board_stage.read(cx).hovered_source(),
            Some(13)
        );
        assert_eq!(
            play.read(cx).turn_entity().read(cx).checker().dice(),
            vec![3, 5]
        );
        assert_eq!(
            play.read(cx)
                .turn_entity()
                .read(cx)
                .checker()
                .preview_chain_for(13),
            vec![(13, 10), (10, 5)]
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn right_click_on_board_undoes_last_checker_step(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let mut session = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
    session.position.dice = vec![5, 3];
    let board_arr = crate::workspaces::play::interruption::board_array(&session.position.board);
    session.legal_turns = Some(crate::workspaces::play::turn::synchronous_checker_turns(
        &board_arr,
        0,
        [5, 3],
    ));

    let board = cx.update(|cx| {
        let sessions = play.read(cx).session_entity().clone();
        sessions.update(cx, |se, cx| se.set_session_for_test(session, false, cx));
        play.read(cx).board_stage.read(cx).board_view().clone()
    });

    // Stage one step directly (without flight animation so undo is immediately allowed).
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let turn = play.read(cx).turn_entity().clone();
        turn.update(cx, |t, cx| {
            assert!(t.click_point(13, &board_arr, 0, true, false, cx).is_some());
        });
    })
    .unwrap();
    cx.run_until_parked();

    let (board_bounds, outside_point) = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                play.read(cx).turn_entity().read(cx).checker().step_pairs(),
                vec![(13, 8)]
            );
            let bounds = board.read(cx).last_hitboxes().board_bounds;
            let outside = gpui_kit::point(
                bounds.origin.x + bounds.size.width + px(24.0),
                bounds.center().y,
            );
            (bounds, outside)
        })
        .unwrap();

    // Right-clicking outside the board does not undo the staged step.
    cx.update_window(window, |_, window, cx| {
        use gpui_kit::InputEvent;
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                button: gpui_kit::MouseButton::Right,
                position: outside_point,
                modifiers: gpui_kit::Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();

    cx.update(|cx| {
        assert_eq!(
            play.read(cx).turn_entity().read(cx).checker().step_pairs(),
            vec![(13, 8)]
        );
    });

    // Right-clicking on the board undoes the staged step, matching the 'z' key.
    cx.update_window(window, |_, window, cx| {
        use gpui_kit::InputEvent;
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                button: gpui_kit::MouseButton::Right,
                position: board_bounds.center(),
                modifiers: gpui_kit::Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();

    cx.update(|cx| {
        assert!(
            play.read(cx)
                .turn_entity()
                .read(cx)
                .checker()
                .steps()
                .is_empty()
        );
    });
}

#[gpui_kit::test]
fn layout_cycle_and_explore_restore_the_exact_draft(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let s = super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
    let board = board_array(&s.position.board);
    let id = s.id;
    cx.update(|cx| {
        play.read(cx)
            .session_entity
            .clone()
            .update(cx, |se, cx| se.set_session_for_test(s, false, cx))
    });
    cx.update_window(window, |_, window, cx| {
        window.resize(size(px(1200.), px(720.)));
        play.update(cx, |ws, cx| {
            ws.options.clock = clock::TimeControl::Quick;
            ws.push_stage_snapshot(cx);
        });
        for locale in [Locale::En, Locale::De] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.find("play-scoreboard").visible());
            assert!(
                window.find("play-turn-guidance").bounds().bottom()
                    < window.find("play-player-card-human").bounds().top()
            );
            window.click("play-layout", cx);
            window.render_frame(cx);
            assert!(window.try_find("play-scoreboard").is_none());
            assert!(window.find("play-history-panel").visible());
            window.render_frame(cx);
            let toolbar = window.find("play-board-toolbar").bounds();
            let human = window.find("play-player-card-human").bounds();
            assert!(
                toolbar.bottom() <= human.top(),
                "{locale:?} {toolbar:?} {human:?}"
            );
            window.click("play-layout", cx);
            window.render_frame(cx);
            assert!(window.try_find("play-history-panel").is_none());
            assert!(window.find("play-action-confirm").visible());
            window.click("play-layout", cx);
        }
        let turn = play.read(cx).turn_entity.clone();
        turn.update(cx, |t, cx| {
            assert!(t.swap_dice(true, false, false, cx));
            assert!(t.click_point(6, &board, 0, true, false, cx).is_some());
        });
        let saved = turn.read(cx).checker().step_pairs();
        play.update(cx, |ws, cx| {
            ws.toggle_mark(cx);
            assert!(ws.marks.contains(&(id, 1, 1)));
            ws.explore(cx);
        });
        window.render_frame(cx);
        assert!(window.find("play-restore").visible());
        assert!(window.try_find("play-action-confirm").is_none());
        assert!(turn.read(cx).checker().steps().is_empty());
        window.click("play-restore", cx);
        window.render_frame(cx);
        assert_eq!(turn.read(cx).checker().step_pairs(), saved);
        assert_eq!(turn.read(cx).checker().dice(), vec![1, 3]);
        assert_eq!(play.read(cx).session(cx).unwrap().version, 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn history_final_counts_and_retry_preserve_staged_checker_input(cx: &mut TestAppContext) {
    use neondojo::play::{PlayHistorySnapshot, PlayHistorySnapshots};
    let (window, play) = open_play(cx);
    let mut s = super::tests::make_session(PlayPhase::Move, PlayMode::Coach);
    let board = board_array(&s.position.board);
    s.history[0].player = 0;
    s.history[0].dice = vec![3, 2];
    s.history[0].notation = "13/10 13/11".into();
    let mut before = s.position.clone();
    before.notation = s.history[0].notation.clone();
    before.dice = s.history[0].dice.clone();
    let mut after = before.clone();
    after.board = neondojo_board::apply_absolute_steps(&board, &[(13, 10), (13, 11)], 0).to_vec();
    let snaps = PlayHistorySnapshots {
        session_id: s.id,
        version: s.version,
        items: vec![PlayHistorySnapshot {
            index: 0,
            game_no: 1,
            move_no: 1,
            kind: "checker".into(),
            before,
            after,
        }],
    };
    cx.update(|cx| {
        play.read(cx)
            .session_entity
            .clone()
            .update(cx, |se, cx| se.set_session_for_test(s.clone(), false, cx))
    });
    cx.update_window(window, |_, window, cx| {
        let turn = play.read(cx).turn_entity.clone();
        turn.update(cx, |t, cx| {
            t.click_point(8, &board, 0, true, false, cx).unwrap();
        });
        play.update(cx, |ws, cx| {
            assert!(ws.review.select(&s, 0));
            ws.review.set_error(s.id, s.version, "offline".into());
            ws.push_stage_snapshot(cx);
            cx.notify();
        });
        window.render_frame(cx);
        window.click("play-review-retry", cx);
        assert_eq!(turn.read(cx).checker().step_pairs(), vec![(8, 5)]);
        play.update(cx, |ws, cx| {
            ws.review.set_snapshots(snaps);
            ws.review.set_view_mode(BoardViewMode::After);
            ws.push_stage_snapshot(cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("play-player-card-human").label(),
            Some("Alice, 162 pips · 0 off")
        );
        play.update(cx, |ws, cx| {
            ws.review.set_view_mode(BoardViewMode::Before);
            ws.push_stage_snapshot(cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("play-player-card-human").label(),
            Some("Alice, 167 pips · 0 off")
        );
        play.update(cx, |ws, cx| ws.exit_history_review(cx));
        assert_eq!(turn.read(cx).checker().step_pairs(), vec![(8, 5)]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn long_history_filters_both_kinds_and_hides_ratings_in_competition(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let mut s = super::tests::make_session(PlayPhase::Roll, PlayMode::Coach);
    s.history = vec![s.history[0].clone(); 120];
    let mut cube = super::tests::make_pending_decision("roll", true, "blunder");
    cube.first_loss = Some(0.134);
    cube.loss = Some(0.002);
    cube.severity = Some("none".into());
    let checker = super::tests::make_pending_decision("move", true, "bad");
    s.decisions = vec![cube, checker];
    let se = cx.update(|cx| play.read(cx).session_entity.clone());
    cx.update(|cx| se.update(cx, |se, cx| se.set_session_for_test(s.clone(), false, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-history-list").visible());
        window.click("play-history-filter", cx);
        window.render_frame(cx);
        window.click("play-history-filter", cx);
        window.render_frame(cx);
        assert!(window.find("play-history-cube-1").visible());
        assert!(
            window
                .find(format!("play-history-row-{}-1", s.id))
                .visible()
        );
    })
    .unwrap();
    s.play_mode = PlayMode::Competition;
    s.version += 1;
    cx.update(|cx| se.update(cx, |se, cx| se.set_session_for_test(s, false, cx)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-history-cube-1").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn one_legal_click_is_buffered_while_the_first_checker_flies(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    let s = super::tests::make_session(PlayPhase::Move, PlayMode::Competition);
    let (board, anim, turn) = cx.update(|cx| {
        let ws = play.read(cx);
        let (board, anim, turn, se) = (
            ws.board_stage.read(cx).board_view().clone(),
            ws.animation_entity.clone(),
            ws.turn_entity.clone(),
            ws.session_entity.clone(),
        );
        se.update(cx, |se, cx| se.set_session_for_test(s, false, cx));
        (board, anim, turn)
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !play
                .read(cx)
                .can_explore(play.read(cx).session(cx).unwrap(), cx)
        );
    })
    .unwrap();
    for pt in [8, 2, 6, 6] {
        cx.update(|cx| {
            board.update(cx, |_, cx| {
                cx.emit(neondojo_board::BoardEvent::PointClicked(pt))
            })
        });
    }
    cx.update(|cx| {
        assert_eq!(turn.read(cx).checker().step_pairs(), vec![(8, 5)]);
        anim.update(cx, |a, cx| {
            a.sample_at(Instant::now() + Duration::from_secs(1), cx)
        });
    });
    cx.update(|cx| {
        assert_eq!(turn.read(cx).checker().step_pairs(), vec![(8, 5), (6, 5)]);
        assert_eq!(play.read(cx).session(cx).unwrap().version, 1);
    });
}
