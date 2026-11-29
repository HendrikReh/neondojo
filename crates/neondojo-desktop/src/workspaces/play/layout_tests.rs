//! Exercise painted board geometry, pointer dispatch, and dialog clipping in a desktop viewport.
use super::*;
use crate::keybindings::register_keybindings;
use crate::theme::{NeonPaletteId, ThemeMode};
use gpui_kit::{
    AnyWindowHandle, Bounds, TestAppContext, WindowBounds, WindowOptions, size, test::TestWindowExt,
};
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

#[gpui_kit::test]
async fn new_match_explains_disabled_presets_and_accepts_supported_strengths(
    cx: &mut TestAppContext,
) {
    use neondojo::engines::SageDifficulty;

    let (window, play) = open_play(cx);
    for locale in Locale::LANGUAGES {
        let (unavailable, unsupported, missing_one, missing_three) = match locale {
            Locale::En => (
                "NeonGammon is unavailable.",
                "does not support difficulty presets",
                "Beginner, Casual, and Intermediate requires verified 1-ply",
                "Full Strength requires verified 3-ply",
            ),
            Locale::De => (
                "NeonGammon ist nicht verfügbar.",
                "unterstützt keine Spielstufen",
                "Einstieg, Hobby und Fortgeschritten muss die Suchtiefe 1-ply",
                "Volle Stärke muss die Suchtiefe 3-ply",
            ),
        };
        for (available, presets, depths, explanation, beginner, full) in [
            (false, Some(false), vec![], Some(unavailable), false, false),
            (
                true,
                Some(false),
                vec![1, 2, 3],
                Some(unsupported),
                false,
                false,
            ),
            (true, Some(true), vec![2, 3], Some(missing_one), false, true),
            (
                true,
                Some(true),
                vec![1, 2],
                Some(missing_three),
                true,
                false,
            ),
            (true, Some(true), vec![1, 2, 3], None, true, true),
            (true, None, vec![1, 2, 3], None, true, true),
        ] {
            cx.update_window(window, |_, window, cx| {
                crate::i18n::set_locale(locale, cx);
                play.update(cx, |ws, cx| {
                    ws.setup_choices.select_engine("bgsage");
                    ws.engines = vec![EngineInfo {
                        id: "bgsage".into(),
                        name: "NeonGammon".into(),
                        available,
                        version: None,
                        fork: None,
                        plies: depths,
                        difficulty_presets: presets,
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
                let mut selected = None;
                for (button, difficulty, enabled) in [
                    (
                        "play-setup-preset-beginner",
                        SageDifficulty::Beginner,
                        beginner,
                    ),
                    (
                        "play-setup-preset-full_strength",
                        SageDifficulty::FullStrength,
                        full,
                    ),
                ] {
                    window.click(button, cx);
                    if enabled {
                        selected = Some(difficulty);
                    }
                    assert_eq!(play.read(cx).setup_choices.bot_difficulty, selected);
                }
                if available {
                    window.click("play-setup-top-two", cx);
                    assert!(play.read(cx).setup_choices.bot_top_two);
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
    for locale in Locale::LANGUAGES {
        for engine in ["gnubg", "bgsage"] {
            for mode in [PlayMode::Training, PlayMode::Tutor] {
                cx.update_window(window, |_, window, cx| {
                    crate::i18n::set_locale(locale, cx);
                    play.update(cx, |ws, cx| {
                        ws.setup_choices.select_engine(engine);
                        ws.setup_choices.mode = mode;
                        cx.notify();
                    });
                    window.render_frame(cx);
                    let content = window.find("play-setup-form").bounds();
                    let body = window.find("play-setup-dialog-body").bounds();
                    let start = window.find("play-setup-start").bounds();
                    let workspace = window.find("play-workspace").bounds();
                    assert!(
                        content.bottom() <= body.bottom() + px(1.),
                        "{locale:?} {engine} {mode:?}: body {body:?}, content {content:?}"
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
            play.read(cx).turn_entity().read(cx).step_pairs(),
            [(8, 5), (6, 5)]
        );
        window.click("play-action-confirm", cx);
    })
    .unwrap();
    assert_eq!(confirmed.get(), Some(0));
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
    cx.update_window(window, |_, window, cx| {
        window.click("play-coach-details", cx);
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
        assert!(window.try_find("play-coach-toolbar").is_none());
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
async fn training_feedback_keeps_continue_visible_with_many_alternatives(cx: &mut TestAppContext) {
    let (window, play) = open_play(cx);
    cx.update(|cx| {
        let mut decision = super::tests::make_pending_decision("move", false, "bad");
        decision.alternatives = (0..24)
            .map(|index| neondojo::play::PlayAlternative {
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
