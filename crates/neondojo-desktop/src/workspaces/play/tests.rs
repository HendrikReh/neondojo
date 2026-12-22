use super::*;
use crate::keybindings::{CloseModal, register_keybindings};
use crate::theme::{NeonPaletteId, ThemeMode};
use crate::workspaces::play::board_dialog::{clamp_dialog_center, clamp_drag_offset};
use crate::workspaces::play::dialogs::project_resignation;
use crate::workspaces::play::interruption::{
    PlayTurnStatusContext, compute_play_turn_status, double_unavailable_reason_key,
    is_resignation_declined, native_steps,
};
use crate::workspaces::play::turn::{PlayTurnEntity, synchronous_checker_turns};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext, WindowOptions};
use neondojo::configuration::ErrorThresholds;
use neondojo::domain_error::{DomainError, ErrorKind};
use neondojo::engines::NeonGammonDifficulty;
use neondojo::model::Position;
use neondojo::play::{
    OpeningRoll, PlayDecision, PlayEngine, PlayHistory, PlayMove, PlayPhase, PlayStep,
};
use neondojo_board::{DieUsage, checker_frame};
use neondojo_i18n::Locale;
use neondojo_rules::backgammon::initial_board;
use std::time::{Duration, Instant};

pub(crate) fn make_session(phase: PlayPhase, mode: PlayMode) -> PlaySession {
    let id = Uuid::new_v4();
    PlaySession {
        opponent: neondojo::play::PlayOpponent::Bot,
        opponent_name: None,
        manual_dice: false,
        can_take_back: false,
        take_back_count: 0,
        paused: false,
        engine_snapshots: {
            let snapshot = neondojo::settings::EngineSnapshot::gnubg("gnubg");
            neondojo::play::PlayEngineSnapshots {
                rules: snapshot.clone(),
                bot: snapshot.clone(),
                analysis: snapshot,
            }
        },
        game_results: None,
        library_match_id: Some(Uuid::new_v4()),
        learning_used: false,
        game_learning_used: false,
        money_session_ended: false,
        match_forfeited: false,
        study_report_id: None,
        study_report_version: None,
        review_game_no: None,
        review: None,
        play_mode: mode,
        tutor_threshold: 0.04,
        error_thresholds: ErrorThresholds::default(),
        training_auto_analysis: true,
        analysis_plies: 3,
        pending_decision: None,
        decisions: Vec::new(),
        id,
        version: 1,
        human_player: 0,
        human_name: "Alice".to_string(),
        match_length: 5,
        bearoff_direction: "right".to_string(),
        engine: PlayEngine {
            id: "gnubg".to_string(),
            version: "GNUbg 1.08".to_string(),
            plies: 1,
            top_two: false,
            difficulty: None,
        },
        position: Position {
            cube_enabled: Some(true),
            id: Uuid::new_v4(),
            match_uuid: id,
            ordinal: 0,
            game_no: 1,
            ply: 1,
            player: 0,
            dice: vec![3, 1],
            board: initial_board().to_vec(),
            position_id: "4HPwATDgc/ABMA".to_string(),
            gnubg_match_id: "MAAAAAAAAAAA".to_string(),
            notation: String::new(),
        },
        phase,
        can_double: true,
        legal_moves: vec![
            PlayMove {
                notation: "8/5 6/5".to_string(),
                steps: vec![PlayStep { from: 8, to: 5 }, PlayStep { from: 6, to: 5 }],
            },
            PlayMove {
                notation: "13/10 24/23".to_string(),
                steps: vec![PlayStep { from: 13, to: 10 }, PlayStep { from: 24, to: 23 }],
            },
        ],
        legal_turns: None,
        history: vec![PlayHistory {
            player: 1,
            dice: vec![6, 5],
            notation: "24/13".to_string(),
        }],
        scores: [0, 0],
        game_no: 1,
        winner: None,
        opening: None,
    }
}

pub(crate) fn make_pending_decision(action: &str, warning: bool, severity: &str) -> PlayDecision {
    PlayDecision {
        first_rating_decisions: None,
        rating_decisions: None,
        game_no: 1,
        history_index: 1,
        id: Uuid::new_v4(),
        action: Some(action.to_string()),
        move_index: Some(0),
        original_action: Some(action.to_string()),
        original_move_index: Some(0),
        original_notation: Some("8/5 6/5".to_string()),
        notation: Some("8/5 6/5".to_string()),
        warning,
        revealed: true,
        assisted: false,
        retry_count: 0,
        first_loss: Some(0.05),
        loss: Some(0.05),
        first_severity: Some(severity.to_string()),
        severity: Some(severity.to_string()),
        alternatives: Vec::new(),
        attempts: Vec::new(),
        committed: false,
    }
}

#[test]
fn double_status_names_the_player_who_offers_the_cube() {
    let mut session = make_session(PlayPhase::DoubleResponse, PlayMode::Competition);
    let status = |session: &PlaySession, locale| {
        compute_play_turn_status(
            locale,
            &PlayTurnStatusContext {
                session: Some(session),
                review_active: false,
                paused: false,
                visual: None,
                opening_phase: false,
                pending_roll: None,
                busy: false,
                hint_open: false,
                awaiting_feedback: false,
                forced_pass: false,
            },
            |player| if player == 0 { "Alice" } else { "Bob" }.to_string(),
        )
    };
    assert_eq!(status(&session, Locale::En), "The bot offers a double");

    // The position belongs to the player who has to answer.
    session.opponent = neondojo::play::PlayOpponent::Human;
    session.position.player = 0;
    assert_eq!(status(&session, Locale::En), "Bob offers a double");
    session.position.player = 1;
    assert_eq!(status(&session, Locale::En), "Alice offers a double");
    assert_eq!(status(&session, Locale::De), "Alice bietet ein Doppel an");
}

#[test]
fn play_interruption_enforces_exact_eight_level_priority_stack() {
    let mut session = make_session(PlayPhase::DoubleResponse, PlayMode::Tutor);
    session.pending_decision = Some(make_pending_decision("take", true, "bad"));

    // 1. blocked overrides everything
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: true,
            resign_open: true,
            hint_open: true,
            coaching: true,
            acknowledged: false,
        }),
        None
    );

    // 2. resign beats hint, coaching, cube, feedback
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: true,
            hint_open: true,
            coaching: true,
            acknowledged: false,
        }),
        Some(PlayInterruption::Resign)
    );

    // 3. hint beats coaching/cube when NOT competition
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: true,
            coaching: true,
            acknowledged: false,
        }),
        Some(PlayInterruption::Hint)
    );

    // Competition suppresses hint and falls through to cube
    let mut comp_session = session.clone();
    comp_session.play_mode = PlayMode::Competition;
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&comp_session),
            blocked: false,
            resign_open: false,
            hint_open: true,
            coaching: false,
            acknowledged: false,
        }),
        Some(PlayInterruption::Cube)
    );

    // 4. inline coaching suppresses cube/feedback dialogs
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: true,
            acknowledged: false,
        }),
        None
    );

    // 5. cube beats awaiting feedback
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: false,
            acknowledged: false,
        }),
        Some(PlayInterruption::Cube)
    );

    // 6. feedback beats game_over
    session.phase = PlayPhase::GameOver;
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: false,
            acknowledged: false,
        }),
        Some(PlayInterruption::Feedback)
    );

    // Routine roll without warning in Training/Coach is NOT awaiting feedback -> GameOver
    session.play_mode = PlayMode::Training;
    session.pending_decision = Some(make_pending_decision("roll", false, "none"));
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: false,
            acknowledged: false,
        }),
        Some(PlayInterruption::GameOver)
    );

    // 7 & 8. Money game unfinished returns GameOver until money_session_ended, then MatchOver until acknowledged
    session.pending_decision = None;
    session.match_length = 0;
    session.phase = PlayPhase::MatchOver;
    session.money_session_ended = false;
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: false,
            acknowledged: false,
        }),
        Some(PlayInterruption::GameOver)
    );
    session.money_session_ended = true;
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: false,
            acknowledged: false,
        }),
        Some(PlayInterruption::MatchOver)
    );
    assert_eq!(
        resolve_play_interruption(PlayInterruptionInput {
            session: Some(&session),
            blocked: false,
            resign_open: false,
            hint_open: false,
            coaching: false,
            acknowledged: true,
        }),
        None
    );
}

#[test]
fn play_session_single_flight_lock_rejects_concurrent_mutations_and_loads() {
    let mut ent = PlaySessionEntity::new(None);
    assert!(ent.can_start_mutation());
    assert!(ent.can_start_load());
    assert!(ent.acquire_test_mutation_lock());

    // While a non-abortable mutation is in flight, both concurrent mutations AND loads are rejected.
    assert!(ent.is_locked());
    assert!(ent.is_mutation_in_flight());
    assert!(!ent.can_start_mutation());
    assert!(!ent.can_start_load());
    assert!(!ent.acquire_test_mutation_lock());

    ent.release_test_mutation_lock();
    assert!(!ent.is_locked());
    assert!(ent.can_start_mutation());
    assert!(ent.can_start_load());
}

#[test]
fn play_turn_synchronous_legality_swap_undo_doubles_and_forced_pass() {
    let board = initial_board();
    let mut turn = PlayTurnEntity::new();
    turn.load_local_position(&board, 0, [3, 1]);

    assert_eq!(turn.checker().dice(), vec![3, 1]);
    assert!(!turn.forced_pass(true));
    assert!(turn.checker().can_swap(true));

    // Hovering point 8 previews destination 5 (preferred first die = 3).
    assert_eq!(turn.checker().destinations_for(8), vec![5]);

    // Swapping dice changes preferred first die to 1 (point 8 -> 7).
    assert!(turn.swap_dice_local(true, false, false));
    assert_eq!(turn.checker().dice(), vec![1, 3]);
    assert_eq!(turn.checker().destinations_for(8), vec![7]);

    // Swap back and play 8/5 then 6/5 -> complete turn.
    assert!(turn.swap_dice_local(true, false, false));
    let frame1 = turn
        .click_point_local(8, &board, 0, true, false)
        .expect("8/5 step");
    assert_eq!(frame1.motions[0].from, 8);
    assert_eq!(frame1.motions[0].to, 5);
    assert_eq!(frame1.sound, Some(PlaySoundKind::Move));
    assert!(!turn.checker().can_swap(true));
    assert_eq!(
        turn.checker().used_dice(),
        [DieUsage::Used, DieUsage::Unused]
    );

    let frame2 = turn
        .click_point_local(6, &board, 0, true, false)
        .expect("6/5 step");
    assert_eq!(frame2.motions[0].from, 6);
    assert_eq!(frame2.motions[0].to, 5);
    assert_eq!(turn.checker().used_dice(), [DieUsage::Used, DieUsage::Used]);
    assert!(turn.completed_move_index(true).is_some());

    // Z undo returns a SILENT reverse frame (`sound: None`).
    let undone = turn
        .undo_local(&board, 0, false, false, false)
        .expect("undo step");
    assert_eq!(undone.sound, None);
    assert_eq!(undone.motions[0].from, 5);
    assert_eq!(undone.motions[0].to, 6);
    assert_eq!(turn.checker().steps().len(), 1);
    assert!(turn.completed_move_index(true).is_none());

    // Doubles half-used die mask (`Unused` -> `Half` -> `Used` / `Unused` -> `Half` -> `Used`).
    let mut dbl = PlayTurnEntity::new();
    dbl.load_local_position(&board, 0, [6, 6]);
    assert!(!dbl.checker().can_swap(true));
    assert_eq!(
        dbl.checker().used_dice(),
        [DieUsage::Unused, DieUsage::Unused]
    );
    assert!(dbl.click_point_local(13, &board, 0, true, false).is_some());
    assert_eq!(
        dbl.checker().used_dice(),
        [DieUsage::Half, DieUsage::Unused]
    );
    assert!(dbl.click_point_local(13, &board, 0, true, false).is_some());
    assert_eq!(
        dbl.checker().used_dice(),
        [DieUsage::Used, DieUsage::Unused]
    );
    assert!(dbl.click_point_local(24, &board, 0, true, false).is_some());
    assert_eq!(dbl.checker().used_dice(), [DieUsage::Used, DieUsage::Half]);
    assert!(dbl.click_point_local(24, &board, 0, true, false).is_some());
    assert_eq!(dbl.checker().used_dice(), [DieUsage::Used, DieUsage::Used]);
    assert!(dbl.completed_move_index(true).is_some());

    // Forced pass: White on bar (point 25) against a closed Black home board (points 19..=24).
    let mut closed = [0i32; 26];
    closed[25] = 1;
    closed[6] = 14;
    closed[19..=24].fill(-2);
    closed[1] = -3;
    let blocked_turns = synchronous_checker_turns(&closed, 0, [4, 2]);
    assert!(blocked_turns.is_empty());
    let mut pass_turn = PlayTurnEntity::new();
    pass_turn.load_local_position(&closed, 0, [4, 2]);
    assert!(pass_turn.forced_pass(true));
    assert!(pass_turn.checker().sources().is_empty());
}

#[test]
fn setup_choices_enforce_preset_and_top_two_mutual_exclusion() {
    use crate::ui::engine_choices::PlyStrength;
    use neondojo::api::MatchAnalysisEngine;
    use setup_dialog::MatchStrength;
    let engines = [EngineInfo {
        id: "neongammon".into(),
        name: "NeonGammon".into(),
        available: true,
        plies: vec![1, 2, 3, 4],
        version: None,
        fork: None,
        max_parallel_threads: None,
    }];
    let mut choices = PlaySetupChoices::default();
    choices.select_engine(MatchAnalysisEngine::NeonGammonNative, &engines);
    let top_two = MatchStrength::Depth(PlyStrength::TopTwo);
    choices.select_strength(top_two, &engines);
    let req = choices.to_create_request(&engines).unwrap();
    assert_eq!(req.play_engine.as_deref(), Some("neongammon"));
    assert_eq!(
        (req.play_plies, req.play_top_two, req.play_difficulty),
        (Some(2), Some(true), None)
    );

    choices.select_strength(
        MatchStrength::Preset(NeonGammonDifficulty::Intermediate),
        &engines,
    );
    let req = choices.to_create_request(&engines).unwrap();
    assert_eq!(req.play_engine.as_deref(), Some("neongammon"));
    assert_eq!(
        (req.play_plies, req.play_top_two, req.play_difficulty),
        (None, None, Some(NeonGammonDifficulty::Intermediate))
    );

    choices.select_strength(top_two, &engines);
    assert_eq!(choices.strength, top_two);
}

#[test]
fn resignation_projection_decline_detection_and_dialog_clamping() {
    let proj = project_resignation(ResignLevel::Gammon, 2, [2, 1], 0, 5);
    assert_eq!(proj.points, 4);
    assert_eq!(proj.projected_scores, [2, 5]);
    assert!(proj.ends_match);

    let money_proj = project_resignation(ResignLevel::Backgammon, 2, [0, 4], 0, 0);
    assert_eq!(money_proj.points, 6);
    assert_eq!(money_proj.projected_scores, [0, 10]);
    assert!(!money_proj.ends_match);

    let declined = DomainError::new(
        ErrorKind::UnprocessableEntity,
        "The bot declined this resignation.",
    );
    assert!(is_resignation_declined(&declined));
    let gnubg_declined = DomainError::new(
        ErrorKind::UnprocessableEntity,
        "GNUbg declined this resignation. Play on.",
    );
    assert!(is_resignation_declined(&gnubg_declined));
    let other = DomainError::new(ErrorKind::Conflict, "Stale version");
    assert!(!is_resignation_declined(&other));

    let clamped = clamp_dialog_center((2000.0, -100.0), (500.0, 400.0), (1280.0, 800.0), 16.0);
    assert_eq!(clamped, (1280.0 - 250.0 - 16.0, 200.0 + 16.0));
    let offset = clamp_drag_offset((999.0, -999.0), (500.0, 400.0), (1280.0, 800.0), 16.0);
    assert_eq!(offset, (374.0, -184.0));
}

#[test]
fn action_frames_native_steps_and_new_cube_offer_detection() {
    assert_eq!(native_steps("bar/22 6/5", 0), vec![(25, 22), (6, 5)]);
    assert_eq!(native_steps("3/off 1/off", 1), vec![(22, 26), (24, 26)]);

    let before = make_session(PlayPhase::OpeningRoll, PlayMode::Coach);
    let mut after = before.clone();
    after.version = 2;
    after.phase = PlayPhase::OpeningResult;
    after.opening = Some(OpeningRoll {
        white_die: 5,
        black_die: 2,
        winner: 0,
        rolls: vec![[3, 3], [5, 2]],
    });
    let frames = action_frames(&before, &after, PlayActionKind::OpeningRoll);
    assert_eq!(frames.len(), 2);
    assert!(matches!(&frames[0], PlayFrame::Dice(d) if d.opening && d.tied));
    assert!(matches!(&frames[1], PlayFrame::Dice(d) if d.opening && !d.tied && d.player == 0));

    let mut cube_after = before.clone();
    cube_after.version = 2;
    cube_after.phase = PlayPhase::DoubleResponse;
    cube_after.history.push(PlayHistory {
        player: 1,
        dice: Vec::new(),
        notation: "double".to_string(),
    });
    assert!(is_new_cube_offer(&before, &cube_after));
    assert!(!is_new_cube_offer(&cube_after, &cube_after));

    // Double unavailable reason covers match-covered cube.
    let mut covered = make_session(PlayPhase::Roll, PlayMode::Coach);
    covered.match_length = 5;
    covered.scores = [4, 0];
    assert_eq!(
        double_unavailable_reason_key(Some(&covered)),
        "doubleMatchCovered"
    );
}

#[gpui_kit::test]
async fn empty_state_preserves_header_tab_focus_exception(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Light, false, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    struct Harness {
        header_focus: FocusHandle,
        play: Entity<PlayWorkspace>,
    }
    impl Render for Harness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .v_flex()
                .child(
                    div()
                        .id("header-tab-play")
                        .test_support()
                        .track_focus(&self.header_focus)
                        .child("Playing"),
                )
                .child(self.play.clone())
        }
    }

    let (window, harness) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let header_focus = cx.focus_handle();
                header_focus.focus(window, cx);
                let play = cx.new(|cx| PlayWorkspace::new_for_test(window, cx));
                cx.new(|_| Harness { header_focus, play })
            })
        })
        .expect("open empty-state harness window");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let h = harness.read(cx);
        assert!(
            h.play.read(cx).is_setup_open(),
            "empty Play should display PlaySetupDialog"
        );
        assert!(
            h.header_focus.is_focused(window),
            "Play empty-state setup dialog MUST NOT steal focus from header tab!"
        );
        assert!(window.find("play-setup-dialog").visible());
        assert!(
            !h.play
                .read(cx)
                .board_stage()
                .read(cx)
                .board_view()
                .read(cx)
                .show_player_bars(),
            "idle Play table behind New Match dialog must hide player score bars"
        );

        // Explicit user-triggered setup (e.g. clicking New Match) DOES focus the dialog.
        let play = h.play.clone();
        play.update(cx, |ws, cx| {
            ws.open_new_match_setup(window, cx);
        });
        window.render_frame(cx);
        assert!(
            !harness.read(cx).header_focus.is_focused(window),
            "explicit New Match setup should focus the dialog"
        );
    })
    .expect("verify empty-state focus exception");
}

#[gpui_kit::test]
async fn modal_dialog_enforces_dismissible_vs_non_dismissible_escape_and_renders_live_session(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play workspace window");

    // Load a live DoubleResponse session -> non-dismissible Cube modal!
    let cube_session = make_session(PlayPhase::DoubleResponse, PlayMode::Tutor);
    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(cube_session, false, cx);
        });
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            play.read(cx).active_interruption(cx),
            Some(PlayInterruption::Cube)
        );
        assert!(window.find("play-cube-dialog").visible());
        let radios = window
            .within("play-live-mode-group")
            .find_all_by_role(gpui_kit::Role::RadioButton);
        assert_eq!(radios.len(), 4);
        assert!(radios.iter().all(|radio| radio.disabled() == Some(true)));
        assert!(
            window.try_find("play-cube-dialog-close").is_none(),
            "non-dismissible Cube dialog must not expose a Close button"
        );
        // Dispatch CloseModal (Escape) -> non-dismissible dialog MUST remain open!
        window.dispatch_action(Box::new(CloseModal), cx);
    })
    .expect("dispatch escape on cube dialog");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            play.read(cx).active_interruption(cx),
            Some(PlayInterruption::Cube)
        );
        assert!(window.find("play-cube-dialog").visible());
    })
    .expect("verify non-dismissible cube dialog stays open");

    // Switch to Move phase and open dismissible Resign dialog -> Escape closes it cleanly.
    let mut move_session = make_session(PlayPhase::Move, PlayMode::Coach);
    move_session.match_length = 3;
    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(move_session, false, cx);
        });
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("play-header-more", cx);
        window.render_frame(cx);
        window.click("play-header-resign", cx);
        window.render_frame(cx);
        assert_eq!(
            play.read(cx).active_interruption(cx),
            Some(PlayInterruption::Resign)
        );
        assert!(window.find("play-resign-dialog").visible());
        let group = "play-resign-levels";
        assert_eq!(
            window.within(group).find_by_label("Single game").checked(),
            Some(true)
        );
        for (index, label, confirmation) in [
            (2usize, "Backgammon", "Resign match"),
            (0, "Single game", "Resign game"),
            (1, "Gammon", "Resign game"),
        ] {
            window.within(group).click(index, cx);
            window.render_frame(cx);
            let radios = window
                .within(group)
                .find_all_by_role(gpui_kit::Role::RadioButton);
            assert_eq!(radios.len(), 3);
            let checked: Vec<_> = radios
                .iter()
                .filter(|radio| radio.checked() == Some(true))
                .map(|radio| radio.label())
                .collect();
            assert_eq!(checked, [Some(label)]);
            assert_eq!(
                window.find("play-resign-confirm").label(),
                Some(confirmation)
            );
            assert_eq!(play.read(cx).session(cx).unwrap().scores, [0, 0]);
        }
        window.dispatch_action(Box::new(CloseModal), cx);
    })
    .expect("dispatch escape on resign dialog");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(play.read(cx).active_interruption(cx), None);
        assert!(window.try_find("play-resign-dialog").is_none());
        assert!(window.find("play-board-toolbar").visible());
        assert!(window.find("play-history-panel").visible());
        window.click("play-header-more", cx);
        window.render_frame(cx);
        window.click("play-header-resign", cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .within("play-resign-levels")
                .find_by_label("Single game")
                .checked(),
            Some(true)
        );
        window.click("play-resign-cancel", cx);
        window.render_frame(cx);
        assert!(window.try_find("play-resign-dialog").is_none());
    })
    .expect("verify dismissible resign dialog closed");
}

#[gpui_kit::test]
async fn history_review_and_mode_edit_preserve_uncommitted_steps_and_animation_isolates_renders(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Paper, ThemeMode::Light, false, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play review/animation window");

    let mut move_session = make_session(PlayPhase::Move, PlayMode::Coach);
    move_session.history[0].dice.clear();
    move_session.history[0].notation = "Double".into();
    let base_board = board_array(&move_session.position.board);

    // First flush session acceptance into PlayWorkspace -> TurnEntity.
    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(move_session.clone(), false, cx);
        });
    });

    // Reverse the dice and play just the 1 (`6/5`).
    cx.update_window(window, |_, window, cx| {
        let turn_ent = play.read(cx).turn_entity().clone();
        turn_ent.update(cx, |t, cx| {
            assert!(t.swap_dice(true, false, false, cx));
            let frame = t.click_point(6, &base_board, 0, true, false, cx);
            assert!(frame.is_some());
        });
        window.render_frame(cx);
        let group = window.within("play-live-mode-group");
        let radios = group.find_all_by_role(gpui_kit::Role::RadioButton);
        assert_eq!(radios.len(), 4);
        for (radio, label) in radios
            .iter()
            .zip(["Competition", "Training", "Coach", "Tutor"])
        {
            assert!(radio.visible());
            assert_eq!(radio.label(), Some(label));
            assert_eq!(radio.checked(), Some(label == "Coach"));
            assert_ne!(radio.disabled(), Some(true));
        }
        window.within("play-live-mode-group").click(3usize, cx);
    })
    .expect("select Tutor with a checker step staged");

    // Deliver the confirmed mode change to the headless workspace.
    let mut tutor_session = move_session;
    tutor_session.version += 1;
    tutor_session.play_mode = PlayMode::Tutor;
    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(tutor_session, true, cx);
        });
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window
                .within("play-live-mode-group")
                .find_by_label("Tutor")
                .checked(),
            Some(true)
        );
        let turn = play.read(cx).turn_entity().read(cx);
        assert_eq!(turn.checker().step_pairs(), [(6, 5)]);
        assert_eq!(turn.checker().dice(), [1, 3]);
        assert_eq!(
            turn.checker().used_dice(),
            [DieUsage::Used, DieUsage::Unused]
        );
        assert!(turn.checker().sources().contains(&8));

        // Enter history review and return to live board -> uncommitted step survives!
        play.update(cx, |ws, cx| {
            let session = ws.session(cx).unwrap();
            ws.review
                .set_snapshots(neondojo::play::PlayHistorySnapshots {
                    session_id: session.id,
                    version: session.version,
                    items: vec![neondojo::play::PlayHistorySnapshot {
                        index: 0,
                        game_no: 1,
                        move_no: 1,
                        kind: "cube".into(),
                        before: session.position.clone(),
                        after: session.position.clone(),
                    }],
                });
            ws.select_history_index(0, window, cx);
        });
        window.render_frame(cx);
        assert!(window.find("play-history-review-toolbar").visible());
        let modes = "play-history-review-modes";
        assert_eq!(
            window
                .within(modes)
                .find_all_by_role(gpui_kit::Role::RadioButton)
                .len(),
            2
        );
        assert_eq!(
            window.within(modes).find_by_label("Final").checked(),
            Some(true)
        );
        for (index, label) in [(0usize, "Initial"), (1, "Final")] {
            window.within(modes).click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(modes).find_by_label(label).checked(),
                Some(true)
            );
        }
        play.update(cx, |ws, cx| {
            ws.exit_history_review(cx);
        });
        window.render_frame(cx);
        assert!(window.try_find("play-history-review-toolbar").is_none());
        assert_eq!(
            play.read(cx).turn_entity().read(cx).checker().steps().len(),
            1,
            "returning from history review must preserve uncommitted local checker steps"
        );
    })
    .expect("verify history review and preserve_steps");

    // Verify animation isolation: PlayAnimationEntity intermediate ticks MUST NOT
    // notify/re-render PlayWorkspace OR PlayBoardStage during checker flights —
    // PlayBoardStage notifies <= 2 times (start + settle) while BoardView renders frames.
    use std::sync::atomic::{AtomicUsize, Ordering};
    let ws_notifies = Arc::new(AtomicUsize::new(0));
    let stage_notifies = Arc::new(AtomicUsize::new(0));
    let (anim, stage_ent) = cx.update(|cx| {
        let ws_flag = Arc::clone(&ws_notifies);
        let stage_flag = Arc::clone(&stage_notifies);
        let stage_ent = play.read(cx).board_stage().clone();
        let anim = play.read(cx).animation_entity().clone();
        cx.observe(&play, move |_, _| {
            ws_flag.fetch_add(1, Ordering::SeqCst);
        })
        .detach();
        cx.observe(&stage_ent, move |_, _| {
            stage_flag.fetch_add(1, Ordering::SeqCst);
        })
        .detach();

        let f = checker_frame(&base_board, 6, 5, 0, vec![3, 1]);
        anim.update(cx, |a, cx| {
            a.enqueue(vec![PlayFrame::Checker(f)], None, cx);
        });
        (anim, stage_ent)
    });
    let _ = stage_ent;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render initial animation frame");

    // Enqueue notified PlayBoardStage once (start). Intermediate flight ticks must not notify.
    assert_eq!(
        stage_notifies.load(Ordering::SeqCst),
        1,
        "PlayBoardStage should notify once on animation start"
    );
    ws_notifies.store(0, Ordering::SeqCst);

    let t0 = Instant::now();
    for step in 1..=30 {
        cx.update(|cx| {
            anim.update(cx, |a, cx| {
                let _ = a.sample_at(t0 + Duration::from_millis(step * 4), cx);
            });
        });
    }
    assert_eq!(
        ws_notifies.load(Ordering::SeqCst),
        0,
        "intermediate PlayAnimationEntity ticks MUST NOT notify/re-render PlayWorkspace"
    );
    assert_eq!(
        stage_notifies.load(Ordering::SeqCst),
        1,
        "intermediate checker flight ticks MUST NOT re-notify PlayBoardStage"
    );

    // Advancing past completion settles to 0% idle GPU (`!is_animating()`) and wakes
    // PlayWorkspace + PlayBoardStage once (total PlayBoardStage notifies <= 2).
    cx.update(|cx| {
        anim.update(cx, |a, cx| {
            assert!(!a.sample_at(t0 + Duration::from_millis(1_000), cx));
            assert!(!a.is_animating());
        });
    });
    assert!(
        ws_notifies.load(Ordering::SeqCst) >= 1,
        "PlayWorkspace should wake once when PlayAnimationEntity emits Settled"
    );
    assert!(
        stage_notifies.load(Ordering::SeqCst) <= 2,
        "PlayBoardStage must notify <= 2 times across a full checker flight (got {})",
        stage_notifies.load(Ordering::SeqCst)
    );

    // Silencing audio on mute toggle & set_visible(false) increments audio generation & cancels animation.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let gen0 = play.read(cx).animation_entity().read(cx).audio_generation();
        assert_eq!(window.find("play-sound-toggle").checked(), Some(true));
        window.click("play-sound-toggle", cx);
        window.render_frame(cx);
        assert_eq!(window.find("play-sound-toggle").checked(), Some(false));
        let gen1 = {
            let anim_ref = play.read(cx).animation_entity().read(cx);
            assert!(!anim_ref.is_sounds_enabled());
            assert!(anim_ref.audio_generation() > gen0);
            anim_ref.audio_generation()
        };

        play.update(cx, |ws, cx| ws.set_visible(false, cx));
        let anim_ref = play.read(cx).animation_entity().read(cx);
        assert!(!anim_ref.is_animating());
        assert!(anim_ref.audio_generation() > gen1);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn setup_settings_button_emits_open_settings_and_coach_panel_renders_inline(
    cx: &mut TestAppContext,
) {
    use std::sync::atomic::{AtomicBool, Ordering};

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Light, false, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let opened_play_settings = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&opened_play_settings);

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let ws = cx.new(|cx| PlayWorkspace::new_for_test(window, cx));
                cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| {
                    if matches!(
                        event,
                        WorkspaceEvent::OpenSettings {
                            category: SettingsCategory::Play
                        }
                    ) {
                        flag.store(true, Ordering::SeqCst);
                    }
                })
                .detach();
                ws
            })
        })
        .expect("open settings/coach test window");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-setup-open-settings").visible());
        window.click("play-setup-open-settings", cx);
    })
    .expect("click play settings button");

    assert!(
        opened_play_settings.load(Ordering::SeqCst),
        "clicking settings gear in PlaySetupDialog must emit WorkspaceEvent::OpenSettings {{ category: SettingsCategory::Play }}"
    );

    // Load a Coach session with a pending move decision -> inline PlayCoachToolbar renders without modal interruption.
    let mut coach_session = make_session(PlayPhase::Move, PlayMode::Coach);
    coach_session.pending_decision = Some(make_pending_decision("move", false, "bad"));
    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(coach_session, false, cx);
        });
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(play.read(cx).active_interruption(cx), None);
        assert!(window.find("play-coach-panel").visible());
        assert!(window.try_find("play-feedback-dialog").is_none());
    })
    .expect("verify inline coach toolbar renders without modal interruption");
}

#[gpui_kit::test]
async fn play_session_version_conflict_clears_steps_and_disables_dismiss_unlike_benchmark_conflict(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play workspace window");

    let session = make_session(PlayPhase::Move, PlayMode::Competition);
    let base_board = board_array(&session.position.board);
    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(session.clone(), false, cx);
        });
    });

    cx.update_window(window, |_, _window, cx| {
        let turn_ent = play.read(cx).turn_entity().clone();
        turn_ent.update(cx, |turn, cx| {
            let frame = turn.click_point(8, &base_board, 0, true, false, cx);
            assert!(
                frame.is_some(),
                "must stage a legal checker step from point 8"
            );
            assert_eq!(turn.checker().steps().len(), 1);
        });
    })
    .expect("stage legal checker step");

    // 1. Benchmark 409 conflict: must preserve staged steps and remain dismissible.
    cx.update_window(window, |_, window, cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.inject_domain_error_for_test(
                DomainError::conflict("A benchmark is using the engines; retry after it finishes"),
                window,
                cx,
            );
        });
    })
    .expect("inject benchmark conflict");

    let dismiss_id = gpui_kit::ElementId::NamedChild(
        Arc::new(gpui_kit::ElementId::from("play-error-banner")),
        "banner-dismiss".into(),
    );
    let retry_id = gpui_kit::ElementId::NamedChild(
        Arc::new(gpui_kit::ElementId::from("play-error-banner")),
        "banner-retry".into(),
    );

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let turn_ent = play.read(cx).turn_entity().clone();
        assert_eq!(
            turn_ent.read(cx).checker().steps().len(),
            1,
            "benchmark conflict must preserve uncommitted checker steps"
        );
        let session_ent = play.read(cx).session_entity().clone();
        assert!(!session_ent.read(cx).requires_reload());
        assert!(window.find("play-error-banner").visible());
        assert!(
            window.find(dismiss_id.clone()).visible(),
            "benchmark conflict banner must remain dismissible"
        );
        window.click(dismiss_id.clone(), cx);
        assert!(
            session_ent.read(cx).error().is_none(),
            "benchmark conflict must be clearable via Dismiss"
        );
    })
    .expect("verify benchmark conflict handling");

    // 2. Play session-version 409 conflict: must clear uncommitted steps and
    //    keep Reload non-dismissible so Dismiss cannot leave stale state.
    cx.update_window(window, |_, window, cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.inject_domain_error_for_test(
                DomainError::conflict("Session changed; reload before playing"),
                window,
                cx,
            );
        });
    })
    .expect("inject session-version conflict");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let turn_ent = play.read(cx).turn_entity().clone();
        assert!(
            turn_ent.read(cx).checker().steps().is_empty(),
            "session-version conflict must immediately clear uncommitted checker steps"
        );
        let session_ent = play.read(cx).session_entity().clone();
        assert!(session_ent.read(cx).requires_reload());
        assert!(window.find("play-error-banner").visible());
        assert!(
            window.find(retry_id.clone()).visible(),
            "session-version conflict must expose Reload saved state action"
        );
        assert!(
            window.try_find(dismiss_id.clone()).is_none(),
            "session-version conflict banner must not expose a Dismiss button"
        );
        // Attempting to clear the error programmatically must not dismiss a stale session.
        session_ent.update(cx, |se, cx| se.clear_error(cx));
        assert!(
            session_ent.read(cx).error().is_some(),
            "clear_error must refuse to dismiss a session-version conflict"
        );

        // Accepting a freshly loaded session clears the reload requirement and banner.
        let mut reloaded = session.clone();
        reloaded.version += 1;
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(reloaded, false, cx);
        });
    })
    .expect("verify session-version conflict handling");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let session_ent = play.read(cx).session_entity().clone();
        assert!(!session_ent.read(cx).requires_reload());
        assert!(session_ent.read(cx).error().is_none());
        assert!(window.try_find("play-error-banner").is_none());
    })
    .expect("verify reload clears conflict banner");
}

#[gpui_kit::test]
async fn setup_dialog_two_humans_and_manual_dice_flow(cx: &mut TestAppContext) {
    use neondojo::play::PlayOpponent;

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play workspace window");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .within("play-setup-opponent-group")
                .find_by_label("vs Bot")
                .visible()
        );
        assert!(
            window
                .within("play-setup-dice-group")
                .find_by_label("Automatic")
                .visible()
        );
        assert!(
            window
                .within("play-setup-engine-group")
                .find_by_label("GNUbg")
                .visible()
        );
        assert!(window.try_find("play-setup-opponent-name").is_none());

        // Select Two Humans -> bot engine/color hide, second human name appears,
        // and play mode defaults to Competition.
        window.within("play-setup-opponent-group").click(1usize, cx);
        window.render_frame(cx);
        assert!(window.find("play-setup-opponent-name").visible());
        assert!(
            window
                .within("play-setup-form")
                .try_find_by_label("GNUbg")
                .is_none()
        );
        assert!(
            window
                .within("play-setup-form")
                .try_find_by_label("White")
                .is_none()
        );
        assert_eq!(play.read(cx).setup_choices.opponent, PlayOpponent::Human);
        assert_eq!(play.read(cx).setup_choices.mode(), PlayMode::Competition);

        // Enable Manual dice.
        window.within("play-setup-dice-group").click(1usize, cx);
        window.render_frame(cx);
        assert!(play.read(cx).setup_choices.manual_dice);

        // Build CreatePlaySession request (works even with empty engine list for HvH).
        let req = play
            .read(cx)
            .setup_choices
            .to_create_request(&[])
            .expect("Two Humans setup must build CreatePlaySession without bot engines");
        assert_eq!(req.opponent, PlayOpponent::Human);
        assert!(req.manual_dice);
        assert_eq!(req.human_player, 0);
        assert!(req.play_engine.is_none());
        assert!(req.play_plies.is_none());

        // Switching back to vs Bot keeps Manual dice enabled.
        window.within("play-setup-opponent-group").click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(play.read(cx).setup_choices.opponent, PlayOpponent::Bot);
        assert!(play.read(cx).setup_choices.manual_dice);
        assert!(
            window
                .within("play-setup-engine-group")
                .find_by_label("GNUbg")
                .visible()
        );
    })
    .expect("verify setup dialog Two Humans and Manual Dice");
}

#[gpui_kit::test]
async fn manual_dice_picker_and_human_vs_human_black_turn(cx: &mut TestAppContext) {
    use neondojo::play::PlayOpponent;

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play workspace window");

    // 1. Manual opening roll: equal dice must keep submit disabled; distinct dice enable it.
    let mut opening = make_session(PlayPhase::OpeningRoll, PlayMode::Competition);
    opening.opponent = PlayOpponent::Human;
    opening.opponent_name = Some("Bob".into());
    opening.manual_dice = true;
    opening.engine.id = "human".into();

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(opening.clone(), false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-manual-dice-picker").visible());
        assert_eq!(
            window.find("play-action-manual-roll").disabled(),
            Some(true)
        );

        // Pick 4 for White and 4 for Black -> equal opening dice stays disabled.
        window.click("play-manual-die-0-4", cx);
        window.click("play-manual-die-1-4", cx);
    })
    .expect("click equal opening dice");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(play.read(cx).manual_dice_draft, [Some(4), Some(4)]);
        assert_eq!(
            window.find("play-action-manual-roll").disabled(),
            Some(true)
        );

        // Change Black die to 2 -> distinct opening dice enables submit.
        window.click("play-manual-die-1-2", cx);
    })
    .expect("click distinct opening die");

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(play.read(cx).manual_dice_draft, [Some(4), Some(2)]);
        assert_ne!(
            window.find("play-action-manual-roll").disabled(),
            Some(true)
        );
    })
    .expect("verify manual opening dice picker enabled");

    // 2. Human vs Human on Black's Move turn: Black can move checkers and no bot engine label shows.
    let base_board = initial_board();
    let black_turns =
        crate::workspaces::play::turn::synchronous_checker_turns(&base_board, 1, [3, 1]);
    let mut black_move = make_session(PlayPhase::Move, PlayMode::Competition);
    black_move.opponent = PlayOpponent::Human;
    black_move.opponent_name = Some("Bob".into());
    black_move.manual_dice = true;
    black_move.engine.id = "human".into();
    black_move.position.player = 1;
    black_move.position.dice = vec![3, 1];
    black_move.position.board = base_board.to_vec();
    black_move.legal_moves = vec![PlayMove {
        notation: "8/5 6/5".into(),
        steps: vec![],
    }];
    black_move.legal_turns = Some(black_turns);
    black_move.history = vec![PlayHistory {
        player: 0,
        dice: vec![5, 2],
        notation: "13/8 24/22".into(),
    }];

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(black_move.clone(), false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);

        // Opponent card must show Bob without any bot engine/ply subtitle.
        let opponent_label = window
            .find("play-player-card-opponent")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(opponent_label.contains("Bob"), "{opponent_label}");
        assert!(!opponent_label.contains("GNUbg"), "{opponent_label}");
        assert!(!opponent_label.contains("NeonGammon"), "{opponent_label}");

        // Black's relative point 8 is absolute point 17 (`25 - 8 = 17`).
        let turn_ent = play.read(cx).turn_entity().clone();
        turn_ent.update(cx, |turn, cx| {
            let frame = turn.click_point(17, &base_board, 1, true, false, cx);
            assert!(frame.is_some(), "Black must be able to move from point 17");
            assert_eq!(turn.checker().steps().len(), 1);
        });

        // Switching to Roll phase for Black shows White's previous dice [5, 2].
        let mut black_roll = black_move.clone();
        black_roll.phase = PlayPhase::Roll;
        black_roll.position.dice.clear();
        black_roll.legal_moves.clear();
        black_roll.legal_turns = None;
        assert_eq!(
            crate::workspaces::play::board_stage::last_bot_roll(&black_roll),
            Some((0, [5, 2]))
        );
    })
    .expect("verify Human vs Human Black turn");
}

#[gpui_kit::test]
async fn take_back_button_visibility_across_matchups_and_dialogs(cx: &mut TestAppContext) {
    use neondojo::play::PlayOpponent;

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Club, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play workspace window");

    // 1. Auto-dice Bot session hides Take back.
    let bot_auto = make_session(PlayPhase::Roll, PlayMode::Competition);
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(bot_auto, false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-header-take-back").is_none());
    })
    .expect("auto-dice bot hides take back");

    // 2. Two Humans with empty stack shows disabled Take back; with stack shows enabled.
    let mut hvh = make_session(PlayPhase::Roll, PlayMode::Competition);
    hvh.opponent = PlayOpponent::Human;
    hvh.opponent_name = Some("Bob".into());
    hvh.can_take_back = false;
    hvh.take_back_count = 0;
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(hvh.clone(), false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-header-take-back").visible());
        assert_eq!(window.find("play-header-take-back").disabled(), Some(true));
    })
    .expect("two humans empty stack disables take back");

    hvh.can_take_back = true;
    hvh.take_back_count = 2;
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(hvh.clone(), false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-header-take-back").visible());
        assert_ne!(window.find("play-header-take-back").disabled(), Some(true));
    })
    .expect("two humans with stack enables take back");

    // 3. Human vs Bot + Manual Dice shows enabled Take back.
    let mut bot_manual = make_session(PlayPhase::Roll, PlayMode::Competition);
    bot_manual.manual_dice = true;
    bot_manual.can_take_back = true;
    bot_manual.take_back_count = 1;
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(bot_manual, false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-header-take-back").visible());
        assert_ne!(window.find("play-header-take-back").disabled(), Some(true));
    })
    .expect("manual-dice bot shows enabled take back");

    // 4. DoubleResponse dialog exposes play-cube-take-back.
    let mut cube = hvh.clone();
    cube.phase = PlayPhase::DoubleResponse;
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(cube, false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-cube-take-back").visible());
        assert_ne!(window.find("play-cube-take-back").disabled(), Some(true));
    })
    .expect("cube dialog shows take back");

    // 5. GameOver dialog exposes play-result-take-back, hidden once money session ended.
    let mut game_over = hvh.clone();
    game_over.phase = PlayPhase::GameOver;
    game_over.winner = Some(0);
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(game_over, false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("play-result-take-back").visible());
        assert_ne!(window.find("play-result-take-back").disabled(), Some(true));
    })
    .expect("result dialog shows take back");

    let mut money_ended = hvh;
    money_ended.match_length = 0;
    money_ended.phase = PlayPhase::MatchOver;
    money_ended.money_session_ended = true;
    cx.update(|cx| {
        let se = play.read(cx).session_entity().clone();
        se.update(cx, |s, cx| s.set_session_for_test(money_ended, false, cx));
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-result-take-back").is_none());
    })
    .expect("ended money session hides take back");
}

#[test]
fn visible_history_start_clears_prior_games_for_money_and_point_matches() {
    use crate::workspaces::play::history::visible_history_start;
    use neondojo::model::{GameResult, GameResultReason};
    use neondojo::play::PlayGameResult;

    let game1_result = PlayGameResult {
        game_no: 1,
        history_index: 1,
        result: GameResult {
            winner: 0,
            points: 1,
            cube: 1,
            multiplier: Some(1),
            reason: GameResultReason::Single,
            scores_after: [1, 0],
        },
    };
    let game2_result = PlayGameResult {
        game_no: 2,
        history_index: 3,
        result: GameResult {
            winner: 1,
            points: 2,
            cube: 2,
            multiplier: Some(1),
            reason: GameResultReason::Drop,
            scores_after: [1, 2],
        },
    };

    for match_length in [0, 5] {
        let mut session = make_session(PlayPhase::GameOver, PlayMode::Competition);
        session.match_length = match_length;
        session.game_no = 1;
        session.history = vec![
            PlayHistory {
                player: 0,
                dice: vec![3, 1],
                notation: "8/5 6/5".into(),
            },
            PlayHistory {
                player: 1,
                dice: vec![],
                notation: "resign".into(),
            },
        ];
        session.game_results = Some(vec![game1_result.clone()]);
        assert_eq!(visible_history_start(&session), 0);

        // Next game starts -> move history clears to empty (starts at len == 2).
        session.game_no = 2;
        session.phase = PlayPhase::OpeningRoll;
        assert_eq!(visible_history_start(&session), 2);

        // Moves in Game 2 start right after Game 1's final move.
        session.phase = PlayPhase::Move;
        session.history.push(PlayHistory {
            player: 0,
            dice: vec![6, 1],
            notation: "13/7 8/7".into(),
        });
        assert_eq!(visible_history_start(&session), 2);

        // Review state rejects prior-game indices and accepts current-game indices.
        let mut review = PlayHistoryReviewState::default();
        assert!(!review.select(&session, 0));
        assert!(!review.select(&session, 1));
        assert!(review.select(&session, 2));
        assert_eq!(review.selected_index(Some(&session)), Some(2));

        // Finishing Game 2 keeps Game 2 visible (not Game 1).
        session.history.push(PlayHistory {
            player: 1,
            dice: vec![],
            notation: "drop".into(),
        });
        session.phase = PlayPhase::GameOver;
        session.game_results = Some(vec![game1_result.clone(), game2_result.clone()]);
        assert_eq!(visible_history_start(&session), 2);

        // Ending the match / money session keeps the just-finished game's moves visible.
        session.phase = PlayPhase::MatchOver;
        session.money_session_ended = match_length == 0;
        assert_eq!(visible_history_start(&session), 2);

        // Starting Game 3 clears Game 1 & Game 2.
        session.money_session_ended = false;
        session.game_no = 3;
        session.phase = PlayPhase::OpeningRoll;
        assert_eq!(visible_history_start(&session), 4);
        assert!(!review.select(&session, 0));
        assert!(!review.select(&session, 2));

        // Fallback when game_results is missing on a fresh game opening clears history.
        session.game_results = None;
        assert_eq!(visible_history_start(&session), 4);
    }
}

#[gpui_kit::test]
async fn move_history_panel_clears_on_new_game_for_money_and_point_matches(
    cx: &mut TestAppContext,
) {
    use neondojo::model::{GameResult, GameResultReason};
    use neondojo::play::PlayGameResult;

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Paper, ThemeMode::Light, false, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play window");

    let game1_result = PlayGameResult {
        game_no: 1,
        history_index: 1,
        result: GameResult {
            winner: 0,
            points: 1,
            cube: 1,
            multiplier: Some(1),
            reason: GameResultReason::Single,
            scores_after: [1, 0],
        },
    };

    // 1. Money game Game 1 finished: shows Game 1's 2 moves and its result summary.
    let mut money = make_session(PlayPhase::GameOver, PlayMode::Competition);
    let session_id = money.id;
    money.match_length = 0;
    money.game_no = 1;
    money.scores = [1, 0];
    money.history = vec![
        PlayHistory {
            player: 0,
            dice: vec![3, 1],
            notation: "8/5 6/5".into(),
        },
        PlayHistory {
            player: 1,
            dice: vec![],
            notation: "resign".into(),
        },
    ];
    money.game_results = Some(vec![game1_result.clone()]);

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(money.clone(), false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("play-history-count").label(), Some("2"));
        assert!(
            window
                .find(format!("play-history-row-{session_id}-0"))
                .visible()
        );
        assert!(
            window
                .find(format!("play-history-row-{session_id}-1"))
                .visible()
        );
        assert!(
            window
                .find(format!("play-history-result-{session_id}-1"))
                .visible()
        );
    })
    .expect("verify Game 1 money history");

    // 2. Game 2 starts (OpeningRoll): Game 1's rows and result are cleared, count is 0.
    let mut game2_opening = money.clone();
    game2_opening.version += 1;
    game2_opening.game_no = 2;
    game2_opening.position.game_no = 2;
    game2_opening.phase = PlayPhase::OpeningRoll;
    game2_opening.manual_dice = true;

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(game2_opening.clone(), false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("play-history-count").label(), Some("0"));
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-0"))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-1"))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("play-history-result-{session_id}-1"))
                .is_none()
        );
    })
    .expect("verify Game 2 opening clears money move history");

    // 3. Game 2 first move plays: only Game 2's row appears, numbered 1, and reviewing it
    //    labels it move 1 of Game 2 while still fetching global snapshot index 2.
    let mut game2_move = game2_opening.clone();
    game2_move.version += 1;
    game2_move.phase = PlayPhase::Roll;
    game2_move.manual_dice = false;
    game2_move.history.push(PlayHistory {
        player: 0,
        dice: vec![6, 1],
        notation: "13/7 8/7".into(),
    });

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(game2_move.clone(), false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("play-history-count").label(), Some("1"));
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-0"))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-1"))
                .is_none()
        );
        let row = window.find(format!("play-history-row-{session_id}-2"));
        assert!(row.visible());
        assert_eq!(
            row.label().map(|t| t.starts_with('1')),
            Some(true),
            "first row in Game 2 should be numbered 1, got {:?}",
            row.label()
        );

        // Seed full backend snapshots (0..3) and verify reviewing Game 2 move 1 works
        // while selecting prior-game indices is rejected.
        play.update(cx, |ws, cx| {
            let session = ws.session(cx).unwrap().clone();
            ws.review
                .set_snapshots(neondojo::play::PlayHistorySnapshots {
                    session_id: session.id,
                    version: session.version,
                    items: vec![
                        neondojo::play::PlayHistorySnapshot {
                            index: 0,
                            game_no: 1,
                            move_no: 1,
                            kind: "checker".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        },
                        neondojo::play::PlayHistorySnapshot {
                            index: 1,
                            game_no: 1,
                            move_no: 1,
                            kind: "resign".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        },
                        neondojo::play::PlayHistorySnapshot {
                            index: 2,
                            game_no: 2,
                            move_no: 1,
                            kind: "checker".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        },
                    ],
                });
            ws.select_history_index(0, window, cx);
            assert!(!ws.review.is_active(Some(&session)));
            ws.select_history_index(2, window, cx);
            assert_eq!(ws.review.selected_index(Some(&session)), Some(2));
        });
        window.render_frame(cx);
        let heading = window
            .find("play-history-review-heading")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(
            heading.contains("1") && heading.contains("2") && !heading.contains("3"),
            "expected Game 2 move 1 heading, got {heading:?}"
        );
    })
    .expect("verify Game 2 move row numbering and review");

    // 4. Point match Game 2 opening also clears Game 1's rows and result summary.
    let mut point_opening = game2_opening;
    point_opening.version = game2_move.version + 1;
    point_opening.match_length = 5;

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(point_opening, false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("play-history-count").label(), Some("0"));
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-0"))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("play-history-result-{session_id}-1"))
                .is_none()
        );
    })
    .expect("verify point match Game 2 opening clears move history");

    // 5. Point match Game 2 first move starts at move 1 and rejects prior-game selection.
    let mut point_match = game2_move;
    point_match.version += 2;
    point_match.match_length = 5;

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(point_match, false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("play-history-count").label(), Some("1"));
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-0"))
                .is_none()
        );
        assert!(
            window
                .try_find(format!("play-history-result-{session_id}-1"))
                .is_none()
        );
        let row = window.find(format!("play-history-row-{session_id}-2"));
        assert!(row.visible());
        assert_eq!(
            row.label().map(|t| t.starts_with('1')),
            Some(true),
            "first row in point match Game 2 should be numbered 1, got {:?}",
            row.label()
        );

        play.update(cx, |ws, cx| {
            let session = ws.session(cx).unwrap().clone();
            ws.review
                .set_snapshots(neondojo::play::PlayHistorySnapshots {
                    session_id: session.id,
                    version: session.version,
                    items: vec![
                        neondojo::play::PlayHistorySnapshot {
                            index: 0,
                            game_no: 1,
                            move_no: 1,
                            kind: "checker".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        },
                        neondojo::play::PlayHistorySnapshot {
                            index: 1,
                            game_no: 1,
                            move_no: 1,
                            kind: "resign".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        },
                        neondojo::play::PlayHistorySnapshot {
                            index: 2,
                            game_no: 2,
                            move_no: 1,
                            kind: "checker".into(),
                            before: session.position.clone(),
                            after: session.position.clone(),
                        },
                    ],
                });
            ws.select_history_index(0, window, cx);
            assert!(!ws.review.is_active(Some(&session)));
            ws.select_history_index(2, window, cx);
            assert_eq!(ws.review.selected_index(Some(&session)), Some(2));
        });
        window.render_frame(cx);
        let heading = window
            .find("play-history-review-heading")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(
            heading.contains("1") && heading.contains("2") && !heading.contains("3"),
            "expected point match Game 2 move 1 heading, got {heading:?}"
        );
    })
    .expect("verify point match clears prior game and restarts numbering at 1");
}

#[gpui_kit::test]
async fn move_history_panel_variable_height_rows_do_not_overlap(cx: &mut TestAppContext) {
    use neondojo::model::{GameResult, GameResultReason};
    use neondojo::play::{PlayDecision, PlayGameResult};

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Paper, ThemeMode::Light, false, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play window");

    let mut session = make_session(PlayPhase::GameOver, PlayMode::Coach);
    let session_id = session.id;
    session.match_length = 7;
    session.game_no = 1;
    session.scores = [1, 0];
    session.history = vec![
        PlayHistory {
            player: 0,
            dice: vec![3, 1],
            notation: "8/5 6/5".into(),
        },
        PlayHistory {
            player: 1,
            dice: vec![],
            notation: "drop".into(),
        },
    ];
    session.decisions = vec![PlayDecision {
        first_rating_decisions: Some(1),
        rating_decisions: Some(1),
        game_no: 1,
        history_index: 0,
        id: Uuid::new_v4(),
        action: Some("move".into()),
        move_index: Some(0),
        original_action: Some("move".into()),
        original_move_index: Some(1),
        original_notation: Some("24/20 13/11".into()),
        notation: Some("8/5 6/5".into()),
        warning: true,
        revealed: false,
        assisted: false,
        retry_count: 1,
        first_loss: Some(0.120),
        loss: Some(0.0),
        first_severity: Some("blunder".into()),
        severity: Some("none".into()),
        alternatives: vec![],
        attempts: vec![],
        committed: true,
    }];
    session.game_results = Some(vec![PlayGameResult {
        game_no: 1,
        history_index: 1,
        result: GameResult {
            winner: 0,
            points: 1,
            cube: 1,
            multiplier: Some(1),
            reason: GameResultReason::Drop,
            scores_after: [1, 0],
        },
    }]);

    cx.update(|cx| {
        let session_ent = play.read(cx).session_entity().clone();
        session_ent.update(cx, |se, cx| {
            se.set_session_for_test(session, false, cx);
        });
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let row0 = window.find(format!("play-history-row-{session_id}-0"));
        let note0 = window.find(format!("play-history-note-{session_id}-0"));
        let row1 = window.find(format!("play-history-row-{session_id}-1"));
        let result1 = window.find(format!("play-history-result-{session_id}-1"));
        let tol = px(0.5);
        assert!(
            row0.bounds().bottom() <= note0.bounds().top() + tol,
            "row 0 ({:?}) overlapped its retry note ({:?})",
            row0.bounds(),
            note0.bounds()
        );
        assert!(
            note0.bounds().bottom() <= row1.bounds().top() + tol,
            "row 0 retry note ({:?}) overlapped row 1 ({:?})",
            note0.bounds(),
            row1.bounds()
        );
        assert!(
            row1.bounds().bottom() <= result1.bounds().top() + tol,
            "row 1 ({:?}) overlapped game result summary ({:?})",
            row1.bounds(),
            result1.bounds()
        );
    })
    .expect("verify variable-height move history rows do not overlap");
}

#[gpui_kit::test]
async fn move_history_autofocuses_last_move_after_human_and_bot_moves_in_match_and_money_games(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, point, size};

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(1280.0), px(720.0)),
        ))),
        ..WindowOptions::default()
    };
    let (window, play) = cx
        .update(|cx| {
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play window");

    let make_moves = |count: usize| -> Vec<PlayHistory> {
        (0..count)
            .map(|i| PlayHistory {
                player: (i % 2) as i32,
                dice: vec![((i % 6) + 1) as i32, (((i + 2) % 6) + 1) as i32],
                notation: format!("{}/{} {}/{}", 24 - (i % 6), 20 - (i % 6), 13, 11),
            })
            .collect()
    };

    for (label, match_length) in [("point match", 7), ("money game", 0)] {
        let mut session = make_session(PlayPhase::Roll, PlayMode::Coach);
        let session_id = session.id;
        session.match_length = match_length;
        session.game_no = 1;
        session.version = 20;
        session.history = make_moves(24);

        // 1. Opening a session with overflowing history scrolls to and selects the last move.
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |se, cx| {
                se.set_session_for_test(session.clone(), false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let scroll = play.read(cx).history_scroll.clone();
            assert!(
                scroll.max_offset().y > px(50.0),
                "{label}: expected overflowing history list, got max_offset={:?}",
                scroll.max_offset()
            );
            assert!(
                scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                "{label}: expected initial scroll at bottom, offset={:?} max={:?}",
                scroll.offset(),
                scroll.max_offset()
            );
            let list_bounds = window.find("play-history-list").bounds();
            let last_row = window.find(format!("play-history-row-{session_id}-23"));
            assert_eq!(
                last_row.selected(),
                Some(true),
                "{label}: last row selected"
            );
            assert!(
                last_row.bounds().bottom() <= list_bounds.bottom() + px(1.0)
                    && last_row.bounds().top() >= list_bounds.top() - px(1.0),
                "{label}: last row {:?} should be visible inside list {:?}",
                last_row.bounds(),
                list_bounds
            );

            // Scroll to top and select an earlier move to simulate user reviewing history.
            scroll.set_offset(point(px(0.0), px(0.0)));
            play.update(cx, |ws, cx| {
                ws.select_history_index(0, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(scroll.offset().y, px(0.0));
            assert_eq!(
                window
                    .find(format!("play-history-row-{session_id}-0"))
                    .selected(),
                Some(true)
            );
        })
        .expect("verify initial scroll and manual review selection");

        // 2. Human makes a move -> exits review, selects the new human move, and scrolls to bottom.
        session.version += 1;
        session.history.push(PlayHistory {
            player: 0,
            dice: vec![6, 5],
            notation: "24/13".into(),
        });
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |se, cx| {
                se.set_session_for_test(session.clone(), false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let scroll = play.read(cx).history_scroll.clone();
            assert!(
                scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                "{label}: expected scroll at bottom after human move, offset={:?} max={:?}",
                scroll.offset(),
                scroll.max_offset()
            );
            let list_bounds = window.find("play-history-list").bounds();
            let human_row = window.find(format!("play-history-row-{session_id}-24"));
            assert_eq!(
                human_row.selected(),
                Some(true),
                "{label}: new human move should be selected"
            );
            assert_eq!(
                window
                    .find(format!("play-history-row-{session_id}-0"))
                    .selected(),
                Some(false)
            );
            assert!(
                human_row.bounds().bottom() <= list_bounds.bottom() + px(1.0)
                    && human_row.bounds().top() >= list_bounds.top() - px(1.0),
                "{label}: human move row {:?} should be visible inside list {:?}",
                human_row.bounds(),
                list_bounds
            );

            // Scroll back to top before the bot moves.
            scroll.set_offset(point(px(0.0), px(0.0)));
            window.render_frame(cx);
            assert_eq!(scroll.offset().y, px(0.0));
        })
        .expect("verify autofocus after human move");

        // 3. Bot makes a move -> selects the new bot move and scrolls to bottom.
        session.version += 1;
        session.history.push(PlayHistory {
            player: 1,
            dice: vec![3, 1],
            notation: "8/5 6/5".into(),
        });
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |se, cx| {
                se.set_session_for_test(session.clone(), false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let scroll = play.read(cx).history_scroll.clone();
            assert!(
                scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                "{label}: expected scroll at bottom after bot move, offset={:?} max={:?}",
                scroll.offset(),
                scroll.max_offset()
            );
            let list_bounds = window.find("play-history-list").bounds();
            let bot_row = window.find(format!("play-history-row-{session_id}-25"));
            assert_eq!(
                bot_row.selected(),
                Some(true),
                "{label}: new bot move should be selected"
            );
            assert!(
                bot_row.bounds().bottom() <= list_bounds.bottom() + px(1.0)
                    && bot_row.bounds().top() >= list_bounds.top() - px(1.0),
                "{label}: bot move row {:?} should be visible inside list {:?}",
                bot_row.bounds(),
                list_bounds
            );

            // 4. Scrolling up without a new move is preserved across non-move updates (e.g., pause).
            scroll.set_offset(point(px(0.0), px(0.0)));
            window.render_frame(cx);
            assert_eq!(scroll.offset().y, px(0.0));
        })
        .expect("verify autofocus after bot move");

        session.version += 1;
        session.paused = true;
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |se, cx| {
                se.set_session_for_test(session.clone(), false, cx);
            });
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let scroll = play.read(cx).history_scroll.clone();
            assert_eq!(
                scroll.offset().y,
                px(0.0),
                "{label}: non-move pause update should not yank manual scroll position"
            );

            // 5. Exiting history review returns selection and scroll to the live last move.
            play.update(cx, |ws, cx| {
                ws.select_history_index(1, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(
                window
                    .find(format!("play-history-row-{session_id}-1"))
                    .selected(),
                Some(true)
            );
            play.update(cx, |ws, cx| {
                ws.exit_history_review(cx);
            });
            window.render_frame(cx);
            assert!(
                scroll.offset().y <= -scroll.max_offset().y + px(1.0),
                "{label}: exiting history review should scroll back to the last move"
            );
            assert_eq!(
                window
                    .find(format!("play-history-row-{session_id}-25"))
                    .selected(),
                Some(true)
            );
        })
        .expect("verify non-move scroll preservation and exit_history_review autofocus");
    }
}

#[gpui_kit::test]
async fn move_history_collapses_to_a_rail_widens_the_board_and_remembers_the_choice(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, point, size};

    cx.update(|cx| {
        gpui_kit::init(cx);
        NeonTheme::init(NeonPaletteId::Graphite, ThemeMode::Dark, true, cx);
        register_keybindings(cx);
        cx.set_global(LocalUiState::default());
    });

    let open = |width: f32, cx: &mut TestAppContext| {
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(width), px(720.0)),
            ))),
            ..WindowOptions::default()
        };
        cx.update(|cx| {
            gpui_kit::open_window(opts, cx, |window, cx| {
                cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
            })
        })
        .expect("open play window")
    };
    let mut session = make_session(PlayPhase::Roll, PlayMode::Coach);
    let session_id = session.id;
    session.game_no = 1;
    session.history = (0..24)
        .map(|i| PlayHistory {
            player: i % 2,
            dice: vec![3, 1],
            notation: "8/5 6/5".into(),
        })
        .collect();
    let show = |play: &Entity<PlayWorkspace>, session: &PlaySession, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let se = play.read(cx).session_entity().clone();
            se.update(cx, |se, cx| {
                se.set_session_for_test(session.clone(), false, cx)
            });
        });
    };

    let (window, play) = open(1280.0, cx);
    show(&play, &session, cx);
    let expanded_stage_width = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("play-history-list").visible());
            assert_eq!(
                window.find("play-history-toggle").label(),
                Some("Collapse move history")
            );
            window
                .find("play-table-stage-container")
                .bounds()
                .size
                .width
        })
        .expect("render expanded move history");

    // 1. Collapsing leaves a slim rail with the move count; the board takes the width.
    cx.update_window(window, |_, window, cx| {
        window.click("play-history-toggle", cx);
        window.render_frame(cx);
        assert!(window.try_find("play-history-list").is_none());
        assert!(
            window
                .try_find(format!("play-history-row-{session_id}-0"))
                .is_none()
        );
        assert_eq!(window.find("play-history-count").label(), Some("24"));
        assert_eq!(
            window.find("play-history-toggle").label(),
            Some("Expand move history")
        );
        let rail = window.find("play-history-panel").bounds();
        assert!(rail.size.width < px(80.0), "rail width {:?}", rail.size);
        let stage_width = window
            .find("play-table-stage-container")
            .bounds()
            .size
            .width;
        assert!(
            stage_width > expanded_stage_width + px(150.0),
            "board stage should widen: {expanded_stage_width:?} -> {stage_width:?}"
        );
        assert!(cx.global::<LocalUiState>().play_history_collapsed);
    })
    .expect("collapse move history");

    // 2. A new workspace restores the choice; below the board only the header row remains.
    let (narrow_window, narrow_play) = open(860.0, cx);
    show(&narrow_play, &session, cx);
    cx.update_window(narrow_window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("play-history-list").is_none());
        let panel = window.find("play-history-panel").bounds();
        let stage = window.find("play-table-stage-container").bounds();
        assert!(panel.top() >= stage.bottom(), "panel sits below the board");
        assert!(panel.size.height < px(70.0), "header row only: {panel:?}");
        assert_eq!(window.find("play-history-count").label(), Some("24"));
        window.click("play-history-toggle", cx);
        window.render_frame(cx);
        assert!(window.find("play-history-list").visible());
        assert!(!cx.global::<LocalUiState>().play_history_collapsed);
    })
    .expect("restore collapsed history below the board");

    // 3. Expanding again scrolls to the newest move, including ones played while collapsed.
    cx.update_window(window, |_, window, cx| {
        play.update(cx, |ws, cx| ws.set_history_collapsed(true, cx));
        window.render_frame(cx);
    })
    .expect("collapse again");
    session.version += 1;
    session.history.push(PlayHistory {
        player: 0,
        dice: vec![6, 5],
        notation: "24/13".into(),
    });
    show(&play, &session, cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("play-history-toggle", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let list = window.find("play-history-list").bounds();
        let last = window.find(format!("play-history-row-{session_id}-24"));
        assert_eq!(last.selected(), Some(true));
        assert!(
            last.bounds().bottom() <= list.bottom() + px(1.0)
                && last.bounds().top() >= list.top() - px(1.0),
            "newest row {:?} should be visible inside list {list:?}",
            last.bounds()
        );
    })
    .expect("expand move history at the newest move");
}

#[gpui_kit::test]
async fn interrupted_history_read_shows_an_error_and_a_replaced_one_does_not(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut session = make_session(PlayPhase::Move, PlayMode::Coach);
    session.history = vec![neondojo::play::PlayHistory {
        player: 0,
        dice: vec![3, 1],
        notation: "8/5 6/5".into(),
    }];
    let (window, play) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(Default::default(), false, cx);
        crate::app_context::connect_interrupted_test_backend(cx);
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| PlayWorkspace::new_for_test(window, cx))
        })
        .unwrap()
    });
    let message = I18n::t(neondojo_i18n::Locale::En, "app", "error.taskInterrupted");
    // Accepting a session resets the review, so let that finish first.
    play.update(cx, |ws, cx| {
        ws.session_entity.update(cx, |entity, cx| {
            entity.set_session_for_test(session.clone(), false, cx);
        });
    });
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        play.update(cx, |ws, cx| {
            assert!(ws.review.select(&session, 0));
            ws.fetch_history_snapshots(&session, window, cx);
            assert!(ws.review.is_loading(Some(&session)));
            // Replacing the read drops its observer along with it.
            ws._history_read = None;
        })
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        play.update(cx, |ws, cx| {
            assert!(ws.review.is_loading(Some(&session)));
            assert_eq!(ws.review.error_message(Some(&session)), None);
            ws.fetch_history_snapshots(&session, window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    play.read_with(cx, |ws, _| {
        assert!(!ws.review.is_loading(Some(&session)));
        assert_eq!(ws.review.error_message(Some(&session)), Some(message));
    });
}
