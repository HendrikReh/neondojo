//! Unit and headless `#[gpui_kit::test]` tests for the Analysis workspace.
//!
//! Verifies all critical invariants:
//! - `DiceTabState` state machine (auto-start, failure non-retry loop, explicit
//!   delete silence across revisits, manual retry, position/engine change auto-start)
//! - Board width clamping for every tab (`320..=1680`), keyboard splitter undo/reset,
//!   and `LocalUiState` atomic persistence
//! - Cube-only (`position_count == 0`) games in move list, selector, and rendering
//! - Persistent notes drafts surviving navigation + conflict preservation
//! - 3-engine candidate alignment & `|Δ|` sorting, monotonic 1s ETA timer,
//!   responsive ≥1050px Statistics layout
//! - Headless GPUI rendering of Welcome Drop, 3-pane Analysis, all tabs,
//!   Dice 6×6 cell click projection, `set_visible` persistence, and `invalidate_match`.

use super::AnalysisWorkspace;
use super::board_views::BoardShows;
use super::cube_stats::stats_uses_two_columns;
use super::mistakes::{MistakeCoverage, MistakeKind, MistakeOrder, Narrowing};
use super::state::{
    ActiveBoardTarget, AnalysisDetailTab, BoardWidthController, DiceDistributionSnapshot,
    DiceTabState, DiceTransitionAction, EngineView, InterleavedMoveRow, MAX_ANNOTATION_TAGS,
    MonotonicRemainingTimer, NoteTargetKey, NotesDraftCache, ReviewView,
    build_interleaved_move_rows, is_cube_only_game,
};
use crate::configure_app;
use crate::local_state::LocalUiState;
use crate::tokio_bridge::TokioBridge;
use chrono::Utc;
use gpui_kit::{AppContext, Role, TestAppContext, WindowOptions, test::TestWindowExt};
use neondojo::{
    analysis_catalog::{AnalysisCatalogEntry, SelectedPositionAnalysis},
    analysis_timing::{AnalysisRemainingTime, RemainingTimeBasis, RemainingTimeState},
    annotations::{Annotation, AnnotationKind, AnnotationUpdate},
    api::MatchAnalysisEngine,
    domain_error::DomainError,
    engine::{Analysis, Candidate, DiceEvaluation, Distribution},
    match_analysis::{CubeEquityUnit, CubeEvaluation, Decision},
    model::{Job, MatchGame, MatchSummary, MoveSeverity, Position},
    move_assessments::AssessmentSource,
    move_catalog::StoredMove,
    review_decisions::ReviewDecision,
    settings::EngineInfo,
};
use neondojo_board::BoardViewMode;
use neondojo_rules::backgammon::initial_board;
use std::collections::HashMap;
use tempfile::tempdir;
use uuid::Uuid;

/// The items of the open **Match** menu.
fn match_menu_items(window: &mut gpui_kit::Window) -> Vec<(usize, String)> {
    let menu = window.within("popup-menu");
    (0..20_usize)
        .filter_map(|index| Some((index, menu.try_find(index)?.label()?.to_owned())))
        .collect()
}

fn sample_deck(name: &str) -> super::Deck {
    super::Deck {
        id: Uuid::new_v4(),
        name: name.into(),
        version: 1,
        card_count: 1,
        due_count: 0,
        review_due_count: 0,
        new_count: 0,
        today_due_count: 0,
        created_at: Utc::now(),
    }
}

/// Opens **Match** and clicks an item.
fn choose_in_match_menu(window: &mut gpui_kit::Window, name: &str, cx: &mut gpui_kit::App) {
    window.click("analysis-match-menu", cx);
    window.render_frame(cx);
    let items = match_menu_items(window);
    let item = items.iter().find(|(_, label)| label == name);
    let (index, _) = item.unwrap_or_else(|| panic!("{name} in {items:?}"));
    window.within("popup-menu").click(*index, cx);
    window.render_frame(cx);
}

#[gpui_kit::test]
fn suggestion_thumbnails_use_the_applied_board_artwork(cx: &mut TestAppContext) {
    let board = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(
            LocalUiState {
                board_theme: "pelagic".into(),
                ..LocalUiState::default()
            },
            false,
            cx,
        );
        let position = neondojo_board::BoardPosition {
            board: initial_board(),
            player: 0,
            dice: vec![3, 1],
            gnubg_match_id: String::new(),
            notation: String::new(),
        };
        super::notes_cards::suggestion_board(0, position, &["Alice".into(), "Bob".into()], cx)
    });
    cx.read(|cx| assert_eq!(board.read(cx).theme_config().board_theme, "pelagic"));
}

#[gpui_kit::test]
fn small_boards_show_the_whole_board(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let pos = sample_position(match_id, 1, 1);
    let reference = super::SuggestionReference {
        job_id: Uuid::new_v4(),
        game_no: 1,
        decision_no: 1,
    };
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(pos.id), None, window, cx);
            let board = neondojo_board::BoardPosition {
                board: initial_board(),
                player: 0,
                dice: vec![3, 1],
                gnubg_match_id: String::new(),
                notation: String::new(),
            };
            let names = ["Alice".into(), "Bob".into()];
            let board = super::notes_cards::suggestion_board(0, board, &names, cx);
            ws.suggestion_boards.insert(reference, board);
            ws.card_suggestions = Some(super::CardSuggestions {
                items: vec![neondojo::learning::CardSuggestion {
                    reference,
                    position: pos.clone(),
                    player_name: "Alice".into(),
                    mistake_kind: neondojo::recurring_mistakes::MistakeKind::Checker,
                    game_plan: neondojo::game_plan::GamePlan::Opening,
                    equity_loss: 0.1,
                    recurring_matches: 1,
                    card_id: None,
                    in_deck: false,
                }],
                has_analysis: true,
                history_available: true,
            });
            ws.collect_cards(window, cx);
        });
        window.render_frame(cx);
        let board = window.find("suggestion-mini-board-0").bounds();
        assert!(board.size.height > gpui_kit::px(80.0));
        assert!(board.size.height <= gpui_kit::px(94.0), "{board:?}");
    })
    .unwrap();
}

/// A decision of an analysis, as the list of mistakes gets it from the backend.
fn sample_review(id: &str, game_no: i32, decision_no: i32, loss: f64) -> ReviewDecision {
    ReviewDecision {
        id: id.into(),
        game_no,
        position_uuid: None,
        move_id: None,
        review_position: None,
        next_checker_no: None,
        imported_rollout_id: None,
        decision: Decision {
            decision_no,
            checker_no: None,
            player: 0,
            kind: "cube".into(),
            played: "no double".into(),
            best: "double".into(),
            played_equity: Some(0.1),
            best_equity: Some(0.1 + loss),
            equity_loss: loss,
            severity: "blunder".into(),
            dice: None,
            evaluation_status: "evaluated".into(),
            checker_candidates: vec![],
            cube_evaluation: None,
        },
        source: AssessmentSource::Native,
        engine: "GNUbg".into(),
        depth: None,
        depth_plies: None,
        job_id: None,
    }
}

/// [`sample_review`] for a checker play.
fn sample_mistake(position_id: Uuid, game_no: i32, ply: i32, loss: f64) -> ReviewDecision {
    let mut row = sample_review(&format!("play-{game_no}-{ply}"), game_no, ply * 2, loss);
    row.position_uuid = Some(position_id);
    row.decision.checker_no = Some(ply);
    row.decision.kind = "checker".into();
    row.decision.player = 1;
    row.decision.dice = Some([3, 1]);
    row.decision.played = "13/10 6/5".into();
    row.decision.best = "8/5 6/5".into();
    row
}

/// From a decision without a mistake, E goes to the next mistake in the order of play and
/// to the costliest one in the order of cost. Both orders wrap around.
#[gpui_kit::test]
fn stepping_starts_beside_a_decision_that_is_not_in_the_list(cx: &mut TestAppContext) {
    let (window, workspace) = open_analysis_with_position(cx);
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            let match_id = ws.match_id.unwrap();
            let plays: Vec<_> = (1..=5)
                .map(|ply| sample_position(match_id, 2, ply))
                .collect();
            let (before, after) = (Uuid::new_v4(), Uuid::new_v4());
            ws.show_mistakes(vec![
                sample_mistake(after, 3, 1, 0.3),
                sample_mistake(plays[3].id, 2, 4, 0.1),
                sample_mistake(before, 1, 1, 0.2),
                sample_mistake(plays[1].id, 2, 2, 0.4),
            ]);
            *ws.positions = plays.clone();
            ws.current_game_no = Some(2);
            ws.current_game_id = Some(Uuid::new_v4());

            let mut step = |at: usize, forward, order, all_moves| {
                ws.mistakes.order = order;
                ws.mistakes.all_moves = all_moves;
                ws.select_checker_position(plays[at].id, window, cx);
                ws.step_mistake(forward, window, cx);
                match ws.game_navigation.take().and_then(|nav| nav.target) {
                    Some(super::AnalysisTarget::Checker(id)) => id,
                    target => panic!("no mistake was asked for: {target:?}"),
                }
            };
            // Next to every move of the game, E follows the game whatever the order is.
            for (order, all_moves) in [
                (MistakeOrder::Play, false),
                (MistakeOrder::Play, true),
                (MistakeOrder::Cost, true),
            ] {
                assert_eq!(step(2, true, order, all_moves), plays[3].id);
                assert_eq!(step(2, false, order, all_moves), plays[1].id);
                assert_eq!(step(3, true, order, all_moves), after);
                assert_eq!(step(1, false, order, all_moves), before);
                assert_eq!(step(4, true, order, all_moves), after);
                assert_eq!(step(0, false, order, all_moves), before);
            }
            let by_cost = MistakeOrder::Cost;
            assert_eq!(step(2, true, by_cost, false), plays[1].id, "costliest");
            assert_eq!(step(2, false, by_cost, false), plays[3].id, "cheapest");
            assert_eq!(step(1, true, by_cost, false), after, "second costliest");
            assert_eq!(step(1, false, by_cost, false), plays[3].id, "wraps");
            assert_eq!(step(3, true, by_cost, false), plays[1].id, "wraps");
        });
    })
    .unwrap();
}

pub(super) fn sample_position(match_id: Uuid, game_no: i32, ply: i32) -> Position {
    Position {
        cube_enabled: Some(true),
        id: Uuid::new_v4(),
        match_uuid: match_id,
        ordinal: ply,
        game_no,
        ply,
        player: 0,
        dice: vec![3, 1],
        board: initial_board().to_vec(),
        position_id: "4HPwATDgc/ABMA".to_string(),
        gnubg_match_id: "cInlAAAAAAAE".to_string(),
        notation: "8/5 6/5".to_string(),
    }
}

/// The cube rollout button is blocked where the backend would refuse the
/// rollout because the doubler cannot turn the cube.
#[test]
fn cube_rollout_needs_a_cube_the_doubler_can_turn() {
    use super::rollouts::doubling_available;
    use neondojo_rules::backgammon::ids::{Field, MatchId};

    let position = |length: i32, score_0: i32, owner: i32| {
        let mut id = MatchId::decode("cInlAAAAAAAE").expect("sample match ID");
        for (field, value) in [
            (Field::LENGTH, length),
            (Field::SCORE_0, score_0),
            (Field::SCORE_1, 0),
            (Field::CUBE_LOG2, 1),
            (Field::CUBE_OWNER, owner),
            (Field::CRAWFORD, 0),
        ] {
            id.set(field, value);
        }
        Position {
            gnubg_match_id: id.encode(),
            ..sample_position(Uuid::new_v4(), 2, 4)
        }
    };

    // A 3-point match at 1-0 with a 2-cube: the leader's 1 + 2 reaches the
    // match, so the cube is dead for its owner, and the other side does not
    // own it.
    let dead = position(3, 1, 0);
    assert!(!doubling_available(&dead, 0));
    assert!(!doubling_available(&dead, 1));
    // The same cube is live at 0-0 and in money play.
    assert!(doubling_available(&position(3, 0, 0), 0));
    assert!(doubling_available(&position(0, 0, 0), 0));
    // A Match ID that does not decode is left for the backend to judge.
    let unreadable = Position {
        gnubg_match_id: "?".into(),
        ..sample_position(Uuid::new_v4(), 2, 4)
    };
    assert!(doubling_available(&unreadable, 0));
}

#[test]
fn refresh_eta_between_game_checkpoints_and_after_countdown_expires() {
    use super::state::{MonotonicRemainingTimer, TimerPhase};
    let mut timer = MonotonicRemainingTimer::default();
    for state in [
        TimerPhase::Waiting,
        TimerPhase::Unavailable,
        TimerPhase::Reestimating,
    ] {
        timer.state = Some(state);
        assert!(timer.needs_sample());
    }
    timer.state = Some(TimerPhase::Estimated);
    timer.display_remaining_ms = Some(800.0);
    assert!(!timer.needs_sample());
    timer.tick_one_second();
    assert!(timer.needs_sample());
    for state in [TimerPhase::Completed, TimerPhase::Failed] {
        timer.state = Some(state);
        assert!(!timer.needs_sample());
    }
}

fn sample_distribution(mean: f64) -> Distribution {
    let mut rolls = Vec::new();
    for d1 in 1..=6 {
        for d2 in 1..=d1 {
            let weight = if d1 == d2 { 1 } else { 2 };
            rolls.push(DiceEvaluation {
                dice: [d1, d2],
                weight,
                probability: f64::from(weight) / 36.0,
                best: Candidate {
                    rank: 1,
                    notation: if d1 == 3 && d2 == 1 {
                        "8/5 6/5".to_string()
                    } else {
                        "24/23 13/11".to_string()
                    },
                    path: None,
                    equity: mean + (f64::from(d1 - d2) * 0.02),
                    probabilities: vec![0.52, 0.14, 0.01, 0.48, 0.12, 0.01],
                    plies: Some(2),
                },
            });
        }
    }
    Distribution {
        engine: "GNUbg".to_string(),
        plies: 2,
        mean_equity: mean,
        rolls,
    }
}

#[test]
fn saved_dice_distribution_uses_actual_checker_depth_when_known() {
    let mut saved = sample_distribution(0.0);
    saved.plies = 4;
    for roll in &mut saved.rolls {
        roll.best.plies = Some(3);
    }
    assert_eq!(saved.checker_plies(), 3);
    saved.rolls[0].best.plies = None;
    assert_eq!(saved.checker_plies(), 4);
    saved.rolls[0].best.plies = Some(3);
    let shown = DiceDistributionSnapshot::from(saved);
    assert_eq!(shown.plies, 3);
}

pub(super) fn sample_job(
    position_id: Uuid,
    status: &str,
    result: Option<serde_json::Value>,
    error: Option<&str>,
) -> Job {
    Job {
        engine_snapshot: neondojo::settings::EngineSnapshot::gnubg("gnubg"),
        id: Uuid::new_v4(),
        position_uuid: Some(position_id),
        match_uuid: None,
        game_no: None,
        total_games: 1,
        completed_games: if status == "completed" { 1 } else { 0 },
        kind: "dice".to_string(),
        plies: 2,
        status: status.to_string(),
        progress: if status == "completed" { 100 } else { 40 },
        result,
        error: error.map(String::from),
        attempts: 1,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

// ── 1. DiceTabState State Machine Invariants ─────────────────────────────────

#[test]
fn dice_tab_state_auto_starts_never_loops_on_error_and_stays_silent_after_delete() {
    let pos_a = Uuid::new_v4();
    let pos_b = Uuid::new_v4();
    let gnubg = MatchAnalysisEngine::Gnubg;
    let sage = MatchAnalysisEngine::NeonGammonNative;

    let mut state = DiceTabState::Idle;

    // 1) Auto-starts when missing for active engine.
    assert!(state.should_auto_start(pos_a, gnubg));
    assert_eq!(
        state.on_missing_result(pos_a, gnubg),
        DiceTransitionAction::StartCalculation {
            position_id: pos_a,
            engine: gnubg,
        }
    );
    assert!(matches!(state, DiceTabState::Submitting { .. }));

    // While submitting, do NOT re-trigger auto-start.
    assert!(!state.should_auto_start(pos_a, gnubg));
    assert_eq!(
        state.on_missing_result(pos_a, gnubg),
        DiceTransitionAction::None
    );

    // 2) Failure sets manual_retry_only = true — NEVER auto-retry loops!
    state.on_failed(pos_a, gnubg, "Engine timed out");
    assert!(!state.should_auto_start(pos_a, gnubg));
    assert_eq!(
        state.on_missing_result(pos_a, gnubg),
        DiceTransitionAction::None
    );

    // 3) Manual tab click retries a Failed state.
    assert_eq!(
        state.on_tab_clicked(pos_a, gnubg),
        DiceTransitionAction::StartCalculation {
            position_id: pos_a,
            engine: gnubg,
        }
    );

    for (status, result, key) in [
        ("completed", None, "analysis.diceInvalidResult"),
        (
            "completed",
            Some(serde_json::json!({})),
            "analysis.diceInvalidResult",
        ),
        ("failed", None, "analysis.diceFailed"),
    ] {
        state.on_job_update(pos_a, gnubg, &sample_job(pos_a, status, result, None));
        assert!(matches!(&state, DiceTabState::Failed {
            error: crate::i18n::UiText::Localized { key: actual, .. }, ..
        } if *actual == key));
    }

    // Job completes -> Ready.
    let dist_json = serde_json::to_value(sample_distribution(0.08)).unwrap();
    let done_job = sample_job(pos_a, "completed", Some(dist_json), None);
    state.on_job_update(pos_a, gnubg, &done_job);
    assert!(matches!(state, DiceTabState::Ready { .. }));
    assert!(matches!(
        state,
        DiceTabState::Ready { job_id: Some(id), .. } if id == done_job.id
    ));

    // 4) Explicit delete transitions to DeletedAwaitingExplicitRequest and stays silent!
    state.on_deleted(pos_a, gnubg);
    assert!(matches!(
        state,
        DiceTabState::DeletedAwaitingExplicitRequest {
            position_id,
            engine
        } if position_id == pos_a && engine == gnubg
    ));
    assert!(!state.should_auto_start(pos_a, gnubg));
    assert_eq!(
        state.on_missing_result(pos_a, gnubg),
        DiceTransitionAction::None
    );
    // Even clicking the Dice tab header again stays silent after explicit delete!
    assert_eq!(
        state.on_tab_clicked(pos_a, gnubg),
        DiceTransitionAction::None
    );
    // Resetting for same position preserves delete silence.
    state.reset_for_position(pos_a, gnubg);
    assert!(!state.should_auto_start(pos_a, gnubg));

    // Explicit manual recalculate button breaks out of delete silence.
    assert_eq!(
        state.on_manual_retry(pos_a, gnubg),
        DiceTransitionAction::StartCalculation {
            position_id: pos_a,
            engine: gnubg,
        }
    );

    // Delete again, then verify switching engine OR switching position DOES auto-start!
    state.on_deleted(pos_a, gnubg);
    assert!(state.should_auto_start(pos_a, sage));
    assert!(state.should_auto_start(pos_b, gnubg));
}

// ── 2. Board Width Clamping & Persistence ──────────────────────────────

#[test]
fn board_splitter_reserves_the_inspector_and_restores_a_wide_preference() {
    let tab = AnalysisDetailTab::Review;
    let mut ctrl = BoardWidthController::from_persisted(crate::local_state::AnalysisBoardWidths {
        overview: Some(1200),
        ..Default::default()
    });
    assert_eq!(ctrl.effective_width(tab, 2560.0), 1200.0);
    assert_eq!(ctrl.effective_width(tab, 1440.0), 762.0);
    assert_eq!(ctrl.effective_width(tab, 2560.0), 1200.0);
    assert_eq!(ctrl.adjust(tab, -16, 1440.0), 746);
    assert_eq!(ctrl.adjust(tab, 64, 1440.0), 762);
    assert!(ctrl.cancel_edit(tab));
    assert_eq!(ctrl.stored_for_tab(tab), Some(1200));
}

#[test]
fn board_widths_clamp_independently_undo_on_escape_and_persist() {
    let mut ctrl = BoardWidthController::default();

    // Clamp below 320 and above 1680 independently per tab.
    assert_eq!(ctrl.set_width(AnalysisDetailTab::Review, 120, 2560.0), 320);
    assert_eq!(
        ctrl.set_width(AnalysisDetailTab::Statistics, 2500, 2560.0),
        1680
    );
    assert_eq!(ctrl.set_width(AnalysisDetailTab::Notes, 620, 2560.0), 620);

    assert_eq!(ctrl.stored_for_tab(AnalysisDetailTab::Review), Some(320));
    assert_eq!(
        ctrl.stored_for_tab(AnalysisDetailTab::Statistics),
        Some(1680)
    );
    assert_eq!(ctrl.stored_for_tab(AnalysisDetailTab::Notes), Some(620));

    // Keyboard edit + Escape reverts pre-edit width cleanly.
    ctrl.begin_edit(AnalysisDetailTab::Notes);
    assert_eq!(ctrl.adjust(AnalysisDetailTab::Notes, 64, 1440.0), 684);
    assert!(ctrl.cancel_edit(AnalysisDetailTab::Notes));
    assert_eq!(ctrl.stored_for_tab(AnalysisDetailTab::Notes), Some(620));

    // Min / Max / Reset per tab without affecting sibling tabs.
    assert_eq!(ctrl.set_min(AnalysisDetailTab::Statistics, 2560.0), 320);
    assert_eq!(ctrl.set_max(AnalysisDetailTab::Statistics, 2560.0), 1680);
    ctrl.reset_tab(AnalysisDetailTab::Statistics);
    assert_eq!(ctrl.stored_for_tab(AnalysisDetailTab::Statistics), None);

    // Atomic persistence roundtrip via LocalUiState.
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("ui-state.json");
    let state = LocalUiState {
        analysis_board_widths: ctrl.widths,
        ..Default::default()
    };
    state.save_atomic(&path).expect("save atomic");
    let reloaded = LocalUiState::load_or_default(&path);
    assert_eq!(reloaded.analysis_board_widths.overview, Some(320));

    assert_eq!(reloaded.analysis_board_widths.statistics, None);
    assert_eq!(reloaded.analysis_board_widths.notes, Some(620));
}

// ── 3. Cube-Only Games (`position_count == 0`) ───────────────────────────────

#[test]
fn cube_only_games_build_interleaved_rows_without_checker_positions() {
    let match_id = Uuid::new_v4();
    let cube_only_game = MatchGame {
        cube_enabled: Some(true),
        result: None,
        game_no: 4,
        position_count: 0,
        white_score: 3,
        black_score: 4,
        crawford: false,
    };
    assert!(is_cube_only_game(&cube_only_game));

    let cube_move_id = Uuid::new_v4();
    let stored_cube = StoredMove {
        id: cube_move_id,
        match_uuid: match_id,
        game_no: 4,
        move_no: 1,
        kind: "cube".to_string(),
        player: 0,
        notation: "double".to_string(),
        position_uuid: None,
        board: initial_board().to_vec(),
        dice: vec![],
        position_id: "4HPwATDgc/ABMA".to_string(),
        gnubg_match_id: "cInlAAAAAAAE".to_string(),
    };
    let mut reply = StoredMove {
        id: Uuid::new_v4(),
        player: 1,
        move_no: 2,
        notation: "drop".into(),
        ..stored_cube.clone()
    };
    let recorded = |reply: &StoredMove| {
        super::cube_stats::recorded_reply(&[stored_cube.clone(), reply.clone()], cube_move_id)
    };
    assert_eq!(recorded(&reply), Some("drop"));
    // WC2014.xg, game 1, catalog moves 9 and 10.
    let offer = StoredMove {
        notation: "Double".into(),
        move_no: 9,
        ..stored_cube.clone()
    };
    for (action, expected) in [
        ("Drop", Some("drop")),
        ("Pass", Some("drop")),
        ("Take", Some("take")),
        ("Double", None),
    ] {
        let response = StoredMove {
            notation: action.into(),
            move_no: 10,
            ..reply.clone()
        };
        assert_eq!(
            super::cube_stats::recorded_reply(&[offer.clone(), response], cube_move_id),
            expected
        );
    }
    reply.notation = "take".into();
    assert_eq!(recorded(&reply), Some("take"));
    reply.game_no += 1;
    assert_eq!(recorded(&reply), None);
    reply.game_no -= 1;
    reply.player = 0;
    assert_eq!(recorded(&reply), None);
    assert_eq!(
        super::cube_stats::recorded_reply(std::slice::from_ref(&stored_cube), cube_move_id),
        None
    );
    let mut cube_review = ReviewDecision {
        imported_rollout_id: None,
        id: "native:101".to_string(),
        position_uuid: None,
        move_id: Some(cube_move_id),
        review_position: Some(sample_position(match_id, 4, 0)),
        next_checker_no: None,
        game_no: 4,
        decision: Decision {
            decision_no: 1,
            checker_no: None,
            player: 0,
            kind: "cube".to_string(),
            played: "double".to_string(),
            best: "no double".to_string(),
            played_equity: Some(0.10),
            best_equity: Some(0.25),
            equity_loss: 0.15,
            severity: "blunder".to_string(),
            dice: None,
            evaluation_status: "evaluated".to_string(),
            checker_candidates: vec![],
            cube_evaluation: Some(CubeEvaluation {
                jacoby_cash: None,
                unit: CubeEquityUnit::Cubeful,
                no_double: 0.25,
                double_take: 0.10,
                double_pass: 1.0,
                probabilities: Some([0.62, 0.18, 0.01, 0.38, 0.08, 0.0]),
            }),
        },
        source: AssessmentSource::Native,
        engine: "GNUbg".to_string(),
        depth: Some("3-ply".to_string()),
        depth_plies: Some(3),
        job_id: Some(Uuid::new_v4()),
    };

    let reference = cube_review.cube_card_reference().unwrap();
    assert_eq!(reference.job_id, cube_review.job_id);
    assert_eq!((reference.game_no, reference.decision_no), (4, 1));
    let mut dead = cube_review.clone();
    dead.decision.evaluation_status = "not_evaluated".into();
    assert!(dead.cube_card_reference().is_none());
    use neondojo_rules::backgammon::ids::{Field, MatchId};
    let mut id = MatchId::decode("cInlAAAAAAAE").unwrap();
    for (field, value) in [
        (Field::LENGTH, 3),
        (Field::SCORE_0, 1),
        (Field::SCORE_1, 0),
        (Field::CUBE_LOG2, 1),
        (Field::CUBE_OWNER, 0),
        (Field::CRAWFORD, 0),
    ] {
        id.set(field, value);
    }
    dead.review_position.as_mut().unwrap().gnubg_match_id = id.encode();
    assert!(!super::rollouts::cube_available(&dead));
    id.set(Field::SCORE_0, 0);
    dead.review_position.as_mut().unwrap().gnubg_match_id = id.encode();
    assert!(super::rollouts::cube_available(&dead));

    // Another occurrence on the same board is not a review of this move.
    cube_review.move_id = Some(Uuid::new_v4());
    let build_rows = |reviews: &[ReviewDecision]| {
        build_interleaved_move_rows(
            &[],
            std::slice::from_ref(&stored_cube),
            &HashMap::new(),
            reviews,
            None,
        )
    };
    let unrelated = build_rows(std::slice::from_ref(&cube_review));
    assert!(
        matches!(unrelated[0].board_target(), Some(ActiveBoardTarget::RecordedCube { move_id, .. }) if move_id == cube_move_id)
    );
    cube_review.move_id = Some(cube_move_id);
    let rows = build_rows(std::slice::from_ref(&cube_review));
    assert_eq!(rows.len(), 1);
    match &rows[0] {
        InterleavedMoveRow::CubeAction {
            evaluated,
            severity,
            notation,
            review_id,
            ..
        } => {
            assert!(*evaluated);
            assert_eq!(*severity, Some(MoveSeverity::Blunder));
            assert_eq!(notation, "double");
            assert_eq!(review_id.as_deref(), Some("native:101"));
        }
        other => panic!("expected CubeAction, got {other:?}"),
    }

    // A double the analysis left unevaluated (a dead cube under TachiAI or
    // PureTD) keeps its review but is no zero-loss decision.
    cube_review.decision = Decision {
        best: String::new(),
        played_equity: None,
        best_equity: None,
        equity_loss: 0.0,
        severity: "none".to_string(),
        evaluation_status: "unavailable".to_string(),
        cube_evaluation: None,
        ..cube_review.decision
    };
    assert!(super::state::review_unavailable(&cube_review));
    let rows = build_rows(std::slice::from_ref(&cube_review));
    assert!(matches!(
        &rows[0],
        InterleavedMoveRow::CubeAction {
            evaluated: false,
            review_id: Some(_),
            ..
        }
    ));
    assert!(matches!(
        rows[0].board_target(),
        Some(ActiveBoardTarget::Cube { .. })
    ));
}

// ── 4. Notes Draft Preservation Across Navigation & 409 Conflict ─────────────

#[test]
fn notes_drafts_survive_navigation_enforce_limits_and_preserve_draft_on_409_conflict() {
    let pos_a = Uuid::new_v4();
    let pos_b = Uuid::new_v4();
    let key_a = NoteTargetKey {
        kind: AnnotationKind::Position,
        target_id: pos_a,
    };
    let key_b = NoteTargetKey {
        kind: AnnotationKind::Position,
        target_id: pos_b,
    };

    let mut cache = NotesDraftCache::default();
    let server_a_v1 = Annotation {
        id: Some(Uuid::new_v4()),
        target_kind: AnnotationKind::Position,
        target_id: pos_a,
        tags: vec!["opening".into()],
        comment: "Initial note".into(),
        version: 1,
        updated_at: Some(Utc::now()),
    };
    cache.merge_loaded(&server_a_v1);

    // User edits Position A -> marks dirty.
    cache
        .ensure_entry(key_a)
        .set_comment("My edited opening note".into())
        .unwrap();
    cache.ensure_entry(key_a).add_tag("priming").unwrap();
    assert!(cache.has_dirty(key_a));

    // User navigates to Position B, edits it, then returns to Position A where server is now v2.
    cache
        .ensure_entry(key_b)
        .set_comment("Position B note".into())
        .unwrap();
    let mut dirty = cache.dirty_keys();
    dirty.sort();
    let mut expected = vec![key_a, key_b];
    expected.sort();
    assert_eq!(
        dirty, expected,
        "quit must see unsaved drafts of every position"
    );
    let server_a_v2 = Annotation {
        version: 2,
        comment: "Edited elsewhere".into(),
        ..server_a_v1.clone()
    };
    let merged_a = cache.merge_loaded(&server_a_v2);
    // Dirty draft on A MUST be preserved!
    assert_eq!(merged_a.comment, "My edited opening note");
    assert_eq!(merged_a.tags, vec!["opening", "priming"]);
    assert_eq!(merged_a.base_version, 1);
    assert!(merged_a.server_latest.is_some());

    // Saving with stale expected_version=1 produces a conflict -> draft STILL preserved!
    let conflict = DomainError::conflict("Annotation version conflict");
    assert!(cache.mark_conflict(key_a, &conflict));
    let after_409 = cache.get(key_a).unwrap();
    assert_eq!(after_409.comment, "My edited opening note");
    assert_eq!(after_409.tags, vec!["opening", "priming"]);
    assert!(after_409.has_conflict);

    // Rebase version keeps draft text and clears conflict error.
    cache.rebase_draft_version(key_a, 2);
    assert_eq!(cache.get(key_a).unwrap().base_version, 2);
    assert_eq!(cache.get(key_a).unwrap().comment, "My edited opening note");
    assert!(!cache.get(key_a).unwrap().has_conflict);

    // Enforce <= 30 tags limit.
    let key_limit = NoteTargetKey {
        kind: AnnotationKind::Match,
        target_id: Uuid::new_v4(),
    };
    for i in 0..MAX_ANNOTATION_TAGS {
        cache
            .ensure_entry(key_limit)
            .add_tag(&format!("tag-{i}"))
            .unwrap();
    }
    assert!(cache.ensure_entry(key_limit).add_tag("tag-31").is_err());
}

// ── 5. Pure Helpers: 3-Engine Compare, Monotonic ETA, Cube Auto-Select, Stats 2-Col ──

fn checker_result(candidates: serde_json::Value) -> SelectedPositionAnalysis {
    let position_id = Uuid::new_v4();
    let record = serde_json::from_value(serde_json::json!({
        "id": Uuid::new_v4(), "match_uuid": Uuid::new_v4(), "position_uuid": position_id,
        "source_format":"xg", "game_no":1, "source_move_no":1, "kind":"checker", "player":0,
        "played":"24/18 13/11", "engine":"eXtreme Gammon", "method":"evaluation", "raw":null,
        "depth":"Mixed", "candidates": candidates
    }))
    .unwrap();
    SelectedPositionAnalysis {
        analysis_id: "imported".into(),
        position_id,
        engine: "eXtreme Gammon".into(),
        depth: Some("Mixed".into()),
        native_checker_equity_kind: None,
        records: vec![record],
        decision: None,
        analysis: None,
    }
}

#[test]
fn compare_sources_use_the_deepest_completed_result_for_this_position_and_provider() {
    use super::{candidate_data::comparison_options, state::CompareEngineSlot};
    let pos = sample_position(Uuid::new_v4(), 1, 1);
    let entry = |id: &str, source: &str, engine: &str, depth, game_no, status: &str| {
        let mut job = sample_job(pos.id, status, None, None);
        job.plies = depth;
        AnalysisCatalogEntry {
            id: id.into(),
            source: source.into(),
            scope: "game".into(),
            engine: engine.into(),
            depth: None,
            game_no: Some(game_no),
            position_id: None,
            created_at: Utc::now(),
            status: status.into(),
            complete: true,
            checker_count: 1,
            cube_count: 0,
            job: Some(job),
        }
    };
    let entries = [
        entry("wrong game", "native", "GNUbg", 5, 2, "completed"),
        entry("in progress", "native", "GNU Backgammon", 5, 1, "running"),
        entry(
            "GNU import",
            "imported",
            "GNU Backgammon",
            4,
            1,
            "completed",
        ),
        entry("XG import", "imported", "eXtreme Gammon", 3, 1, "completed"),
        entry("deep", "native", "GNU Backgammon", 3, 1, "completed"),
        entry("shallow", "native", "GNU Backgammon", 1, 1, "completed"),
    ];
    let mut selected = entry("most recent", "native", "GNU Backgammon", 3, 1, "completed");
    selected.created_at = entries[4].created_at + chrono::Duration::seconds(1);
    let ids = |slot| {
        comparison_options(&entries, Some(&selected), &pos, slot)
            .into_iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(CompareEngineSlot::Xg), ["XG import"]);
    assert_eq!(
        ids(CompareEngineSlot::Gnubg),
        ["most recent", "deep", "shallow"]
    );
    assert!(ids(CompareEngineSlot::NeonGammon).is_empty());
}

#[test]
fn imported_and_native_comparison_retains_equities_depths_rank_paths_and_source_units() {
    use super::candidate_data::{build_candidate_compare_rows, extract_candidates};
    use super::state::CompareEngineSlot::{Gnubg, Xg};
    use neondojo_i18n::Locale::En;
    use serde_json::json;
    // The first decision of WC2014.xg, with the file's results deliberately out of equity order.
    let mut pos = sample_position(Uuid::new_v4(), 1, 1);
    pos.dice = vec![6, 2];
    pos.notation = "24/18 13/11".into();
    assert_eq!(
        super::candidate_data::candidate_notation(En, &pos, "24/22 22/16"),
        "24/16"
    );
    let mut result = checker_result(json!([
        {"rank":1,"notation":"24/16","equity":-0.010413,"equity_kind":"cubeful","depth":"Opening Book V2","probabilities":{},"raw":null},
        {"rank":2,"notation":"24/18 13/11","equity":0.014604,"equity_kind":"cubeful","depth":"Opening Book V2","probabilities":{"win":0.55,"win_gammon":0.11,"win_backgammon":0.01,"lose_gammon":0.13,"lose_backgammon":0.02},"raw":null},
        {"rank":3,"notation":"24/18 6/4","equity":-0.122220,"equity_kind":"cubeful","depth":"3-ply","probabilities":{},"raw":null}
    ]));
    let retained_id = result.records[0].id;
    result.records[0].rollout_slots = vec![1];
    let mut opponent = result.records[0].clone();
    opponent.data.player = 1;
    opponent.data.candidates[0].notation = "opponent".into();
    result.records.insert(0, opponent);
    let xg = extract_candidates(&result, 0, Some(Xg));
    assert_eq!(xg[0].rollout, Some((retained_id, 1)));
    assert!(xg[1].rollout.is_none());
    assert_eq!(xg[0].rank(), 1);
    assert_eq!(xg[0].notation, pos.notation);
    assert_eq!(xg[0].depth.as_deref(), Some("Opening Book V2"));
    assert_eq!(xg[2].depth.as_deref(), Some("3-ply"));
    let outcomes = xg[0]
        .outcomes()
        .map(|p| neondojo_i18n::format_percent(En, p.unwrap(), 1));
    assert_eq!(
        outcomes,
        ["55.0%", "10.0%", "1.0%", "45.0%", "11.0%", "2.0%"]
    );
    assert_eq!(
        xg[1].difference_text(En, xg[1].loss(Some(&xg[0])), 6, false),
        "0.025017"
    );

    let native = |rank, notation: &str, path: &str, equity| Candidate {
        rank,
        notation: notation.into(),
        path: Some(path.into()),
        equity,
        probabilities: vec![],
        plies: Some(1),
    };
    result.analysis = Some(Analysis {
        cube_enabled: None,
        engine: "GNUbg".into(),
        plies: 2,
        candidates: vec![
            native(1, "24/18 13/11", "13/11 24/18", 0.015127),
            native(2, "24/16", "24/18 18/16", 0.009203),
        ],
    });
    use neondojo::analysis_catalog::NativeCheckerEquityKind;
    assert_eq!(extract_candidates(&result, 0, None)[0].unit, "unknown");
    result.native_checker_equity_kind = Some(NativeCheckerEquityKind::Cubeless);
    let cubeless = extract_candidates(&result, 0, Some(Gnubg));
    assert_eq!(cubeless[0].unit, "cubeless");
    assert!(
        build_candidate_compare_rows(&pos, [&xg, &cubeless, &[], &[], &[], &[]], None)[0]
            .delta(1)
            .is_none()
    );
    result.native_checker_equity_kind = Some(NativeCheckerEquityKind::Cubeful);
    let gnu = extract_candidates(&result, 0, Some(Gnubg));
    assert_eq!(extract_candidates(&result, 0, None)[0].unit, "cubeful");
    let rows = build_candidate_compare_rows(&pos, [&xg, &gnu, &[], &[], &[], &[]], None);
    assert_eq!(rows.len(), 3);
    assert!(rows[0].played);
    assert_eq!(rows[0].slots[1].unwrap().preview(), "13/11 24/18");
    assert_eq!(gnu[0].depth.as_deref(), Some("1-ply"));
    assert_eq!(gnu[0].equity_text(En, 6), "+0.015127");
    assert_eq!(
        gnu[0].difference_text(En, rows[0].delta(1), 6, true),
        "+0.000523"
    );
    assert_eq!(
        gnu[1].difference_text(En, rows[1].delta(1), 6, true),
        "+0.019616"
    );
    assert!(rows[2].delta(1).is_none());
    let mut reversed = build_candidate_compare_rows(&pos, [&xg, &gnu, &[], &[], &[], &[]], None);
    reversed[0].reference = 1;
    assert_eq!(reversed[0].delta(0), rows[0].delta(1).map(|d| -d));
    let sorted = build_candidate_compare_rows(&pos, [&xg, &gnu, &[], &[], &[], &[]], Some(Gnubg));
    assert_eq!(sorted[0].display_notation, "24/16");
    assert_eq!(sorted[2].display_notation, "24/18 6/4");
}

#[test]
fn candidate_comparison_preserves_missing_values_and_incompatible_units() {
    use super::candidate_data::{
        CheckerCandidate, build_candidate_compare_rows, extract_candidates,
    };
    use super::state::CompareEngineSlot::Xg;
    use neondojo_i18n::Locale::En;
    use serde_json::json;

    let pos = sample_position(Uuid::new_v4(), 1, 1);
    let result = checker_result(json!([
        {"rank":1,"notation":"8/5 6/5","equity":0.50,"equity_kind":"mwc","depth":"XGRoller++","probabilities":[0.6,null,0.01,null,0.1,0.02],"raw":null},
        {"rank":2,"notation":"13/10 6/5","equity":0.48,"equity_kind":"mwc","depth":null,"probabilities":{"win":0.5,"win_gammon":0.6,"win_backgammon":0.1},"raw":null},
        {"rank":3,"notation":"8/4","equity":null,"equity_kind":"mwc","depth":null,"probabilities":{},"raw":null},
        {"rank":4,"notation":"6/2","equity":0.0,"equity_kind":"unknown","depth":null,"probabilities":{},"raw":null}
    ]));
    let xg = extract_candidates(&result, 0, Some(Xg));
    assert!(xg.iter().all(|c| c.xg_equity_rank.is_none()));
    assert_eq!(xg[0].equity_text(En, 3), "50.000%");
    assert_eq!(
        xg[1].difference_text(En, xg[1].loss(Some(&xg[0])), 3, false),
        "2.000 pp"
    );
    assert_eq!(xg[0].outcomes()[1], None);
    assert_eq!(xg[0].outcomes()[2], Some(0.01));
    assert_eq!(xg[0].outcomes()[3], Some(0.4));
    assert_eq!(xg[1].outcomes()[0..3], [Some(0.5), None, None]);
    assert_eq!(xg[2].equity_text(En, 6), "—");
    assert_eq!(xg[2].loss(Some(&xg[0])), None);
    assert_eq!(xg[2].depth, None);
    assert_eq!(xg[3].loss(Some(&xg[3])), None);
    let native = CheckerCandidate::native(
        &Candidate {
            rank: 1,
            notation: "8/5 6/5".into(),
            path: None,
            equity: 0.500,
            probabilities: vec![],
            plies: None,
        },
        "normalized_cubeful",
    );
    let local = [native];
    let rows = build_candidate_compare_rows(&pos, [&xg, &local, &[], &[], &[], &[]], None);
    assert_eq!(rows[0].delta(1), None);
}

#[test]
fn compare_matrix_monotonic_eta_and_responsive_stats_work() {
    use super::candidate_data::{CheckerCandidate, build_candidate_compare_rows};
    use super::state::CompareEngineSlot;
    let match_id = Uuid::new_v4();
    let pos = sample_position(match_id, 1, 1);

    let xg_cands = [
        Candidate {
            rank: 1,
            notation: "8/5 6/5".into(),
            path: None,
            equity: 0.220,
            probabilities: vec![],
            plies: Some(3),
        },
        Candidate {
            rank: 2,
            notation: "13/10 6/5".into(),
            path: None,
            equity: 0.140,
            probabilities: vec![],
            plies: Some(3),
        },
    ];
    let gnubg_cands = [
        Candidate {
            rank: 1,
            notation: "6/5 8/5".into(), // Same resulting board in different order!
            path: None,
            equity: 0.215,
            probabilities: vec![],
            plies: Some(3),
        },
        Candidate {
            rank: 2,
            notation: "13/10 6/5".into(),
            path: None,
            equity: 0.185,
            probabilities: vec![],
            plies: Some(3),
        },
    ];
    let xg_cands = xg_cands.map(|c| CheckerCandidate::native(&c, "cubeful"));
    let gnubg_cands = gnubg_cands.map(|c| CheckerCandidate::native(&c, "normalized_cubeful"));
    let rows = build_candidate_compare_rows(
        &pos,
        [&xg_cands, &gnubg_cands, &[], &[], &[], &[]],
        Some(CompareEngineSlot::Gnubg),
    );
    assert_eq!(
        rows.len(),
        2,
        "equivalent notations align by resulting board"
    );
    // Sorted by |Δ| descending: 13/10 6/5 has 0.185 − 0.140 = 0.045.
    assert_eq!(rows[0].display_notation, "13/10 6/5");
    assert!((rows[0].delta(1).unwrap() - 0.045).abs() < 1e-6);

    // Monotonic 1s countdown does not jump upward on minor poll jitter.
    let job_id = Uuid::new_v4();
    let mut timer = MonotonicRemainingTimer::default();
    timer.sync_from_server(&AnalysisRemainingTime {
        job_id,
        status: "running".into(),
        state: RemainingTimeState::Estimated,
        basis: Some(RemainingTimeBasis::Observed),
        remaining_ms: Some(12_000.0),
        total_moves: 100,
        completed_moves: 50,
        timed_moves: 50,
        measured_elapsed_ms: 12_000.0,
        current_game_elapsed_ms: 0.0,
        sampled_at: Utc::now(),
        attempt: 1,
    });
    timer.tick_one_second();
    assert_eq!(timer.display_remaining_ms, Some(11_000.0));
    timer.sync_from_server(&AnalysisRemainingTime {
        job_id,
        status: "running".into(),
        state: RemainingTimeState::Estimated,
        basis: Some(RemainingTimeBasis::Observed),
        remaining_ms: Some(13_000.0), // Minor upward jitter ignored
        total_moves: 100,
        completed_moves: 52,
        timed_moves: 52,
        measured_elapsed_ms: 13_000.0,
        current_game_elapsed_ms: 0.0,
        sampled_at: Utc::now(),
        attempt: 1,
    });
    assert_eq!(timer.display_remaining_ms, Some(11_000.0));

    timer.display_remaining_ms = Some(0.0);
    timer.sync_from_server(&AnalysisRemainingTime {
        job_id,
        status: "running".into(),
        state: RemainingTimeState::Estimated,
        basis: Some(RemainingTimeBasis::Observed),
        remaining_ms: Some(5_000.0),
        total_moves: 100,
        completed_moves: 80,
        timed_moves: 80,
        measured_elapsed_ms: 20_000.0,
        current_game_elapsed_ms: 0.0,
        sampled_at: Utc::now(),
        attempt: 1,
    });
    assert_eq!(timer.display_remaining_ms, Some(5_000.0));

    use neondojo_i18n::Locale;
    assert_eq!(
        super::cube_stats::statistics_game_labels(Locale::En, 1),
        ("Game 1".into(), "Open game 1".into())
    );
    assert_eq!(
        super::cube_stats::statistics_game_labels(Locale::De, 2),
        ("Spiel 2".into(), "Spiel 2 öffnen".into())
    );

    // Statistics responsive 2-column threshold >= 1050px.
    assert!(!stats_uses_two_columns(1049.0));
    assert!(stats_uses_two_columns(1050.0));
}

#[test]
fn saving_multiline_comments_preserves_newer_edits_and_advances_version() {
    let key = NoteTargetKey {
        kind: AnnotationKind::Move,
        target_id: Uuid::new_v4(),
    };
    let mut drafts = NotesDraftCache::default();
    let submitted = AnnotationUpdate {
        tags: vec![],
        comment: "Line one\nLine two".into(),
        expected_version: 0,
    };
    let saved = Annotation {
        id: None,
        target_kind: key.kind,
        target_id: key.target_id,
        tags: vec![],
        comment: submitted.comment.clone(),
        version: 1,
        updated_at: None,
    };
    let text = "Line one\nLine two\nThird paragraph";
    drafts.ensure_entry(key).set_comment(text.into()).unwrap();
    drafts.mark_saved(&saved, &submitted);
    let draft = drafts.get(key).unwrap();
    assert_eq!(draft.comment, text);
    assert_eq!(draft.base_version, 1);
    assert!(draft.dirty);
    let final_update = AnnotationUpdate {
        comment: text.into(),
        expected_version: 1,
        tags: vec![],
    };
    drafts.mark_saved(
        &Annotation {
            comment: text.into(),
            version: 2,
            ..saved.clone()
        },
        &final_update,
    );
    assert_eq!(drafts.get(key).unwrap().comment, text);
    assert!(!drafts.has_dirty(key));
    // A read started before either save can arrive after both writes.
    let current = drafts.merge_loaded(&saved);
    assert_eq!((current.base_version, current.comment.as_str()), (2, text));
}

// ── 6. Headless GPUI Rendering & Interaction Tests ───────────────────────────

fn init_headless_test_env(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        TokioBridge::init(cx).expect("init tokio bridge");
        configure_app(LocalUiState::default(), false, cx);
    });
}

#[gpui_kit::test]
fn opening_book_status_offers_management_only_when_unavailable(cx: &mut TestAppContext) {
    use neondojo::opening_book::{BookConfig, lookup, lookup_with_rules};

    init_headless_test_env(cx);
    let match_id = Uuid::new_v4();
    let imported = neondojo::import::parse_sgf("(;GM[6]RU[Jacoby];W[31hefe])").unwrap();
    let opening = &imported.positions[0];
    let position = Position {
        player: opening.player,
        board: opening.board.clone(),
        position_id: opening.position_id.clone(),
        gnubg_match_id: opening.match_id.clone(),
        ..sample_position(match_id, 1, 1)
    };
    let missing_books = tempdir().unwrap();
    let mut config = BookConfig {
        version: 1,
        provider: "off".into(),
        path: missing_books
            .path()
            .join("missing.sqlite")
            .display()
            .to_string(),
        xg_path: missing_books
            .path()
            .join("missing.ob")
            .display()
            .to_string(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let off = runtime.block_on(lookup(&config, &position, None)).unwrap();
    config.provider = "automatic".into();
    let unavailable = runtime.block_on(lookup(&config, &position, None)).unwrap();
    let no_entry = runtime
        .block_on(lookup_with_rules(&config, &position, None, None))
        .unwrap();

    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            let position_id = position.id;
            *ws.positions = vec![position];
            ws.select_checker_position(position_id, window, cx);
            ws.show_review(ReviewView::Engine(EngineView::Evaluation), window, cx);
        });
        let toggle = "analysis-opening-book-toggle";
        let shortcut = "analysis-manage-opening-books";
        for (result, label) in [
            (off, "Off"),
            (no_entry, "No book entry"),
            (unavailable, "Book unavailable"),
        ] {
            workspace.update(cx, |ws, cx| {
                ws.opening_book = Some(result);
                cx.notify();
            });
            window.render_frame(cx);
            let expected = format!("Opening book. {label}");
            assert_eq!(window.find(toggle).label(), Some(expected.as_str()));
            assert_eq!(
                window.try_find(shortcut).is_some(),
                label == "Book unavailable"
            );
        }
        assert_eq!(window.find(shortcut).label(), Some("Manage opening books"));
        window.click(shortcut, cx);
        window.render_frame(cx);
        assert!(window.find("book-bgdb-path-input").visible());
        assert!(window.find("book-xg-path-input").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn study_cards_deck_picker_clears_the_previous_decks_suggestions(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(Uuid::new_v4());
            ws.decks = ["Openings", "Blitz", "Holding", "Race"]
                .map(sample_deck)
                .into();
            ws.selected_deck_id = Some(ws.decks[2].id);
            ws.card_suggestions = Some(super::CardSuggestions {
                items: Vec::new(),
                has_analysis: false,
                history_available: true,
            });
            ws.selected_suggestions.insert(super::SuggestionReference {
                job_id: Uuid::new_v4(),
                game_no: 1,
                decision_no: 1,
            });
            ws.collect_cards(window, cx);
        });
        let picker = "analysis-cards-deck-picker";
        window.render_frame(cx);
        assert_eq!(
            window
                .within(picker)
                .find_by_label("Holding (1 card in deck)")
                .checked(),
            Some(true)
        );
        window.within(picker).click(1usize, cx);
        let ws = workspace.read(cx);
        assert_eq!(ws.selected_deck_id, Some(ws.decks[1].id));
        assert!(ws.card_suggestions.is_none());
        assert!(ws.selected_suggestions.is_empty());
        workspace.update(cx, |ws, cx| {
            ws.decks.push(sample_deck("Bearoff"));
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("Blitz (1 card in deck)"));
    })
    .unwrap();
}

fn open_analysis_with_position(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<AnalysisWorkspace>,
) {
    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            let match_id = Uuid::new_v4();
            let position = sample_position(match_id, 1, 1);
            let position_id = position.id;
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.current_game_no = Some(1);
            ws.mistakes.all_moves = true;
            *ws.positions = vec![position];
            ws.select_checker_position(position_id, window, cx);
        });
    })
    .unwrap();
    (window, workspace)
}

#[gpui_kit::test]
fn move_history_keeps_the_selected_checker_row_clear_of_its_neighbors(cx: &mut TestAppContext) {
    let (window, workspace) = open_analysis_with_position(cx);
    cx.update_window(window, |_, window, cx| {
        let [before, current, after] = workspace.update(cx, |ws, cx| {
            let match_id = ws.match_id.unwrap();
            let positions = [3, 4, 5].map(|ply| sample_position(match_id, 1, ply));
            let ids = positions.each_ref().map(|pos| pos.id);
            *ws.positions = positions.into();
            ws.assessments.insert(
                ids[1],
                super::MoveAssessmentSnapshot {
                    severity: MoveSeverity::Bad,
                    equity_loss: 0.035,
                    imported: true,
                    engine: "XG".into(),
                    depth: None,
                },
            );
            ws.select_checker_position(ids[1], window, cx);
            ids
        });
        window.render_frame(cx);
        let selected = window.find(format!("move-row-{current}"));
        assert_eq!(selected.selected(), Some(true));
        let bounds = selected.bounds();
        let previous = window.find(format!("move-row-{before}")).bounds();
        let next = window.find(format!("move-row-{after}")).bounds();
        assert!(
            previous.bottom() < bounds.top() && bounds.bottom() < next.top(),
            "selected row {bounds:?} needs space between {previous:?} and {next:?}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn board_splitter_commits_on_release_over_the_handle(cx: &mut TestAppContext) {
    use gpui_kit::{point, px, size};

    let (window, workspace) = open_analysis_with_position(cx);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let start = window.find("analysis-board-splitter").bounds().center();
        let width = window.find("analysis-board-pane").bounds().size.width;
        window.drag(start, point(start.x - px(80.), start.y), cx);
        let resized = width - px(80.);
        assert_eq!(
            window.find("analysis-board-pane").bounds().size.width,
            resized
        );
        assert_eq!(
            cx.global::<LocalUiState>().analysis_board_widths.overview,
            Some(f32::from(resized) as u32)
        );
        window.click("analysis-board-splitter", cx);
        window.simulate_mouse_move(start, cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("analysis-board-pane").bounds().size.width,
            resized
        );
        assert!(!workspace.read(cx).dragging_splitter);
    })
    .unwrap();
}

#[gpui_kit::test]
fn board_splitter_ignores_hover_after_a_missed_release(cx: &mut TestAppContext) {
    use gpui_kit::{InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, point, px, size};

    let (window, workspace) = open_analysis_with_position(cx);
    cx.simulate_window_resize(window, size(px(1440.), px(900.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let start = window.find("analysis-board-splitter").bounds().center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: start,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                pressed_button: Some(MouseButton::Left),
                position: point(start.x - px(40.), start.y),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        let resized = workspace.read(cx).board_widths.widths.overview;
        assert!(resized.is_some());
        // The window never received mouse-up. The next movement has no button down.
        window.simulate_mouse_move(start, cx);
        assert_eq!(workspace.read(cx).board_widths.widths.overview, resized);
        assert_eq!(
            cx.global::<LocalUiState>().analysis_board_widths.overview,
            resized
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_list_shows_what_went_wrong_in_both_orders(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};
    use neondojo_i18n::Locale;

    let (window, workspace) = open_analysis_with_position(cx);
    cx.simulate_window_resize(window, size(px(1280.), px(800.)));
    cx.update_window(window, |_, window, cx| {
        crate::i18n::set_locale(Locale::En, cx);
        workspace.update(cx, |ws, cx| {
            let game = |game_no, position_count| MatchGame {
                game_no,
                position_count,
                white_score: 0,
                black_score: 0,
                crawford: false,
                cube_enabled: Some(true),
                result: None,
            };
            ws.games = vec![game(1, 9), game(2, 4)];
            ws.mistakes.all_moves = false;
            // A skipped double has the number of its play. A double before move 7 and a
            // pass after the last play have no number of their own.
            let mut skipped = sample_review("skipped", 1, 3, 0.251234);
            skipped.decision.checker_no = Some(2);
            let mut double = sample_review("double", 1, 11, 0.085);
            double.next_checker_no = Some(7);
            double.decision.played = "double".into();
            double.decision.best = "no double".into();
            let mut pass = sample_review("pass", 2, 9, 0.085);
            pass.decision.played = "drop".into();
            pass.decision.best = "take".into();
            let mut correct = sample_mistake(Uuid::new_v4(), 1, 5, 0.0);
            correct.decision.severity = "none".into();
            ws.show_mistakes(vec![
                pass,
                sample_mistake(ws.positions[0].id, 1, 2, 0.085),
                correct,
                double,
                skipped,
            ]);
            ws.mistakes.coverage = MistakeCoverage::Complete;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("analysis-list-title").label(),
            Some("What went wrong?")
        );
        // The open play is the third costliest: equal costs keep the order of play.
        assert_eq!(
            window.find("analysis-mistake-count").label(),
            Some("2 of 4")
        );
        let list = window.find("analysis-move-history-pane").bounds();
        let tops = |window: &gpui_kit::Window, ids: [&str; 4]| {
            ids.map(|id| {
                let bounds = window.find(format!("mistake-{id}")).bounds();
                assert!(bounds.left() >= list.left() && bounds.right() <= list.right());
                bounds.top()
            })
        };
        let by_cost = tops(window, ["skipped", "play-1-2", "double", "pass"]);
        assert!(by_cost.is_sorted(), "{by_cost:?}");
        for (id, fields) in [
            (
                "skipped",
                [
                    "Game 1, move 2",
                    "White",
                    "No double",
                    "Best Double",
                    "Blunder",
                    "0.251234 EMG",
                ],
            ),
            (
                "play-1-2",
                [
                    "Game 1, move 2",
                    "Black",
                    "13/10 6/5",
                    "Best 8/5 6/5",
                    "Blunder",
                    "0.085 EMG",
                ],
            ),
            (
                "double",
                [
                    "Game 1, move 7",
                    "White",
                    "Double",
                    "Best No double",
                    "Blunder",
                    "0.085 EMG",
                ],
            ),
            (
                "pass",
                [
                    "Game 2, move 5",
                    "White",
                    "Pass",
                    "Best Take",
                    "Blunder",
                    "0.085 EMG",
                ],
            ),
        ] {
            let row = window.find(format!("mistake-{id}"));
            let label = row.label().unwrap();
            for field in fields {
                assert!(label.contains(field), "{id} misses {field}: {label}");
            }
            assert_eq!(row.selected(), Some(id == "play-1-2"), "{id}");
        }

        let order = "analysis-mistake-order";
        assert_eq!(
            window.within(order).find_by_label("By cost").checked(),
            Some(true)
        );
        window.within(order).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(workspace.read(cx).mistakes.order, MistakeOrder::Play);
        let in_order = tops(window, ["skipped", "play-1-2", "double", "pass"]);
        assert!(in_order.is_sorted(), "{in_order:?}");

        // One player, in German.
        crate::i18n::set_locale(Locale::De, cx);
        window.render_frame(cx);
        let players = "analysis-move-player-filter-bar";
        assert_eq!(
            window.within(players).find_by_label("Beide").checked(),
            Some(true)
        );
        window.within(players).click(1usize, cx);
        window.render_frame(cx);
        assert!(window.try_find("mistake-play-1-2").is_none());
        let label = window.find("mistake-skipped").label().unwrap().to_owned();
        assert!(
            label.contains("Nicht doppeln")
                && label.contains("Spiel 1, Zug 2")
                && label.contains("0,251234 EMG"),
            "{label}"
        );
        // The open play is not in this list, so there is no place to name.
        assert_eq!(
            window.find("analysis-mistake-count").label(),
            Some("3 Fehler")
        );
        window.within(players).click(2usize, cx);
        window.render_frame(cx);
        assert!(window.try_find("mistake-skipped").is_none());
        assert_eq!(
            window.find("analysis-mistake-count").label(),
            Some("1 von 1")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn supported_desktop_viewports_fit_the_painted_board_and_review_controls(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{px, size};

    let (window, workspace) = open_analysis_with_position(cx);

    for (width, height) in crate::tests::supported_desktop_viewports() {
        cx.simulate_window_resize(window, size(px(width), px(height)));
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let pane = window.find("analysis-board-pane").bounds();
            let inspector = window.find("analysis-inspector-pane").bounds();
            let history = window.find("analysis-move-history-pane").bounds();
            let board = workspace
                .read(cx)
                .board_view
                .read(cx)
                .last_hitboxes()
                .board_bounds;
            let heading = window.find("analysis-board-heading").bounds();
            let controls = window.find("analysis-board-controls").bounds();
            assert!(history.right() <= pane.left() && pane.right() <= inspector.left());
            assert!(inspector.right() <= px(width) + px(1.));
            assert!(
                board.size.width >= pane.size.width * 0.84,
                "{width}×{height}: painted board {board:?} in {pane:?}"
            );
            assert!(heading.top() >= pane.top() && heading.bottom() <= board.top());
            assert!(board.left() >= pane.left() && board.bottom() <= controls.top());
            assert!(controls.bottom() <= pane.bottom());
        })
        .unwrap();
    }
}

/// German labels are longer than English ones, and players can have long names.
#[gpui_kit::test]
async fn every_control_of_a_decision_fits_from_the_smallest_window_to_4k(cx: &mut TestAppContext) {
    use gpui_kit::{Bounds, Pixels, px, size};
    use neondojo_i18n::Locale;

    let open = ImportedMatch::open(cx);
    let (play, cube) = open.workspace.read_with(cx, |ws, _| {
        let wrong = |review: &&ReviewDecision| review.decision.severity != "none";
        let cube = ws.cube_decisions.iter().find(wrong);
        (ws.positions[0].id, cube.unwrap().clone())
    });
    open.update(cx, |ws, _, cx| {
        let summary = ws.match_summary.as_mut().unwrap();
        summary.white = "Weiß mit einem besonders langen Namen".into();
        summary.black = "Schwarz mit einem noch längeren Namen".into();
        ws.decks = vec![sample_deck("Rückspiele und Halteposition mit Kontakt")];
        ws.selected_deck_id = Some(ws.decks[0].id);
        cx.notify();
    });
    for on_cube in [false, true] {
        open.update(cx, |ws, window, cx| {
            if on_cube {
                let no = cube.decision.decision_no;
                ws.select_cube_decision(cube.id.clone(), no, None, window, cx);
            } else {
                ws.select_checker_position(play, window, cx);
            }
        });
        open.settle(cx, |_| true);
        for content in [
            crate::window_size::minimum_content(),
            size(px(1920.), px(1080.)),
            size(px(3840.), px(2160.)),
        ] {
            cx.simulate_window_resize(open.window, content);
            for locale in [Locale::De, Locale::En] {
                act(open.window, cx, |_, cx| crate::i18n::set_locale(locale, cx));
                act(open.window, cx, |window, _| {
                    let case = format!("cube {on_cube} at {content:?} in {locale:?}");
                    let inside = |part: Bounds<Pixels>, area: Bounds<Pixels>, id: &str| {
                        assert!(
                            part.left() >= area.left()
                                && part.right() <= area.right()
                                && part.top() >= area.top()
                                && part.bottom() <= area.bottom()
                                && part.size.width >= px(16.),
                            "{id} {part:?} in {area:?}, {case}"
                        );
                    };
                    let list = window.find("analysis-move-history-pane").bounds();
                    let board = window.find("analysis-board-pane").bounds();
                    for (group, count, area) in [
                        ("analysis-move-player-filter-bar", 3usize, list),
                        ("analysis-mistake-order", 2, list),
                        ("analysis-board-shows", 3, board),
                    ] {
                        for index in 0..count {
                            let choice = window.within(group).find(index).bounds();
                            inside(choice, area, group);
                        }
                    }
                    let answer = window.find("analysis-inspector-pane").bounds();
                    assert!(answer.bottom() <= content.height, "{case}");
                    let footer = window.find("analysis-review-footer").bounds();
                    inside(footer, answer, "footer");
                    let mut parts = vec![
                        ("analysis-all-moves", list),
                        ("board-prev-mistake", board),
                        ("board-next-mistake", board),
                        ("answer-engine-data", footer),
                        ("review-action", footer),
                        ("review-action-decks", footer),
                    ];
                    // Only a checker play has a table of moves.
                    let table = window.try_find("answer-all-moves");
                    assert_eq!(table.is_none(), on_cube, "{case}");
                    if table.is_some() {
                        parts.push(("answer-all-moves", footer));
                    }
                    for (id, area) in parts {
                        inside(window.find(id).bounds(), area, id);
                    }
                    // The better move is on screen without scrolling, above the footer.
                    let headline = window.find("answer-headline").bounds();
                    inside(headline, answer, "headline");
                    assert!(headline.bottom() <= footer.top(), "{case}");
                });
            }
        }
    }
    act(open.window, cx, |_, cx| {
        crate::i18n::set_locale(Locale::En, cx)
    });
    open.close(cx);
}

/// The loss is the column that matters most, and it is the last one.
#[gpui_kit::test]
async fn the_smallest_window_shows_the_loss_of_every_move(cx: &mut TestAppContext) {
    let open = ImportedMatch::open_file("analysis-game1.sgf", cx);
    cx.simulate_window_resize(open.window, crate::window_size::minimum_content());
    open.settle(cx, |ws| ws.position_result.is_some());
    let plays = open.workspace.read_with(cx, |ws, _| {
        // The first play comes again for the last check.
        let plays = ws.positions.iter().chain(ws.positions.first());
        plays.map(|pos| pos.id).collect::<Vec<_>>()
    });
    let mut tables = 0;
    for play in plays {
        open.update(cx, |ws, window, cx| {
            ws.select_checker_position(play, window, cx);
            ws.show_review(super::ReviewView::AllMoves, window, cx);
        });
        open.settle(cx, |ws| {
            let result = ws.position_result.as_ref();
            result.is_some_and(|result| result.position_id == play)
        });
        act(open.window, cx, |window, _| {
            let Some(loss) = window.try_find("candidate-loss-0") else {
                return;
            };
            tables += 1;
            let (loss, pane) = (
                loss.bounds(),
                window.find("analysis-inspector-pane").bounds(),
            );
            assert!(loss.right() <= pane.right(), "{loss:?} in {pane:?}");
            // Above the table, once for all rows.
            assert!(window.find("candidates-engine-caption").visible());
            assert!(window.try_find("candidate-depth-0").is_none());
        });
    }
    assert!(tables > 5, "{tables} tables");

    // Local analyses name the depth in full above the table and shortly in the rows.
    // A row whose depth is not the one above the table has to say so.
    for (above, repeated) in [
        ("1-ply cubeful deterministic", false),
        ("3-ply cubeful", true),
    ] {
        open.update(cx, |ws, _, cx| {
            let result = ws.position_result.as_mut().unwrap();
            result.analysis_id = above.into();
            result.depth = Some(above.into());
            cx.notify();
        });
        act(open.window, cx, |window, _| {
            let notation = window.find("candidate-move-0").bounds();
            let depth = window.try_find("candidate-depth-0").map(|d| d.bounds());
            assert_eq!(depth.is_some(), repeated, "{above}");
            assert!(
                depth.is_none_or(|depth| {
                    depth.left() >= notation.right() && depth.top() < notation.bottom()
                }),
                "candidate notation and depth must fit side by side",
            );
        });
    }
    open.close(cx);
}

/// German plan names are long, and so are some players' names.
#[gpui_kit::test]
async fn the_smallest_window_shows_the_game_plans_of_both_players(cx: &mut TestAppContext) {
    use neondojo_i18n::Locale;

    let open = ImportedMatch::open(cx);
    cx.simulate_window_resize(open.window, crate::window_size::minimum_content());
    let play = open.workspace.read_with(cx, |ws, _| ws.positions[0].id);
    open.update(cx, |ws, window, cx| {
        ws.select_checker_position(play, window, cx);
        let view = super::ReviewView::Engine(super::EngineView::Evaluation);
        ws.show_review(view, window, cx);
    });
    open.settle(cx, |ws| ws.position_result.is_some());
    for locale in [Locale::De, Locale::En] {
        act(open.window, cx, |_, cx| crate::i18n::set_locale(locale, cx));
        act(open.window, cx, |window, _| {
            let panel = window.find("analysis-game-plan-panel").bounds();
            for side in ["white", "black"] {
                let plan = window.find(format!("game-plan-{side}")).bounds();
                assert!(
                    plan.right() <= panel.right() && plan.bottom() <= panel.bottom(),
                    "{side} {plan:?} in {panel:?}, {locale:?}"
                );
            }
        });
    }
    open.close(cx);
}

#[gpui_kit::test]
async fn the_self_test_choices_fit_the_smallest_window(cx: &mut TestAppContext) {
    let (window, _) = open_analysis_with_position(cx);
    cx.simulate_window_resize(window, crate::window_size::minimum_content());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        choose_in_match_menu(window, "Test yourself", cx);
        let choice = window.find("attempt-1").bounds();
        let panel = window.find("analysis-blind").bounds();
        assert!(choice.right() < panel.right(), "{choice:?} in {panel:?}");
    })
    .unwrap();
}

#[gpui_kit::test]
async fn a_narrow_board_keeps_its_views_and_the_mistake_arrows(cx: &mut TestAppContext) {
    use gpui_kit::{point, px};
    let open = ImportedMatch::open(cx);
    cx.simulate_window_resize(open.window, crate::window_size::minimum_content());
    let play = open.workspace.read_with(cx, |ws, _| ws.positions[0].id);
    open.update(cx, |ws, window, cx| {
        ws.select_checker_position(play, window, cx);
        ws.focus_handle.focus(window, cx);
    });
    act(open.window, cx, |window, cx| window.press("2", cx));
    for narrow in [false, true] {
        if narrow {
            act(open.window, cx, |window, cx| {
                let start = window.find("analysis-board-splitter").bounds().center();
                window.drag(start, point(start.x - px(300.), start.y), cx);
            });
        }
        act(open.window, cx, |window, _| {
            let pane = window.find("analysis-board-pane").bounds();
            assert_eq!(pane.size.width == px(320.), narrow, "{pane:?}");
            let caption = window.find("analysis-board-caption").bounds();
            let view = window.within("analysis-board-shows").find(0usize).bounds();
            let next = window.find("board-next-mistake").bounds();
            assert!(next.right() <= pane.right(), "{next:?} in {pane:?}");
            assert!(caption.size.width > px(20.), "{caption:?}");
            assert_eq!(next.top() >= view.bottom(), narrow);
        });
    }
    open.close(cx);
}

#[gpui_kit::test]
async fn history_steps_through_unreviewed_double_and_take_in_both_directions(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt;
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let first = sample_position(match_id, 8, 23);
    let last = sample_position(match_id, 8, 24);
    let moves: Vec<_> = [
        (Some(first.id), "8/5"),
        (None, "double"),
        (None, "take"),
        (Some(last.id), "6/5"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (position_uuid, notation))| StoredMove {
        id: Uuid::new_v4(),
        match_uuid: match_id,
        game_no: 8,
        move_no: 23 + i as i32,
        player: (i % 2) as i32,
        notation: notation.into(),
        position_uuid,
        kind: if position_uuid.is_some() {
            "checker"
        } else {
            "cube"
        }
        .into(),
        board: first.board.clone(),
        dice: vec![],
        position_id: first.position_id.clone(),
        gnubg_match_id: first.gnubg_match_id.clone(),
    })
    .collect();
    let double = moves[1].id;
    let take = moves[2].id;
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.match_id = Some(match_id);
            ws.current_game_no = Some(8);
            *ws.positions = vec![first.clone(), last.clone()];
            *ws.source_moves = moves;
            ws.select_checker_position(first.id, window, cx);
            for (delta, expected) in [(1, double), (1, take), (-1, double), (1, take)] {
                ws.step_move(delta, window, cx);
                assert!(matches!(ws.active_target, Some(ActiveBoardTarget::RecordedCube { move_id, .. }) if move_id == expected));
                assert!(!window.has_active_dialog(cx));
            }
            ws.step_move(1, window, cx);
            assert_eq!(ws.selected_checker_decision(), Some(last.id));
            ws.step_move(-1, window, cx);
            assert!(matches!(
                ws.active_target,
                Some(ActiveBoardTarget::RecordedCube { move_id, return_position_id: Some(id), .. })
                    if move_id == take && id == first.id
            ));
            assert!(!window.has_active_dialog(cx));
        });
    }).unwrap();
}

#[gpui_kit::test]
fn long_imported_analysis_captions_wrap_in_the_catalog(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(Uuid::new_v4());
            ws.catalog_items.push(AnalysisCatalogEntry {
                id: "xg".into(),
                source: "imported".into(),
                scope: "match".into(),
                engine: "eXtreme Gammon".into(),
                depth: Some("2-ply, 3-ply, 4-ply, Opening Book V2, XGRoller+, XGRoller++".into()),
                game_no: None,
                position_id: None,
                created_at: Utc::now(),
                status: "completed".into(),
                complete: true,
                checker_count: 460,
                cube_count: 27,
                job: None,
            });
            cx.notify();
        });
        window.render_frame(cx);
        choose_in_match_menu(window, "Displayed analysis…", cx);
        let menu = window.find("analysis-catalog-menu").bounds();
        let option = window.find("catalog-pick-xg").bounds();
        assert!(option.left() >= menu.left() && option.right() <= menu.right());
        let automatic = window.find("catalog-opt-auto").bounds();
        assert!(option.size.height > automatic.size.height);
        assert_eq!(
            (option.left(), option.right()),
            (automatic.left(), automatic.right())
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn game_picker_searches_and_steps_through_match_order(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let picker = "game-dropdown-trigger";
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(Uuid::new_v4());
            ws.current_game_id = Some(Uuid::new_v4());
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find(picker).is_none(), "the list needs no game");
        workspace.update(cx, |ws, cx| {
            ws.mistakes.all_moves = true;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find(picker).disabled(), Some(true));
        let pane = window.find("analysis-move-history-pane").bounds();
        for id in ["game-prev-btn", picker, "game-next-btn"] {
            let control = window.find(id).bounds();
            assert!(
                control.left() >= pane.left() && control.right() <= pane.right(),
                "{id} {control:?} in {pane:?}"
            );
        }
        workspace.update(cx, |ws, cx| {
            ws.games = [2, 7, 12]
                .map(|game_no| MatchGame {
                    game_no,
                    cube_enabled: Some(true),
                    result: None,
                    position_count: if game_no == 12 { 0 } else { 6 },
                    white_score: 1,
                    black_score: 0,
                    crawford: game_no == 12,
                })
                .into();
            ws.current_game_no = Some(2);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.find("game-prev-btn").disabled(), Some(true));
        window.click(picker, cx);
        assert_eq!(window.find(picker).expanded(), Some(true));
        window.input("crawford", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.update_window(window, |_, window, cx| {
        assert_eq!(workspace.read(cx).current_game_no, Some(2));
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        // The picked game is read first. Here nothing reads it, so it is opened by hand.
        let asked = |cx: &gpui_kit::App| workspace.read(cx).game_navigation.map(|nav| nav.game_no);
        assert_eq!(asked(cx), Some(12));
        assert_eq!(workspace.read(cx).current_game_no, Some(2));
        workspace.update(cx, |ws, cx| {
            ws.current_game_no = Some(12);
            cx.notify();
        });
        window.render_frame(cx);
        let caption = window.find(picker).value().unwrap().to_owned();
        assert!(caption.contains("Crawford"));
        assert!(caption.contains(neondojo_i18n::I18n::t(
            neondojo_i18n::Locale::En,
            "analysis-catalog",
            "cubeOnly"
        )));
        assert_eq!(window.find("game-next-btn").disabled(), Some(true));
        window.click("game-prev-btn", cx);
        assert_eq!(asked(cx), Some(7));
        workspace.update(cx, |ws, cx| {
            ws.current_game_no = Some(7);
            cx.notify();
        });
        window.render_frame(cx);
        window.click("game-next-btn", cx);
        assert_eq!(asked(cx), Some(12));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn catalog_pages_follow_checker_navigation_and_reject_stale_continuations(
    cx: &mut TestAppContext,
) {
    use neondojo::analysis_catalog::AnalysisCatalogPage;
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let first = sample_position(match_id, 1, 1);
    let second = sample_position(match_id, 1, 2);
    let page = |id: &str, cursor: Option<&str>| AnalysisCatalogPage {
        match_id,
        source_revision: 1,
        items: vec![AnalysisCatalogEntry {
            id: id.into(),
            source: "imported".into(),
            scope: "match".into(),
            engine: "XG".into(),
            depth: None,
            game_no: None,
            position_id: None,
            created_at: Utc::now(),
            status: "completed".into(),
            complete: true,
            checker_count: 1,
            cube_count: 0,
            job: None,
        }],
        selected: None,
        selected_id: Some("job:chosen".into()),
        next_cursor: cursor.map(str::to_owned),
    };
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.match_id = Some(match_id);
            *ws.positions = vec![first.clone(), second.clone()];
            ws.select_checker_position(first.id, window, cx);
            let (epoch, query) = ws.begin_catalog_read(None);
            assert_eq!(query.position_id, Some(first.id));
            assert!(ws.apply_catalog_page(epoch, page("xg", Some("first-next")), false));
            ws.card_suggestions = Some(super::CardSuggestions {
                items: Vec::new(),
                has_analysis: false,
                history_available: true,
            });
            let mut revised = page("xg", Some("first-next"));
            revised.source_revision += 1;
            assert!(ws.apply_catalog_page(epoch, revised, false));
            assert!(ws.card_suggestions.is_none(), "same deck, updated analysis");
            let read_epoch = ws.position_epoch;
            assert!(ws.accepts_position_result(read_epoch, first.id, Some("job:chosen")));
            assert!(!ws.accepts_position_result(read_epoch, first.id, None));
            assert!(!ws.accepts_position_result(read_epoch, first.id, Some("job:old")));
            assert!(!ws.accepts_position_result(
                read_epoch.wrapping_sub(1),
                first.id,
                Some("job:chosen")
            ));
            assert_eq!(ws.effective_compare_ids(&first)[0].as_deref(), Some("xg"));
            let (continuation, query) = ws.begin_catalog_read(ws.catalog_next_cursor.clone());
            assert_eq!(query.position_id, Some(first.id));
            assert_eq!(query.cursor.as_deref(), Some("first-next"));

            ws.select_checker_position(second.id, window, cx);
            assert!(!ws.accepts_position_result(read_epoch, first.id, Some("job:chosen")));
            assert!(ws.catalog_items.is_empty());
            assert!(ws.catalog_next_cursor.is_none());
            assert_eq!(ws.catalog_selected_id.as_deref(), Some("job:chosen"));
            let (second_read, query) = ws.begin_catalog_read(None);
            assert_eq!(query.position_id, Some(second.id));
            ws.select_checker_position(first.id, window, cx);
            assert!(!ws.apply_catalog_page(continuation, page("late append", None), true));
            assert!(!ws.apply_catalog_page(second_read, page("late head", None), false));
            assert!(ws.catalog_items.is_empty());
        });
    })
    .unwrap();
}

fn engine_info(id: &str, name: &str, plies: Vec<i32>) -> EngineInfo {
    EngineInfo {
        id: id.into(),
        name: name.into(),
        available: true,
        plies,
        version: None,
        fork: None,
        max_parallel_threads: None,
    }
}

fn assert_depth_radios(
    window: &mut gpui_kit::Window,
    group: &'static str,
    expected: &[(&str, bool)],
) {
    let radios = window.within(group).find_all_by_role(Role::RadioButton);
    assert_eq!(radios.len(), expected.len());
    for (radio, &(label, checked)) in radios.iter().zip(expected) {
        assert_eq!(radio.label(), Some(label));
        assert_eq!(radio.checked(), Some(checked));
    }
}

#[gpui_kit::test]
fn single_match_analysis_radios_follow_engine_capabilities(cx: &mut TestAppContext) {
    use neondojo_i18n::Locale;

    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let match_id = Uuid::new_v4();
    cx.update_window(window, |_, window, cx| {
        let jobs = workspace.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.current_game_no = Some(2);
            ws.match_summary = Some(MatchSummary {
                id: match_id,
                manual_position: false,
                source_available: true,
                filename: "analysis.xg".into(),
                format: "xg".into(),
                white: "Alice".into(),
                black: "Bob".into(),
                match_length: 5,
                position_count: 1,
                created_at: Utc::now(),
            });
            cx.notify();
            ws.job_controller.clone()
        });
        jobs.update(cx, |jobs, cx| {
            jobs.engines = vec![
                engine_info("gnubg", "GNUbg", vec![1, 2, 3, 4, 5]),
                engine_info("neongammon", "NeonGammon", vec![2, 4]),
            ];
            cx.notify();
        });
        window.render_frame(cx);
        choose_in_match_menu(window, "Analyze…", cx);
        let engines = "analysis-match-engine-group";
        let depths = "analysis-match-depth-group";
        assert_eq!(
            window.within(engines).find_by_label("GNUbg").checked(),
            Some(true)
        );
        let scope = "analysis-match-scope-group";
        assert_eq!(
            window.within(scope).find_by_label("Entire match").checked(),
            Some(true)
        );
        window.within(scope).click(1usize, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(scope).find_by_label("Game 2").checked(),
            Some(true)
        );
        window.within(depths).click(4usize, cx);
        assert_eq!(jobs.read(cx).options.plies, 5);
        window.render_frame(cx);
        for _ in 0..64 {
            if window.within(depths).find(4usize).focused() == Some(true) {
                break;
            }
            window.focus_next(cx);
            window.render_frame(cx);
        }
        assert_eq!(window.within(depths).find(4usize).focused(), Some(true));
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(jobs.read(cx).options.plies, 1);
        window.press("left", cx);
        window.render_frame(cx);
        assert_eq!(jobs.read(cx).options.plies, 5);
        jobs.update(cx, |jobs, _| {
            jobs.estimate = Some(neondojo::benchmarks::estimate::AnalysisTimeEstimate {
                match_id,
                game_no: Some(2),
                engine_id: "gnubg".into(),
                engine_version: None,
                plies: 5,
                position_count: 1,
                estimated_ms: Some(1000.0),
                unavailable_reason: None,
                benchmark: None,
            });
        });
        jobs.update(cx, |jobs, _| {
            assert!(jobs.can_start_match(jobs.options.engine, 5));
            jobs.estimate.as_mut().unwrap().unavailable_reason =
                Some(neondojo::benchmarks::estimate::EstimateUnavailableReason::EngineUnavailable);
            assert!(!jobs.can_start_match(jobs.options.engine, 5));
        });
        window.within(engines).click(1usize, cx);
        assert!(jobs.read(cx).estimate.is_none());
        window.render_frame(cx);
        assert_eq!(
            window.within(engines).find_by_label("NeonGammon").checked(),
            Some(true)
        );
        assert_depth_radios(window, depths, &[("2-ply", false), ("4-ply", true)]);
        window.within(depths).click(0usize, cx);
        window.render_frame(cx);
        assert_depth_radios(window, depths, &[("2-ply", true), ("4-ply", false)]);
        assert_eq!(jobs.read(cx).options.plies, 2);
        assert!(jobs.read(cx).options.scope_current_game);
        assert_eq!(
            jobs.read(cx).next_analysis_name(Locale::En).as_deref(),
            Some("NeonGammon · 2-ply")
        );
        window.within(engines).click(0usize, cx);
        window.render_frame(cx);
        assert_depth_radios(
            window,
            depths,
            &[
                ("1-ply", false),
                ("2-ply", true),
                ("3-ply", false),
                ("4-ply", false),
                ("5-ply", false),
            ],
        );

        crate::i18n::set_locale(Locale::De, cx);
        window.render_frame(cx);
        assert_depth_radios(
            window,
            depths,
            &[
                ("1-Ply", false),
                ("2-Ply", true),
                ("3-Ply", false),
                ("4-Ply", false),
                ("5-Ply", false),
            ],
        );
        crate::i18n::set_locale(Locale::En, cx);

        jobs.update(cx, |jobs, cx| {
            jobs.engines[1].available = false;
            jobs.engines[0].plies.clear();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(window.within(engines).find(1usize).disabled(), Some(true));
        assert!(
            window
                .within("analysis-options")
                .try_find_by_label("2-ply")
                .is_none()
        );
        window.within(scope).click(0usize, cx);
        assert!(!jobs.read(cx).options.scope_current_game);
        workspace.update(cx, |ws, cx| {
            ws.current_game_no = None;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window
                .within(scope)
                .find_by_label("Current game")
                .disabled(),
            Some(true)
        );
        window.within(scope).click(1usize, cx);
        assert!(!jobs.read(cx).options.scope_current_game);
        for start in ["click", "enter"] {
            if start == "click" {
                window.click("opt-start-now", cx);
            } else {
                window.press("enter", cx);
            }
            window.render_frame(cx);
            assert!(window.find("analysis-options").visible(), "{start}");
            assert!(!jobs.read(cx).busy_submitting, "{start}");
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn recalculate_dialogs_offer_one_click_supported_depths(cx: &mut TestAppContext) {
    use neondojo::api::PositionJobKind;

    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let position_id = Uuid::new_v4();
    let engines = "recalc-engine-group";
    let depths = "recalc-depth-group";
    cx.update_window(window, |_, window, cx| {
        let jobs = workspace.read(cx).job_controller.clone();
        for kind in [PositionJobKind::Analysis, PositionJobKind::Dice] {
            jobs.update(cx, |jobs, cx| {
                jobs.engines = vec![
                    engine_info("gnubg", "GNUbg", vec![1, 3, 4, 5]),
                    engine_info("neongammon", "NeonGammon", vec![2, 4]),
                ];
                jobs.open_recalculate_dialog(
                    position_id,
                    kind,
                    MatchAnalysisEngine::NeonGammonNative,
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            // The match default is GNUbg at 3-ply, but this position opens on NeonGammon.
            assert_eq!(
                window.within(engines).find_by_label("NeonGammon").checked(),
                Some(true)
            );
            assert_depth_radios(window, depths, &[("2-ply", false), ("4-ply", true)]);
            window.within(engines).click(0usize, cx);
            window.render_frame(cx);
            assert_depth_radios(
                window,
                depths,
                &[
                    ("1-ply", false),
                    ("3-ply", false),
                    ("4-ply", true),
                    ("5-ply", false),
                ],
            );
            window.within(depths).click(1usize, cx);
            window.render_frame(cx);
            window.within(engines).click(1usize, cx);
            window.render_frame(cx);
            assert_depth_radios(window, depths, &[("2-ply", false), ("4-ply", true)]);
            window.within(depths).click(0usize, cx);
            window.render_frame(cx);
            assert_depth_radios(window, depths, &[("2-ply", true), ("4-ply", false)]);

            jobs.update(cx, |jobs, cx| {
                jobs.engines[0].available = false;
                jobs.engines[1].plies.clear();
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.within(engines).find(0usize).disabled(), Some(true));
            // Five engine options remain visible. NeonGammon
            // reports no depths.
            assert_eq!(
                window
                    .within("recalc-dialog-body")
                    .find_all_by_role(Role::RadioButton)
                    .len(),
                5
            );
            window.click("recalc-submit", cx);
            window.render_frame(cx);
            assert!(window.find("recalc-dialog-body").visible());
            assert!(jobs.read(cx).last_error.is_none());
            match kind {
                PositionJobKind::Analysis => window.click("recalc-cancel", cx),
                PositionJobKind::Dice => {
                    jobs.update(cx, |jobs, cx| {
                        jobs.engines[1].plies = vec![2, 4];
                        cx.notify();
                    });
                    window.render_frame(cx);
                    assert_depth_radios(window, depths, &[("2-ply", true), ("4-ply", false)]);
                    window.click("recalc-submit", cx);
                }
            }
            window.render_frame(cx);
            assert!(window.try_find("recalc-dialog-body").is_none());
            assert_eq!(jobs.read(cx).options.engine, MatchAnalysisEngine::Gnubg);
            assert_eq!(jobs.read(cx).options.plies, 3);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn headless_renders_welcome_drop_then_full_three_pane_tabs_dice_projection_notes_and_invalidation(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, px, size};

    init_headless_test_env(cx);

    let (window, entity) = cx
        .update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1440.), px(900.)),
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .expect("open analysis test window");

    // Seed a complete match with 2 games (Game 1 normal + Game 2 cube-only) in memory.
    let match_id = Uuid::new_v4();
    let pos1 = sample_position(match_id, 1, 1);
    let pos1_id = pos1.id;
    let mut distribution = sample_distribution(0.05);
    distribution.rolls.retain(|r| r.dice != [6, 2]);
    distribution
        .rolls
        .iter_mut()
        .find(|r| r.dice == [6, 1])
        .unwrap()
        .best
        .path = Some("13/7 8/7".into());
    let dist_snap: DiceDistributionSnapshot = distribution.into();
    let comparison_entry = |run: usize| AnalysisCatalogEntry {
        id: format!("job:{run}"),
        source: "native".into(),
        scope: "match".into(),
        engine: "NeonGammon".into(),
        depth: Some("4-ply".into()),
        game_no: None,
        position_id: None,
        created_at: Utc::now(),
        status: "completed".into(),
        complete: true,
        checker_count: 1,
        cube_count: 1,
        job: None,
    };

    cx.update_window(window, |_, window, cx| {
        // Initially renders Welcome drop zone.
        window.render_frame(cx);
        assert!(window.find("analysis-welcome-drop-screen").visible());

        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.match_summary = Some(MatchSummary {
                id: match_id,
                manual_position: false,
                source_available: true,
                filename: "sample.xg".into(),
                format: "xg".into(),
                white: "Alice".into(),
                black: "Bob".into(),
                match_length: 7,
                position_count: 1,
                created_at: Utc::now(),
            });
            ws.games = vec![
                MatchGame {
                    cube_enabled: Some(true),
                    result: None,
                    game_no: 1,
                    position_count: 1,
                    white_score: 0,
                    black_score: 0,
                    crawford: false,
                },
                MatchGame {
                    cube_enabled: Some(true),
                    result: None,
                    game_no: 2,
                    position_count: 0, // Cube-only game!
                    white_score: 2,
                    black_score: 0,
                    crawford: false,
                },
            ];
            ws.current_game_no = Some(1);
            ws.current_game_id = Some(Uuid::new_v4());
            *ws.positions = vec![pos1.clone()];
            ws.active_target = Some(ActiveBoardTarget::Checker {
                position_id: pos1_id,
            });
            ws.catalog_items = vec![AnalysisCatalogEntry {
                id: "job:1".into(),
                source: "native".into(),
                scope: "match".into(),
                engine: "GNUbg".into(),
                depth: Some("3-ply".into()),
                game_no: None,
                position_id: None,
                created_at: Utc::now(),
                status: "completed".into(),
                complete: true,
                checker_count: 1,
                cube_count: 1,
                job: None,
            }];
            ws.position_result = Some(SelectedPositionAnalysis {
                native_checker_equity_kind: Some(
                    neondojo::analysis_catalog::NativeCheckerEquityKind::Cubeful,
                ),
                analysis_id: "job:1".into(),
                position_id: pos1_id,
                engine: "GNUbg".into(),
                depth: Some("3-ply".into()),
                records: vec![],
                decision: None,
                analysis: Some(Analysis {
                    cube_enabled: Some(true),
                    engine: "GNUbg".into(),
                    plies: 3,
                    candidates: vec![
                        Candidate {
                            rank: 1,
                            notation: "8/5 6/5".into(),
                            path: None,
                            equity: 0.220,
                            probabilities: vec![0.56, 0.16, 0.01, 0.44, 0.11, 0.01],
                            plies: Some(3),
                        },
                        Candidate {
                            rank: 2,
                            notation: "13/10 6/5".into(),
                            path: None,
                            equity: 0.150,
                            probabilities: vec![0.53, 0.14, 0.01, 0.47, 0.12, 0.01],
                            plies: Some(3),
                        },
                        Candidate {
                            rank: 3,
                            notation: "24/23 13/10".into(),
                            path: None,
                            equity: 0.140,
                            probabilities: vec![0.52, 0.14, 0.01, 0.48, 0.12, 0.01],
                            plies: Some(3),
                        },
                    ],
                }),
            });
            ws.dice_state = DiceTabState::Ready {
                position_id: pos1_id,
                engine: MatchAnalysisEngine::Gnubg,
                job_id: Some(Uuid::new_v4()),
                distribution: dist_snap,
            };
            ws.select_checker_position(pos1_id, window, cx);
            ws.mistakes.all_moves = true;
        });

        window.render_frame(cx);
        assert!(window.find("analysis-workspace").visible());
        assert!(window.find("analysis-move-history-pane").visible());
        assert!(window.find("analysis-board-pane").visible());
        assert!(window.find("analysis-reasons").visible());
        window.click("answer-engine-data", cx);
        window.render_frame(cx);
        assert!(window.find("analysis-game-plan-panel").visible());
        assert!(window.find("analysis-position-ids").visible());
        window.click("answer-back", cx);
        window.render_frame(cx);
        window.click("answer-all-moves", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("move-history-player-name").is_none(),
            "checker rows show the player marker without repeating the name",
        );
        let move_row = window.find(format!("move-row-{pos1_id}"));
        let description = move_row
            .label()
            .expect("checker row has an accessible name");
        assert!(description.contains("Alice") && description.contains("3–1"));
        assert_eq!(
            window.find("analysis-candidate-table").role(),
            Some(gpui_kit::Role::Table)
        );
        assert_eq!(
            window.find("candidate-row-1-8/5 6/5").role(),
            Some(gpui_kit::Role::Row)
        );
        assert_eq!(
            window.find("candidate-equity-0").role(),
            Some(gpui_kit::Role::Cell)
        );
        for (locale, by_cost) in [
            (neondojo_i18n::Locale::En, "By cost"),
            (neondojo_i18n::Locale::De, "Nach Verlust"),
        ] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            for (index, hint) in ["emgHint", "mwcHint"].into_iter().enumerate() {
                assert_eq!(
                    window
                        .within("candidates-unit-toggle")
                        .find(index)
                        .description(),
                    Some(neondojo_i18n::I18n::t(locale, "candidate", hint))
                );
            }
            // Both choices above the list fit side by side in the narrow pane.
            window.click("analysis-all-moves", cx);
            window.render_frame(cx);
            let pane = window.find("analysis-move-history-pane").bounds();
            let order = window
                .within("analysis-mistake-order")
                .find_all_by_role(Role::RadioButton);
            assert_eq!(order[0].label(), Some(by_cost));
            let players = window
                .within("analysis-move-player-filter-bar")
                .find_all_by_role(Role::RadioButton);
            assert_eq!((players.len(), order.len()), (3, 2));
            for radios in [players, order] {
                let top = radios[0].bounds().top();
                for radio in radios {
                    let bounds = radio.bounds();
                    assert_eq!(bounds.top(), top, "{locale:?}: {:?} wrapped", radio.label());
                    assert!(bounds.left() >= pane.left() && bounds.right() <= pane.right());
                }
            }
            window.click("analysis-all-moves", cx);
            window.render_frame(cx);
            assert!(window.find(format!("move-row-{pos1_id}")).visible());
        }
        crate::i18n::set_locale(neondojo_i18n::Locale::En, cx);
        window.render_frame(cx);
        choose_in_match_menu(window, "Displayed analysis…", cx);
        window.click("catalog-del-job:1", cx);
        for (locale, cancel, delete) in [
            (neondojo_i18n::Locale::De, "Abbrechen", "Löschen"),
            (neondojo_i18n::Locale::En, "Cancel", "Delete"),
        ] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("confirm-del-analysis-cancel").label(),
                Some(cancel)
            );
            assert_eq!(window.find("confirm-del-analysis-ok").label(), Some(delete));
        }
        window.click("confirm-del-analysis-cancel", cx);
        window.render_frame(cx);
        // Only the question closes. The list stays open until something is chosen.
        assert!(window.try_find("confirm-del-analysis-ok").is_none());
        assert!(window.find("analysis-catalog-menu").visible());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("analysis-catalog-menu").is_none());
    })
    .expect("look at the stored analyses");
    // The menu is gone once this step is over.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);

        // The selected archived GNUbg analysis continues to supply the board and
        // candidates when new jobs use the NeonGammon calculation profile.
        entity.update(cx, |ws, cx| {
            ws.catalog_selected = ws.catalog_items.pop();
            ws.job_controller.update(cx, |jobs, _| {
                jobs.options.engine = MatchAnalysisEngine::NeonGammonNative
            });
            assert_eq!(
                ws.calculation_engine(cx),
                MatchAnalysisEngine::NeonGammonNative
            );
            assert_eq!(ws.position_result.as_ref().unwrap().engine, "GNUbg");
            let pending = DiceTabState::Submitting {
                position_id: pos1_id,
                engine: MatchAnalysisEngine::NeonGammonNative,
            };
            let previous = std::mem::replace(&mut ws.dice_state, pending);
            let controller = ws.job_controller.clone();
            for engine in [
                MatchAnalysisEngine::Gnubg,
                MatchAnalysisEngine::NeonGammonNative,
            ] {
                ws.on_job_event(
                    &controller,
                    &super::jobs::AnalysisJobEvent::DiceSubmissionFailed {
                        position_id: pos1_id,
                        engine,
                        message: "unavailable".into(),
                    },
                    window,
                    cx,
                );
                assert_eq!(
                    matches!(ws.dice_state, DiceTabState::Failed { .. }),
                    engine == MatchAnalysisEngine::NeonGammonNative
                );
            }
            ws.dice_state = previous;
            ws.catalog_items.push(ws.catalog_selected.take().unwrap());
            ws.job_controller.update(cx, |jobs, _| {
                jobs.options.engine = MatchAnalysisEngine::Gnubg
            });
        });

        use gpui_kit::{
            InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point,
        };
        let start = window.find("analysis-board-splitter").bounds().center();
        let finish = point(window.viewport_size().width - px(1.), start.y);
        let before = cx.global::<LocalUiState>().analysis_board_widths.overview;
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: start,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        for x in [start.x + px(20.), start.x + px(40.), finish.x] {
            window.dispatch_event(
                MouseMoveEvent {
                    pressed_button: Some(MouseButton::Left),
                    position: point(x, start.y),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(
                cx.global::<LocalUiState>().analysis_board_widths.overview,
                before
            );
        }
        let resized = entity.read(cx).board_widths.widths.overview;
        assert_eq!(resized, Some(762));
        let inspector = window.find("analysis-inspector-pane").bounds();
        assert_eq!(inspector.size.width, px(400.));
        assert_eq!(inspector.right(), window.viewport_size().width);
        let candidate = window.find("candidate-move-1").bounds();
        assert!(
            inspector.contains(&candidate.origin) && inspector.contains(&candidate.bottom_right())
        );
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: finish,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(
            cx.global::<LocalUiState>().analysis_board_widths.overview,
            resized
        );

        entity.update(cx, |ws, cx| {
            let deck_id = Uuid::new_v4();
            ws.decks = vec![neondojo::learning::Deck {
                id: deck_id,
                name: "Opening errors".into(),
                version: 0,
                card_count: 0,
                due_count: 0,
                review_due_count: 0,
                new_count: 0,
                today_due_count: 0,
                created_at: Utc::now(),
            }];
            ws.decks_read = true;
            ws.selected_deck_id = Some(deck_id);
            // Automatic selection still saves the exact source rendered with this decision.
            ws.catalog_selected_id = None;
            cx.notify();
        });
        window.render_frame(cx);
        window.click("candidate-row-2-13/10 6/5", cx);
        let alternative = entity.read(cx).preview.clone();
        assert_eq!(alternative.candidate.as_ref().unwrap().route, "13/10 6/5");
        assert_eq!(
            window.find("review-action").label(),
            Some("Add to “Opening errors”")
        );
        window.click("review-action", cx);
        let ws = entity.read(cx);
        assert_eq!(ws.preview, alternative);
        let request = ws.play_card_request(ws.selected_checker_decision().unwrap());
        assert_eq!(
            (request.position_id, request.match_id, request.game_no),
            (Some(pos1_id), Some(match_id), Some(1))
        );
        assert_eq!(request.analysis_id.as_deref(), Some("job:1"));
        let second_deck = Uuid::new_v4();
        entity.update(cx, |ws, cx| {
            let mut deck = ws.decks[0].clone();
            deck.id = second_deck;
            deck.name = "Rematch".into();
            ws.decks.push(deck);
            cx.notify();
        });
        window.render_frame(cx);
        window.click("review-action-decks", cx);
        window.render_frame(cx);
        let mut menu = window.within("popup-menu");
        assert_eq!(menu.find(2_usize).label(), Some("Rematch"));
        menu.click(2_usize, cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).selected_deck_id, Some(second_deck));
        assert_eq!(entity.read(cx).preview, alternative);
        assert_eq!(
            window.find("review-action").label(),
            Some("Add to “Rematch”")
        );
        entity.update(cx, |ws, cx| {
            ws.active_target = Some(ActiveBoardTarget::Cube {
                review_id: "cube".into(),
                decision_no: 1,
                return_position_id: Some(pos1_id),
            });
            assert!(ws.card_source(neondojo_i18n::Locale::En).is_none());
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("review-action").is_none());
        entity.update(cx, |ws, cx| ws.select_checker_position(pos1_id, window, cx));

        // Switch to Dice Equity 6x6 tab and click cell (6, 1) -> projects hypothetical dice preview!
        window.render_frame(cx);
        window.click("answer-engine-data", cx);
        window.render_frame(cx);
        window.click("engine-view-dice", cx);
        window.render_frame(cx);
        assert!(window.find("dice-equity-6x6-grid").visible());
        assert!(window.find("dice-equity-heatmap-scale").visible());
        assert!(window.find("dice-equity-volatility").visible());
        assert!(window.find("dice-equity-extremes").visible());
        assert!(window.find("dice-selected-roll-delta").visible());
        for first in 1..=6 {
            for second in 1..=6 {
                assert!(window.find(format!("dice-cell-{first}-{second}")).visible());
            }
        }
        assert!(
            window.find("dice-selected-roll-caption").visible(),
            "actual roll selected initially"
        );
        window.click("dice-cell-6-1", cx);
        window.render_frame(cx);
        assert!(window.find("dice-selected-roll-caption").visible());
        let ws_ref = entity.read(cx);
        assert_eq!(ws_ref.selected_dice_cell, Some([6, 1]));
        assert_eq!(ws_ref.preview.mode, BoardViewMode::Arrows);
        assert_eq!(
            ws_ref
                .preview
                .hypothetical_dice
                .as_ref()
                .unwrap()
                .best_notation,
            "13/7 8/7"
        );
        window.click("dice-cell-1-6", cx);
        assert_eq!(
            entity
                .read(cx)
                .preview
                .hypothetical_dice
                .as_ref()
                .unwrap()
                .best_notation,
            "13/7 8/7"
        );
        window.click("dice-best-roll-btn", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).selected_dice_cell, Some([6, 1]));
        window.click("dice-worst-roll-btn", cx);
        window.render_frame(cx);
        assert!(entity.read(cx).selected_dice_cell.is_some());
        window.click("dice-cell-2-6", cx);
        assert!(entity.read(cx).preview.hypothetical_dice.is_none());
        assert!(window.try_find("dice-selected-roll-caption").is_none());

        // White on the bar cannot enter against a closed board on double sixes.
        entity.update(cx, |ws, cx| {
            let mut closed = [0; 26];
            closed[25] = 1;
            closed[19..=24].fill(-2);
            ws.positions[0].board = closed.to_vec();
            let DiceTabState::Ready { distribution, .. } = &mut ws.dice_state else {
                panic!("expected dice results")
            };
            let double = distribution
                .rolls
                .iter_mut()
                .find(|r| r.dice == [6, 6])
                .unwrap();
            double.best.notation = "Cannot move".into();
            double.best.equity = distribution.mean_equity - 0.1;
            cx.notify();
        });
        window.render_frame(cx);
        window.click("dice-cell-6-6", cx);
        let ws = entity.read(cx);
        let preview = ws.preview.hypothetical_dice.as_ref().unwrap();
        assert_eq!(preview.dice, [6, 6]);
        assert!(matches!(
            neondojo_board::project_move(
                &ws.positions[0].board.clone().try_into().unwrap(),
                0,
                &preview.dice,
                &preview.best_notation
            ),
            neondojo_board::MovePreview::Ok { forced: true, .. }
        ));

        // Switch to the Statistics and Notes (with 409 conflict banner!) tabs.
        window.click("analysis-tab-statistics", cx);
        window.render_frame(cx);
        assert!(window.find("analysis-stats-empty").visible());

        entity.update(cx, |ws, cx| {
            use neondojo::analysis_statistics::catalog::{
                CatalogAnalysisSummary, CatalogGameStatistics, MatchAnalysisStatistics,
            };
            ws.catalog_items.push(comparison_entry(2));
            ws.statistics = Some(MatchAnalysisStatistics {
                analysis_id: None,
                needs_cube_rule_reanalysis: false,
                error_breakdown: None,
                summary: Some(CatalogAnalysisSummary {
                    engine: "GNUbg".into(),
                    plies: Some(2),
                    recorded_depth: None,
                    total_games: 2,
                    completed_games: 2,
                    total_moves: 1,
                    analyzed_moves: 1,
                    players: Default::default(),
                    performance_rating: None,
                }),
                games: ws
                    .games
                    .iter()
                    .map(|g| CatalogGameStatistics {
                        game_no: g.game_no,
                        white_score: g.white_score,
                        black_score: g.black_score,
                        crawford: g.crawford,
                        analyzed: true,
                        needs_cube_rule_reanalysis: false,
                        summary: None,
                        error_breakdown: None,
                    })
                    .collect(),
            });
            cx.notify();
        });
        window.render_frame(cx);
        window.within("stats-compare-pick-a").click(1usize, cx);
        window.render_frame(cx);
        assert!(window.find("stats-compare-error-A").visible());

        assert_eq!(
            entity.read(cx).compare_stats[0].analysis_id.as_deref(),
            Some("job:2")
        );
        entity.update(cx, |ws, cx| {
            for run in 3..=5 {
                ws.catalog_items.push(comparison_entry(run));
            }
            cx.notify();
        });
        window.render_frame(cx);
        window.click("stats-compare-pick-b", cx);
        window.input("job:5", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            entity.read(cx).compare_stats[0].analysis_id.as_deref(),
            Some("job:2")
        );
        assert_eq!(
            entity.read(cx).compare_stats[1].analysis_id.as_deref(),
            Some("job:5")
        );
    });

    cx.update_window(window, |_, window, cx| {
        // Seed a 409 conflict draft on Notes and verify banner renders cleanly.
        entity.update(cx, |ws, cx| {
            let key = NoteTargetKey {
                kind: AnnotationKind::Position,
                target_id: pos1_id,
            };
            ws.notes_drafts
                .as_mut(cx)
                .ensure_entry(key)
                .set_comment("Preserved draft text".into())
                .unwrap();
            ws.notes_drafts
                .as_mut(cx)
                .mark_conflict(key, &DomainError::conflict("Stale version 1 vs 2"));
            ws.select_detail_tab(AnalysisDetailTab::Notes, window, cx);
        });
        window.render_frame(cx);
        assert!(window.find("analysis-notes-inspector").visible());
        assert!(window.find("notes-conflict-banner").visible());
        window.click("note-add-tag-btn", cx);
        for (locale, review, statistics, warning, load, overwrite, empty_tag) in [
            (
                neondojo_i18n::Locale::De,
                "Auswertung",
                "Statistik",
                "Diese Notizen wurden an anderer Stelle geändert. Dein Entwurf bleibt erhalten.",
                "Neueste Version laden und Entwurf verwerfen",
                "Mit meinem Entwurf überschreiben",
                "Gib einen Tag ein.",
            ),
            (
                neondojo_i18n::Locale::En,
                "Review",
                "Statistics",
                "These notes were changed elsewhere. Your draft has been preserved.",
                "Load latest and discard draft",
                "Overwrite with my draft",
                "Enter a tag.",
            ),
        ] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            assert_eq!(window.find("analysis-tab-review").label(), Some(review));
            assert_eq!(
                window.find("analysis-tab-statistics").label(),
                Some(statistics)
            );
            assert_eq!(window.find("notes-conflict-banner").label(), Some(warning));
            assert_eq!(
                window.find("notes-validation-error").label(),
                Some(empty_tag)
            );
            assert_eq!(
                window.find("notes-conflict-load-latest").label(),
                Some(load)
            );
            assert_eq!(
                window.find("notes-conflict-overwrite").label(),
                Some(overwrite)
            );
        }

        let field = entity.read(cx).comment_input.clone();
        let state = field.read(cx);
        assert!(state.input_bounds().size.height >= state.line_height().unwrap() * 4.);
        field.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        window.input("First paragraph", cx);
        window.press("enter", cx);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("Second\nThird".into()));
        window.press("cmd-v", cx);
        assert_eq!(field.read(cx).value(), "First paragraph\nSecond\nThird");
    })
    .expect("edit the current note");
    cx.update_window(window, |_, window, cx| {
        window.click("notes-scope-match", cx);
        let field = entity.read(cx).comment_input.clone();
        assert_eq!(field.read(cx).value(), "");
        window.click("notes-scope-position", cx);
        assert_eq!(field.read(cx).value(), "First paragraph\nSecond\nThird");
        let long_line = "Checker play ".repeat(80);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(long_line.clone()));
        field.update(cx, |input, cx| input.focus(window, cx));
        window.press("cmd-a", cx);
        window.press("cmd-v", cx);
        window.render_frame(cx);
        assert_eq!(field.read(cx).value().as_ref(), &long_line);
        assert!(field.read(cx).display_map().wrap_row_count() > 1);
    })
    .expect("replace the note");
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        // **Collect cards…** opens from any tab.
        choose_in_match_menu(window, "Collect cards…", cx);
        assert!(window.find("analysis-cards-inspector").visible());
        for (locale, create, refresh) in [
            (neondojo_i18n::Locale::De, "Deck erstellen", "Aktualisieren"),
            (neondojo_i18n::Locale::En, "Create deck", "Refresh"),
        ] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            assert_eq!(window.find("cards-create-deck-btn").label(), Some(create));
            assert_eq!(
                window.find("cards-refresh-suggestions").label(),
                Some(refresh)
            );
        }

        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("analysis-cards-inspector").is_none());
        assert!(!entity.read(cx).collecting_cards);

        // Switch to Game 2 (cube-only position_count == 0) — renders without errors!
        entity.update(cx, |ws, cx| {
            ws.current_game_no = Some(2);
            ws.positions.clear();
            ws.source_moves.clear();
            ws.active_target = None;
            ws.select_detail_tab(AnalysisDetailTab::Review, window, cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("analysis-move-list-empty").visible());

        // Hide & show workspace -> hidden placeholder has 0x0 bounds while job_controller stays alive.
        let jc_id_before = entity.read(cx).job_controller.entity_id();
        entity.update(cx, |ws, cx| ws.set_visible(false, window, cx));
        window.render_frame(cx);
        assert!(!window.find("analysis-workspace-hidden").visible());
        entity.update(cx, |ws, cx| ws.set_visible(true, window, cx));
        window.render_frame(cx);
        assert!(window.find("analysis-workspace").visible());
        let jc_id_after = entity.read(cx).job_controller.entity_id();
        assert_eq!(jc_id_before, jc_id_after);

        // Open a game from Statistics last. This test has no database connection.
        window.click("analysis-tab-statistics", cx);
        window.render_frame(cx);
        window.click("stats-open-game-2", cx);
        assert_eq!(entity.read(cx).current_game_no, Some(2));
        assert_eq!(entity.read(cx).active_tab, AnalysisDetailTab::Review);

        // The game that is open stays, with the error and a way to try again.
        window.render_frame(cx);
        assert!(window.find("analysis-three-pane-body").visible());
        assert!(window.find("analysis-read-error").visible());
        assert!(window.find("analysis-retry-read").visible());

        // invalidate_match clears cached match state and returns to Welcome drop screen.
        entity.update(cx, |ws, cx| ws.invalidate_match(match_id, cx));
        window.render_frame(cx);
        assert!(window.find("analysis-welcome-drop-screen").visible());
    })
    .expect("run headless analysis workspace test");
}

#[gpui_kit::test]
fn welcome_browse_imports_the_supported_files(cx: &mut TestAppContext) {
    use crate::events::WorkspaceEvent;

    init_headless_test_env(cx);
    let dir = tempfile::tempdir().unwrap();
    let [match_file, other] = ["game.xg", "notes.pdf"].map(|name| dir.path().join(name));
    for file in [&match_file, &other] {
        std::fs::write(file, b"content").unwrap();
    }
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let imports = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = imports.clone();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&workspace, move |_, event: &WorkspaceEvent, _| {
            if let WorkspaceEvent::ImportMatchFiles(batch) = event {
                seen.borrow_mut().push(batch.clone());
            }
        })
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("analysis-welcome-dropzone", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && options.multiple && !options.directories);
        Some(vec![match_file.clone(), other])
    });
    cx.run_until_parked();

    let imports = imports.borrow();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].accepted.len(), 1);
    assert_eq!(imports[0].accepted[0].path, match_file);
    assert_eq!(imports[0].skipped_unsupported, 1);
}

#[gpui_kit::test]
async fn returning_to_the_same_match_compares_newly_saved_engines(cx: &mut TestAppContext) {
    use crate::{
        app_context::DesktopAppContext,
        shell::{AppShell, WorkspaceId},
    };
    use gpui_kit::BorrowAppContext;
    use neondojo::{
        api::PositionQuery,
        library::Library,
        runtime::{CoreConfig, CoreRuntime},
        sqlite_store::codec::{Id, Json, Micros},
    };
    use std::{
        path::Path,
        sync::Arc,
        time::{Duration, Instant},
    };

    init_headless_test_env(cx);
    cx.update(|cx| cx.background_executor().allow_parking());
    let dir = tempdir().unwrap();
    let handle = cx.update(|cx| TokioBridge::handle(cx));
    let (rt, summary, position, cached) = handle.block_on(async {
        let path = dir.path().join("library.sqlite3");
        let rt = CoreRuntime::start(CoreConfig::on_library(path.clone()))
            .await
            .unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../backend/tests/fixtures/game-results-match.sgf");
        let facade = rt.facade();
        let summary = facade.import_match_path(&fixture, None).await.unwrap().r#match;
        let position = facade.list_positions(PositionQuery {
            match_id: Some(summary.id),
            game_no: Some(1),
            limit: Some(1),
            ..Default::default()
        }).await.unwrap().items.remove(0);
        rt.shutdown().await.unwrap();

        // Seed saved results without installing engines or running a search.
        let library = Library::open_existing(path.clone()).await.unwrap();
        let gnu_id = Uuid::new_v4();
        let pid = position.id;
        let notation = position.notation.clone();
        library.store().write(move |tx| -> anyhow::Result<()> {
            for (id, engine, equity) in [
                (gnu_id, "gnubg", 0.1),
                (Uuid::new_v4(), "tachiai", 0.2),
                (Uuid::new_v4(), "tachiai_enhanced", 0.25),
                (Uuid::new_v4(), "puretd", 0.3),
            ] {
                let mut snapshot = neondojo::settings::EngineSnapshot::gnubg("gnubg");
                snapshot.engine_id = engine.into();
                let result = serde_json::json!({
                    "engine": engine,
                    "plies": 3,
                    "candidates": [{"rank": 1, "notation": notation, "equity": equity, "probabilities": []}]
                });
                tx.execute(
                    "INSERT INTO jobs(id, position_uuid, kind, plies, status, engine_config,
                         engine_snapshot, created_at, updated_at, source_revision, result)
                     SELECT ?1, p.id, 'analysis', 3, 'completed', ?2, ?3, ?4, ?4, m.source_revision, ?5
                     FROM positions p JOIN matches m ON m.id = p.match_uuid WHERE p.id = ?6",
                    (Id(id), engine, Json(snapshot), Micros(tx.now()), Json(result), Id(pid)),
                )?;
            }
            Ok(())
        }).await.unwrap();
        library.close().await.unwrap();
        let rt = Arc::new(CoreRuntime::start(CoreConfig::on_existing_library(path)).await.unwrap());
        let facade = rt.facade();
        facade.select_displayed_analysis(summary.id, Some(format!("job:{gnu_id}"))).await.unwrap();
        let mut page = facade.list_analysis_catalog(summary.id, Default::default()).await.unwrap();
        // Analysis was left open when only GNUbg was available.
        page.items.retain(|entry| entry.engine == "gnubg");
        (rt, summary, position, page)
    });
    let (window, shell) = cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| {
            ctx.set_connected(rt.clone(), rt.facade())
        });
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AppShell::new(None, window, cx))
        })
        .unwrap()
    });
    let match_id = summary.id;
    let position_id = position.id;
    let analysis = cx
        .update_window(window, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.select_workspace(WorkspaceId::Analysis, window, cx);
                let analysis = shell.analysis_workspace().unwrap();
                analysis.update(cx, |ws, cx| {
                    ws.match_id = Some(match_id);
                    ws.match_summary = Some(summary);
                    ws.welcome_mode = false;
                    ws.current_game_no = Some(1);
                    *ws.positions = vec![position];
                    ws.active_target = Some(ActiveBoardTarget::Checker { position_id });
                    assert!(ws.apply_catalog_page(ws.catalog_epoch, cached, false));
                    ws.review_view = ReviewView::Engine(EngineView::Compare);
                    ws.load_visible_comparison(window, cx);
                });
                shell.select_workspace(WorkspaceId::Library, window, cx);
                shell.handle_workspace_event(
                    crate::events::WorkspaceEvent::OpenMatchInAnalysis {
                        match_id,
                        game_no: None,
                        position_id: None,
                        decision_no: None,
                    },
                    window,
                    cx,
                );
                analysis
            })
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        if analysis.read_with(cx, |ws, _| {
            !ws.catalog_loading && !ws.position_result_loading && ws.comparison.task.is_none()
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "comparison did not finish loading"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    analysis.read_with(cx, |ws, _| {
        assert_eq!(ws.active_checker_position_id(), Some(position_id));
        assert_eq!(ws.catalog_selected.as_ref().unwrap().engine, "gnubg");
        assert_eq!(
            ws.compare_slots
                .each_ref()
                .map(|list| list.first().and_then(|c| c.equity)),
            [None, Some(0.1), None, Some(0.2), Some(0.25), Some(0.3)]
        );
    });
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(2280.), gpui_kit::px(1400.)),
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        for id in [
            "compare-equity-0-1",
            "compare-equity-0-3",
            "compare-equity-0-4",
        ] {
            assert!(window.find(id).visible(), "{id}");
        }
    })
    .unwrap();
    cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
    });
    handle.block_on(crate::app_context::shutdown_core_runtime(rt));
}

#[gpui_kit::test]
async fn headless_persists_per_tab_widths_emits_workspace_events_and_renders_compare_and_rolls(
    cx: &mut TestAppContext,
) {
    use crate::events::WorkspaceEvent;
    use neondojo::model::{DiceCount, DiceStats};
    use std::sync::{Arc, Mutex};

    init_headless_test_env(cx);

    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = Arc::clone(&events);

    let (window, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let ent = cx.new(|cx| AnalysisWorkspace::new(window, cx));
                cx.subscribe(&ent, move |_, ev: &WorkspaceEvent, _| {
                    let tag = match ev {
                        WorkspaceEvent::SearchPositionInLibrary { position_id } => {
                            format!("search:{position_id}")
                        }
                        WorkspaceEvent::OpenStudyReport { match_id } => {
                            format!("study:{match_id}")
                        }
                        _ => "other".to_string(),
                    };
                    events_cb.lock().unwrap().push(tag);
                })
                .detach();
                ent
            })
        })
        .expect("open analysis interaction test window");

    let match_id = Uuid::new_v4();
    let pos1 = sample_position(match_id, 1, 1);
    let pos1_id = pos1.id;

    cx.update_window(window, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.match_summary = Some(MatchSummary {
                id: match_id,
                manual_position: false,
                source_available: true,
                filename: "match.xg".into(),
                format: "xg".into(),
                white: "Alice".into(),
                black: "Bob".into(),
                match_length: 5,
                position_count: 1,
                created_at: Utc::now(),
            });
            ws.games = vec![MatchGame {
                cube_enabled: Some(true),
                result: None,
                game_no: 1,
                position_count: 1,
                white_score: 0,
                black_score: 0,
                crawford: false,
            }];
            ws.current_game_no = Some(1);
            *ws.positions = vec![pos1.clone()];
            ws.compare_slots = [
                vec![super::candidate_data::CheckerCandidate::native(
                    &Candidate {
                        rank: 1,
                        notation: "8/5 6/5".into(),
                        path: None,
                        equity: 0.21,
                        probabilities: vec![],
                        plies: Some(3),
                    },
                    "cubeful",
                )],
                vec![super::candidate_data::CheckerCandidate::native(
                    &Candidate {
                        rank: 1,
                        notation: "8/5 6/5".into(),
                        path: None,
                        equity: 0.20,
                        probabilities: vec![],
                        plies: Some(3),
                    },
                    "cubeful",
                )],
                vec![],
                vec![],
                vec![],
                vec![],
            ];
            ws.observed_rolls = Some(DiceStats {
                total: 36,
                player_totals: [18, 18],
                rolls: vec![
                    DiceCount {
                        dice: [6, 6],
                        count: 2,
                        player_counts: [1, 1],
                        expected_probability: 1.0 / 36.0,
                    },
                    DiceCount {
                        dice: [3, 1],
                        count: 3,
                        player_counts: [2, 1],
                        expected_probability: 2.0 / 36.0,
                    },
                ],
            });
            ws.select_checker_position(pos1_id, window, cx);
            ws.catalog_items = vec![neondojo::analysis_catalog::AnalysisCatalogEntry {
                id: "native:ng-1".into(),
                source: "native".into(),
                engine: "NeonGammon 5.0.0".into(),
                depth: Some("3-ply".into()),
                scope: "match".into(),
                status: "completed".into(),
                complete: true,
                game_no: None,
                position_id: None,
                checker_count: 1,
                cube_count: 0,
                created_at: chrono::Utc::now(),
                job: None,
            }];
        });

        window.render_frame(cx);

        // Emit OpenStudyReport and SearchPositionInLibrary from the header.
        choose_in_match_menu(window, "Study report", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        choose_in_match_menu(window, "Find a position", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);

        // Open Compare moves and Game rolls in the engine data.
        window.click("answer-engine-data", cx);
        window.render_frame(cx);
        window.click("engine-view-compare", cx);
        window.render_frame(cx);
    })
    .unwrap();

    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1650.), gpui_kit::px(1000.)),
    );
    cx.update_window(window, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.positions[0].dice = vec![6, 2];
            ws.positions[0].notation = "24/18 13/11".into();
            ws.compare_slots[0][0].notation = "24/18 13/11".into();
            ws.compare_slots[0][0].xg_equity_rank = Some(1);
            ws.compare_slots[1][0].notation = "24/18 13/11".into();
            ws.compare_slots[1][0].path = Some("13/11 24/18".into());
            // A second row sorts ahead of the selected move by absolute equity difference.
            for (candidates, equity) in ws.compare_slots.iter_mut().zip([0.01, 0.10]) {
                let mut other = candidates[0].clone();
                other.notation = "24/16".into();
                other.path = Some("24/18 18/16".into());
                other.equity = Some(equity);
                other.rank = 2;
                other.xg_equity_rank = Some(2);
                candidates.push(other);
            }
            ws.compare_slots[1][1].rank = 12;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("compare-equity-0-1").bounds().left(),
            window.find("compare-equity-1-1").bounds().left(),
            "a two-digit rank and arrow must leave the equity aligned",
        );
        window.click("compare-cell-0-0", cx);
        assert!(
            window
                .find("analysis-board-caption")
                .label()
                .unwrap()
                .contains("XG · #1 · 24/18 13/11")
        );
        window.press("tab", cx);
        window.press("enter", cx);
        assert!(
            window
                .find("analysis-board-caption")
                .label()
                .unwrap()
                .contains("GNUbg · #1 · 13/11 24/18")
        );
        window.click("compare-cell-0-2", cx);
        assert!(
            window
                .find("analysis-board-caption")
                .label()
                .unwrap()
                .contains("GNUbg · #1 · 13/11 24/18")
        );
        window.click("compare-sort-delta-1", cx);
        assert_eq!(window.find("compare-cell-1-1").selected(), Some(true));
        assert!(
            window
                .find("analysis-board-caption")
                .label()
                .unwrap()
                .contains("GNUbg · #1 · 13/11 24/18")
        );
        entity.update(cx, |ws, cx| {
            ws.compare_sort_delta = None;
            ws.compare_slots[0].truncate(1);
            ws.compare_slots[1].truncate(1);
            ws.compare_slots[1][0].path = None;
            ws.preview.reset();
            cx.notify();
        });
    })
    .unwrap();

    for width in [1024.0, 1440.0, 1920.0, 2560.0] {
        cx.simulate_window_resize(
            window,
            gpui_kit::size(gpui_kit::px(width), gpui_kit::px(900.0)),
        );
        cx.update_window(window, |_, window, cx| {
            let mut short_width = gpui_kit::px(0.0);
            for (notation, dice) in [("8/5 6/5", [3, 1]), ("24/21 24/21 13/10 13/10", [3, 3])] {
                entity.update(cx, |ws, cx| {
                    ws.positions[0].dice = dice.to_vec();
                    ws.positions[0].notation = notation.into();
                    ws.compare_slots[0][0].notation = notation.into();
                    ws.compare_slots[1][0].notation = notation.into();
                    cx.notify();
                });
                window.render_frame(cx);
                assert!(window.find("analysis-compare-matrix").visible());
                assert!(window.find("rollout-checker").visible());
                let header = window.find("compare-move-header").bounds();
                let played = window.find("compare-move-0").bounds();
                let inspector = window.find("analysis-engine-data").bounds();
                assert_eq!(
                    window.find("analysis-compare-matrix").role(),
                    Some(gpui_kit::Role::Table)
                );
                assert_eq!(
                    window.find("compare-move-header").role(),
                    Some(gpui_kit::Role::ColumnHeader)
                );
                assert_eq!(
                    window.find("compare-cell-0-0").role(),
                    Some(gpui_kit::Role::Button)
                );
                let table = window.find("analysis-compare-matrix").bounds();
                let xg = window.find("compare-cell-0-0").bounds();
                let gnu = window.find("compare-cell-0-1").bounds();
                let empty = window.find("compare-cell-0-2").bounds();
                let rank = window.find("compare-rank-0-1").bounds();
                let equity = window.find("compare-equity-0-1").bounds();
                assert!(equity.left() - rank.right() >= gpui_kit::px(10.));
                assert!(equity.right() <= gnu.right());
                if width == 1024.0 {
                    assert!(table.size.width > inspector.size.width);
                } else if width >= 1920.0 {
                    assert!((table.right() - inspector.right()).abs() <= gpui_kit::px(1.0));
                    assert!((xg.size.width - gnu.size.width).abs() <= gpui_kit::px(1.0));
                    assert!(xg.size.width > empty.size.width);
                    let loss = window.find("compare-loss-0-1").bounds();
                    let depth = window.find("compare-depth-0-1").bounds();
                    assert_eq!(loss.top(), depth.top());
                    assert!(depth.left() > loss.right());
                }
                assert_eq!(header.left(), played.left());
                assert_eq!(header.right(), played.right());
                if dice[0] == dice[1] {
                    assert!(played.size.width > short_width);
                } else {
                    assert!(played.size.width <= gpui_kit::px(130.0));
                    short_width = played.size.width;
                }
            }
            if width == 1024.0 {
                window.scroll(
                    "analysis-compare-scroll",
                    gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                        gpui_kit::px(-800.0),
                        gpui_kit::px(0.0),
                    )),
                    cx,
                );
                window.render_frame(cx);
                let last = window.find("compare-cell-0-2").bounds();
                let viewport = window.find("analysis-compare-scroll").bounds();
                assert!(last.right() <= viewport.right());
            }
        })
        .unwrap();
    }
    cx.update_window(window, |_, window, cx| {
        window.click("engine-view-rolls", cx);
        window.render_frame(cx);
        assert!(window.find("analysis-observed-rolls-bars").visible());
        let scope = "observed-roll-scope";
        assert_eq!(
            window.within(scope).find_by_label("Game rolls").checked(),
            Some(true)
        );
        window.within(scope).click(1usize, cx);
        assert_eq!(
            window.within(scope).find_by_label("Match rolls").checked(),
            Some(true)
        );
        assert_eq!(entity.read(cx).observed_rolls_game_no(), None);
        assert!(window.try_find("analysis-observed-rolls-bars").is_none());
        window.within(scope).click(0usize, cx);
        assert_eq!(
            window.within(scope).find_by_label("Game rolls").checked(),
            Some(true)
        );
        assert_eq!(entity.read(cx).observed_rolls_game_no(), Some(1));
        assert_eq!(entity.read(cx).selected_checker_decision(), Some(pos1_id));

        entity.update(cx, |ws, cx| {
            ws.current_game_no = None;
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window.within(scope).find_by_label("Game rolls").disabled(),
            Some(true)
        );
        assert_eq!(
            window.within(scope).find_by_label("Match rolls").checked(),
            Some(true)
        );
        assert_eq!(
            window.find("engine-view-rolls").label(),
            Some("Match rolls")
        );

        // Adjust board width on the Review tab and verify LocalUiState persistence.
        entity.update(cx, |ws, cx| {
            ws.board_widths
                .set_width(AnalysisDetailTab::Review, 780, 2560.0);
            ws.board_widths
                .set_width(AnalysisDetailTab::Notes, 540, 2560.0);
            if cx.has_global::<LocalUiState>() {
                let w = ws.board_widths.widths;
                gpui_kit::BorrowAppContext::update_global::<LocalUiState, _>(cx, |s, _| {
                    s.analysis_board_widths = w;
                });
            }
            cx.notify();
        });
        window.render_frame(cx);

        let persisted = cx.global::<LocalUiState>().analysis_board_widths;
        assert_eq!(persisted.overview, Some(780));
        assert_eq!(persisted.notes, Some(540));
    })
    .expect("run headless interaction test");

    let seen = events.lock().unwrap().clone();
    assert!(seen.contains(&format!("study:{match_id}")));
    assert!(seen.contains(&"search:4HPwATDgc/ABMA".to_string()));
}

#[gpui_kit::test]
async fn move_notes_editor_restores_multiline_drafts_when_changing_decisions(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::WindowExt;
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let pos = sample_position(match_id, 1, 1);
    let moves = ["8/5 6/5", "take"]
        .into_iter()
        .enumerate()
        .map(|(ix, action)| StoredMove {
            id: Uuid::new_v4(),
            match_uuid: match_id,
            game_no: 1,
            move_no: (ix + 1) as i32,
            kind: if ix == 0 { "checker" } else { "cube" }.into(),
            player: ix as i32,
            notation: action.into(),
            position_uuid: (ix == 0).then_some(pos.id),
            board: pos.board.clone(),
            dice: vec![],
            position_id: pos.position_id.clone(),
            gnubg_match_id: pos.gnubg_match_id.clone(),
        })
        .collect();
    let field = cx
        .update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.open_match(match_id, Some(1), Some(pos.id), None, window, cx);
                ws.active_tab = AnalysisDetailTab::Notes;
                *ws.source_moves = moves;
                ws.open_move_notes(window, cx);
            });
            window.render_frame(cx);
            window.click("move-notes-comment", cx);
            let field = window
                .focused_input(cx)
                .unwrap()
                .as_textarea()
                .unwrap()
                .clone();
            assert!(
                field.read(cx).input_bounds().size.height
                    >= field.read(cx).line_height().unwrap() * 4.
            );
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "Checker play\nReview the hit.".into(),
            ));
            window.press("cmd-v", cx);
            field
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        let frame = window.find("move-notes-board").bounds();
        let board = window.find("move-notes-mini-board").bounds();
        assert_eq!(frame.size.height, gpui_kit::px(250.0));
        assert!(board.top() >= frame.top() && board.bottom() <= frame.bottom());
        window.click("move-notes-item-1", cx);
        window.render_frame(cx);
        assert!(window.find("rollout-cube").visible());
        assert_eq!(field.read(cx).value(), "");
        window.click("move-notes-item-0", cx);
        assert_eq!(field.read(cx).value(), "Checker play\nReview the hit.");
        window.close_dialog(cx);
        let inspector = workspace.read(cx).comment_input.clone();
        assert_eq!(inspector.read(cx).value(), "Checker play\nReview the hit.");
        workspace.update(cx, |ws, cx| ws.open_move_notes(window, cx));
        window.render_frame(cx);
        window.click("move-notes-comment", cx);
        let reopened = window
            .focused_input(cx)
            .unwrap()
            .as_textarea()
            .unwrap()
            .clone();
        assert_ne!(reopened, field);
        assert_eq!(reopened.read(cx).value(), "Checker play\nReview the hit.");
    })
    .unwrap();
}

#[gpui_kit::test]
async fn move_notes_comment_and_save_need_no_scrolling_in_the_smallest_window(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, ScrollDelta, WindowBounds, point, px};
    init_headless_test_env(cx);
    let minimum = crate::window_size::minimum_content();
    let (window, workspace) = cx
        .update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    minimum,
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let pos = sample_position(match_id, 1, 1);
    let cube = StoredMove {
        id: Uuid::new_v4(),
        match_uuid: match_id,
        game_no: 1,
        move_no: 1,
        kind: "cube".into(),
        player: 0,
        notation: "take".into(),
        position_uuid: None,
        board: pos.board.clone(),
        dice: vec![],
        position_id: pos.position_id.clone(),
        gnubg_match_id: pos.gnubg_match_id.clone(),
    };
    cx.update_window(window, |_, window, cx| {
        assert_eq!(window.viewport_size(), minimum);
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(pos.id), None, window, cx);
            ws.active_tab = AnalysisDetailTab::Notes;
            *ws.source_moves = vec![cube];
            ws.open_move_notes(window, cx);
        });
        window.render_frame(cx);

        let pane = window.find("move-notes-detail-scroll").bounds();
        let board = window.find("move-notes-board").bounds();
        let comment = window.find("move-notes-comment").bounds();
        let save = window.find("move-notes-save").bounds();
        assert!(comment.left() >= board.right(), "{comment:?} {board:?}");
        assert!(comment.top() >= pane.top() && comment.bottom() <= pane.bottom());
        assert!(save.top() >= pane.bottom(), "{save:?} {pane:?}");
        assert!(save.bottom() <= minimum.height);

        // Scrolling the details leaves Close and Save where they are.
        window.scroll(
            "move-notes-detail-scroll",
            ScrollDelta::Pixels(point(px(0.), px(-400.))),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(window.find("move-notes-save").bounds(), save);
    })
    .unwrap();
}

#[gpui_kit::test]
async fn notes_header_keeps_move_notes_button_whole_in_the_smallest_window(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds};
    init_headless_test_env(cx);
    let minimum = crate::window_size::minimum_content();
    let (window, workspace) = cx
        .update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    minimum,
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let mut pos = sample_position(match_id, 1, 7);
    pos.notation = "bar/24*/18*/12* 13/7*/1*".into();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(pos.id), None, window, cx);
            ws.current_game_id = Some(Uuid::new_v4());
            *ws.positions = vec![pos.clone()];
            ws.select_checker_position(pos.id, window, cx);
            ws.select_detail_tab(AnalysisDetailTab::Notes, window, cx);
        });
        for locale in [neondojo_i18n::Locale::De, neondojo_i18n::Locale::En] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            let inspector = window.find("analysis-notes-inspector").bounds();
            let tab = window.find("notes-scope-position").bounds();
            let button = window.find("open-move-notes-dialog-btn").bounds();
            assert!(
                button.right() <= inspector.right(),
                "{button:?} {inspector:?}"
            );
            assert!(button.left() >= tab.right(), "{button:?} {tab:?}");
            let caption = window.find("notes-target-caption").bounds();
            assert!(caption.top() >= tab.bottom(), "{caption:?} {tab:?}");
            assert!(
                caption.right() <= inspector.right(),
                "{caption:?} {inspector:?}"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn notes_tab_opens_move_notes_at_the_selected_decision(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let positions = [1, 2].map(|ply| sample_position(match_id, 1, ply));
    let moves: Vec<_> = [Some(&positions[0]), None, Some(&positions[1])]
        .into_iter()
        .zip(1..)
        .map(|(pos, move_no)| StoredMove {
            id: Uuid::new_v4(),
            match_uuid: match_id,
            game_no: 1,
            move_no,
            kind: if pos.is_some() { "checker" } else { "cube" }.into(),
            player: 0,
            notation: if pos.is_some() { "8/5 6/5" } else { "take" }.into(),
            position_uuid: pos.map(|pos| pos.id),
            board: positions[0].board.clone(),
            dice: vec![],
            position_id: positions[0].position_id.clone(),
            gnubg_match_id: positions[0].gnubg_match_id.clone(),
        })
        .collect();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(positions[0].id), None, window, cx);
            ws.current_game_id = Some(Uuid::new_v4());
            *ws.positions = positions.to_vec();
            *ws.source_moves = moves.clone();
        });
        for (selected, mv) in moves.iter().enumerate().rev() {
            workspace.update(cx, |ws, cx| {
                ws.select_recorded_move(mv.id, true, window, cx);
            });
            window.render_frame(cx);
            window.click("open-move-notes-dialog-btn", cx);
            window.render_frame(cx);
            for ix in 0..moves.len() {
                assert_eq!(
                    window.find(format!("move-notes-item-{ix}")).selected(),
                    Some(ix == selected),
                    "decision {selected}, item {ix}"
                );
            }
            window.close_dialog(cx);
            window.render_frame(cx);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn position_notes_follow_the_selected_cube_decision(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let positions = [1, 2].map(|ply| sample_position(match_id, 1, ply));
    // Checker play, double, take, checker play with a skipped double before it.
    let moves: Vec<_> = [
        (Some(&positions[0]), "8/5 6/5"),
        (None, "double"),
        (None, "take"),
        (Some(&positions[1]), "24/13"),
    ]
    .into_iter()
    .zip(1..)
    .map(|((pos, notation), move_no)| StoredMove {
        id: Uuid::new_v4(),
        match_uuid: match_id,
        game_no: 1,
        move_no,
        kind: if pos.is_some() { "checker" } else { "cube" }.into(),
        player: 0,
        notation: notation.into(),
        position_uuid: pos.map(|pos| pos.id),
        board: positions[0].board.clone(),
        dice: vec![],
        position_id: positions[0].position_id.clone(),
        gnubg_match_id: positions[0].gnubg_match_id.clone(),
    })
    .collect();
    let review = |ix: usize, played: &str| {
        let mut position = positions[1].clone();
        position.id = moves[ix].position_uuid.unwrap_or(Uuid::nil());
        ReviewDecision {
            imported_rollout_id: None,
            id: format!("native:{ix}"),
            position_uuid: None,
            move_id: Some(moves[ix].id),
            review_position: Some(position),
            next_checker_no: None,
            game_no: 1,
            decision: Decision {
                decision_no: moves[ix].move_no,
                checker_no: None,
                player: 0,
                kind: "cube".into(),
                played: played.into(),
                best: "no double".into(),
                played_equity: Some(0.10),
                best_equity: Some(0.25),
                equity_loss: 0.15,
                severity: "blunder".into(),
                dice: None,
                evaluation_status: "evaluated".into(),
                checker_candidates: vec![],
                cube_evaluation: None,
            },
            source: AssessmentSource::Native,
            engine: "GNUbg".into(),
            depth: None,
            depth_plies: None,
            job_id: None,
        }
    };
    let reviews = [
        review(1, "double"),
        review(2, "take"),
        review(3, "no double"),
    ];
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(positions[0].id), None, window, cx);
            ws.current_game_id = Some(Uuid::new_v4());
            *ws.positions = positions.to_vec();
            *ws.source_moves = moves.clone();
            *ws.cube_decisions = reviews.to_vec();
        });
        for (review, item, kind, target_id, caption) in [
            (&reviews[0], 1, AnnotationKind::Move, moves[1].id, "Double"),
            (&reviews[1], 2, AnnotationKind::Move, moves[2].id, "Take"),
            // A skipped double shares the note of the checker play after it.
            (
                &reviews[2],
                3,
                AnnotationKind::Position,
                positions[1].id,
                "Ply 2",
            ),
        ] {
            let played = &review.decision.played;
            workspace.update(cx, |ws, cx| {
                ws.select_cube_decision(
                    review.id.clone(),
                    review.decision.decision_no,
                    Some(positions[0].id),
                    window,
                    cx,
                );
                ws.select_detail_tab(AnalysisDetailTab::Notes, window, cx);
                let key = NoteTargetKey { kind, target_id };
                assert_eq!(ws.current_note_target_key(), Some(key), "{played}");
                let shown = ws.note_target_caption(cx).unwrap();
                assert!(shown.starts_with("Game 1 · "), "{played}: {shown}");
                assert!(shown.contains(caption), "{played}: {shown}");
                assert!(ws.add_note_tag("cube", cx));
                assert!(ws.notes_drafts.read(cx).has_dirty(key), "{played}");
                // "Saved" belongs to one note and must not carry over to the next.
                assert!(!ws.notes_saved_feedback, "{played}");
                ws.notes_saved_feedback = true;
            });
            window.render_frame(cx);
            assert!(window.find("notes-target-caption").visible());
            window.click("open-move-notes-dialog-btn", cx);
            window.render_frame(cx);
            for ix in 0..moves.len() {
                assert_eq!(
                    window.find(format!("move-notes-item-{ix}")).selected(),
                    Some(ix == item),
                    "{played}, item {ix}"
                );
            }
            window.close_dialog(cx);
            window.render_frame(cx);
        }
        let position_a = NoteTargetKey {
            kind: AnnotationKind::Position,
            target_id: positions[0].id,
        };
        let drafts = workspace.read(cx).notes_drafts.clone();
        assert!(!drafts.read(cx).has_dirty(position_a));
    })
    .unwrap();
}

#[gpui_kit::test]
fn position_caption_translates_a_forced_pass(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let mut pos = sample_position(Uuid::new_v4(), 1, 7);
    pos.notation = "Cannot move".into();
    cx.update(|cx| {
        for (locale, expected) in [
            (neondojo_i18n::Locale::De, "Aussetzen"),
            (neondojo_i18n::Locale::En, "Cannot move"),
        ] {
            crate::i18n::set_locale(locale, cx);
            let caption = super::notes_cards::position_caption(&pos, cx);
            assert!(caption.ends_with(&format!(" · {expected}")), "{caption}");
        }
    });
}

#[gpui_kit::test]
async fn board_preview_line_translates_a_forced_pass(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let mut pos = sample_position(match_id, 1, 7);
    pos.notation = "Cannot move".into();
    cx.update_window(window, |_, window, cx| {
        crate::i18n::set_locale(neondojo_i18n::Locale::De, cx);
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(pos.id), None, window, cx);
            *ws.positions = vec![pos.clone()];
            ws.select_checker_position(pos.id, window, cx);
            ws.show_on_board(BoardShows::Played, cx);
        });
        window.render_frame(cx);
        let label = |window: &gpui_kit::Window| {
            window
                .find("analysis-board-caption")
                .label()
                .unwrap()
                .to_owned()
        };
        assert!(label(window).ends_with("Aussetzen"), "{}", label(window));

        for (best_notation, expected) in [
            ("Cannot move", "6–6: Aussetzen"),
            ("24/18 18/12", "6–6: 24/18 18/12"),
        ] {
            workspace.update(cx, |ws, cx| {
                ws.preview.hypothetical_dice = Some(super::HypotheticalDicePreview {
                    dice: [6, 6],
                    best_notation: best_notation.into(),
                });
                cx.notify();
            });
            window.render_frame(cx);
            assert!(label(window).ends_with(expected), "{}", label(window));
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn cube_outcomes_caption_wraps_in_the_smallest_window(cx: &mut TestAppContext) {
    use gpui_kit::{Bounds, WindowBounds};
    init_headless_test_env(cx);
    let minimum = crate::window_size::minimum_content();
    let (window, workspace) = cx
        .update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    minimum,
                ))),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |w, cx| {
                cx.new(|cx| AnalysisWorkspace::new(w, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let pos = sample_position(match_id, 1, 1);
    let review = ReviewDecision {
        imported_rollout_id: None,
        id: "native:1".into(),
        position_uuid: None,
        move_id: None,
        review_position: Some(pos.clone()),
        next_checker_no: None,
        game_no: 1,
        decision: Decision {
            decision_no: 1,
            checker_no: None,
            player: 0,
            kind: "cube".into(),
            played: "double".into(),
            best: "no double".into(),
            played_equity: Some(0.10),
            best_equity: Some(0.25),
            equity_loss: 0.15,
            severity: "blunder".into(),
            dice: None,
            evaluation_status: "evaluated".into(),
            checker_candidates: vec![],
            cube_evaluation: Some(CubeEvaluation {
                jacoby_cash: None,
                unit: CubeEquityUnit::Cubeful,
                no_double: 0.25,
                double_take: 0.10,
                double_pass: 1.0,
                probabilities: None,
            }),
        },
        source: AssessmentSource::Native,
        engine: "GNUbg".into(),
        depth: None,
        depth_plies: None,
        job_id: None,
    };
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.open_match(match_id, Some(1), Some(pos.id), None, window, cx);
            ws.match_summary = Some(MatchSummary {
                id: match_id,
                manual_position: false,
                source_available: true,
                filename: "sample.xg".into(),
                format: "xg".into(),
                white: "Maximiliane Musterfrau-Beispiel".into(),
                black: "Douglas Mayfield".into(),
                match_length: 7,
                position_count: 1,
                created_at: Utc::now(),
            });
            *ws.positions = vec![pos.clone()];
            *ws.cube_decisions = vec![review.clone()];
            ws.select_cube_decision(review.id.clone(), 1, Some(pos.id), window, cx);
            ws.show_review(ReviewView::Engine(EngineView::Evaluation), window, cx);
        });
        for locale in [neondojo_i18n::Locale::De, neondojo_i18n::Locale::En] {
            crate::i18n::set_locale(locale, cx);
            window.render_frame(cx);
            let details = window.find("analysis-cube-details").bounds();
            let caption = window.find("cube-outcomes-caption").bounds();
            assert!(details.right() <= minimum.width, "{details:?}");
            assert!(
                caption.right() <= details.right(),
                "{locale:?}: {caption:?} {details:?}"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn over_limit_note_survives_match_switch_and_delayed_conflict_resolution(
    cx: &mut TestAppContext,
) {
    init_headless_test_env(cx);
    let (window, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let text = "x".repeat(super::state::MAX_COMMENT_CHARS + 1);
    let key = NoteTargetKey {
        kind: AnnotationKind::Match,
        target_id: first,
    };
    let latest = Annotation {
        id: None,
        target_kind: key.kind,
        target_id: first,
        tags: Vec::new(),
        comment: "Server version".into(),
        version: 2,
        updated_at: None,
    };
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.active_tab = AnalysisDetailTab::Notes;
            ws.notes_scope = AnnotationKind::Match;
            ws.open_match(first, Some(1), None, None, window, cx);
            let drafts = ws.notes_drafts.clone();
            assert!(
                drafts
                    .as_mut(cx)
                    .ensure_entry(key)
                    .prepare_update(text.clone())
                    .is_err()
            );
            drafts
                .as_mut(cx)
                .mark_conflict(key, &DomainError::conflict("Conflict"));
            let original = drafts.read(cx).get(key).unwrap().clone();
            ws.open_match(second, Some(1), None, None, window, cx);
            ws.load_current_note(window, cx);
            ws.apply_note_conflict_resolution(key, &original, &latest, false, window, cx);
            assert_eq!(ws.comment_input.read(cx).value(), "");
            assert_eq!(drafts.read(cx).get(key), Some(&original));
            ws.open_match(first, Some(1), None, None, window, cx);
            ws.load_current_note(window, cx);
            assert_eq!(ws.comment_input.read(cx).value().as_ref(), text);
            let update = drafts
                .as_mut(cx)
                .ensure_entry(key)
                .prepare_update("Corrected".into())
                .unwrap();
            assert_eq!(update.comment, "Corrected");
            ws.apply_note_conflict_resolution(key, &original, &latest, false, window, cx);
            assert_eq!(drafts.read(cx).get(key).unwrap().comment, "Corrected");
        });
    })
    .unwrap();
}

#[gpui_kit::test]
async fn failed_game_switch_hides_previous_board_and_keeps_confirmed_selection(
    cx: &mut TestAppContext,
) {
    init_headless_test_env(cx);
    let (win, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();
    cx.update_window(win, |_, window, cx| {
        let mid = Uuid::new_v4();
        let pos = sample_position(mid, 1, 4);
        let pid = pos.id;
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(mid);
            ws.current_game_no = Some(1);
            ws.positions.push(pos);
            ws.select_checker_position(pid, window, cx);
            ws.comparison.error = Some("Previous game comparison failed".into());
            ws.select_game(8, None, window, cx);
            assert!(ws.active_target.is_none());
            assert!(ws.positions.is_empty());
            assert!(ws.comparison.error.is_none());
            let saved = cx.global::<LocalUiState>().workspace_selection.unwrap();
            assert_eq!((saved.game_no, saved.position_id), (1, Some(pid)));
        });
        window.render_frame(cx);
        assert!(
            !window
                .try_find("analysis-board-pane")
                .is_some_and(|el| el.visible())
        );
        assert!(
            window
                .find(gpui_kit::ElementId::NamedChild(
                    std::sync::Arc::new("analysis-game-error".into()),
                    "banner-retry".into(),
                ))
                .visible()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn right_arrow_keeps_advancing_after_clicking_a_history_row(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (win, workspace) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();
    let match_id = Uuid::new_v4();
    let positions = (1..=4)
        .map(|ply| sample_position(match_id, 1, ply))
        .collect::<Vec<_>>();
    let first_id = positions[0].id;
    cx.update_window(win, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.current_game_no = Some(1);
            *ws.positions = positions;
            ws.mistakes.all_moves = true;
            ws.select_checker_position(first_id, window, cx);
        });
        window.render_frame(cx);
        window.click(format!("move-row-{first_id}"), cx);
        window.render_frame(cx);
        assert_eq!(
            workspace.read(cx).active_checker_position_id(),
            Some(first_id)
        );
        for expected_ply in 2..=4 {
            window.press("right", cx);
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).active_position().unwrap().ply,
                expected_ply
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn right_arrow_advances_move_without_preview_and_switches_board_mode_during_custom_preview(
    cx: &mut TestAppContext,
) {
    init_headless_test_env(cx);
    let (win, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();

    let mid = Uuid::new_v4();
    let pos1 = sample_position(mid, 1, 1);
    let pos2 = sample_position(mid, 1, 2);
    let pos1_id = pos1.id;
    let pos2_id = pos2.id;

    cx.update_window(win, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(mid);
            ws.current_game_no = Some(1);
            *ws.positions = vec![pos1, pos2];
            ws.position_result = Some(SelectedPositionAnalysis {
                native_checker_equity_kind: Some(
                    neondojo::analysis_catalog::NativeCheckerEquityKind::Cubeful,
                ),
                analysis_id: "job:1".into(),
                position_id: pos1_id,
                engine: "GNUbg".into(),
                depth: Some("3-ply".into()),
                records: vec![],
                decision: None,
                analysis: Some(Analysis {
                    cube_enabled: Some(true),
                    engine: "GNUbg".into(),
                    plies: 3,
                    candidates: vec![Candidate {
                        rank: 1,
                        notation: "8/5 6/5".into(),
                        path: None,
                        equity: 0.220,
                        probabilities: vec![0.56, 0.16, 0.01, 0.44, 0.11, 0.01],
                        plies: Some(3),
                    }],
                }),
            });
            ws.select_checker_position(pos1_id, window, cx);
            ws.focus_handle.focus(window, cx);
            cx.notify();
        });
        window.render_frame(cx);

        // Without custom preview, Right arrow must advance to the next move (NextPosition)
        assert!(!entity.read(cx).preview.is_custom_preview());
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).active_checker_position_id(), Some(pos2_id));

        // During custom candidate preview, Right/Left MUST still step moves (never hijacked),
        // while `]` / `[` / `v` control Initial / Arrows / Final board preview modes!
        entity.update(cx, |ws, cx| {
            ws.preview_candidate(
                super::candidate_data::CandidatePreview::move_only("8/5 6/5".to_string()),
                cx,
            );
            ws.preview.mode = BoardViewMode::Before;
            cx.notify();
        });
        window.render_frame(cx);
        assert!(entity.read(cx).preview.is_custom_preview());
        window.press("]", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).active_checker_position_id(), Some(pos2_id));
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::After);
        window.press("[", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::Before);
        window.press("v", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::Arrows);
        window.press("left", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).active_checker_position_id(), Some(pos1_id));
    })
    .unwrap();
}

#[test]
fn job_event_progress_patches_in_place_without_db_fetch() {
    use super::jobs::apply_job_event_progress;
    use neondojo::model::JobEvent;

    let t0 = Utc::now();
    let t1 = t0 + chrono::Duration::seconds(1);
    let t_old = t0 - chrono::Duration::seconds(2);
    let mut job = Job {
        id: Uuid::new_v4(),
        kind: "match".into(),
        status: "running".into(),
        position_uuid: None,
        match_uuid: Some(Uuid::new_v4()),
        game_no: None,
        progress: 10,
        total_games: 5,
        completed_games: 0,
        plies: 3,
        attempts: 1,
        engine_snapshot: neondojo::settings::EngineSnapshot::gnubg("gnubg"),
        result: None,
        error: None,
        created_at: t0,
        updated_at: t0,
    };

    let mut last_event_id = 1;
    let stale = JobEvent {
        id: 1,
        job_id: job.id,
        event: "progress".into(),
        data: serde_json::json!({"status": "running", "progress": 5}),
        created_at: t_old,
    };
    assert!(!apply_job_event_progress(
        &mut job,
        &stale,
        &mut last_event_id
    ));
    assert_eq!(job.progress, 10);

    let fresh = JobEvent {
        id: 2,
        job_id: job.id,
        event: "progress".into(),
        data: serde_json::json!({
            "status": "running",
            "progress": 42,
            "completed_games": 2,
            "total_games": 5
        }),
        created_at: t1,
    };
    assert!(apply_job_event_progress(
        &mut job,
        &fresh,
        &mut last_event_id
    ));
    assert_eq!(last_event_id, 2);
    assert_eq!(job.progress, 42);
    assert_eq!(job.completed_games, 2);
    assert_eq!(job.updated_at, t1);
}

#[gpui_kit::test]
fn analysis_job_changed_emits_only_on_status_transitions(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (win, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();

    cx.update_window(win, |_, _, cx| {
        entity.update(cx, |ws, _| {
            let job_id = Uuid::new_v4();
            let mut job = Job {
                id: job_id,
                kind: "match".into(),
                status: "running".into(),
                position_uuid: None,
                match_uuid: Some(Uuid::new_v4()),
                game_no: None,
                progress: 1,
                total_games: 5,
                completed_games: 0,
                plies: 3,
                attempts: 1,
                engine_snapshot: neondojo::settings::EngineSnapshot::gnubg("gnubg"),
                result: None,
                error: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            };
            // First running event transitions from unseen -> running (emits once)
            assert!(ws.record_job_status_transition(&job));
            // 10 intermediate progress ticks with same status must emit 0 times
            for pct in 10..=100 {
                job.progress = pct;
                assert!(!ws.record_job_status_transition(&job));
            }
            // Terminal transition emits once and removes tracking entry
            job.status = "completed".into();
            assert!(ws.record_job_status_transition(&job));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn move_history_reuses_layout_during_job_updates(cx: &mut TestAppContext) {
    init_headless_test_env(cx);
    let (win, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let mid = Uuid::new_v4();
    let pos = sample_position(mid, 1, 1);
    let mut job = sample_job(pos.id, "running", None, None);
    job.match_uuid = Some(mid);
    let history = cx
        .update_window(win, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.welcome_mode = false;
                ws.match_id = Some(mid);
                ws.positions.push(pos.clone());
                ws.mistakes.all_moves = true;
                ws.select_checker_position(pos.id, window, cx);
                ws.job_controller
                    .update(cx, |jobs, cx| jobs.track_match_job(mid, job.clone(), cx));
            });
            window.render_frame(cx);
            window.draw(cx).clear(cx);
            let history = workspace.read(cx).move_history_view.clone().unwrap();
            assert!(history.read(cx).renders > 0);
            window.reset_layout_stats();
            (history.clone(), history.read(cx).renders)
        })
        .unwrap();
    let jobs = cx.update(|cx| workspace.read(cx).job_controller.clone());
    for progress in [50, 60, 70] {
        let initial = job.clone();
        let batch = cx.update(|cx| {
            TokioBridge::handle(cx).block_on(async move {
                let id = initial.id;
                let events =
                    futures_util::stream::iter((progress - 9..=progress).map(move |pct| {
                        neondojo::model::JobEvent {
                            id: pct,
                            job_id: id,
                            event: "progress".into(),
                            data: serde_json::json!({"progress":pct}),
                            created_at: Utc::now(),
                        }
                    }));
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                super::jobs::forward_job_events(initial, 0, Box::pin(events), tx, || async {
                    panic!("progress should not fetch a checkpoint")
                })
                .await;
                let (job, poll_eta) = rx.recv().await.unwrap();
                assert!(!poll_eta && rx.recv().await.is_none());
                job
            })
        });
        assert_eq!(i64::from(batch.progress), progress);
        job = batch;
        cx.update(|cx| {
            jobs.update(cx, |jc, cx| {
                jc.apply_job_snapshot(job.clone(), cx);
                cx.notify();
            })
        });
        cx.update_window(win, |_, window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(
                workspace.read(cx).move_history_view.as_ref(),
                Some(&history.0)
            );
            assert_eq!(history.0.read(cx).renders, history.1);
        })
        .unwrap();
    }
    cx.update_window(win, |_, window, _| {
        let stats = window.layout_stats();
        assert!(stats.frames >= 3 && stats.views_reused > 0, "{stats:?}");
    })
    .unwrap();
}

#[tokio::test]
async fn job_burst_publishes_the_latest_progress_and_immediate_checkpoint() {
    use neondojo::model::JobEvent;
    use tokio::sync::mpsc;
    let job = sample_job(Uuid::new_v4(), "running", None, None);
    let (events, rx) = mpsc::unbounded_channel();
    let stream =
        futures_util::stream::unfold(rx, |mut rx| async move { Some((rx.recv().await?, rx)) });
    let (tx, mut snapshots) = mpsc::unbounded_channel();
    let mut checkpoint = job.clone();
    checkpoint.completed_games = 1;
    let id = job.id;
    let forward = tokio::spawn(super::jobs::forward_job_events(
        job,
        0,
        Box::pin(stream),
        tx,
        move || std::future::ready(Ok(checkpoint.clone())),
    ));
    let event = |n, name: &str| JobEvent {
        id: n,
        job_id: id,
        event: name.to_owned(),
        data: serde_json::json!({"progress":n}),
        created_at: Utc::now(),
    };
    for n in 41..=80 {
        events.send(event(n, "progress")).unwrap();
    }
    let (latest, eta) = snapshots.recv().await.unwrap();
    assert_eq!(latest.progress, 80);
    assert!(!eta);
    events.send(event(81, "game-checkpoint")).unwrap();
    let (latest, eta) = snapshots.recv().await.unwrap();
    assert_eq!(latest.completed_games, 1);
    assert!(eta);
    drop(events);
    forward.await.unwrap();
    assert!(snapshots.recv().await.is_none());
}

#[gpui_kit::test]
fn statistics_clear_on_snapshot_changes_and_late_comparisons_do_not_repopulate_them(
    cx: &mut TestAppContext,
) {
    use neondojo::analysis_statistics::catalog::MatchAnalysisStatistics;
    let stats = |id: &str| MatchAnalysisStatistics {
        needs_cube_rule_reanalysis: false,
        analysis_id: Some(id.to_owned()),
        summary: None,
        games: vec![],
        error_breakdown: None,
    };
    init_headless_test_env(cx);
    let (_, ws) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update(|cx| {
        ws.update(cx, |ws, cx| {
            let mid = Uuid::new_v4();
            ws.match_id = Some(mid);
            ws.statistics = Some(stats("old"));
            ws.catalog_selected_id = Some("new".into());
            ws.load_statistics(mid, cx);
            assert!(ws.statistics.is_none());
            ws.load_compare_statistics(false, "other".into(), cx);
            ws.apply_compare_statistics(mid, false, "other", Ok(stats("other")));
            ws.load_compare_statistics(true, "old".into(), cx);
            ws.apply_compare_statistics(mid, true, "old", Ok(stats("old")));
            ws.load_compare_statistics(true, "new".into(), cx);
            ws.apply_compare_statistics(mid, true, "new", Err("database failure".into()));
            ws.apply_compare_statistics(mid, true, "old", Ok(stats("old")));
            ws.apply_compare_statistics(Uuid::new_v4(), true, "new", Ok(stats("new")));
            assert_eq!(
                ws.compare_stats[0]
                    .result
                    .as_ref()
                    .unwrap()
                    .as_ref()
                    .err()
                    .map(String::as_str),
                Some("database failure")
            );
            assert_eq!(
                ws.compare_stats[1]
                    .result
                    .as_ref()
                    .unwrap()
                    .as_ref()
                    .ok()
                    .unwrap()
                    .analysis_id
                    .as_deref(),
                Some("other")
            );
        })
    });
}

struct MockJobWatchBackend {
    get_job_responses: std::sync::Mutex<std::collections::VecDeque<Result<Job, DomainError>>>,
    stream_responses: std::sync::Mutex<
        std::collections::VecDeque<Result<neondojo::facade::JobEventStream, DomainError>>,
    >,
    get_job_calls: std::sync::Mutex<Vec<Uuid>>,
    watch_calls: std::sync::Mutex<Vec<(Uuid, i64)>>,
}

impl MockJobWatchBackend {
    fn new(
        get_job_responses: Vec<Result<Job, DomainError>>,
        stream_responses: Vec<Result<neondojo::facade::JobEventStream, DomainError>>,
    ) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            get_job_responses: std::sync::Mutex::new(get_job_responses.into()),
            stream_responses: std::sync::Mutex::new(stream_responses.into()),
            get_job_calls: std::sync::Mutex::new(Vec::new()),
            watch_calls: std::sync::Mutex::new(Vec::new()),
        })
    }
}

impl super::jobs::JobWatchBackend for MockJobWatchBackend {
    fn get_job(&self, id: Uuid) -> neondojo::facade::FacadeFuture<'_, Job> {
        self.get_job_calls.lock().unwrap().push(id);
        let resp = self
            .get_job_responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(DomainError::missing()));
        Box::pin(std::future::ready(resp))
    }

    fn watch_job_events(
        &self,
        id: Uuid,
        after: i64,
    ) -> neondojo::facade::FacadeFuture<'_, neondojo::facade::JobEventStream> {
        self.watch_calls.lock().unwrap().push((id, after));
        let resp = self
            .stream_responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(DomainError::unavailable("no scripted stream")));
        Box::pin(std::future::ready(resp))
    }
}

async fn pump_until(
    cx: &mut TestAppContext,
    mut predicate: impl FnMut(&mut gpui_kit::App) -> bool,
) {
    for _ in 0..200 {
        cx.run_until_parked();
        if cx.update(&mut predicate) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.run_until_parked();
    assert!(
        cx.update(&mut predicate),
        "condition was not reached before timeout"
    );
}

#[gpui_kit::test]
async fn terminal_job_event_with_older_timestamp_is_not_dropped_before_stream_eof(
    cx: &mut TestAppContext,
) {
    use super::jobs::{AnalysisJobEvent, MatchAnalysisJobEntity};
    use neondojo::model::JobEvent;
    use std::cell::RefCell;
    use std::rc::Rc;

    init_headless_test_env(cx);
    cx.update(|cx| cx.background_executor().allow_parking());

    let match_id = Uuid::new_v4();
    let t_event = Utc::now();
    let t_job_updated = t_event + chrono::Duration::seconds(5);
    let mut running_job = sample_job(Uuid::new_v4(), "running", None, None);
    running_job.kind = "match".into();
    running_job.position_uuid = None;
    running_job.match_uuid = Some(match_id);
    running_job.progress = 90;
    running_job.updated_at = t_job_updated;
    let job_id = running_job.id;

    let mut completed_job = running_job.clone();
    completed_job.status = "completed".into();
    completed_job.progress = 100;
    completed_job.completed_games = 1;

    // Terminal event carries created_at < job.updated_at followed immediately by stream EOF.
    let terminal_event = JobEvent {
        id: 7,
        job_id,
        event: "completed".into(),
        data: serde_json::json!({
            "status": "completed",
            "progress": 100,
            "completed_games": 1,
            "total_games": 1
        }),
        created_at: t_event,
    };
    let stream: neondojo::facade::JobEventStream =
        Box::pin(futures_util::stream::iter([terminal_event]));

    let backend = MockJobWatchBackend::new(
        vec![Ok(running_job.clone()), Ok(completed_job.clone())],
        vec![Ok(stream)],
    );

    let emitted_statuses: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let emitted_clone = Rc::clone(&emitted_statuses);
    let (entity, _sub) = cx.update(|cx| {
        let entity = cx.new(MatchAnalysisJobEntity::new);
        let sub = cx.subscribe(&entity, move |_, event: &AnalysisJobEvent, _| {
            if let AnalysisJobEvent::MatchJobUpdated { job, .. } = event {
                emitted_clone.borrow_mut().push(job.status.clone());
            }
        });
        entity.update(cx, |jobs, cx| {
            jobs.test_watch_backend = Some(backend.clone());
            jobs.remaining
                .entry(job_id)
                .or_default()
                .sync_from_server(&AnalysisRemainingTime {
                    job_id,
                    status: "running".into(),
                    state: RemainingTimeState::Estimated,
                    basis: Some(RemainingTimeBasis::Observed),
                    remaining_ms: Some(15_000.0),
                    total_moves: 50,
                    completed_moves: 40,
                    timed_moves: 40,
                    measured_elapsed_ms: 10_000.0,
                    current_game_elapsed_ms: 0.0,
                    sampled_at: Utc::now(),
                    attempt: 1,
                });
            jobs.ensure_countdown_ticker_for_test(cx);
            assert!(jobs.has_countdown_task());
            jobs.track_match_job(match_id, running_job.clone(), cx);
        });
        (entity, sub)
    });

    pump_until(cx, |cx| {
        let jobs = entity.read(cx);
        jobs.active_match_jobs
            .get(&job_id)
            .is_some_and(|j| j.status == "completed")
            && !jobs.has_watch_task(job_id)
    })
    .await;

    cx.update(|cx| {
        let jobs = entity.read(cx);
        assert_eq!(jobs.active_job_count(), 0);
        assert!(!jobs.has_watch_task(job_id));
        assert!(jobs.remaining.is_empty());
        assert!(!jobs.has_countdown_task());
    });
    assert!(
        emitted_statuses.borrow().iter().any(|s| s == "completed"),
        "expected MatchJobUpdated(completed), saw {:?}",
        emitted_statuses.borrow()
    );
}

#[gpui_kit::test]
async fn premature_stream_close_cleans_watch_task_reconciles_and_reattaches(
    cx: &mut TestAppContext,
) {
    use super::jobs::{MatchAnalysisJobEntity, watch_reconnect_backoff};
    use neondojo::model::JobEvent;
    use tokio::sync::mpsc;

    init_headless_test_env(cx);
    cx.update(|cx| cx.background_executor().allow_parking());

    // Part 1: Premature non-terminal EOF -> watch_tasks cleanup -> get_job reconciliation
    // -> bounded backoff -> re-attach with monotonic last_event_id -> completion.
    let match_id = Uuid::new_v4();
    let mut running_job = sample_job(Uuid::new_v4(), "running", None, None);
    running_job.kind = "match".into();
    running_job.position_uuid = None;
    running_job.match_uuid = Some(match_id);
    running_job.progress = 20;
    let job_id = running_job.id;

    let mut reconciled_job = running_job.clone();
    reconciled_job.progress = 55;

    let mut completed_job = running_job.clone();
    completed_job.status = "completed".into();
    completed_job.progress = 100;
    completed_job.completed_games = 1;

    // Stream 1 emits a non-terminal progress event (id=10) and closes prematurely.
    let first_stream: neondojo::facade::JobEventStream =
        Box::pin(futures_util::stream::iter([JobEvent {
            id: 10,
            job_id,
            event: "progress".into(),
            data: serde_json::json!({"status": "running", "progress": 35}),
            created_at: Utc::now(),
        }]));
    // Stream 2 stays open until we send a terminal event so we can observe re-attachment.
    let (stream2_tx, stream2_rx) = mpsc::unbounded_channel();
    let second_stream: neondojo::facade::JobEventStream = Box::pin(futures_util::stream::unfold(
        stream2_rx,
        |mut rx| async move { Some((rx.recv().await?, rx)) },
    ));

    let backend = MockJobWatchBackend::new(
        vec![
            Ok(running_job.clone()),    // initial get_job on watcher #1
            Ok(reconciled_job.clone()), // reconciliation get_job after premature EOF
            Ok(reconciled_job.clone()), // initial get_job on watcher #2
            Ok(completed_job.clone()),  // refresh get_job on terminal event in watcher #2
        ],
        vec![Ok(first_stream), Ok(second_stream)],
    );

    let entity = cx.update(|cx| {
        let entity = cx.new(MatchAnalysisJobEntity::new);
        entity.update(cx, |jobs, cx| {
            jobs.test_watch_backend = Some(backend.clone());
            jobs.remaining
                .entry(job_id)
                .or_default()
                .sync_from_server(&AnalysisRemainingTime {
                    job_id,
                    status: "running".into(),
                    state: RemainingTimeState::Estimated,
                    basis: Some(RemainingTimeBasis::Observed),
                    remaining_ms: Some(20_000.0),
                    total_moves: 60,
                    completed_moves: 15,
                    timed_moves: 15,
                    measured_elapsed_ms: 5_000.0,
                    current_game_elapsed_ms: 0.0,
                    sampled_at: Utc::now(),
                    attempt: 1,
                });
            jobs.ensure_countdown_ticker_for_test(cx);
            jobs.track_match_job(match_id, running_job.clone(), cx);
        });
        entity
    });

    // Wait for stream 1 EOF -> watch_tasks removed -> get_job reconciliation applied (progress=55)
    // -> bounded backoff timer pending.
    pump_until(cx, |cx| {
        let jobs = entity.read(cx);
        !jobs.has_watch_task(job_id)
            && jobs.has_reconcile_task(job_id)
            && jobs
                .active_match_jobs
                .get(&job_id)
                .is_some_and(|j| j.progress == 55)
    })
    .await;

    assert_eq!(
        backend.watch_calls.lock().unwrap().as_slice(),
        &[(job_id, 0)]
    );

    // Advance clock past bounded backoff so watcher #2 re-attaches with after=10.
    cx.executor().advance_clock(watch_reconnect_backoff(1));

    pump_until(cx, |cx| {
        backend.watch_calls.lock().unwrap().len() == 2 && entity.read(cx).has_watch_task(job_id)
    })
    .await;

    assert_eq!(
        backend.watch_calls.lock().unwrap().as_slice(),
        &[(job_id, 0), (job_id, 10)]
    );

    // Send terminal event on stream 2 and verify clean completion.
    stream2_tx
        .send(JobEvent {
            id: 11,
            job_id,
            event: "completed".into(),
            data: serde_json::json!({"status": "completed", "progress": 100, "completed_games": 1, "total_games": 1}),
            created_at: Utc::now(),
        })
        .unwrap();
    drop(stream2_tx);

    pump_until(cx, |cx| {
        let jobs = entity.read(cx);
        jobs.active_job_count() == 0 && !jobs.has_watch_task(job_id) && !jobs.has_countdown_task()
    })
    .await;

    // Part 2: watch_job_events returns Err and reconciliation get_job returns 404 ->
    // active state cleared and countdown_task stopped.
    let mut missing_job = sample_job(Uuid::new_v4(), "running", None, None);
    missing_job.kind = "match".into();
    missing_job.position_uuid = None;
    missing_job.match_uuid = Some(match_id);
    let missing_id = missing_job.id;

    let backend_404 = MockJobWatchBackend::new(
        vec![Ok(missing_job.clone()), Err(DomainError::missing())],
        vec![Err(DomainError::unavailable("stream failed"))],
    );

    cx.update(|cx| {
        entity.update(cx, |jobs, cx| {
            jobs.test_watch_backend = Some(backend_404.clone());
            jobs.remaining
                .entry(missing_id)
                .or_default()
                .sync_from_server(&AnalysisRemainingTime {
                    job_id: missing_id,
                    status: "running".into(),
                    state: RemainingTimeState::Estimated,
                    basis: Some(RemainingTimeBasis::Observed),
                    remaining_ms: Some(9_000.0),
                    total_moves: 30,
                    completed_moves: 10,
                    timed_moves: 10,
                    measured_elapsed_ms: 3_000.0,
                    current_game_elapsed_ms: 0.0,
                    sampled_at: Utc::now(),
                    attempt: 1,
                });
            jobs.ensure_countdown_ticker_for_test(cx);
            assert!(jobs.has_countdown_task());
            jobs.track_match_job(match_id, missing_job.clone(), cx);
        });
    });

    pump_until(cx, |cx| {
        let jobs = entity.read(cx);
        !jobs.has_watch_task(missing_id)
            && !jobs.has_reconcile_task(missing_id)
            && !jobs.active_match_jobs.contains_key(&missing_id)
            && jobs.remaining.is_empty()
            && !jobs.has_countdown_task()
    })
    .await;
}

#[gpui_kit::test]
fn job_errors_format_in_german_via_domain_error_catalog(cx: &mut TestAppContext) {
    use super::jobs::format_job_error;
    use neondojo::{
        configuration::ConfigurationIssue,
        domain_error::{DomainError, ErrorKind},
    };
    use neondojo_i18n::Locale;

    init_headless_test_env(cx);

    let mut err = DomainError::new(
        ErrorKind::UnprocessableEntity,
        "Some settings are unavailable on this computer",
    );
    err.body.code = Some("unavailable_resources".into());
    err.body.issues = Some(vec![ConfigurationIssue {
        path: "analysis.engine".into(),
        code: "engine_unavailable".into(),
        message: "NeonGammon is unavailable at the requested depth".into(),
        engine: None,
    }]);

    cx.update(|cx| crate::i18n::set_locale(Locale::De, cx));
    let locale = cx.update(|cx| crate::i18n::current_locale(cx));
    assert_eq!(locale, Locale::De);

    let de = format_job_error(locale, &err);
    let en = format_job_error(Locale::En, &err);
    assert!(
        de.contains("Einige dieser Einstellungen sind auf diesem Computer nicht verfügbar."),
        "expected German base message, got: {de}"
    );
    assert!(
        de.contains("Die Engine ist nicht verfügbar."),
        "expected German issue message, got: {de}"
    );
    assert_ne!(de, en);
    assert_ne!(de, err.to_string());
}

#[gpui_kit::test]
fn statistics_marks_an_analysis_with_unevaluated_decisions_as_partial(cx: &mut TestAppContext) {
    use neondojo::analysis_statistics::catalog::{CatalogAnalysisSummary, MatchAnalysisStatistics};
    use neondojo::model::PlayerAnalysisSummary;
    use neondojo_i18n::Locale;

    init_headless_test_env(cx);
    let (window, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();

    // Every game and checker move is analysed; a dead-cube double and its
    // answer are not, one decision per player.
    let statistics = |unavailable: i32| MatchAnalysisStatistics {
        needs_cube_rule_reanalysis: false,
        analysis_id: Some("job:1".into()),
        error_breakdown: None,
        summary: Some(CatalogAnalysisSummary {
            engine: "TachiAI (BGBlitz 3.4.2, v6_192_nf)".into(),
            plies: Some(3),
            recorded_depth: Some("3-ply".into()),
            total_games: 2,
            completed_games: 2,
            total_moves: 7,
            analyzed_moves: 7,
            players: [0, 1].map(|player| PlayerAnalysisSummary {
                player,
                cube_decisions: 3,
                unavailable,
                ..Default::default()
            }),
            performance_rating: None,
        }),
        games: vec![],
    };

    cx.update_window(window, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(Uuid::new_v4());
            ws.select_detail_tab(AnalysisDetailTab::Statistics, window, cx);
            ws.statistics = Some(statistics(0));
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("analysis-stats-partial-coverage").is_none());

        entity.update(cx, |ws, cx| {
            ws.statistics = Some(statistics(1));
            cx.notify();
        });
        window.render_frame(cx);
        let badge = window.find("analysis-stats-partial-coverage");
        assert!(badge.visible());
        assert_eq!(
            badge.label(),
            Some("Partial coverage · 2 decisions not evaluated")
        );

        crate::i18n::set_locale(Locale::De, cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("analysis-stats-partial-coverage").label(),
            Some("Teilweise Abdeckung · 2 Entscheidungen nicht bewertet")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn statistics_renders_partial_coverage_em_dash_breakdown_and_comparison_without_summary(
    cx: &mut TestAppContext,
) {
    use neondojo::analysis_statistics::catalog::{CatalogAnalysisSummary, MatchAnalysisStatistics};
    use neondojo::model::PlayerAnalysisSummary;
    use neondojo_i18n::Locale;

    init_headless_test_env(cx);
    let (window, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .unwrap();

    let match_id = Uuid::new_v4();
    let comparable_entry = |idx: usize| AnalysisCatalogEntry {
        id: format!("job:{idx}"),
        source: "native".into(),
        scope: "match".into(),
        engine: "GNUbg".into(),
        depth: Some(format!("{idx}-ply")),
        game_no: None,
        position_id: None,
        created_at: Utc::now(),
        status: "completed".into(),
        complete: true,
        checker_count: 10,
        cube_count: 2,
        job: None,
    };

    cx.update_window(window, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.catalog_items = vec![comparable_entry(1), comparable_entry(2)];
            ws.select_detail_tab(AnalysisDetailTab::Statistics, window, cx);
            ws.statistics = Some(MatchAnalysisStatistics {
                needs_cube_rule_reanalysis: false,
                analysis_id: Some("job:1".into()),
                error_breakdown: None,
                summary: Some(CatalogAnalysisSummary {
                    engine: "GNUbg".into(),
                    plies: Some(2),
                    recorded_depth: Some("2-ply".into()),
                    total_games: 3,
                    completed_games: 1,
                    total_moves: 30,
                    analyzed_moves: 12,
                    players: [
                        PlayerAnalysisSummary {
                            player: 0,
                            doubtful: 2,
                            bad: 1,
                            blunder: 1,
                            very_bad: 0,
                            ..Default::default()
                        },
                        PlayerAnalysisSummary {
                            player: 1,
                            doubtful: 1,
                            bad: 2,
                            blunder: 0,
                            very_bad: 1,
                            ..Default::default()
                        },
                    ],
                    performance_rating: None,
                }),
                games: vec![],
            });
            cx.notify();
        });
        window.render_frame(cx);

        // Partial coverage badge/caption in English.
        let badge = window.find("analysis-stats-partial-coverage");
        assert!(badge.visible());
        let en_label = badge.label().unwrap_or("");
        assert!(
            en_label.contains("Partial coverage")
                && en_label.contains("1 of 3 games fully analyzed")
                && en_label.contains("12 of 30 checker moves analyzed"),
            "unexpected EN partial coverage caption: {en_label}"
        );

        // Checker/Cube grade cells render em dash ("—") when error_breakdown is None.
        for player in [0, 1] {
            for severity in ["doubtful", "bad", "blunder", "very_bad"] {
                let checker_id = gpui_kit::SharedString::from(format!(
                    "stats-grade-{player}-{severity}-checker"
                ));
                let cube_id =
                    gpui_kit::SharedString::from(format!("stats-grade-{player}-{severity}-cube"));
                assert_eq!(window.find(checker_id).value(), Some("—"));
                assert_eq!(window.find(cube_id).value(), Some("—"));
            }
        }
        assert!(window.find("analysis-match-comparison").visible());

        // Partial coverage badge/caption switches to German live.
        crate::i18n::set_locale(Locale::De, cx);
        window.render_frame(cx);
        let de_badge = window.find("analysis-stats-partial-coverage");
        let de_label = de_badge.label().unwrap_or("");
        assert!(
            de_label.contains("Teilweise Abdeckung")
                && de_label.contains("1 von 3 Spielen vollständig analysiert")
                && de_label.contains("12 von 30 Checkerzügen analysiert"),
            "unexpected DE partial coverage caption: {de_label}"
        );

        // Comparison still renders when stats.summary is None and >= 2 comparable entries exist.
        entity.update(cx, |ws, cx| {
            ws.statistics = Some(MatchAnalysisStatistics {
                needs_cube_rule_reanalysis: false,
                analysis_id: Some("job:1".into()),
                summary: None,
                games: vec![],
                error_breakdown: None,
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("analysis-stats-empty").visible());
        assert!(window.find("analysis-match-comparison").visible());
    })
    .unwrap();
}

#[test]
fn dice_heatmap_normalization_is_symmetric_monotonic_and_floored() {
    use super::candidates::{dice_heatmap_half_span, dice_heatmap_intensity};

    // Flat distribution uses the minimum floor so tiny noise stays near neutral.
    let flat = DiceDistributionSnapshot {
        engine: "gnubg".into(),
        plies: 2,
        mean_equity: 0.125,
        rolls: vec![super::state::DiceRollEntry {
            dice: [6, 1],
            weight: 2,
            probability: 2.0 / 36.0,
            best: Candidate {
                rank: 1,
                notation: "13/7 8/7".into(),
                path: None,
                equity: 0.130,
                probabilities: vec![0.5, 0.1, 0.0, 0.5, 0.1, 0.0],
                plies: Some(2),
            },
        }],
    };
    let flat_span = dice_heatmap_half_span(&flat);
    assert!((flat_span - 0.05).abs() < 1e-9);
    assert!(dice_heatmap_intensity(0.130, 0.125, flat_span) < 0.25);

    // Skewed distribution takes the largest absolute deviation symmetrically.
    let mut skewed = flat;
    skewed.rolls[0].best.equity = 0.525; // +0.400 above mean
    skewed.rolls.push(super::state::DiceRollEntry {
        dice: [2, 1],
        weight: 2,
        probability: 2.0 / 36.0,
        best: Candidate {
            rank: 1,
            notation: "6/5 24/22".into(),
            path: None,
            equity: 0.025, // -0.100 below mean
            probabilities: vec![0.5, 0.1, 0.0, 0.5, 0.1, 0.0],
            plies: Some(2),
        },
    });
    let span = dice_heatmap_half_span(&skewed);
    assert!((span - 0.40).abs() < 1e-9);

    // Zero delta maps to neutral 0.0; symmetric deltas have opposite intensities.
    assert_eq!(dice_heatmap_intensity(0.125, 0.125, span), 0.0);
    assert_eq!(dice_heatmap_intensity(f64::NAN, 0.125, span), 0.0);
    let pos_small = dice_heatmap_intensity(0.225, 0.125, span);
    let neg_small = dice_heatmap_intensity(0.025, 0.125, span);
    assert!((pos_small + neg_small).abs() < 1e-6);

    // Strict monotonicity across equity values.
    let neg_max = dice_heatmap_intensity(-0.275, 0.125, span);
    let pos_max = dice_heatmap_intensity(0.525, 0.125, span);
    assert!((neg_max + 1.0).abs() < 1e-6);
    assert!((pos_max - 1.0).abs() < 1e-6);
    assert!(neg_max < neg_small && neg_small < 0.0 && 0.0 < pos_small && pos_small < pos_max);
}

#[gpui_kit::test]
async fn library_changes_close_a_deleted_match_and_refresh_an_edited_one(cx: &mut TestAppContext) {
    use crate::events::ChangedMatches;
    use neondojo::domain_error::DomainError;

    init_headless_test_env(cx);
    cx.update(|cx| cx.background_executor().allow_parking());
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let match_id = Uuid::new_v4();
    let summary = move |white: &str| MatchSummary {
        id: match_id,
        manual_position: false,
        source_available: true,
        filename: "analysis.xg".into(),
        format: "xg".into(),
        white: white.into(),
        black: "Bob".into(),
        match_length: 5,
        position_count: 1,
        created_at: Utc::now(),
    };
    let opened = summary("Alice");
    workspace.update(cx, |ws, cx| {
        ws.welcome_mode = false;
        ws.match_id = Some(match_id);
        ws.match_summary = Some(opened);
        // Imports and changes to other matches leave the open match alone.
        ws.on_library_changed(&ChangedMatches::None, cx);
        ws.on_library_changed(&ChangedMatches::Some(vec![Uuid::new_v4()]), cx);
        assert_eq!(ws.match_id, Some(match_id));
    });
    let observe = |result: Result<
        (MatchSummary, Option<neondojo::databases::DatabaseMatch>),
        DomainError,
    >,
                   cx: &mut TestAppContext| {
        cx.update_window(window, |_, _, cx| {
            workspace.update(cx, |ws, cx| {
                let read = TokioBridge::spawn_read(cx, async move { result });
                ws.observe_library_change(match_id, read, cx)
            })
        })
        .unwrap()
    };

    // An edited match stays open with its new summary.
    observe(Ok((summary("Alicia"), None)), cx).await;
    workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.match_id, Some(match_id));
        assert!(!ws.welcome_mode);
        assert_eq!(ws.match_summary.as_ref().unwrap().white, "Alicia");
    });

    // A reply for a match that has since been replaced is ignored.
    let stale = observe(Err(DomainError::missing()), cx);
    workspace.update(cx, |ws, _| ws.match_epoch = ws.match_epoch.wrapping_add(1));
    stale.await;
    workspace.read_with(cx, |ws, _| assert_eq!(ws.match_id, Some(match_id)));

    // A deleted match closes and Analysis returns to the start view.
    observe(Err(DomainError::missing()), cx).await;
    workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.match_id, None);
        assert!(ws.match_summary.is_none());
        assert!(ws.welcome_mode);
    });
}

#[test]
fn dice_volatility_and_extremes_weight_doubles_once_and_skip_flat_positions() {
    use super::candidates::{dice_equity_extremes, dice_equity_std_dev};

    let make_entry = |dice: [i32; 2], weight: i32, equity: f64| super::state::DiceRollEntry {
        dice,
        weight,
        probability: f64::from(weight) / 36.0,
        best: Candidate {
            rank: 1,
            notation: "13/7 8/7".into(),
            path: None,
            equity,
            probabilities: vec![0.5, 0.1, 0.0, 0.5, 0.1, 0.0],
            plies: Some(2),
        },
    };

    // Flat distribution: zero volatility and no distinct extremes.
    let flat = DiceDistributionSnapshot {
        engine: "gnubg".into(),
        plies: 2,
        mean_equity: -0.5,
        rolls: vec![make_entry([6, 6], 1, -0.5), make_entry([6, 1], 2, -0.5)],
    };
    assert_eq!(dice_equity_std_dev(&flat), Some(0.0));
    assert!(dice_equity_extremes(&flat).is_none());

    // Weighted volatility: weight 1 at +0.6 and weight 2 at -0.3 -> mean = 0.0,
    // variance = (1*0.36 + 2*0.09) / 3 = 0.18 -> std_dev = sqrt(0.18).
    let weighted = DiceDistributionSnapshot {
        engine: "gnubg".into(),
        plies: 2,
        mean_equity: 0.0,
        rolls: vec![make_entry([6, 6], 1, 0.6), make_entry([2, 1], 2, -0.3)],
    };
    let sigma = dice_equity_std_dev(&weighted).unwrap();
    assert!((sigma - 0.18_f64.sqrt()).abs() < 1e-9);
    let (worst, best) = dice_equity_extremes(&weighted).unwrap();
    assert_eq!(worst.dice, [2, 1]);
    assert_eq!(best.dice, [6, 6]);
}

#[gpui_kit::test]
async fn failed_match_loads_offer_a_retry_and_close_missing_matches(cx: &mut TestAppContext) {
    use super::{AnalysisTarget, MatchLoadFailure};
    use crate::local_state::WorkspaceSelection;
    use neondojo::domain_error::DomainError;

    init_headless_test_env(cx);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let match_id = Uuid::new_v4();
    let position_id = Uuid::new_v4();
    let summary = MatchSummary {
        id: match_id,
        manual_position: false,
        source_available: true,
        filename: "analysis.xg".into(),
        format: "xg".into(),
        white: "Alice".into(),
        black: "Bob".into(),
        match_length: 5,
        position_count: 1,
        created_at: Utc::now(),
    };
    let open = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.open_match(match_id, Some(2), Some(position_id), None, window, cx);
                ws.match_epoch
            })
        })
        .unwrap()
    };
    let apply = |epoch: u64,
                 result: Result<(MatchSummary, Vec<MatchGame>), DomainError>,
                 cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.apply_match_load(
                    match_id,
                    epoch,
                    result,
                    (Some(2), Some(AnalysisTarget::Checker(position_id))),
                    window,
                    cx,
                )
            })
        })
        .unwrap()
    };

    // A failed read keeps the match selected with its error and target.
    let epoch = open(cx);
    assert!(!apply(
        epoch,
        Err(DomainError::unavailable("Database offline")),
        cx
    ));
    workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.match_id, Some(match_id));
        assert!(!ws.welcome_mode);
        assert_eq!(
            ws.match_load_failure,
            Some(MatchLoadFailure {
                message: "Database offline".into(),
                game_no: Some(2),
                target: Some(AnalysisTarget::Checker(position_id)),
            })
        );
    });

    // Reopening the match starts a new load instead of keeping the error.
    let reopened = open(cx);
    assert_ne!(reopened, epoch);
    workspace.read_with(cx, |ws, _| assert!(ws.match_load_failure.is_none()));

    // A reply for the earlier load is ignored.
    assert!(!apply(epoch, Err(DomainError::unavailable("late")), cx));
    workspace.read_with(cx, |ws, _| assert!(ws.match_load_failure.is_none()));

    // A successful read clears the error and opens the match.
    apply(reopened, Err(DomainError::unavailable("again")), cx);
    let retried = cx
        .update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.retry_match_load(window, cx);
                ws.match_epoch
            })
        })
        .unwrap();
    assert!(apply(retried, Ok((summary, Vec::new())), cx));
    workspace.read_with(cx, |ws, _| {
        assert!(ws.match_load_failure.is_none());
        assert_eq!(ws.match_summary.as_ref().map(|m| m.id), Some(match_id));
    });

    // A missing match closes, returns to the start view and forgets the
    // saved selection.
    let epoch = cx
        .update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.match_summary = None;
                ws.open_match(match_id, Some(2), Some(position_id), None, window, cx);
                ws.match_epoch
            })
        })
        .unwrap();
    cx.update(|cx| {
        gpui_kit::BorrowAppContext::update_global::<LocalUiState, _>(cx, |state, _| {
            state.workspace_selection = Some(WorkspaceSelection {
                match_id,
                game_no: 2,
                position_id: Some(position_id),
                ply: None,
                decision_no: None,
            });
        })
    });
    assert!(!apply(epoch, Err(DomainError::missing()), cx));
    workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.match_id, None);
        assert!(ws.welcome_mode);
        assert!(ws.match_load_failure.is_none());
    });
    cx.update(|cx| assert!(cx.global::<LocalUiState>().workspace_selection.is_none()));
}

#[gpui_kit::test]
async fn library_note_opens_the_recorded_cube_board_without_an_evaluation(cx: &mut TestAppContext) {
    check_library_note_opens_recorded_take(cx, "WC2014.gnubg.sgf", false);
}

#[gpui_kit::test]
async fn library_note_opens_the_recorded_cube_board_with_its_imported_evaluation(
    cx: &mut TestAppContext,
) {
    check_library_note_opens_recorded_take(cx, "WC2014.xg", true);
}

fn check_library_note_opens_recorded_take(
    cx: &mut TestAppContext,
    fixture: &str,
    has_review: bool,
) {
    use crate::app_context::DesktopAppContext;
    use crate::shell::{AppShell, WorkspaceId};
    use gpui_kit::BorrowAppContext;
    use neondojo::{
        annotations::SearchQuery,
        runtime::{CoreConfig, CoreRuntime},
    };
    use std::{
        path::Path,
        sync::Arc,
        time::{Duration, Instant},
    };

    init_headless_test_env(cx);
    cx.update(|cx| cx.background_executor().allow_parking());
    let dir = tempdir().unwrap();
    let handle = cx.update(|cx| TokioBridge::handle(cx));
    let comment = "Check this recorded take";
    let (rt, take, hit) = handle.block_on(async {
        let config = CoreConfig::on_library(dir.path().join("library.sqlite3"));
        let rt = Arc::new(CoreRuntime::start(config).await.unwrap());
        let facade = rt.facade();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../backend/tests/fixtures")
            .join(fixture);
        let imported = facade.import_match_path(&path, None).await.unwrap();
        let take = facade
            .get_move_catalog(imported.r#match.id, 9)
            .await
            .unwrap()
            .items
            .into_iter()
            .find(|mv| mv.move_no == 18 && mv.notation == "Take")
            .expect("recorded game 9 Take");
        facade
            .save_annotations(
                AnnotationKind::Move,
                take.id,
                AnnotationUpdate {
                    tags: Vec::new(),
                    comment: comment.into(),
                    expected_version: 0,
                },
            )
            .await
            .unwrap();
        let hit = facade
            .search_annotations(SearchQuery {
                q: Some(comment.into()),
                ..Default::default()
            })
            .await
            .unwrap()
            .items
            .into_iter()
            .next()
            .expect("search finds the saved note");
        assert_eq!(hit.target_id, take.id);
        (rt, take, hit)
    });
    let (window, shell) = cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| {
            ctx.set_connected(rt.clone(), rt.facade());
        });
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AppShell::new(None, window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let library = shell.update(cx, |shell, cx| {
            shell.select_workspace(WorkspaceId::Library, window, cx);
            shell.library_workspace().unwrap()
        });
        library.update(cx, |ws, cx| ws.open_annotation_hit(hit, cx));
    })
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        let ready = shell.read_with(cx, |shell, cx| {
            shell.analysis_workspace().is_some_and(|analysis| {
                let ws = analysis.read(cx);
                ws.active_cube_decision().is_some() == has_review
                    && ws.comment_input.read(cx).value().as_ref() == comment
            })
        });
        if ready || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    shell.read_with(cx, |shell, cx| {
        let analysis = shell.analysis_workspace().expect("Analysis opened");
        let ws = analysis.read(cx);
        assert_eq!(
            ws.active_cube_decision().map(|review| review.move_id),
            has_review.then_some(Some(take.id))
        );
        let board = ws.board_view.read(cx).position();
        assert_eq!(board.board.as_slice(), take.board.as_slice());
        assert_eq!(board.gnubg_match_id, take.gnubg_match_id);
        assert_eq!(ws.current_note_target_key().unwrap().target_id, take.id);
        assert_eq!(ws.current_game_no, Some(take.game_no));
        assert_eq!(ws.active_tab, AnalysisDetailTab::Notes);
        assert_eq!(ws.comment_input.read(cx).value().as_ref(), comment);
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let heading = window.find("analysis-board-heading");
        let heading = heading.label().unwrap();
        assert!(heading.contains(" · Game 9, move "), "{heading}");
        // Without an evaluation the heading is the only place that names the action.
        assert_eq!(heading.contains(" · Take · "), !has_review, "{heading}");
        assert_eq!(heading.contains(": take or pass?"), has_review, "{heading}");
        window.click("analysis-tab-review", cx);
        window.render_frame(cx);
        let headline = window.find("answer-headline");
        let headline = headline.label().unwrap();
        assert_eq!(headline == "Not evaluated", !has_review, "{headline}");
        // The way back to the play is the same with and without an evaluation.
        window.click("answer-checker-move", cx);
        window.render_frame(cx);
        assert!(window.try_find("answer-checker-move").is_none());
    })
    .unwrap();
    cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
    });
    handle.block_on(crate::app_context::shutdown_core_runtime(rt));
}

#[gpui_kit::test]
async fn stale_catalog_selection_reloads_checker_and_cube_rows_from_the_fallback(
    cx: &mut TestAppContext,
) {
    use crate::app_context::DesktopAppContext;
    use gpui_kit::BorrowAppContext;
    use neondojo::move_assessments::MoveAssessmentQuery;
    use neondojo::runtime::{CoreConfig, CoreRuntime};
    use std::{
        path::Path,
        sync::Arc,
        time::{Duration, Instant},
    };

    init_headless_test_env(cx);
    cx.update(|cx| cx.background_executor().allow_parking());
    let dir = tempdir().unwrap();
    let handle = cx.update(|cx| TokioBridge::handle(cx));
    let (rt, summary, game, position) = handle.block_on(async {
        let config = CoreConfig::on_library(dir.path().join("library.sqlite3"));
        let rt = Arc::new(CoreRuntime::start(config).await.unwrap());
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../backend/tests/fixtures/WC2014.xg");
        let imported = rt.facade().import_match_path(&path, None).await.unwrap();
        let game = rt
            .facade()
            .get_move_catalog(imported.r#match.id, 1)
            .await
            .unwrap();
        let marks = rt
            .facade()
            .get_move_assessments(
                imported.r#match.id,
                MoveAssessmentQuery {
                    game_no: 1,
                    analysis_id: None,
                },
            )
            .await
            .unwrap();
        let position_id = marks
            .items
            .first()
            .expect("evaluated checker move")
            .position_id;
        assert!(
            game.items
                .iter()
                .any(|m| m.position_uuid == Some(position_id))
        );
        let position = rt.facade().get_position(position_id).await.unwrap();
        (rt, imported.r#match, game, position)
    });
    let (window, workspace) = cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| {
            ctx.set_connected(rt.clone(), rt.facade())
        });
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| AnalysisWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let match_id = summary.id;
    let game_id = game.game_id;
    let position_id = position.id;
    let move_count = game.items.len();
    let fallback = format!("imported:{match_id}");
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.match_id = Some(match_id);
            ws.welcome_mode = false;
            ws.match_summary = Some(summary);
            ws.current_game_no = Some(1);
            ws.current_game_id = Some(game_id);
            *ws.positions = vec![position];
            *ws.source_moves = game.items;
            ws.active_target = Some(ActiveBoardTarget::Checker { position_id });
            ws.catalog_initialized = true;
            let vanished = format!("job:{}", Uuid::new_v4());
            ws.catalog_selected_id = Some(vanished.clone());
            ws.select_displayed_analysis(Some(vanished), window, cx);
        });
    })
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if workspace.read_with(cx, |ws, _| {
            ws.catalog_selected_id.is_none()
                && ws
                    .catalog_selected
                    .as_ref()
                    .is_some_and(|row| row.id == fallback)
                && !ws.assessments.is_empty()
                && ws.assessments.values().all(|row| row.imported)
                && !ws.cube_decisions.is_empty()
                && ws
                    .cube_decisions
                    .iter()
                    .all(|row| matches!(row.source, AssessmentSource::Imported))
        }) {
            break;
        }
        if Instant::now() >= deadline {
            workspace.read_with(cx, |ws, _| {
                panic!(
                    "wanted {fallback}, selected {:?}, assessments {}, cube rows {}",
                    ws.catalog_selected.as_ref().map(|row| &row.id),
                    ws.assessments.len(),
                    ws.cube_decisions.len(),
                )
            });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.current_game_id, Some(game_id));
        assert_eq!(ws.source_moves.len(), move_count);
        assert_eq!(ws.active_position().map(|p| p.id), Some(position_id));
        assert!(ws.assessments.contains_key(&position_id));
    });
    cx.update(|cx| {
        cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
    });
    handle.block_on(crate::app_context::shutdown_core_runtime(rt));
}

/// A failed catalog write reports its error. A conflict or a missing entry also
/// reloads the stale catalog; a result for a match no longer open is ignored.
#[gpui_kit::test]
fn failed_catalog_writes_are_reported_and_stale_catalogs_reload(cx: &mut TestAppContext) {
    use crate::events::WorkspaceEvent;
    use neondojo::domain_error::ErrorKind;
    use std::sync::{Arc, Mutex};

    init_headless_test_env(cx);
    let notices: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let ws = cx.new(|cx| AnalysisWorkspace::new(window, cx));
            cx.subscribe(&ws, move |_, event: &WorkspaceEvent, _| {
                // The workspace's own start-up reads can post other notices.
                if let WorkspaceEvent::ShowNotice(notice) = event
                    && notice.id == "delete-analysis-err"
                {
                    seen.lock().unwrap().push(notice.id.to_string());
                }
            })
            .detach();
            ws
        })
        .unwrap()
    });
    let open = Uuid::new_v4();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.match_id = Some(open);
            let epoch = ws.catalog_epoch;
            ws.catalog_write_failed(
                open,
                "select-analysis-err",
                Ok(DomainError::invalid("deleted selection")),
                window,
                cx,
            );
            assert_ne!(ws.catalog_epoch, epoch);
        })
    })
    .unwrap();
    let cases = [
        (
            open,
            Ok(DomainError::conflict("revision changed")),
            true,
            true,
        ),
        (
            open,
            Ok(DomainError::new(ErrorKind::NotFound, "gone")),
            true,
            true,
        ),
        (
            open,
            Ok(DomainError::new(ErrorKind::Internal, "db down")),
            true,
            false,
        ),
        (
            open,
            Err(crate::tokio_bridge::TaskInterrupted::for_test()),
            true,
            false,
        ),
        (
            Uuid::new_v4(),
            Ok(DomainError::conflict("other match")),
            false,
            false,
        ),
    ];
    for (match_id, failure, reported, reloaded) in cases {
        notices.lock().unwrap().clear();
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.match_id = Some(open);
                let epoch = ws.catalog_epoch;
                ws.catalog_write_failed(match_id, "delete-analysis-err", failure, window, cx);
                assert_eq!(ws.catalog_epoch != epoch, reloaded, "catalog reload");
            });
        })
        .unwrap();
        cx.run_until_parked();
        let ids = notices.lock().unwrap().clone();
        assert_eq!(
            ids == ["delete-analysis-err"],
            reported,
            "error notice: {ids:?}"
        );
    }
}

#[test]
fn compare_keeps_both_tachiai_modes_and_puretd_separate() {
    use super::candidate_data::{
        CheckerCandidate, build_candidate_compare_rows, comparison_options,
    };
    use super::state::CompareEngineSlot;
    use neondojo::analysis_catalog::AnalysisCatalogEntry;

    let match_id = Uuid::new_v4();
    let pos = sample_position(match_id, 1, 1);
    let make_entry = |id: &str, source: &str, engine: &str| AnalysisCatalogEntry {
        id: id.into(),
        source: source.into(),
        engine: engine.into(),
        depth: Some("2-ply".into()),
        scope: "match".into(),
        status: "completed".into(),
        complete: true,
        game_no: None,
        position_id: None,
        checker_count: 10,
        cube_count: 2,
        created_at: Utc::now(),
        job: None,
    };
    let catalog = vec![
        make_entry("xg-1", "imported", "eXtreme Gammon 2.19"),
        make_entry("gnubg-1", "native", "GNU Backgammon 1.08"),
        make_entry("ng-1", "native", "NeonGammon 5.0.0"),
        make_entry("tachiai-1", "native", "TachiAI 0.2.0"),
        make_entry("enhanced-1", "native", "TachiAI Enhanced (BGBlitz)"),
        make_entry("puretd-1", "native", "PureTD 0.1.4"),
    ];
    for (slot, expected_id) in [
        (CompareEngineSlot::Xg, "xg-1"),
        (CompareEngineSlot::Gnubg, "gnubg-1"),
        (CompareEngineSlot::NeonGammon, "ng-1"),
        (CompareEngineSlot::Tachiai, "tachiai-1"),
        (CompareEngineSlot::TachiaiEnhanced, "enhanced-1"),
        (CompareEngineSlot::Puretd, "puretd-1"),
    ] {
        let opts = comparison_options(&catalog, None, &pos, slot);
        assert_eq!(opts.len(), 1, "expected 1 option for {slot:?}");
        assert_eq!(opts[0].id, expected_id);
    }

    let mk = |eq: f64| {
        [CheckerCandidate::native(
            &Candidate {
                rank: 1,
                notation: "8/5 6/5".into(),
                path: None,
                equity: eq,
                probabilities: vec![],
                plies: Some(2),
            },
            "cubeful",
        )]
    };
    let xg = mk(0.200);
    let gnu = mk(0.195);
    let ng = mk(0.202);
    let tachi = mk(0.210);
    let ptd = mk(0.180);
    let rows = build_candidate_compare_rows(&pos, [&xg, &gnu, &ng, &tachi, &tachi, &ptd], None);
    assert_eq!(rows.len(), 1);
    assert!((rows[0].delta(CompareEngineSlot::Tachiai as usize).unwrap() - 0.010).abs() < 1e-6);
    assert!((rows[0].delta(CompareEngineSlot::Puretd as usize).unwrap() + 0.020).abs() < 1e-6);
}

#[test]
fn move_history_player_filter_filters_checker_and_cube_rows() {
    let match_id = Uuid::new_v4();
    let mut pos_w = sample_position(match_id, 1, 1);
    pos_w.player = 0;
    let mut pos_b = sample_position(match_id, 1, 2);
    pos_b.player = 1;
    let positions = vec![pos_w, pos_b];
    let all = build_interleaved_move_rows(&positions, &[], &HashMap::new(), &[], None);
    assert_eq!(all.len(), 2);
    let white = build_interleaved_move_rows(&positions, &[], &HashMap::new(), &[], Some(0));
    assert_eq!(white.len(), 1);
    let black = build_interleaved_move_rows(&positions, &[], &HashMap::new(), &[], Some(1));
    assert_eq!(black.len(), 1);
}

#[gpui_kit::test]
async fn pre_double_cube_does_not_double_displayed_cube_and_option_number_keys_switch_tabs(
    cx: &mut gpui_kit::TestAppContext,
) {
    init_headless_test_env(cx);

    let (window, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
        })
        .expect("open wave1 analysis test window");

    let match_id = Uuid::new_v4();
    let pos1 = sample_position(match_id, 1, 1);
    let pos2 = sample_position(match_id, 1, 2);
    let make_cube = |id: &str, dno: i32, played: &str| ReviewDecision {
        imported_rollout_id: None,
        id: id.into(),
        position_uuid: None,
        move_id: Some(Uuid::new_v4()),
        review_position: Some(pos1.clone()),
        next_checker_no: None,
        game_no: 1,
        decision: Decision {
            decision_no: dno,
            checker_no: None,
            kind: "cube".into(),
            player: 0,
            played: played.into(),
            best: "double".into(),
            played_equity: Some(0.10),
            best_equity: Some(0.185),
            equity_loss: 0.085,
            severity: "blunder".into(),
            dice: None,
            evaluation_status: "evaluated".into(),
            checker_candidates: vec![],
            cube_evaluation: None,
        },
        source: AssessmentSource::Native,
        engine: "NeonGammon 5.0.0".into(),
        depth: Some("2-ply".into()),
        depth_plies: Some(2),
        job_id: None,
    };

    let cube_offer = make_cube("cube-1", 1, "double");
    let cube_take = make_cube("cube-2", 2, "take");

    cx.update_window(window, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(match_id);
            ws.match_summary = Some(MatchSummary {
                id: match_id,
                manual_position: false,
                source_available: true,
                filename: "wave1.xg".into(),
                format: "xg".into(),
                white: "Alice".into(),
                black: "Bob".into(),
                match_length: 7,
                position_count: 2,
                created_at: Utc::now(),
            });
            ws.games = vec![MatchGame {
                cube_enabled: Some(true),
                result: None,
                game_no: 1,
                position_count: 2,
                white_score: 0,
                black_score: 0,
                crawford: false,
            }];
            ws.current_game_no = Some(1);
            *ws.positions = vec![pos1.clone(), pos2.clone()];
            *ws.cube_decisions = vec![cube_offer.clone(), cube_take.clone()];
            ws.select_cube_decision("cube-1".into(), 1, None, window, cx);
            ws.focus_handle.focus(window, cx);
        });
        window.render_frame(cx);

        // Pre-double offer ("double") must NOT set cube_offer_pending on BoardView.
        assert!(
            !entity.read(cx).board_view.read(cx).cube_offer_pending(),
            "pre-double offer should display pre-offer cube value"
        );

        // The answer to the double.
        entity.update(cx, |ws, cx| {
            ws.select_cube_decision("cube-2".into(), 2, None, window, cx)
        });
        window.render_frame(cx);
        assert!(
            entity.read(cx).board_view.read(cx).cube_offer_pending(),
            "take/drop response must display pending offered cube"
        );

        // Tab shortcuts ⌥1..3 switch Analysis detail tabs cleanly.
        window.press("alt-2", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).active_tab, AnalysisDetailTab::Statistics);
        window.press("alt-3", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).active_tab, AnalysisDetailTab::Notes);
        window.press("alt-1", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).active_tab, AnalysisDetailTab::Review);

        // Select checker position 0 and verify left/right step decisions rather than hijacking
        // board view mode, while `v` / `[` / `]` control Before/Arrows/After.
        entity.update(cx, |ws, cx| {
            ws.select_checker_position(pos1.id, window, cx);
            ws.preview.mode = BoardViewMode::Arrows;
            cx.notify();
        });
        window.render_frame(cx);
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(
            entity.read(cx).active_target,
            Some(ActiveBoardTarget::Checker {
                position_id: pos2.id
            })
        );
        // Selecting a new move resets board view mode to Before; `v`/`[`/`]` cycle modes directly.
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::Before);

        window.press("v", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::Arrows);
        window.press("v", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::After);
        window.press("[", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::Before);
        window.press("]", cx);
        window.render_frame(cx);
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::After);
    })
    .unwrap();
}

#[test]
fn percentile_includes_ties_forced_passes_and_all_ordered_rolls() {
    use super::candidates::weighted_percentile;
    let mut snapshot = DiceDistributionSnapshot::from(sample_distribution(0.));
    assert_eq!(weighted_percentile(&snapshot, 0.), Some(6. / 36.));
    snapshot.rolls[1].best.notation = "pass".into();
    snapshot.rolls[1].best.equity = 0.;
    assert_eq!(weighted_percentile(&snapshot, 0.), Some(8. / 36.));
    assert_eq!(weighted_percentile(&snapshot, 1.), Some(1.));
    snapshot.rolls[1].dice = [1, 1];
    assert_eq!(weighted_percentile(&snapshot, 0.), None);
    snapshot.rolls.pop();
    assert_eq!(weighted_percentile(&snapshot, 0.), None);
}

#[test]
fn blind_choices_are_unique_legal_boards_and_equivalent_routes_agree() {
    use super::{candidate_data::board_key, session::legal_plays};
    let mut pos = sample_position(Uuid::new_v4(), 1, 1);
    pos.dice = vec![5, 1];
    assert_eq!(board_key(&pos, "24/23 23/18"), board_key(&pos, "24/18"));
    for player in [0, 1] {
        pos.player = player;
        for dice in [[5, 1], [4, 4]] {
            pos.dice = dice.to_vec();
            let choices = legal_plays(&pos);
            assert!(!choices.is_empty());
            let mut seen = std::collections::HashSet::new();
            for (play, board) in choices {
                assert!(seen.insert(board));
                assert_eq!(board_key(&pos, &play), format!("board:{board:?}"));
            }
        }
    }
}

#[test]
fn transient_hover_and_final_use_the_same_route_without_losing_selection() {
    use super::{board_pane::BoardPreviewState, candidate_data::CandidatePreview};
    let pos = sample_position(Uuid::new_v4(), 1, 1);
    let mut preview = BoardPreviewState {
        mode: BoardViewMode::After,
        candidate: Some(CandidatePreview::move_only("8/5 6/5".into())),
        hover_candidate: Some("13/10 6/5".into()),
        ..Default::default()
    };
    assert_eq!(preview.effective_candidate().unwrap().route, "13/10 6/5");
    let hovered = preview.final_board(&pos).unwrap();
    preview.hover_candidate = None;
    assert_eq!(preview.effective_candidate().unwrap().route, "8/5 6/5");
    assert_ne!(preview.final_board(&pos).unwrap(), hovered);
    preview.mode = BoardViewMode::Before;
    assert!(preview.final_board(&pos).is_none());
}

#[gpui_kit::test]
async fn sorted_candidates_blind_choices_and_pins_keep_the_source(cx: &mut TestAppContext) {
    use gpui_kit::{Bounds, WindowBounds, px, size};
    init_headless_test_env(cx);
    let (window, entity) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1440.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |w, cx| cx.new(|cx| AnalysisWorkspace::new(w, cx)),
            )
        })
        .unwrap();
    let mid = Uuid::new_v4();
    let mut pos = sample_position(mid, 1, 1);
    pos.gnubg_match_id =
        neondojo_rules::backgammon::ids::match_id(7, [0, 0], 1, 3, false, false, 0, [3, 1]);
    let plays = super::session::legal_plays(&pos);
    let last = plays.last().unwrap().0.clone();
    let candidates = plays
        .into_iter()
        .enumerate()
        .map(|(i, (notation, _))| Candidate {
            rank: i as i32 + 1,
            notation,
            path: None,
            equity: 0.25 - i as f64 / 100.0,
            probabilities: vec![0.5, 0.12, 0.01, 0.5, 0.10, 0.01],
            plies: Some(2),
        })
        .collect();
    cx.update_window(window, |_, window, cx| {
        entity.update(cx, |ws, cx| {
            ws.welcome_mode = false;
            ws.match_id = Some(mid);
            ws.match_summary = Some(MatchSummary {
                id: mid,
                manual_position: false,
                source_available: true,
                filename: "review.sgf".into(),
                format: "sgf".into(),
                white: "Alice".into(),
                black: "Bob".into(),
                match_length: 7,
                position_count: 1,
                created_at: Utc::now(),
            });
            ws.current_game_no = Some(1);
            ws.games = vec![MatchGame {
                cube_enabled: Some(true),
                result: None,
                game_no: 1,
                position_count: 1,
                white_score: 0,
                black_score: 0,
                crawford: false,
            }];
            *ws.positions = vec![pos.clone()];
            ws.select_checker_position(pos.id, window, cx);
            ws.position_result = Some(SelectedPositionAnalysis {
                analysis_id: "job:test".into(),
                position_id: pos.id,
                engine: "GNUbg".into(),
                depth: Some("2-ply".into()),
                native_checker_equity_kind: Some(
                    neondojo::analysis_catalog::NativeCheckerEquityKind::Cubeful,
                ),
                records: vec![],
                decision: None,
                analysis: Some(Analysis {
                    engine: "GNUbg".into(),
                    cube_enabled: Some(true),
                    plies: 2,
                    candidates,
                }),
            });
            crate::ui::table::update_preferences("analysis-candidate-table", cx, |prefs| {
                prefs.sort = Some(crate::local_state::TableSort::new("0", true));
            });
            cx.notify();
        });
        window.render_frame(cx);
        window.click("answer-all-moves", cx);
        window.render_frame(cx);
        for (index, (term, scale)) in [
            ("Equivalent Money Game", "cube"),
            ("Match Winning Chance", "percentage point"),
        ]
        .into_iter()
        .enumerate()
        {
            let control = window.within("candidates-unit-toggle").find(index);
            let help = control
                .description()
                .expect("unit toggle explains the scale");
            assert!(help.contains(term) && help.contains(scale), "{help}");
        }
        entity.update(cx, |ws, cx| ws.step_candidate_preview(1, cx));
        window.render_frame(cx);
        assert_eq!(
            entity.read(cx).preview.candidate.as_ref().unwrap().route,
            last
        );
        window.click("pin-A", cx);
        window.render_frame(cx);
        window.click("variations-open", cx);
        window.render_frame(cx);
        assert!(window.find("analysis-variations").visible());
        window.click("return-analysis", cx);
        window.render_frame(cx);
        choose_in_match_menu(window, "Test yourself", cx);
        assert!(window.find("analysis-blind").visible());
        assert_eq!(entity.read(cx).preview.mode, BoardViewMode::Before);
        // Every play has a name of its own, from the highest point down.
        let choices = entity.read(cx).session.choices.clone();
        let names: Vec<_> = choices.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(
            names.iter().collect::<std::collections::HashSet<_>>().len(),
            names.len(),
            "{names:?}"
        );
        assert!(names[0].starts_with("24/"), "{names:?}");
        assert_eq!(window.find("attempt-0").label(), Some(names[0]));
        window.click("attempt-0", cx);
        window.render_frame(cx);
        let ws = entity.read(cx);
        assert!(!ws.session.testing);
        assert_eq!(ws.selected_checker_decision(), Some(pos.id));
        assert_eq!(ws.active_position().unwrap().board, pos.board);
        assert!(window.find("analysis-own-choice").visible());
        assert!(window.find("answer-headline").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn failed_catalog_and_card_suggestion_loads_show_an_error(cx: &mut TestAppContext) {
    use crate::events::WorkspaceEvent;
    use std::{cell::RefCell, rc::Rc};

    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    let (window, workspace) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        crate::app_context::connect_interrupted_test_backend(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let ws = cx.new(|cx| AnalysisWorkspace::new(window, cx));
            cx.subscribe(&ws, move |_, event: &WorkspaceEvent, cx| {
                if let WorkspaceEvent::ShowNotice(notice) = event
                    && ["catalog-load", "card-suggestions-load"].contains(&notice.id.as_ref())
                {
                    seen.borrow_mut()
                        .push((notice.id.to_string(), notice.message.resolve(cx)));
                }
            })
            .detach();
            ws
        })
        .unwrap()
    });
    cx.run_until_parked();
    notices.borrow_mut().clear();
    let open = Uuid::new_v4();
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.match_id = Some(open);
            ws.selected_deck_id = Some(Uuid::new_v4());
            // The older of two catalog reads is out of date and stays silent.
            ws.refresh_catalog(open, None, window, cx);
            ws.refresh_catalog(open, None, window, cx);
            ws.refresh_card_suggestions(cx);
            assert!(ws.catalog_loading && ws.card_suggestions_loading);
        });
    })
    .unwrap();
    cx.run_until_parked();
    workspace.read_with(cx, |ws, _| {
        assert!(!ws.catalog_loading && !ws.card_suggestions_loading);
    });
    let mut notices = notices.take();
    notices.sort();
    let message = neondojo_i18n::I18n::t(neondojo_i18n::Locale::En, "app", "error.taskInterrupted");
    assert_eq!(
        notices,
        [
            ("card-suggestions-load".to_string(), message.into()),
            ("catalog-load".to_string(), message.into()),
        ]
    );
}

/// Switching analyses refills the same number of marks for the same positions.
/// The move list must follow even when no frame was drawn in between.
#[gpui_kit::test]
fn move_list_follows_a_switched_analysis_without_a_render_in_between(cx: &mut TestAppContext) {
    let (_window, workspace) = open_analysis_with_position(cx);
    workspace.update(cx, |ws, _| {
        let position_id = ws.positions[0].id;
        let mark = |severity| super::state::MoveAssessmentSnapshot {
            severity,
            equity_loss: 0.1,
            imported: true,
            engine: "XG".into(),
            depth: None,
        };
        let shown = |ws: &AnalysisWorkspace| match &ws.interleaved_rows()[..] {
            [InterleavedMoveRow::Checker { assessment, .. }] => {
                assessment.as_ref().map(|a| a.severity)
            }
            rows => panic!("expected one checker row, got {}", rows.len()),
        };
        for severity in [MoveSeverity::Blunder, MoveSeverity::None] {
            *ws.assessments = [(position_id, mark(severity))].into();
            assert_eq!(shown(ws), Some(severity));
        }
        // Rows are still shared while nothing changes.
        let rows = ws.interleaved_rows();
        assert!(std::rc::Rc::ptr_eq(&rows, &ws.interleaved_rows()));
    });
}

#[gpui_kit::test]
fn an_interrupted_analysis_job_call_is_explained_in_german(cx: &mut TestAppContext) {
    let jobs = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        crate::i18n::set_locale(neondojo_i18n::Locale::De, cx);
        crate::app_context::connect_interrupted_test_backend(cx);
        cx.new(super::jobs::MatchAnalysisJobEntity::new)
    });
    cx.run_until_parked();
    let job = Uuid::new_v4();
    jobs.update(cx, |jobs, cx| jobs.cancel_job(job, cx));
    cx.run_until_parked();
    jobs.read_with(cx, |jobs, _| {
        assert_eq!(
            jobs.last_error.as_deref(),
            Some("Der Vorgang wurde unterbrochen. Versuche es erneut.")
        );
        assert!(jobs.cancelling_jobs.is_empty());
    });
}

/// An analysed match in a disposable library, open in game 1 with everything loaded.
struct ImportedMatch {
    _dir: tempfile::TempDir,
    handle: tokio::runtime::Handle,
    rt: std::sync::Arc<neondojo::runtime::CoreRuntime>,
    match_id: Uuid,
    window: gpui_kit::AnyWindowHandle,
    workspace: gpui_kit::Entity<AnalysisWorkspace>,
}

impl ImportedMatch {
    /// The XG file with its recorded evaluations.
    fn open(cx: &mut TestAppContext) -> Self {
        let this = Self::open_file("WC2014.xg", cx);
        this.settle(cx, |ws| {
            ws.position_result.is_some() && !ws.cube_decisions.is_empty()
        });
        this
    }

    fn open_file(file: &str, cx: &mut TestAppContext) -> Self {
        use crate::app_context::DesktopAppContext;
        use gpui_kit::BorrowAppContext;
        use neondojo::runtime::{CoreConfig, CoreRuntime};
        use std::{path::Path, sync::Arc};

        init_headless_test_env(cx);
        cx.update(|cx| cx.background_executor().allow_parking());
        let dir = tempdir().unwrap();
        let handle = cx.update(|cx| TokioBridge::handle(cx));
        let (rt, match_id) = handle.block_on(async {
            let config = CoreConfig::on_library(dir.path().join("library.sqlite3"));
            let rt = Arc::new(CoreRuntime::start(config).await.unwrap());
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../backend/tests/fixtures")
                .join(file);
            let imported = rt.facade().import_match_path(&path, None).await.unwrap();
            (rt, imported.r#match.id)
        });
        let (window, workspace) = cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| {
                ctx.set_connected(rt.clone(), rt.facade())
            });
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| AnalysisWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let this = Self {
            _dir: dir,
            handle,
            rt,
            match_id,
            window,
            workspace,
        };
        this.update(cx, |ws, window, cx| {
            ws.open_match(match_id, Some(1), None, None, window, cx);
        });
        this
    }

    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        update: impl FnOnce(
            &mut AnalysisWorkspace,
            &mut gpui_kit::Window,
            &mut gpui_kit::Context<AnalysisWorkspace>,
        ) -> R,
    ) -> R {
        cx.update_window(self.window, |_, window, cx| {
            self.workspace.update(cx, |ws, cx| update(ws, window, cx))
        })
        .unwrap()
    }

    fn settle(&self, cx: &mut TestAppContext, ready: impl Fn(&AnalysisWorkspace) -> bool) {
        use std::time::{Duration, Instant};
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            cx.run_until_parked();
            if self.workspace.read_with(cx, |ws, _| {
                !ws.loading_game
                    && !ws.start_pending
                    && ws.queued_navigation.is_none()
                    && ws.mistakes.coverage != MistakeCoverage::Loading
                    && !ws.catalog_loading
                    && !ws.position_result_loading
                    && !ws.opening_book_loading
                    && ready(ws)
            }) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the workspace did not finish loading"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn close(self, cx: &mut TestAppContext) {
        use crate::app_context::DesktopAppContext;
        use gpui_kit::BorrowAppContext;
        cx.update(|cx| {
            cx.update_global::<DesktopAppContext, _>(|ctx, _| ctx.take_runtime_for_shutdown())
        });
        self.handle
            .block_on(crate::app_context::shutdown_core_runtime(self.rt));
    }
}

/// The list of all moves has to show the play that E or a game change selects.
#[gpui_kit::test]
async fn the_move_list_scrolls_to_the_play_selected_elsewhere(cx: &mut TestAppContext) {
    use super::state::InterleavedMoveRow;

    // The selected row, or for a skipped double the play it belongs to.
    fn assert_row_visible(open: &ImportedMatch, cx: &mut TestAppContext, what: &str) -> usize {
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let ws = open.workspace.read(cx);
            let rows = ws.interleaved_rows();
            let target = ws.active_target.clone();
            let play = ws.active_checker_position_id();
            let row = rows
                .iter()
                .position(|row| row.is_selected(target.as_ref()))
                .or_else(|| {
                    rows.iter().position(|row| {
                        matches!(row, InterleavedMoveRow::Checker { position, .. } if Some(position.id) == play)
                    })
                })
                .unwrap_or_else(|| panic!("{what}: no row for {target:?}"));
            let id = match &rows[row] {
                InterleavedMoveRow::Checker { position, .. } => format!("move-row-{}", position.id),
                _ => format!("cube-row-{row}"),
            };
            assert!(
                window.try_find(id).is_some_and(|row| row.visible()),
                "{what}: row {row} is outside the visible part of the list"
            );
            row
        })
        .unwrap()
    }

    let open = ImportedMatch::open(cx);
    let errors = open.workspace.read_with(cx, |ws, _| ws.mistakes.rows.len());
    assert!(errors > 5);
    open.update(cx, |ws, _, _| ws.mistakes.all_moves = true);
    let (mut far_down, mut recorded_cube, mut skipped_double) = (false, false, false);
    for step in 0..errors {
        if far_down && recorded_cube && skipped_double {
            break;
        }
        open.update(cx, |ws, window, cx| ws.step_mistake(true, window, cx));
        open.settle(cx, |ws| ws.active_target.is_some());
        far_down |= assert_row_visible(&open, cx, &format!("error {step}")) > 20;
        open.workspace.read_with(cx, |ws, _| {
            if let Some(cube) = ws.active_cube_decision() {
                let skipped = cube.decision.played == "no double";
                skipped_double |= skipped;
                recorded_cube |= !skipped;
            }
        });
    }
    assert!(far_down, "the errors reach far enough down the list");
    assert!(recorded_cube, "the errors include a recorded cube action");
    assert!(skipped_double, "the errors include a skipped double");

    // Another game starts with its first play, wherever the list was before.
    let (long_game, other_game) = open.workspace.read_with(cx, |ws, _| {
        let long = ws.games.iter().max_by_key(|game| game.position_count);
        let long = long.unwrap().game_no;
        let other = ws.games.iter().find(|game| game.game_no != long);
        (long, other.unwrap().game_no)
    });
    open.update(cx, |ws, window, cx| {
        ws.select_game(long_game, None, window, cx);
    });
    open.settle(cx, |ws| ws.position_result.is_some());
    open.update(cx, |ws, window, cx| {
        let last = ws.positions.last().unwrap().id;
        ws.select_checker_position(last, window, cx);
    });
    assert!(assert_row_visible(&open, cx, "last play") > 20);
    open.update(cx, |ws, window, cx| {
        ws.select_game(other_game, None, window, cx)
    });
    open.settle(cx, |ws| ws.position_result.is_some());
    assert_eq!(assert_row_visible(&open, cx, "first play"), 0);
    open.close(cx);
}

/// The list of mistakes follows the decision on screen, but not against the user.
#[gpui_kit::test]
async fn the_mistake_list_scrolls_to_the_decision_that_is_opened(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let ids = open.workspace.read_with(cx, |ws, _| {
        let rows = ws.listed_mistakes();
        rows.iter()
            .map(|row| format!("mistake-{}", row.review.id))
            .collect::<Vec<_>>()
    });
    let visible = |cx: &mut TestAppContext, id: &str| {
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window
                .try_find(id.to_owned())
                .is_some_and(|row| row.visible())
        })
        .unwrap()
    };
    // From a play without a mistake, back goes to the end of the list.
    open.update(cx, |ws, window, cx| {
        let listed: Vec<_> = ws
            .mistakes
            .rows
            .iter()
            .filter_map(|row| row.review.position_uuid)
            .collect();
        let play = ws.positions.iter().find(|pos| !listed.contains(&pos.id));
        let play = play.unwrap().id;
        ws.select_checker_position(play, window, cx);
    });
    open.settle(cx, |_| true);
    assert!(visible(cx, &ids[0]) && !visible(cx, ids.last().unwrap()));
    open.update(cx, |ws, window, cx| ws.step_mistake(false, window, cx));
    open.settle(cx, |_| true);
    assert!(visible(cx, ids.last().unwrap()) && !visible(cx, &ids[0]));
    // A row that is scrolled under the order buttons does not take their click.
    let shown = open
        .workspace
        .read_with(cx, |ws, _| ws.active_target.clone());
    cx.update_window(open.window, |_, window, cx| {
        let pane = "analysis-move-history-pane";
        for _ in 0..8 {
            let up = gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(7.));
            window.scroll(pane, gpui_kit::ScrollDelta::Pixels(up), cx);
            window.render_frame(cx);
            for (index, order) in [(1usize, MistakeOrder::Play), (0, MistakeOrder::Cost)] {
                window.within("analysis-mistake-order").click(index, cx);
                window.render_frame(cx);
                assert_eq!(open.workspace.read(cx).mistakes.order, order);
            }
        }
    })
    .unwrap();
    open.settle(cx, |ws| ws.active_target == shown);
    // Scrolled away by hand, the list stays there.
    cx.update_window(open.window, |_, window, cx| {
        window.scroll(
            "analysis-move-history-pane",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(9000.))),
            cx,
        );
    })
    .unwrap();
    assert!(visible(cx, &ids[0]));
    open.close(cx);
}

/// The cube decisions belong to the game on screen, and only the list of mistakes covers
/// the whole match.
#[gpui_kit::test]
async fn the_cube_decisions_follow_to_the_game_that_is_opened(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let games = |cx: &mut TestAppContext| {
        open.workspace.read_with(cx, |ws, _| {
            ws.cube_decisions
                .iter()
                .map(|row| row.game_no)
                .collect::<std::collections::BTreeSet<_>>()
        })
    };
    assert_eq!(games(cx), [1].into());
    let last = open.workspace.read_with(cx, |ws, _| {
        ws.cube_decisions.last().unwrap().decision.decision_no
    });
    open.update(cx, |ws, window, cx| ws.select_game(2, None, window, cx));
    open.settle(cx, |ws| ws.current_game_no == Some(2));
    assert_eq!(games(cx), [2].into());

    // A link opens a decision of another game by its number.
    open.update(cx, |ws, window, cx| {
        ws.open_match(open.match_id, Some(1), None, Some(last), window, cx)
    });
    open.settle(cx, |ws| ws.active_cube_decision().is_some());
    assert_eq!(games(cx), [1].into());
    open.workspace.read_with(cx, |ws, _| {
        let review = ws.active_cube_decision().unwrap();
        assert_eq!((review.game_no, review.decision.decision_no), (1, last));
    });
    open.close(cx);
}

/// A cube decision returns to its checker position. **All moves** must then list that
/// position's candidates, also when it draws before they are loaded.
#[gpui_kit::test]
async fn cube_decisions_load_the_candidates_of_the_checker_position_they_return_to(
    cx: &mut TestAppContext,
) {
    use super::extract_candidates;

    let open = ImportedMatch::open(cx);
    let settle = |cx: &mut TestAppContext, ready: &dyn Fn(&AnalysisWorkspace) -> bool| {
        open.settle(cx, ready)
    };
    let (handle, rt, match_id) = (&open.handle, &open.rt, open.match_id);
    let (window, workspace) = (open.window, open.workspace.clone());

    // Positions with different candidate lists, in game order.
    let expected = |id: Uuid, player: i32| {
        let result = handle
            .block_on(rt.facade().get_position_analysis_result(id, None))
            .unwrap()
            .unwrap();
        let mut routes: Vec<_> = extract_candidates(&result, player, None)
            .iter()
            .map(|candidate| candidate.preview().to_owned())
            .collect();
        routes.sort();
        routes
    };
    let mut plays: Vec<(Uuid, Vec<String>)> = Vec::new();
    for (id, player) in workspace.read_with(cx, |ws, _| {
        ws.positions
            .iter()
            .map(|pos| (pos.id, pos.player))
            .collect::<Vec<_>>()
    }) {
        let routes = expected(id, player);
        if routes.len() > 1 && plays.iter().all(|(_, seen)| *seen != routes) {
            plays.push((id, routes));
        }
        if plays.len() == 3 {
            break;
        }
    }
    let [first, reviewed, recorded] = plays.try_into().expect("three evaluated plays");

    let shown = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.show_review(ReviewView::AllMoves, window, cx)
            });
            window.render_frame(cx);
            let mut routes = workspace.read(cx).candidate_panel.routes();
            routes.sort();
            routes
        })
        .unwrap()
    };
    let review = workspace.read_with(cx, |ws, _| ws.cube_decisions[0].clone());
    for (target, (position_id, routes)) in [
        (
            ActiveBoardTarget::Cube {
                review_id: review.id.clone(),
                decision_no: review.decision.decision_no,
                return_position_id: Some(reviewed.0),
            },
            &reviewed,
        ),
        (
            ActiveBoardTarget::RecordedCube {
                move_id: Uuid::new_v4(),
                return_position_id: Some(recorded.0),
            },
            &recorded,
        ),
    ] {
        let position_id = *position_id;
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.select_checker_position(first.0, window, cx);
            });
        })
        .unwrap();
        settle(cx, &|ws| ws.position_result.is_some());
        assert_eq!(shown(cx), first.1);

        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.select_history_target(target, window, cx);
                assert_eq!(ws.active_checker_position_id(), Some(position_id));
                ws.select_checker_position(position_id, window, cx);
            });
        })
        .unwrap();
        assert_eq!(
            shown(cx),
            Vec::<String>::new(),
            "no candidates before the position's own result is loaded"
        );
        settle(cx, &|ws| ws.position_result.is_some());
        assert_eq!(shown(cx), *routes, "after returning to the play");
    }

    // Continue analysis and the list of mistakes open a decision by its number, without
    // naming the play it belongs to. A double returns to the play before it, a skipped
    // double to its own play.
    let (double, skipped) = workspace.read_with(cx, |ws, _| {
        let find = |played: &str| {
            ws.cube_decisions
                .iter()
                .rfind(|cube| cube.game_no == 1 && cube.decision.played == played)
                .cloned()
                .unwrap_or_else(|| panic!("no {played} in game 1"))
        };
        (find("double"), find("no double"))
    });
    let before_double = workspace.read_with(cx, |ws, _| {
        let index = ws
            .source_moves
            .iter()
            .position(|mv| Some(mv.id) == double.move_id)
            .unwrap();
        ws.source_moves[index - 1].position_uuid.unwrap()
    });
    let after_skipped = skipped.review_position.as_ref().unwrap().id;
    for (cube, position_id) in [(&double, before_double), (&skipped, after_skipped)] {
        let played = &cube.decision.played;
        cx.update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.select_checker_position(first.0, window, cx);
                let decision_no = Some(cube.decision.decision_no);
                ws.open_match(match_id, Some(1), None, decision_no, window, cx);
                assert_eq!(ws.active_checker_position_id(), Some(first.0), "{played}");
            });
        })
        .unwrap();
        settle(cx, &|ws| {
            ws.active_cube_decision()
                .is_some_and(|row| row.id == cube.id)
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                workspace.read(cx).active_checker_position_id(),
                Some(position_id),
                "{played}"
            );
            window.click("answer-checker-move", cx);
            window.render_frame(cx);
            let ws = workspace.read(cx);
            assert_eq!(ws.active_tab, AnalysisDetailTab::Review, "{played}");
            assert!(
                matches!(ws.active_target, Some(ActiveBoardTarget::Checker { position_id: id }) if id == position_id),
                "{played}"
            );
        })
        .unwrap();
        settle(cx, &|ws| ws.position_result.is_some());
    }
    open.close(cx);
}

/// Dice equity must not keep the dice of the play selected before a cube decision, and
/// has to start the missing calculation once it is shown again.
#[gpui_kit::test]
fn cube_decisions_replace_the_dice_of_the_play_selected_before(cx: &mut TestAppContext) {
    let (window, workspace) = open_analysis_with_position(cx);
    let dice = ReviewView::Engine(EngineView::Dice);
    cx.update_window(window, |_, window, cx| {
        workspace.update(cx, |ws, cx| {
            let first = ws.active_checker_position_id().unwrap();
            let next = sample_position(ws.match_id.unwrap(), 1, 2);
            let next_id = next.id;
            ws.positions.push(next);
            let engine = ws.calculation_engine(cx);
            ws.show_review(dice, window, cx);
            ws.dice_state
                .on_failed(first, engine, "dice of the first play");

            ws.select_cube_decision("review".into(), 3, Some(next_id), window, cx);
            assert_eq!(ws.review_view, ReviewView::Reasons);
            assert!(matches!(ws.dice_state, DiceTabState::Idle));

            for play in [next_id, first] {
                ws.select_checker_position(play, window, cx);
                assert!(matches!(ws.dice_state, DiceTabState::Idle));
                ws.show_review(dice, window, cx);
                assert!(
                    matches!(
                        ws.dice_state,
                        DiceTabState::Submitting { position_id, .. } if position_id == play
                    ),
                    "{:?}",
                    ws.dice_state
                );
            }
        });
    })
    .unwrap();
}

/// The decision not to double has no row of its own. The play it belongs to links to it,
/// and it leads back to that play.
#[gpui_kit::test]
async fn a_play_links_to_the_cube_decision_before_its_roll(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let click = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
            window.render_frame(cx);
        })
        .unwrap();
        open.settle(cx, |_| true);
    };
    let link = |cx: &mut TestAppContext| {
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("answer-cube-before-roll").is_some()
        })
        .unwrap()
    };
    let (with, without) = open.workspace.read_with(cx, |ws, _| {
        let skipped = |pos: &Position| {
            let mv = ws
                .source_moves
                .iter()
                .find(|mv| mv.position_uuid == Some(pos.id))
                .unwrap();
            ws.cube_decisions
                .iter()
                .find(|row| row.move_id == Some(mv.id))
                .cloned()
        };
        let with = ws
            .positions
            .iter()
            .find_map(|pos| Some((pos.clone(), skipped(pos)?)))
            .expect("a skipped double");
        let without = ws.positions.iter().find(|pos| skipped(pos).is_none());
        (with, without.expect("a play without the cube").id)
    });
    let (play, review) = with;
    assert_eq!(review.decision.played, "no double");

    open.update(cx, |ws, window, cx| {
        ws.select_checker_position(without, window, cx)
    });
    open.settle(cx, |ws| ws.position_result.is_some());
    assert!(!link(cx), "the player could not double");
    open.update(cx, |ws, window, cx| {
        ws.select_checker_position(play.id, window, cx)
    });
    open.settle(cx, |ws| ws.position_result.is_some());
    assert!(link(cx));

    click("answer-cube-before-roll", cx);
    open.workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.active_cube_decision().unwrap().id, review.id);
        assert_eq!(ws.active_tab, AnalysisDetailTab::Review);
    });
    assert!(!link(cx), "this is the decision itself");

    // Another tab leaves the decision as it is.
    for tab in ["analysis-tab-statistics", "analysis-tab-review"] {
        click(tab, cx);
        open.workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.active_cube_decision().unwrap().id, review.id, "{tab}");
        });
    }
    click("answer-checker-move", cx);
    open.settle(cx, |ws| ws.position_result.is_some());
    open.workspace.read_with(cx, |ws, cx| {
        assert_eq!(ws.selected_checker_decision(), Some(play.id));
        assert_eq!(
            ws.board_view.read(cx).position().board.as_slice(),
            play.board.as_slice()
        );
        assert_eq!(ws.position_result.as_ref().unwrap().position_id, play.id);
    });
    open.close(cx);
}

/// Without an evaluation the mistakes are unknown, not zero.
#[gpui_kit::test]
async fn an_unanalyzed_match_offers_an_analysis_instead_of_no_mistakes(cx: &mut TestAppContext) {
    use neondojo_i18n::Locale;

    let open = ImportedMatch::open_file("WC2014.mat", cx);
    open.settle(cx, |ws| !ws.positions.is_empty());
    let shown = |locale: Locale, cx: &mut TestAppContext| {
        cx.update_window(open.window, |_, window, cx| {
            crate::i18n::set_locale(locale, cx);
            open.workspace.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
            assert!(window.try_find("analysis-mistake-count").is_none());
            let action = ["analysis-analyze-mistakes", "analysis-retry-mistakes"]
                .into_iter()
                .find_map(|id| window.try_find(id))
                .map(|button| button.label().unwrap().to_owned());
            let reason = window.find("analysis-no-mistakes");
            // The only filled button. It says below what it starts.
            assert!(window.try_find("review-action").is_none());
            assert_eq!(
                window.try_find("analysis-next-analysis").is_some(),
                window.try_find("analysis-analyze-mistakes").is_some()
            );
            (reason.label().unwrap().to_owned(), action)
        })
        .unwrap()
    };
    open.workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.mistakes.coverage, MistakeCoverage::NotAnalyzed);
    });
    assert_eq!(
        shown(Locale::En, cx),
        ("Not analyzed".into(), Some("Analyze".into()))
    );
    assert_eq!(
        shown(Locale::De, cx),
        ("Nicht analysiert".into(), Some("Analysieren".into()))
    );
    for (coverage, reason, action) in [
        (MistakeCoverage::Loading, "Loading …", None),
        (
            MistakeCoverage::Failed,
            "Mistakes not loaded",
            Some("Retry"),
        ),
        (
            MistakeCoverage::Partial,
            "No mistakes found.",
            Some("Analyze"),
        ),
        (MistakeCoverage::Complete, "No mistakes found.", None),
    ] {
        open.update(cx, |ws, _, _| ws.mistakes.coverage = coverage);
        assert_eq!(
            shown(Locale::En, cx),
            (reason.to_owned(), action.map(str::to_owned)),
            "{coverage:?}"
        );
    }
    open.close(cx);
}

/// How much of the match the mistakes cover comes from the statistics of the analysis.
#[gpui_kit::test]
async fn an_incomplete_analysis_marks_the_number_of_mistakes(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    // The place in the list, and whether the list is marked as incomplete.
    let count = |cx: &mut TestAppContext| {
        cx.update_window(open.window, |_, window, cx| {
            crate::i18n::set_locale(neondojo_i18n::Locale::En, cx);
            open.workspace.update(cx, |_, cx| cx.notify());
            window.render_frame(cx);
            let count = window.find("analysis-mistake-count");
            let partial = window.try_find("analysis-mistakes-partial");
            let partial = partial.map(|mark| mark.label().unwrap().to_owned());
            (count.label().unwrap().to_owned(), partial)
        })
        .unwrap()
    };
    let (facade, match_id) = (open.rt.facade(), open.match_id);
    let mut statistics = open
        .handle
        .spawn(async move {
            facade
                .get_match_statistics(match_id, Default::default())
                .await
        })
        .await
        .unwrap()
        .unwrap();
    open.update(cx, |ws, window, cx| {
        let play = ws.mistakes.rows[0].clone();
        ws.open_mistake(&play, window, cx);
        ws.mistakes.coverage = MistakeCoverage::Complete;
    });
    open.settle(cx, |_| true);
    let total = open.workspace.read_with(cx, |ws, _| ws.mistakes.rows.len());
    let place = open.workspace.read_with(cx, |ws, _| {
        let rows = ws.listed_mistakes();
        rows.iter().position(|row| row.is_shown(ws)).unwrap() + 1
    });
    let place = format!("{place} of {total}");
    assert_eq!(count(cx), (place.clone(), None));
    open.update(cx, |ws, _, _| {
        ws.mistakes.coverage = MistakeCoverage::Partial;
    });
    assert_eq!(count(cx), (place, Some("Partial".into())));

    open.update(cx, |ws, _, _| {
        let games = ws.games.len() as i32;
        assert!(games > 1);
        let mut coverage = |total: i32, completed: i32, missing: i32| {
            let summary = statistics.summary.as_mut().unwrap();
            (summary.total_games, summary.completed_games) = (total, completed);
            summary.analyzed_moves = summary.total_moves - missing;
            ws.mistake_coverage(Some(&statistics))
        };
        assert_eq!(coverage(games, games, 0), MistakeCoverage::Complete);
        assert_eq!(coverage(games, games, 1), MistakeCoverage::Partial);
        assert_eq!(coverage(games, games - 1, 0), MistakeCoverage::Partial);
        assert_eq!(coverage(1, 1, 0), MistakeCoverage::Partial, "one game only");
        // Statistics that cannot be read leave the mistakes in place.
        assert_eq!(ws.mistake_coverage(None), MistakeCoverage::Partial);
        ws.mistakes.rows.clear();
        assert_eq!(ws.mistake_coverage(None), MistakeCoverage::Failed);
        statistics.summary = None;
        assert_eq!(
            ws.mistake_coverage(Some(&statistics)),
            MistakeCoverage::NotAnalyzed
        );

        // One calculated position says nothing about the doubles of a match with a
        // single play. A position set up by hand has no other decision.
        let analysis = ws.catalog_selected.as_mut().unwrap();
        analysis.position_id = Some(Uuid::new_v4());
        analysis.status = "completed".into();
        for (manual, coverage) in [
            (false, MistakeCoverage::Partial),
            (true, MistakeCoverage::Complete),
        ] {
            let summary = ws.match_summary.as_mut().unwrap();
            (summary.position_count, summary.manual_position) = (1, manual);
            assert_eq!(
                ws.mistake_coverage(Some(&statistics)),
                coverage,
                "set up by hand: {manual}"
            );
        }
    });
    open.close(cx);
}

/// What the list, the board and the panel on the right show, drawn in one frame.
fn shown_decision(open: &ImportedMatch, cx: &mut TestAppContext) -> (Option<i32>, Uuid, Uuid) {
    cx.update_window(open.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("analysis-three-pane-body").visible(),
            "the three areas stay on screen"
        );
        let ws = open.workspace.read(cx);
        let play = ws.active_checker_position_id().expect("a decision");
        let position = ws.active_position().expect("its position is loaded");
        let board = match ws.active_cube_decision() {
            Some(cube) => cube.review_position.as_ref().unwrap().board.clone(),
            None => position.board.clone(),
        };
        assert_eq!(
            ws.board_view.read(cx).position().board.as_slice(),
            board.as_slice(),
            "the board shows the selected decision"
        );
        let panel = ws.active_position_result().unwrap_or_else(|| {
            panic!(
                "the panel is empty: {:?}, reading {}, error {:?}",
                ws.active_target, ws.position_result_loading, ws.position_error
            )
        });
        (ws.current_game_no, play, panel.position_id)
    })
    .unwrap()
}

/// Sorted by cost, almost every mistake is in another game. Going there must never
/// empty the screen or mix two decisions.
#[gpui_kit::test]
async fn stepping_through_mistakes_changes_the_whole_screen_at_once(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let mut before = shown_decision(&open, cx);
    let mut games = std::collections::BTreeSet::new();
    for step in 0..12 {
        // Holding the key down asks for the next mistake before the last one was read.
        for _ in 0..=step % 3 {
            open.update(cx, |ws, window, cx| ws.step_mistake(true, window, cx));
        }
        // Whatever is on screen while the next mistake is read belongs together.
        loop {
            let shown = shown_decision(&open, cx);
            assert_eq!(shown.1, shown.2, "board and panel show the same decision");
            if !open.workspace.read_with(cx, |ws, _| ws.loading_game) {
                break;
            }
            assert!(
                shown == before || step % 3 > 0,
                "the previous decision stays until the next is read"
            );
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        open.settle(cx, |_| true);
        before = shown_decision(&open, cx);
        games.insert(before.0);
    }
    assert!(games.len() > 2, "{games:?}");
    open.close(cx);
}

/// The review counted 74 mistakes in the evaluations recorded in this file.
#[gpui_kit::test]
async fn the_e_key_reaches_every_mistake_once_in_both_orders(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    open.update(cx, |ws, window, cx| ws.focus_handle.focus(window, cx));
    let shown = |cx: &mut TestAppContext| {
        open.workspace.read_with(cx, |ws, _| {
            let rows = ws.listed_mistakes();
            let shown: Vec<_> = rows.iter().filter(|row| row.is_shown(ws)).collect();
            assert_eq!(shown.len(), 1, "one row stands for the decision on screen");
            shown[0].review.id.clone()
        })
    };
    let mut costs = Vec::new();
    for order in [MistakeOrder::Cost, MistakeOrder::Play] {
        let listed = open.update(cx, |ws, window, cx| {
            ws.mistakes.order = order;
            let rows = ws.listed_mistakes();
            ws.open_mistake(&rows[0], window, cx);
            let place = |row: &super::mistakes::Mistake| {
                (row.review.game_no, row.review.decision.decision_no)
            };
            match order {
                MistakeOrder::Cost => {
                    costs = rows
                        .iter()
                        .map(|row| row.review.decision.equity_loss)
                        .collect();
                    assert!(rows.windows(2).all(|pair| {
                        let [a, b] = [&pair[0], &pair[1]];
                        let (first, second) =
                            (a.review.decision.equity_loss, b.review.decision.equity_loss);
                        first > second || (first == second && place(a) <= place(b))
                    }));
                }
                MistakeOrder::Play => assert!(rows.is_sorted_by_key(|row| place(row))),
            }
            rows.iter()
                .map(|row| row.review.id.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(listed.len(), 74);
        open.settle(cx, |_| true);
        for (key, step) in [("e", 1), ("shift-e", listed.len() - 1)] {
            for turn in 0..=listed.len() {
                assert_eq!(
                    shown(cx),
                    listed[turn * step % listed.len()],
                    "{key} {turn}"
                );
                if turn < listed.len() {
                    cx.update_window(open.window, |_, window, cx| {
                        window.render_frame(cx);
                        window.press(key, cx);
                    })
                    .unwrap();
                    open.settle(cx, |_| true);
                }
            }
        }
    }
    assert!(costs.iter().all(|cost| *cost > 0.0));
    open.close(cx);
}

/// An analysis that continues keeps its entry, so only its job tells that there is more.
#[gpui_kit::test]
async fn a_finished_analysis_updates_the_list_without_emptying_it(cx: &mut TestAppContext) {
    use super::jobs::AnalysisJobEvent;

    let open = ImportedMatch::open(cx);
    let total = open.workspace.read_with(cx, |ws, _| ws.mistakes.rows.len());
    for status in ["completed", "failed"] {
        open.update(cx, |ws, window, cx| {
            ws.mistakes.rows.truncate(10);
            let event = AnalysisJobEvent::MatchJobUpdated {
                match_id: open.match_id,
                job: sample_job(Uuid::new_v4(), status, None, None),
            };
            ws.on_job_event(&ws.job_controller.clone(), &event, window, cx);
            assert_eq!(ws.mistakes.rows.len(), 10, "the list stays meanwhile");
        });
        open.settle(cx, |ws| ws.mistakes.rows.len() == total);
    }
    open.close(cx);
}

/// The control used last can go away with the decision it belonged to.
#[gpui_kit::test]
async fn the_keys_keep_working_when_the_focused_control_goes_away(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let press = |cx: &mut TestAppContext, key: &str| {
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
            window.render_frame(cx);
        })
        .unwrap();
        open.settle(cx, |_| true);
        cx.update_window(open.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
    };
    let shown = |cx: &mut TestAppContext| {
        open.workspace.read_with(cx, |ws, _| {
            ws.listed_mistakes().iter().position(|row| row.is_shown(ws))
        })
    };
    let number = "stats-grade-1-blunder-total";
    open.update(cx, |ws, window, cx| ws.focus_handle.focus(window, cx));
    for first in ["e", "alt-1"] {
        press(cx, "alt-2");
        open.settle(cx, |ws| ws.statistics.is_some());
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(number, cx);
            window.render_frame(cx);
        })
        .unwrap();
        press(cx, first);
        cx.update_window(open.window, |_, window, _| {
            assert!(
                window.try_find(number).is_none(),
                "{first} leaves Statistics"
            );
        })
        .unwrap();
        press(cx, "e");
        let before = shown(cx).unwrap();
        press(cx, "e");
        assert_eq!(shown(cx), Some(before + 1), "after {first}");
    }
    open.close(cx);
}

/// A match opens at its costliest mistake, but a link or the restored decision wins.
#[gpui_kit::test]
async fn a_match_starts_at_its_costliest_mistake(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let reopen = |target: Option<(i32, Option<Uuid>)>, cx: &mut TestAppContext| {
        open.update(cx, |ws, window, cx| {
            ws.invalidate_match(open.match_id, cx);
            ws.active_tab = AnalysisDetailTab::Review;
            let (game, position) = target.unzip();
            ws.open_match(open.match_id, game, position.flatten(), None, window, cx);
        });
        open.settle(cx, |ws| ws.active_target.is_some());
    };
    reopen(None, cx);
    let (game, play) = open.workspace.read_with(cx, |ws, _| {
        let rows = ws.listed_mistakes();
        assert!(rows[0].is_shown(ws));
        assert!(
            rows[1..]
                .iter()
                .all(|row| row.review.decision.equity_loss <= rows[0].review.decision.equity_loss)
        );
        let other = ws
            .games
            .iter()
            .map(|game| game.game_no)
            .find(|game| Some(*game) != ws.current_game_no)
            .unwrap();
        (other, ws.positions[0].id)
    });
    // A game alone opens at its first play.
    reopen(Some((game, None)), cx);
    let other_play = open.workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.current_game_no, Some(game));
        assert_eq!(ws.selected_checker_decision(), Some(ws.positions[0].id));
        ws.positions[3].id
    });
    assert_ne!(play, other_play);
    reopen(Some((game, Some(other_play))), cx);
    open.workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.selected_checker_decision(), Some(other_play));
    });
    open.close(cx);

    // Without an analysis it opens at the first play.
    let open = ImportedMatch::open_file("WC2014.mat", cx);
    open.update(cx, |ws, window, cx| {
        ws.invalidate_match(open.match_id, cx);
        ws.active_tab = AnalysisDetailTab::Statistics;
        ws.open_match(open.match_id, None, None, None, window, cx);
    });
    open.settle(cx, |ws| ws.active_target.is_some());
    open.workspace.read_with(cx, |ws, _| {
        assert_eq!(
            ws.current_game_no,
            ws.games.first().map(|game| game.game_no)
        );
        assert_eq!(ws.selected_checker_decision(), Some(ws.positions[0].id));
    });
    open.close(cx);
}

/// A number in Statistics shows the mistakes it counts, and a label that takes the limit
/// away again.
#[gpui_kit::test]
async fn a_number_in_statistics_narrows_the_list_until_its_label_is_removed(
    cx: &mut TestAppContext,
) {
    let open = ImportedMatch::open(cx);
    let draw = |cx: &mut TestAppContext,
                act: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        cx.update_window(open.window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
        open.settle(cx, |_| true);
    };
    let all = open.workspace.read_with(cx, |ws, _| ws.mistakes.rows.len());
    draw(cx, &|window, cx| {
        window.click("analysis-tab-statistics", cx)
    });
    open.settle(cx, |ws| ws.statistics.is_some());

    let (player, severity) = (1, MoveSeverity::Blunder);
    for (part, kind) in [
        ("total", None),
        ("checker", Some(MistakeKind::Checker)),
        ("cube", Some(MistakeKind::Cube)),
    ] {
        let id = format!("stats-grade-{player}-blunder-{part}");
        let before = open
            .workspace
            .read_with(cx, |ws, _| ws.active_target.clone());
        draw(cx, &|window, cx| {
            let number = window.find(id.clone());
            let counted: usize = number.value().unwrap().parse().unwrap();
            assert!(counted > 0, "{part}");
            window.click(id.clone(), cx);
            let ws = open.workspace.read(cx);
            assert_eq!(ws.listed_mistakes().len(), counted, "{part}");
            assert_eq!(ws.mistakes.narrowing, Some(Narrowing { severity, kind }));
            assert_eq!(ws.move_player_filter, Some(player));
            assert!(
                ws.listed_mistakes().iter().all(|row| {
                    row.severity == severity && row.review.decision.player == player
                })
            );
        });
        open.workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.active_target, before, "narrowing opens nothing");
            assert_eq!(ws.active_tab, AnalysisDetailTab::Statistics);
        });
    }

    // The label takes the limit away; the chosen player has its own control.
    draw(cx, &|window, cx| {
        crate::i18n::set_locale(neondojo_i18n::Locale::En, cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("analysis-narrowing").label(),
            Some("Cube · Blunder")
        );
        window.click("analysis-narrowing", cx);
        window.render_frame(cx);
        assert!(window.try_find("analysis-narrowing").is_none());
        window
            .within("analysis-move-player-filter-bar")
            .click(0usize, cx);
        assert_eq!(open.workspace.read(cx).listed_mistakes().len(), all);
        window.click("stats-grade-0-blunder-total", cx);
        assert!(open.workspace.read(cx).mistakes.narrowing.is_some());
    });

    // Another match starts with all of its mistakes.
    open.update(cx, |ws, window, cx| {
        ws.open_match(Uuid::new_v4(), Some(1), None, None, window, cx);
        assert_eq!(ws.mistakes.narrowing, None);
        assert_eq!(ws.move_player_filter, None);
    });
    open.close(cx);
}

/// A note, a bookmark or a card marks its row in both lists.
#[gpui_kit::test]
async fn saved_notes_mark_the_row_of_their_decision(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let play = open.workspace.read_with(cx, |ws, _| {
        let rows = ws.listed_mistakes();
        let row = rows
            .iter()
            .find(|row| row.review.decision.kind == "checker")
            .unwrap();
        (row.review.position_uuid.unwrap(), row.review.id.clone())
    });
    let facade = open.rt.facade();
    open.handle
        .block_on(facade.bookmark_position(play.0))
        .unwrap();
    open.update(cx, |ws, window, cx| {
        let rows = ws.mistakes.rows.clone();
        let row = rows.iter().find(|row| row.review.id == play.1).unwrap();
        ws.open_mistake(row, window, cx);
        ws.load_marks(cx);
    });
    open.settle(cx, |ws| ws.marks().contains_key(&play.0));
    for all_moves in [false, true] {
        cx.update_window(open.window, |_, window, cx| {
            open.workspace.update(cx, |ws, cx| {
                ws.mistakes.all_moves = all_moves;
                cx.notify();
            });
            window.render_frame(cx);
            let row = if all_moves {
                format!("move-row-{}", play.0)
            } else {
                format!("mistake-{}", play.1)
            };
            let label = window.find(row).label().unwrap().to_owned();
            assert!(label.ends_with("Bookmark"), "{label}");
        })
        .unwrap();
    }
    open.close(cx);
}

// ── The answer in **Review** ─────────────────────────────────────────────────

/// The opening 3-1 with three analyzed plays, the first one best.
fn analyzed_opening(match_id: Uuid) -> (Position, SelectedPositionAnalysis) {
    let position = sample_position(match_id, 1, 1);
    let candidate = |rank, notation: &str, equity, chances: [f64; 6]| Candidate {
        rank,
        notation: notation.into(),
        path: None,
        equity,
        probabilities: chances.to_vec(),
        plies: Some(3),
    };
    let result = SelectedPositionAnalysis {
        analysis_id: "job:opening".into(),
        position_id: position.id,
        engine: "GNUbg".into(),
        depth: Some("3-ply".into()),
        native_checker_equity_kind: Some(
            neondojo::analysis_catalog::NativeCheckerEquityKind::Cubeful,
        ),
        records: vec![],
        decision: None,
        analysis: Some(Analysis {
            engine: "GNUbg".into(),
            cube_enabled: Some(true),
            plies: 3,
            candidates: vec![
                candidate(1, "8/5 6/5", 0.22, [0.56, 0.16, 0.01, 0.44, 0.11, 0.01]),
                candidate(2, "13/10 6/5", 0.10, [0.53, 0.14, 0.01, 0.47, 0.15, 0.01]),
                candidate(3, "24/23 13/10", 0.05, [0.52, 0.14, 0.01, 0.48, 0.12, 0.01]),
                candidate(4, "24/20", 0.04, [0.52, 0.14, 0.01, 0.48, 0.12, 0.01]),
            ],
        }),
    };
    (position, result)
}

#[test]
fn the_answer_names_the_better_play_its_cost_and_the_reasons() {
    use super::{answer::Answer, candidates::Prepared};
    use neondojo_i18n::Locale;
    let (mut pos, result) = analyzed_opening(Uuid::new_v4());
    let thresholds = neondojo::configuration::ErrorThresholds::default();
    let answer = |pos: &Position, result: Option<&_>, locale| {
        let prepared = Prepared::new(pos, result, 0, locale);
        Answer::play(locale, pos, &prepared, None, &thresholds)
    };

    // The best play says so and compares nothing.
    pos.notation = "6/5 8/5".into();
    let right = answer(&pos, Some(&result), Locale::En);
    assert_eq!(right.headline, "8/5 6/5 was the best move");
    assert_eq!(right.note.as_deref(), Some("Nothing lost."));
    assert_eq!((&right.cost, &right.numbers), (&None, &None));
    assert!(right.reasons.is_none());
    assert_eq!(right.others, [1, 2]);

    pos.notation = "13/10 6/5".into();
    let wrong = answer(&pos, Some(&result), Locale::En);
    assert_eq!(wrong.headline, "8/5 6/5 was better");
    let cost = wrong.cost.unwrap();
    assert_eq!(
        (cost.text.as_str(), cost.loss.as_str(), cost.severity),
        ("13/10 6/5 cost 0.120", "0.120", thresholds.classify(0.12))
    );
    // Losing gammons changes more than winning them.
    let numbers = wrong.numbers.unwrap();
    assert_eq!(numbers.columns, ["Played", "Better"]);
    assert_eq!(
        numbers.rows,
        [
            ("Wins", vec!["53.0%".to_owned(), "56.0%".to_owned()]),
            (
                "Loses a gammon",
                vec!["15.0%".to_owned(), "11.0%".to_owned()]
            ),
        ]
    );
    let reasons = wrong.reasons.unwrap();
    assert_eq!(reasons.title, "On the board, 8/5 6/5");
    assert!((1..=2).contains(&reasons.facts.len()), "{reasons:?}");
    assert!(
        reasons
            .facts
            .iter()
            .any(|fact| fact == "It holds the 5 point. The other move does not."),
        "{reasons:?}"
    );
    // Chances only appear in the table.
    assert!(
        reasons.facts.iter().all(|fact| !fact.contains('%')),
        "{reasons:?}"
    );
    assert_eq!(wrong.others, [2, 3]);

    let german = answer(&pos, Some(&result), Locale::De);
    assert_eq!(german.headline, "8/5 6/5 war besser");
    assert_eq!(german.cost.unwrap().text, "13/10 6/5 kostete 0,120");

    // The list and the panel take the loss and the grade from the same place.
    let prepared = Prepared::new(&pos, Some(&result), 0, Locale::En);
    let row = super::MoveAssessmentSnapshot {
        severity: MoveSeverity::Bad,
        equity_loss: 0.047,
        imported: true,
        engine: "XG".into(),
        depth: None,
    };
    let cost = Answer::play(Locale::En, &pos, &prepared, Some(&row), &thresholds)
        .cost
        .unwrap();
    assert_eq!(
        (cost.loss.as_str(), cost.severity),
        ("0.047", MoveSeverity::Bad)
    );
    let row = super::MoveAssessmentSnapshot {
        severity: MoveSeverity::None,
        equity_loss: 0.0,
        ..row
    };
    let equal = Answer::play(Locale::En, &pos, &prepared, Some(&row), &thresholds);
    assert_eq!(equal.headline, "13/10 6/5 was as good as 8/5 6/5");
    assert_eq!(
        (equal.cost, equal.note.as_deref()),
        (None, Some("Nothing lost."))
    );

    // Without an evaluation nothing is claimed, but it can be calculated.
    let missing = answer(&pos, None, Locale::En);
    assert_eq!(missing.headline, "Not analyzed");
    assert!(missing.can_analyze && missing.cost.is_none());

    // A saved position has no play to judge.
    pos.notation.clear();
    let saved = answer(&pos, Some(&result), Locale::En);
    assert_eq!(saved.headline, "8/5 6/5 is the best move");
    assert_eq!((saved.cost, saved.note), (None, None));

    // Closed out on the bar.
    pos.board = {
        let mut closed = [0; 26];
        closed[25] = 1;
        closed[19..=24].fill(-2);
        closed.to_vec()
    };
    pos.notation = "Cannot move".into();
    let forced = answer(&pos, None, Locale::En);
    assert_eq!(forced.headline, "No legal move");
    assert!(!forced.can_analyze);
}

#[test]
fn the_answer_to_a_cube_decision_names_the_better_action() {
    use super::answer::Answer;
    use neondojo_i18n::Locale;
    let review =
        |played: &str, best: &str, loss: f64, [wait, take, pass]: [f64; 3]| ReviewDecision {
            imported_rollout_id: None,
            id: "native:1".into(),
            position_uuid: None,
            move_id: None,
            review_position: None,
            next_checker_no: None,
            game_no: 1,
            decision: Decision {
                decision_no: 1,
                checker_no: None,
                player: i32::from(matches!(played, "take" | "drop")),
                kind: "cube".into(),
                played: played.into(),
                best: best.into(),
                played_equity: None,
                best_equity: None,
                equity_loss: loss,
                severity: if loss > 0.0 { "blunder" } else { "none" }.into(),
                dice: None,
                evaluation_status: "evaluated".into(),
                checker_candidates: vec![],
                cube_evaluation: Some(CubeEvaluation {
                    jacoby_cash: None,
                    unit: CubeEquityUnit::Cubeful,
                    no_double: wait,
                    double_take: take,
                    double_pass: pass,
                    probabilities: Some([0.70, 0.20, 0.01, 0.30, 0.08, 0.01]),
                }),
            },
            source: AssessmentSource::Native,
            engine: "GNUbg".into(),
            depth: None,
            depth_plies: None,
            job_id: None,
        };
    let players = ["Alice".into(), "Bob".into()];
    let double = [0.60, 0.70, 1.0];
    let cash = [0.80, 1.20, 1.0];
    let early = [0.50, 0.30, 1.0];
    let gammonish = [1.10, 1.40, 1.0];
    for (played, best, loss, values, headline, cost, last_fact) in [
        (
            "double",
            "double",
            0.0,
            double,
            "Doubling was right",
            None,
            "Bob should take.",
        ),
        (
            "double",
            "double",
            0.0,
            cash,
            "Doubling was right",
            None,
            "Bob should pass.",
        ),
        (
            "double",
            "no double",
            0.2,
            early,
            "Waiting was better",
            Some("Doubling cost 0.200"),
            "Bob would have a take.",
        ),
        (
            "double",
            "no double",
            0.1,
            gammonish,
            "Playing on was better",
            Some("Doubling cost 0.100"),
            "The gammons are worth more than the pass.",
        ),
        (
            "no double",
            "double",
            0.1,
            double,
            "Doubling was better",
            Some("Rolling without doubling cost 0.100"),
            "Bob should take.",
        ),
        (
            "no double",
            "no double",
            0.0,
            early,
            "Not doubling was right",
            None,
            "Bob would have a take.",
        ),
        (
            "no double",
            "no double",
            0.0,
            gammonish,
            "Playing on was right",
            None,
            "The gammons are worth more than the pass.",
        ),
    ] {
        let answer = Answer::cube(
            Locale::En,
            &review(played, best, loss, values),
            None,
            &players,
        );
        assert_eq!(answer.headline, headline);
        assert_eq!(answer.cost.as_ref().map(|cost| cost.text.as_str()), cost);
        assert_eq!(answer.note.is_some(), cost.is_none(), "{headline}");
        let facts = answer.reasons.unwrap().facts;
        assert_eq!(facts.len(), 2, "{facts:?}");
        assert_eq!(facts[1], last_fact, "{headline}");
        let rows = answer.numbers.unwrap().rows;
        assert_eq!(rows[1], ("Wins a gammon", vec!["20.0%".to_owned()]));
    }
    // Take and pass are judged from the side that answers the double.
    for (played, best, loss, headline, cost) in [
        ("take", "take", 0.0, "Taking was right", None),
        (
            "take",
            "drop",
            0.2,
            "Passing was better",
            Some("Taking cost 0.200"),
        ),
        ("drop", "drop", 0.0, "Passing was right", None),
        (
            "drop",
            "take",
            0.3,
            "Taking was better",
            Some("Passing cost 0.300"),
        ),
    ] {
        let values = [0.0, if best == "take" { -0.70 } else { -1.20 }, -1.0];
        let answer = Answer::cube(
            Locale::En,
            &review(played, best, loss, values),
            None,
            &players,
        );
        assert_eq!(answer.headline, headline);
        assert_eq!(answer.cost.map(|cost| cost.text).as_deref(), cost);
        let reasons = answer.reasons.unwrap().facts;
        assert_eq!(
            reasons[1],
            if best == "take" {
                "The position is worth playing on."
            } else {
                "The position is worse than passing."
            }
        );
        assert_eq!(answer.numbers.unwrap().rows[1].0, "Loses a gammon");
    }
    let german = Answer::cube(
        Locale::De,
        &review("no double", "double", 0.1, double),
        None,
        &players,
    );
    assert_eq!(german.headline, "Doppeln war besser");
    assert_eq!(
        german.cost.unwrap().text,
        "Ohne Doppel zu würfeln kostete 0,100"
    );
}

#[test]
fn a_play_is_written_from_the_highest_point_down() {
    use super::candidate_data::in_order;
    use neondojo_i18n::Locale;
    for (written, expected) in [
        ("6/4* 6/5", "6/5 6/4*"),
        ("13/9 24/21", "24/21 13/9"),
        ("6/3(2) bar/22*/16", "bar/22*/16 6/3(2)"),
        ("2/off 6/5", "6/5 2/off"),
        ("6/4 16/14 6/4 16/14", "16/14(2) 6/4(2)"),
        ("8/2* 8/2 7/1", "8/2*(2) 7/1"),
        ("6/4(2) 6/4 13/11", "13/11 6/4(3)"),
        ("", ""),
        ("Cannot move", "Cannot move"),
    ] {
        assert_eq!(in_order(written), expected);
    }
    // XG leaves out the star of a hit.
    let (mut pos, _) = analyzed_opening(Uuid::new_v4());
    pos.dice = vec![6, 1];
    pos.board[7] = -1;
    pos.board[5] = -1;
    let name = |play| super::candidate_data::candidate_notation(Locale::En, &pos, play);
    assert_eq!(name("6/5 13/7"), "13/7* 6/5*");
    assert_eq!(name("8/7 13/7"), "13/7* 8/7");
    // Two steps of one checker are one move, in any order.
    assert_eq!(
        super::candidate_data::play_label(Locale::En, "6/2 8/6"),
        "8/2"
    );
}

/// The board, the row in the list and the answer belong to one decision, for every play
/// and every cube decision of a match.
#[gpui_kit::test]
async fn every_decision_shows_the_same_on_the_board_in_the_list_and_in_the_answer(
    cx: &mut TestAppContext,
) {
    use super::candidate_data::play_label;
    use neondojo_i18n::{Locale, format_decimal};
    let open = ImportedMatch::open(cx);
    let games = open.workspace.read_with(cx, |ws, _| {
        ws.games.iter().map(|game| game.game_no).collect::<Vec<_>>()
    });
    let mistakes: HashMap<String, (f64, MoveSeverity, String)> =
        open.workspace.read_with(cx, |ws, _| {
            ws.mistakes
                .rows
                .iter()
                .map(|row| {
                    let key = match row
                        .review
                        .position_uuid
                        .filter(|_| row.review.decision.kind == "checker")
                    {
                        Some(play) => play.to_string(),
                        None => row.review.id.clone(),
                    };
                    let decision = &row.review.decision;
                    let name = play_label(Locale::En, &decision.played);
                    (key, (decision.equity_loss, row.severity, name))
                })
                .collect()
        });
    let (mut plays, mut cubes, mut found) = (0, 0, 0);
    for game in games {
        open.update(cx, |ws, window, cx| ws.select_game(game, None, window, cx));
        open.settle(cx, |ws| ws.current_game_no == Some(game));
        let targets = open.workspace.read_with(cx, |ws, _| {
            let plays = ws.positions.iter().map(|pos| ActiveBoardTarget::Checker {
                position_id: pos.id,
            });
            let cubes = ws.cube_decisions.iter().map(|row| ActiveBoardTarget::Cube {
                review_id: row.id.clone(),
                decision_no: row.decision.decision_no,
                return_position_id: None,
            });
            plays.chain(cubes).collect::<Vec<_>>()
        });
        for target in targets {
            open.update(cx, |ws, window, cx| {
                ws.select_history_target(target.clone(), window, cx)
            });
            open.settle(cx, |ws| {
                ws.active_cube_decision().is_some() || ws.position_result.is_some()
            });
            open.workspace.read_with(cx, |ws, cx| {
                let answer = ws.answer(cx).expect("an answer");
                let (key, board, played, evaluated) = match ws.active_cube_decision() {
                    Some(row) => {
                        cubes += 1;
                        let position = row.review_position.as_ref().unwrap();
                        let evaluated = !super::state::review_unavailable(row);
                        let played = row.decision.played.clone();
                        (row.id.clone(), &position.board, played, evaluated)
                    }
                    None => {
                        plays += 1;
                        let pos = ws.active_position().unwrap();
                        let result = ws.active_position_result().expect("its own candidates");
                        assert_eq!(result.position_id, pos.id);
                        (pos.id.to_string(), &pos.board, pos.notation.clone(), true)
                    }
                };
                let context = format!("game {game}, {played}: {answer:?}");
                assert_eq!(
                    ws.board_view.read(cx).position().board.as_slice(),
                    board.as_slice(),
                    "{context}"
                );
                // The list of all moves selects the same decision; only a skipped double
                // has no row.
                let selected = ws
                    .interleaved_rows()
                    .iter()
                    .filter(|row| row.is_selected(ws.active_target.as_ref()))
                    .count();
                assert_eq!(selected, usize::from(played != "no double"), "{context}");
                match mistakes.get(&key) {
                    Some((loss, severity, name)) => {
                        found += 1;
                        let cost = answer.cost.as_ref().expect(&context);
                        if ws.active_cube_decision().is_none() {
                            // The same play is written the same way everywhere.
                            assert!(cost.text.starts_with(name), "{name}: {context}");
                            assert_eq!(ws.shown_move_name(cx).as_ref(), Some(name));
                        }
                        assert_eq!(cost.loss, format_decimal(Locale::En, *loss, 3, 3));
                        assert_eq!(cost.severity, *severity, "{context}");
                        assert!(answer.headline.ends_with(" was better"), "{context}");
                    }
                    None if evaluated => {
                        assert!(
                            answer.cost.as_ref().is_none_or(|cost| !matches!(
                                cost.severity,
                                MoveSeverity::Bad | MoveSeverity::Blunder | MoveSeverity::VeryBad
                            )),
                            "{context}"
                        );
                    }
                    None => assert_eq!(answer.headline, "Not evaluated"),
                }
            });
        }
    }
    assert_eq!(found, mistakes.len(), "of {plays} plays and {cubes} cubes");
    assert!(plays > 300 && cubes > 100, "{plays} plays, {cubes} cubes");
    open.close(cx);
}

/// Acts on the window as drawn, and lets the next frame settle.
fn act(
    window: gpui_kit::AnyWindowHandle,
    cx: &mut TestAppContext,
    act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        act(window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
}

/// The opening 3-1 played as 13/10 6/5, which cost 0.120.
fn open_analyzed_mistake(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<AnalysisWorkspace>,
    Uuid,
) {
    let (window, workspace) = open_analysis_with_position(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1440.), gpui_kit::px(900.)),
    );
    let play = cx
        .update_window(window, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                let (mut pos, mut result) = analyzed_opening(ws.match_id.unwrap());
                pos.notation = "13/10 6/5".into();
                pos.id = ws.positions[0].id;
                result.position_id = pos.id;
                let play = pos.id;
                *ws.positions = vec![pos];
                ws.position_result = Some(result);
                ws.focus_handle.focus(window, cx);
                cx.notify();
                play
            })
        })
        .unwrap();
    (window, workspace, play)
}

/// Every view of **Review** opens from the answer, and one key leads back.
#[gpui_kit::test]
fn the_answer_opens_every_view_and_escape_leads_back(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_analyzed_mistake(cx);
    act(window, cx, |window, _| {
        assert_eq!(
            window.find("answer-headline").label(),
            Some("8/5 6/5 was better")
        );
        let cost = window.find("answer-cost");
        assert!(
            cost.label().unwrap().starts_with("13/10 6/5 cost 0.120 · "),
            "{:?}",
            cost.label()
        );
        for id in ["answer-numbers", "answer-reasons", "answer-other-moves"] {
            assert!(window.find(id).visible(), "{id}");
        }
        // The rest waits behind its link.
        for id in [
            "analysis-candidate-table",
            "candidates-unit-toggle",
            "recalculate-position-btn",
            "analysis-game-plan-panel",
            "analysis-position-ids",
        ] {
            assert!(window.try_find(id).is_none(), "{id}");
        }
    });

    // Another move goes on the board and comes off again.
    let route = |cx: &TestAppContext| {
        workspace.read_with(cx, |ws, _| {
            let shown = ws.preview.candidate.as_ref();
            shown.map(|shown| shown.route.clone())
        })
    };
    let other = ("answer-other-move", 2usize);
    act(window, cx, |window, cx| window.click(other, cx));
    assert_eq!(route(cx).as_deref(), Some("24/23 13/10"));
    act(window, cx, |window, cx| {
        assert_eq!(window.find(other).selected(), Some(true));
        window.click(other, cx);
    });
    assert_eq!(route(cx), None);
    act(window, cx, |window, cx| window.press("alt-b", cx));
    assert_eq!(route(cx).as_deref(), Some("8/5 6/5"));
    act(window, cx, |window, cx| window.press("2", cx));

    act(window, cx, |window, _| {
        assert_eq!(
            window.find("answer-all-moves").label(),
            Some("Best 4 of 16 moves")
        );
    });
    for (link, view) in [
        ("answer-all-moves", "analysis-candidate-table"),
        ("answer-engine-data", "recalculate-position-btn"),
    ] {
        for back in ["escape", "answer-back"] {
            act(window, cx, |window, cx| window.click(link, cx));
            act(window, cx, |window, cx| {
                assert!(window.find(view).visible(), "{view}");
                assert!(window.try_find("analysis-reasons").is_none(), "{link}");
                assert!(window.find("answer-headline").visible(), "{link}");
                if back == "escape" {
                    window.press(back, cx);
                } else {
                    window.click(back, cx);
                }
            });
            act(window, cx, |window, _| {
                assert!(window.find("analysis-reasons").visible(), "{link}, {back}");
            });
        }
    }

    act(window, cx, |window, cx| {
        window.click("answer-engine-data", cx)
    });
    act(window, cx, |window, _| {
        for id in ["analysis-game-plan-panel", "analysis-position-ids"] {
            assert!(window.try_find(id).is_some(), "{id}");
        }
    });
    for view in EngineView::ALL {
        act(window, cx, |window, cx| {
            window.click(format!("engine-view-{}", view.id()), cx)
        });
        workspace.read_with(cx, |ws, _| {
            assert_eq!(ws.review_view, ReviewView::Engine(view));
        });
    }

    // Another decision starts with its answer.
    act(window, cx, |window, cx| {
        workspace.update(cx, |ws, cx| {
            let next = sample_position(ws.match_id.unwrap(), 1, 2);
            let id = next.id;
            ws.positions.push(next);
            ws.select_checker_position(id, window, cx);
            assert_eq!(ws.review_view, ReviewView::Reasons);
        });
    });
}

/// A test hides the answer wherever it is written, and any way out of it shows it again.
#[gpui_kit::test]
fn a_test_hides_the_answer_until_it_ends(cx: &mut TestAppContext) {
    let (window, workspace, play) = open_analyzed_mistake(cx);
    let row = format!("move-row-{play}");
    let row_names_the_play = |window: &mut gpui_kit::Window| {
        let row = window.find(row.clone());
        row.label().unwrap().contains("13/10 6/5")
    };
    act(window, cx, |window, _| assert!(row_names_the_play(window)));

    for way in ["escape", "exit", "reveal", "choice", "tab"] {
        act(window, cx, |window, cx| {
            choose_in_match_menu(window, "Test yourself", cx)
        });
        act(window, cx, |window, cx| {
            assert!(window.find("analysis-blind").visible(), "{way}");
            for id in [
                "answer-headline",
                "answer-cost",
                "analysis-board-shows",
                "analysis-board-caption",
                "review-action",
            ] {
                assert!(window.try_find(id).is_none(), "{way}: {id}");
            }
            assert!(!row_names_the_play(window), "{way}");
            // The keys that show a move on the board must not tell it either.
            for key in ["2", "3", "v", "]", "alt-b", "alt-down"] {
                window.press(key, cx);
            }
            let ws = workspace.read(cx);
            assert!(ws.session.testing, "{way}");
            assert_eq!(ws.preview.mode, BoardViewMode::Before, "{way}");
            assert!(ws.preview.candidate.is_none(), "{way}");
        });
        act(window, cx, |window, cx| match way {
            "escape" => {
                window.press("escape", cx);
            }
            "exit" => window.click("analysis-test-exit", cx),
            "reveal" => window.click("analysis-reveal", cx),
            "choice" => window.click("attempt-0", cx),
            _ => {
                window.click("analysis-tab-notes", cx);
                window.render_frame(cx);
                window.click("analysis-tab-review", cx);
            }
        });
        act(window, cx, |window, cx| {
            assert!(!workspace.read(cx).session.testing, "{way}");
            assert!(window.find("answer-headline").visible(), "{way}");
            assert!(row_names_the_play(window), "{way}");
            assert_eq!(
                window.try_find("analysis-own-choice").is_some(),
                way == "choice"
            );
        });
    }

    // Another decision ends it as well.
    act(window, cx, |window, cx| {
        choose_in_match_menu(window, "Test yourself", cx)
    });
    act(window, cx, |window, cx| {
        workspace.update(cx, |ws, cx| {
            let next = sample_position(ws.match_id.unwrap(), 1, 2);
            let id = next.id;
            ws.positions.push(next);
            ws.select_checker_position(id, window, cx);
            assert!(!ws.session.testing);
        });
    });
}

// ── Add to deck, then the next mistake ───────────────────────────────────────

/// Creates the decks and opens the first mistake of this kind.
fn open_mistake_to_save(
    open: &ImportedMatch,
    cx: &mut TestAppContext,
    kind: &str,
    decks: &[&str],
) -> Vec<Uuid> {
    let facade = open.rt.facade();
    let decks: Vec<_> = decks
        .iter()
        .map(|name| {
            open.handle
                .block_on(facade.create_deck((*name).into()))
                .unwrap()
                .id
        })
        .collect();
    open.update(cx, |ws, window, cx| {
        let rows = ws.listed_mistakes();
        let row = rows
            .iter()
            .find(|row| {
                row.review.decision.kind == kind
                    && (kind == "checker" || row.review.cube_card_reference().is_some())
            })
            .unwrap();
        ws.open_mistake(row, window, cx);
        ws.load_decks(cx);
        ws.focus_handle.focus(window, cx);
    });
    open.settle(cx, |ws| {
        ws.decks_read
            && ws.decks.len() == decks.len()
            && ws.card_source(neondojo_i18n::Locale::En).is_some()
    });
    decks
}

fn cards_in(open: &ImportedMatch, deck_id: Uuid) -> Vec<Uuid> {
    let query = neondojo::learning::CardQuery {
        deck_id: Some(deck_id),
        ..Default::default()
    };
    let page = open
        .handle
        .block_on(open.rt.facade().card_window(query, None))
        .unwrap();
    page.items.iter().map(|item| item.card.id).collect()
}

fn deck(open: &ImportedMatch, deck_id: Uuid) -> super::Deck {
    let decks = open.handle.block_on(open.rt.facade().list_decks()).unwrap();
    decks.into_iter().find(|deck| deck.id == deck_id).unwrap()
}

/// What the button says, and the line beside it.
fn button_and_line(
    open: &ImportedMatch,
    cx: &mut TestAppContext,
) -> (Option<String>, Option<String>, bool) {
    cx.update_window(open.window, |_, window, cx| {
        window.render_frame(cx);
        let text = |id: &'static str| {
            window
                .try_find(id)
                .and_then(|node| node.label().map(str::to_owned))
        };
        (
            text("review-action"),
            text("review-card-feedback"),
            window.try_find("review-card-undo").is_some(),
        )
    })
    .unwrap()
}

fn press(open: &ImportedMatch, cx: &mut TestAppContext, key: &str) {
    act(open.window, cx, |window, cx| window.press(key, cx));
    open.settle(cx, |ws| !ws.cards_busy);
}

#[gpui_kit::test]
async fn one_button_saves_the_play_and_leads_to_the_next_mistake(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let [first] = open_mistake_to_save(&open, cx, "checker", &["First"])[..] else {
        unreachable!()
    };
    let shown = open
        .workspace
        .read_with(cx, |ws, _| ws.active_target.clone());
    assert_eq!(
        button_and_line(&open, cx),
        (Some("Add to “First”".into()), None, false)
    );
    press(&open, cx, "d");
    let saved = (
        Some("Next mistake".into()),
        Some("Added to “First”.".into()),
        true,
    );
    assert_eq!(button_and_line(&open, cx), saved);
    assert_eq!(cards_in(&open, first).len(), 1);
    open.workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.active_target, shown, "saving stays with the decision");
        assert_eq!(ws.decks[0].card_count, 1);
    });
    // D saves nothing more. The button leads on now.
    press(&open, cx, "d");
    assert_eq!(cards_in(&open, first).len(), 1);
    assert_eq!(button_and_line(&open, cx), saved);

    act(open.window, cx, |window, cx| {
        window.click("review-card-undo", cx)
    });
    open.settle(cx, |ws| !ws.cards_busy && ws.decks[0].card_count == 0);
    assert_eq!(
        button_and_line(&open, cx),
        (Some("Add to “First”".into()), None, false)
    );
    assert!(cards_in(&open, first).is_empty());

    // By keyboard alone: the button keeps the focus, saves and then goes on.
    act(open.window, cx, |window, cx| {
        for _ in 0..200 {
            if window.find("review-action").focused() == Some(true) {
                break;
            }
            window.press("tab", cx);
            window.render_frame(cx);
        }
        assert_eq!(window.find("review-action").focused(), Some(true));
        window.press("enter", cx);
    });
    open.settle(cx, |ws| !ws.cards_busy && !ws.card_saves.is_empty());
    assert_eq!(cards_in(&open, first).len(), 1);
    // The same evaluation is read again now and then. The button and its focus stay.
    let loading = |cx: &mut TestAppContext, loading| {
        open.update(cx, |ws, _, cx| {
            ws.position_result_loading = loading;
            cx.notify();
        });
        act(open.window, cx, |window, _| {
            assert_eq!(window.find("review-action").focused(), Some(true));
        });
    };
    loading(cx, true);
    loading(cx, false);
    act(open.window, cx, |window, cx| window.press("enter", cx));
    open.settle(cx, |ws| ws.active_target != shown);
    open.close(cx);
}

/// Undo belongs to the click that added the card.
#[gpui_kit::test]
async fn undo_is_missing_when_the_deck_already_had_the_card(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let [first] = open_mistake_to_save(&open, cx, "checker", &["First"])[..] else {
        unreachable!()
    };
    let request = open.workspace.read_with(cx, |ws, _| {
        ws.play_card_request(ws.selected_checker_decision().unwrap())
    });
    open.handle
        .block_on(open.rt.facade().add_cards(first, request))
        .unwrap();
    press(&open, cx, "d");
    assert_eq!(
        button_and_line(&open, cx),
        (
            Some("Next mistake".into()),
            Some("Already in “First”.".into()),
            false
        )
    );
    assert_eq!(cards_in(&open, first).len(), 1);
    open.close(cx);
}

/// Another deck keeps its card, and whatever else happened to the deck stays.
#[gpui_kit::test]
async fn undo_only_takes_the_new_card_out_of_its_deck(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let [first, second] = open_mistake_to_save(&open, cx, "checker", &["First", "Second"])[..]
    else {
        unreachable!()
    };
    let facade = open.rt.facade();
    let request = |cx: &mut TestAppContext, play: Uuid| {
        open.workspace
            .read_with(cx, |ws, _| ws.play_card_request(play))
    };
    let play = open
        .workspace
        .read_with(cx, |ws, _| ws.selected_checker_decision().unwrap());
    let shared = request(cx, play);
    open.handle
        .block_on(facade.add_cards(second, shared))
        .unwrap();
    let card = cards_in(&open, second);

    let undo = |cx: &mut TestAppContext| {
        act(open.window, cx, |window, cx| {
            window.click("review-card-undo", cx)
        });
        open.settle(cx, |ws| !ws.cards_busy);
        assert_eq!(
            button_and_line(&open, cx),
            (Some("Add to “First”".into()), None, false)
        );
    };
    press(&open, cx, "d");
    assert_eq!(cards_in(&open, first), card, "both decks share the card");
    undo(cx);
    assert!(cards_in(&open, first).is_empty());
    assert_eq!(cards_in(&open, second), card);

    // Meanwhile the deck gets a second card.
    press(&open, cx, "d");
    let other = open.workspace.read_with(cx, |ws, _| {
        let mut plays = ws.positions.iter().map(|pos| pos.id);
        plays.find(|id| *id != play).unwrap()
    });
    let other = request(cx, other);
    open.handle
        .block_on(facade.add_cards(first, other))
        .unwrap();
    undo(cx);
    let left = cards_in(&open, first);
    assert_eq!(left.len(), 1);
    assert_ne!(left, card);

    // Meanwhile **Study** takes the card out itself.
    press(&open, cx, "d");
    let removal = neondojo::learning::RemoveCards {
        expected_version: deck(&open, first).version,
        card_ids: card.clone(),
    };
    open.handle
        .block_on(facade.remove_deck_cards(first, removal))
        .unwrap();
    undo(cx);
    assert_eq!(cards_in(&open, first), left);
    assert_eq!(cards_in(&open, second), card);

    // Meanwhile the whole deck goes. The next deck takes its place.
    press(&open, cx, "d");
    open.handle
        .block_on(facade.delete_deck(first, deck(&open, first).version))
        .unwrap();
    act(open.window, cx, |window, cx| {
        window.click("review-card-undo", cx)
    });
    open.settle(cx, |ws| !ws.cards_busy && ws.decks.len() == 1);
    assert_eq!(
        button_and_line(&open, cx),
        (Some("Add to “Second”".into()), None, false)
    );
    open.close(cx);
}

#[gpui_kit::test]
async fn cube_decisions_use_the_same_button(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let [first] = open_mistake_to_save(&open, cx, "cube", &["First"])[..] else {
        unreachable!()
    };
    open.workspace
        .read_with(cx, |ws, _| assert!(ws.active_cube_decision().is_some()));
    press(&open, cx, "d");
    assert_eq!(
        button_and_line(&open, cx),
        (
            Some("Next mistake".into()),
            Some("Added to “First”.".into()),
            true
        )
    );
    assert_eq!(cards_in(&open, first).len(), 1);
    act(open.window, cx, |window, cx| {
        window.click("review-card-undo", cx)
    });
    open.settle(cx, |ws| !ws.cards_busy && ws.card_saves.is_empty());
    assert!(cards_in(&open, first).is_empty());

    // Saved again and forgotten by the screen: the deck already has it.
    press(&open, cx, "d");
    open.update(cx, |ws, _, cx| {
        ws.card_saves.clear();
        cx.notify();
    });
    press(&open, cx, "d");
    assert_eq!(
        button_and_line(&open, cx).1.as_deref(),
        Some("Already in “First”.")
    );
    assert!(!button_and_line(&open, cx).2);
    open.close(cx);
}

/// A deck that is gone gets nothing, and the button names one that exists.
#[gpui_kit::test]
async fn a_failed_save_keeps_the_button_and_says_why(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let [first, second] = open_mistake_to_save(&open, cx, "checker", &["First", "Second"])[..]
    else {
        unreachable!()
    };
    let version = deck(&open, first).version;
    open.handle
        .block_on(open.rt.facade().delete_deck(first, version))
        .unwrap();
    press(&open, cx, "d");
    open.settle(cx, |ws| ws.decks.len() == 1);
    let (button, line, undo) = button_and_line(&open, cx);
    assert_eq!(button.as_deref(), Some("Add to “Second”"));
    assert!(line.is_some() && !undo);
    press(&open, cx, "d");
    assert_eq!(cards_in(&open, second).len(), 1);
    open.close(cx);
}

/// The second click of a double-click must not skip the next mistake, and a test hides
/// what the button would give away.
#[gpui_kit::test]
async fn a_double_click_saves_once_and_a_test_ignores_the_key(cx: &mut TestAppContext) {
    use gpui_kit::InputEvent as _;
    let open = ImportedMatch::open(cx);
    let [first] = open_mistake_to_save(&open, cx, "checker", &["First"])[..] else {
        unreachable!()
    };
    open.update(cx, |ws, _, cx| {
        ws.session.testing = true;
        cx.notify();
    });
    press(&open, cx, "d");
    assert_eq!(button_and_line(&open, cx).0, None);
    assert!(cards_in(&open, first).is_empty());
    open.update(cx, |ws, _, cx| {
        ws.session.testing = false;
        ws.active_tab = AnalysisDetailTab::Notes;
        cx.notify();
    });
    press(&open, cx, "d");
    assert!(
        cards_in(&open, first).is_empty(),
        "the button is not on screen"
    );

    open.update(cx, |ws, _, cx| {
        ws.active_tab = AnalysisDetailTab::Review;
        cx.notify();
    });
    let shown = open
        .workspace
        .read_with(cx, |ws, _| ws.active_target.clone());
    let click = |cx: &mut TestAppContext, click_count| {
        act(open.window, cx, |window, cx| {
            let position = window.find("review-action").bounds().center();
            let button = gpui_kit::MouseButton::Left;
            for event in [
                gpui_kit::MouseDownEvent {
                    button,
                    position,
                    click_count,
                    ..Default::default()
                }
                .to_platform_input(),
                gpui_kit::MouseUpEvent {
                    button,
                    position,
                    click_count,
                    ..Default::default()
                }
                .to_platform_input(),
            ] {
                window.dispatch_event(event, cx);
            }
        });
        open.settle(cx, |ws| !ws.cards_busy);
    };
    click(cx, 1);
    // However long saving took, the clicks came right after each other.
    open.update(cx, |ws, _, _| {
        ws.review_action_clicked = Some(std::time::Instant::now());
    });
    click(cx, 2);
    assert_eq!(cards_in(&open, first).len(), 1);
    open.workspace.read_with(cx, |ws, _| {
        assert_eq!(ws.active_target, shown);
        assert_eq!(ws.card_saves.len(), 1);
    });
    open.close(cx);
}

/// Without a deck the button leads to the window that creates one.
#[gpui_kit::test]
async fn the_first_deck_is_created_from_the_button(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    open_mistake_to_save(&open, cx, "checker", &[]);
    assert_eq!(
        button_and_line(&open, cx),
        (Some("Create deck".into()), None, false)
    );
    press(&open, cx, "d");
    act(open.window, cx, |window, cx| {
        // Only the name matters here. The suggestions belong to **Collect cards…**.
        assert!(window.try_find("analysis-cards-inspector").is_none());
        window.input("Mistakes", cx);
        window.press("enter", cx);
    });
    open.settle(cx, |ws| !ws.cards_busy && ws.decks.len() == 1);
    act(open.window, cx, |window, _| {
        assert!(window.try_find("cards-create-deck-btn").is_none());
    });
    // The keyboard is back in the workspace.
    assert_eq!(
        button_and_line(&open, cx).0.as_deref(),
        Some("Add to “Mistakes”")
    );
    press(&open, cx, "d");
    assert_eq!(
        button_and_line(&open, cx).1.as_deref(),
        Some("Added to “Mistakes”.")
    );
    open.close(cx);
}

/// A window opened from a menu gives the keyboard back to the workspace, not to the menu.
#[gpui_kit::test]
async fn shortcuts_work_after_a_window_from_a_menu(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    open_mistake_to_save(&open, cx, "checker", &["First"]);
    act(open.window, cx, |window, cx| {
        window.click("review-action-decks", cx);
        window.render_frame(cx);
        // The title, the only deck and a separator come first.
        window.within("popup-menu").click(3_usize, cx);
    });
    act(open.window, cx, |window, cx| {
        window.input("Second", cx);
        window.press("enter", cx);
    });
    open.settle(cx, |ws| !ws.cards_busy && ws.decks.len() == 2);
    press(&open, cx, "d");
    assert_eq!(
        button_and_line(&open, cx).1.as_deref(),
        Some("Added to “Second”.")
    );

    act(open.window, cx, |window, cx| {
        choose_in_match_menu(window, "Collect cards…", cx);
    });
    open.settle(cx, |ws| ws.collecting_cards && !ws.card_suggestions_loading);
    let before = open
        .workspace
        .read_with(cx, |ws, _| ws.active_target.clone());
    press(&open, cx, "escape");
    open.settle(cx, |ws| !ws.collecting_cards);
    press(&open, cx, "e");
    open.workspace
        .read_with(cx, |ws, _| assert_ne!(ws.active_target, before));
    open.close(cx);
}

/// **More** opens everything that saves more than one decision.
#[gpui_kit::test]
async fn collect_cards_adds_all_errors_of_the_match(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let [first] = open_mistake_to_save(&open, cx, "checker", &["First"])[..] else {
        unreachable!()
    };
    act(open.window, cx, |window, cx| {
        choose_in_match_menu(window, "Collect cards…", cx);
    });
    open.settle(cx, |ws| ws.collecting_cards && !ws.card_suggestions_loading);
    act(open.window, cx, |window, cx| {
        window.click("cards-add-match-errors", cx)
    });
    open.settle(cx, |ws| !ws.cards_busy && ws.cards_status.is_some());
    let added = cards_in(&open, first).len();
    assert!(added > 1);
    open.workspace
        .read_with(cx, |ws, _| assert_eq!(ws.decks[0].card_count, added as i64));
    open.close(cx);
}

fn board_heading(window: &gpui_kit::Window) -> String {
    let heading = window.find("analysis-board-heading");
    heading.label().unwrap().to_owned()
}

/// What the board shows, as the selected view and the line next to it.
fn board_state(window: &mut gpui_kit::Window) -> (Option<&'static str>, Option<String>) {
    let views = window.within("analysis-board-shows");
    let selected = ["Position", "Played", "Best"]
        .into_iter()
        .find(|name| views.find_by_label(name).checked() == Some(true));
    let caption = window.try_find("analysis-board-caption");
    (
        selected,
        caption.map(|caption| caption.label().unwrap().to_owned()),
    )
}

#[gpui_kit::test]
fn the_board_shows_the_position_the_played_and_the_best_move(cx: &mut TestAppContext) {
    let (window, workspace, _) = open_analyzed_mistake(cx);
    let played = (Some("Played"), Some("13/10 6/5".to_owned()));
    let best = (Some("Best"), Some("8/5 6/5".to_owned()));
    act(window, cx, |window, _| {
        let heading = board_heading(window);
        assert!(
            heading.contains(" to play 3–1 · Game 1, move "),
            "{heading}"
        );
        assert_eq!(board_state(window), (Some("Position"), None));
        // They stand once on the screen: under the board.
        assert!(window.try_find("pin-played").is_none());
    });
    for (key, view, expected) in [
        ("3", 2usize, best.clone()),
        ("1", 0, (Some("Position"), None)),
        ("2", 1, played.clone()),
    ] {
        act(window, cx, |window, cx| window.press(key, cx));
        act(window, cx, |window, cx| {
            assert_eq!(board_state(window), expected, "{key}");
            window.press("alt-down", cx);
            window.press("alt-down", cx);
            window.press("alt-down", cx);
        });
        act(window, cx, |window, cx| {
            assert_eq!(board_state(window).0, None, "another move is on the board");
            window.within("analysis-board-shows").click(view, cx);
        });
        act(window, cx, |window, _| {
            assert_eq!(board_state(window), expected, "{view}");
        });
    }

    // The keys of the board and the tabs keep apart.
    for (key, tab) in [
        ("alt-2", AnalysisDetailTab::Statistics),
        ("alt-3", AnalysisDetailTab::Notes),
        ("alt-1", AnalysisDetailTab::Review),
    ] {
        act(window, cx, |window, cx| window.press(key, cx));
        assert_eq!(workspace.read_with(cx, |ws, _| ws.active_tab), tab);
    }

    // `]` and V still show how a move ends.
    act(window, cx, |window, cx| window.press("3", cx));
    act(window, cx, |window, cx| window.press("]", cx));
    act(window, cx, |window, cx| {
        let end = (Some("Best"), Some("8/5 6/5 · Final".to_owned()));
        assert_eq!(board_state(window), end);
        window.press("v", cx);
    });
    act(window, cx, |window, _| {
        assert_eq!(board_state(window), (Some("Position"), None));
    });

    // A decision opens with the view that was used last.
    act(window, cx, |window, cx| window.press("2", cx));
    act(window, cx, |window, cx| {
        workspace.update(cx, |ws, cx| {
            let play = ws.active_checker_position_id().unwrap();
            ws.select_checker_position(play, window, cx);
        });
    });
    act(window, cx, |window, _| {
        assert_eq!(board_state(window), played)
    });
    act(window, cx, |window, cx| window.press("1", cx));

    // The best move stays on the board when the engine data opens. Another play does not.
    act(window, cx, |window, cx| window.press("3", cx));
    act(window, cx, |window, cx| {
        window.click("answer-engine-data", cx)
    });
    act(window, cx, |window, _| {
        assert_eq!(board_state(window), best)
    });
    act(window, cx, |window, cx| window.press("escape", cx));
    act(window, cx, |window, cx| {
        window.click(("answer-other-move", 2usize), cx)
    });
    act(window, cx, |window, cx| {
        window.click("answer-engine-data", cx)
    });
    act(window, cx, |window, _| {
        assert_eq!(board_state(window).0, Some("Position"));
    });

    // Without an evaluation there is no best move.
    act(window, cx, |window, cx| {
        workspace.update(cx, |ws, cx| {
            ws.position_result = None;
            cx.notify();
        });
        window.press("2", cx);
    });
    act(window, cx, |window, cx| {
        let views = window.within("analysis-board-shows");
        assert_eq!(views.find_by_label("Best").disabled(), Some(true));
        window.press("3", cx);
    });
    act(window, cx, |window, _| {
        assert_eq!(board_state(window), played)
    });
}

/// A cube decision has no move to show, and its sentence asks the question that was open.
#[gpui_kit::test]
async fn the_board_asks_the_cube_question_and_steps_through_the_mistakes(cx: &mut TestAppContext) {
    use neondojo_i18n::Locale;
    let open = ImportedMatch::open(cx);
    let (double, take, total) = open.workspace.read_with(cx, |ws, _| {
        let find = |played: &[&str]| {
            ws.cube_decisions
                .iter()
                .find(|row| played.contains(&row.decision.played.as_str()))
                .unwrap()
                .clone()
        };
        let total = ws.listed_mistakes().len();
        (
            find(&["double", "no double"]),
            find(&["take", "drop"]),
            total,
        )
    });
    for (row, english, german) in [
        (
            &double,
            ": double or roll? · ",
            ": doppeln oder würfeln? · ",
        ),
        (&take, ": take or pass? · ", ": annehmen oder passen? · "),
    ] {
        open.update(cx, |ws, window, cx| {
            ws.select_cube_decision(row.id.clone(), row.decision.decision_no, None, window, cx);
            ws.focus_handle.focus(window, cx);
        });
        for (locale, question, place) in [
            (Locale::De, german, "Spiel 1, Zug "),
            (Locale::En, english, "Game 1, move "),
        ] {
            act(open.window, cx, |_, cx| crate::i18n::set_locale(locale, cx));
            act(open.window, cx, |window, _| {
                let heading = board_heading(window);
                assert!(
                    heading.contains(question) && heading.contains(place),
                    "{heading}"
                );
            });
        }
        for key in ["3", "2"] {
            act(open.window, cx, |window, cx| window.press(key, cx));
            act(open.window, cx, |window, _| {
                assert_eq!(board_state(window), (Some("Position"), None));
                let views = window.within("analysis-board-shows");
                for name in ["Played", "Best"] {
                    assert_eq!(views.find_by_label(name).disabled(), Some(true), "{name}");
                }
            });
        }
    }
    act(open.window, cx, |window, _| {
        let heading = board_heading(window);
        assert!(heading.contains(" doubles to 2. "), "{heading}");
    });

    // The arrows below the board go through the list on the left, in its order.
    let place = |cx: &mut TestAppContext| {
        let mut label = String::new();
        act(open.window, cx, |window, _| {
            let count = window.find("analysis-mistake-count");
            label = count.label().unwrap().to_owned();
        });
        label
    };
    open.update(cx, |ws, window, cx| {
        let first = ws.listed_mistakes()[0].clone();
        ws.open_mistake(&first, window, cx);
    });
    open.settle(cx, |_| true);
    assert_eq!(place(cx), format!("1 of {total}"));
    // The sentence names the same place as the list, for plays and for the cube.
    let mut kinds = std::collections::HashSet::new();
    for index in 0..total {
        let row = open.update(cx, |ws, window, cx| {
            let row = ws.listed_mistakes()[index].clone();
            ws.open_mistake(&row, window, cx);
            row
        });
        open.settle(cx, |_| true);
        act(open.window, cx, |window, _| {
            let list = window.find(format!("mistake-{}", row.review.id));
            let named = format!("Game {}, move {} · ", row.review.game_no, row.move_no);
            assert!(list.label().unwrap().contains(&named), "{named}");
            let heading = board_heading(window);
            assert!(heading.contains(&named), "{heading}: {named}");
        });
        kinds.insert(row.review.decision.kind.clone());
    }
    assert_eq!(kinds.len(), 2, "{kinds:?}");
    open.update(cx, |ws, window, cx| {
        let first = ws.listed_mistakes()[0].clone();
        ws.open_mistake(&first, window, cx);
    });
    open.settle(cx, |_| true);
    for (button, shown) in [("board-next-mistake", 2), ("board-prev-mistake", 1)] {
        act(open.window, cx, |window, cx| window.click(button, cx));
        open.settle(cx, |_| true);
        assert_eq!(place(cx), format!("{shown} of {total}"), "{button}");
    }
    open.close(cx);
}

/// The tools for the position left the board, but every one of them is still there.
#[gpui_kit::test]
async fn the_match_menu_has_the_tools_for_the_position(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let choose = |item: &str, cx: &mut TestAppContext| {
        act(open.window, cx, |window, cx| {
            choose_in_match_menu(window, item, cx)
        });
    };
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    cx.update(|cx| {
        cx.subscribe(&open.workspace, move |_, event, _| {
            if let super::WorkspaceEvent::SearchPositionInLibrary { position_id } = event {
                seen.borrow_mut().push(position_id.clone());
            }
        })
        .detach();
    });

    for saved in [true, false] {
        let item = if saved {
            "Save position"
        } else {
            "Remove from collection"
        };
        choose(item, cx);
        open.settle(cx, |ws| !ws.bookmark_busy && ws.bookmarked == saved);
        act(open.window, cx, |window, _| {
            assert_eq!(board_heading(window).ends_with("Bookmark"), saved);
        });
    }
    let id = open
        .workspace
        .read_with(cx, |ws, _| ws.shown_position().unwrap().position_id.clone());
    choose("Copy GNUbg Position ID", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_ref(), Some(&id));
    act(open.window, cx, |window, _| {
        assert_eq!(
            board_state(window).1.as_deref(),
            Some("GNUbg position ID: Copied")
        );
    });
    choose("Find a position", cx);
    assert_eq!(*events.borrow(), [id]);
    choose("Edit position…", cx);
    act(open.window, cx, |window, _| {
        assert!(window.try_find("position-editor").is_some());
    });
    // The editor stays open while it loads the position.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut closed = false;
    while !closed {
        assert!(
            std::time::Instant::now() < deadline,
            "the editor stays open"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        act(open.window, cx, |window, cx| window.press("escape", cx));
        act(open.window, cx, |window, _| {
            closed = window.try_find("position-editor").is_none();
        });
    }

    open.close(cx);
}

/// Everything the two header rows had is still there, in one place.
#[gpui_kit::test]
async fn the_match_menu_replaces_the_header_buttons(cx: &mut TestAppContext) {
    use crate::keybindings::{ExportCurrentMatch, ImportMatchFiles};

    let open = ImportedMatch::open(cx);
    let items = |cx: &mut TestAppContext| {
        let mut items = Vec::new();
        act(open.window, cx, |window, cx| {
            window.click("analysis-match-menu", cx);
            window.render_frame(cx);
            items = match_menu_items(window);
            window.press("escape", cx);
        });
        items.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    let position = [
        "Save position",
        "Edit position…",
        "Find a position",
        "Copy GNUbg Position ID",
    ];
    let whole = [
        "Match details…",
        "Displayed analysis…",
        "Analyze again…",
        "Test yourself",
        "Collect cards…",
        "Study report",
    ];
    let files = ["Import match…", "Export match…"];
    assert_eq!(items(cx), [&whole[..], &position, &files].concat());

    // Both reach the window around Analysis, which opens the file dialogs.
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let (import, export) = (asked.clone(), asked.clone());
    cx.update(|cx| {
        cx.on_action(move |_: &ImportMatchFiles, _| import.borrow_mut().push("import"));
        cx.on_action(move |_: &ExportCurrentMatch, _| export.borrow_mut().push("export"));
    });
    for name in files {
        act(open.window, cx, |window, cx| {
            choose_in_match_menu(window, name, cx)
        });
    }
    assert_eq!(*asked.borrow(), ["import", "export"]);

    // A test shows its answer in **Review**, from whatever tab it starts.
    act(open.window, cx, |window, cx| {
        window.click("analysis-tab-notes", cx);
        window.render_frame(cx);
        choose_in_match_menu(window, "Test yourself", cx);
    });
    open.workspace.read_with(cx, |ws, _| {
        assert!(ws.session.testing);
        assert_eq!(ws.active_tab, AnalysisDetailTab::Review);
    });
    // The item has nothing to do during a test, so the menu stays open.
    act(open.window, cx, |window, cx| {
        choose_in_match_menu(window, "Test yourself", cx)
    });
    act(open.window, cx, |window, cx| {
        assert!(!match_menu_items(window).is_empty());
        window.press("escape", cx);
    });
    act(open.window, cx, |window, cx| window.press("escape", cx));
    open.workspace
        .read_with(cx, |ws, _| assert!(!ws.session.testing));

    // A saved position whose match was deleted keeps its tools.
    open.update(cx, |ws, _, cx| {
        ws.match_summary.as_mut().unwrap().source_available = false;
        cx.notify();
    });
    let kept = ["Match details…", "Displayed analysis…", "Test yourself"];
    assert_eq!(items(cx), [&kept[..], &position, &files[..1]].concat());
    open.close(cx);
}

/// Names, result, notices, tabs and menu share a row and stay apart at every width.
#[gpui_kit::test]
async fn the_header_is_one_row(cx: &mut TestAppContext) {
    use gpui_kit::px;

    let open = ImportedMatch::open(cx);
    open.workspace.read_with(cx, |ws, _| {
        assert!(ws.match_meta.is_some(), "the result comes from the library");
    });
    let long = "Weiß mit einem besonders langen Namen";
    for (names, source_available) in [
        (None, true),
        (Some([long, long]), true),
        (Some([long, long]), false),
    ] {
        open.update(cx, |ws, _, cx| {
            let summary = ws.match_summary.as_mut().unwrap();
            summary.source_available = source_available;
            if let Some([white, black]) = names {
                summary.white = white.into();
                summary.black = black.into();
                ws.match_meta.as_mut().unwrap().import_warning_count = 12;
            }
            cx.notify();
        });
        for size in [
            crate::window_size::minimum_content(),
            gpui_kit::size(px(1920.), px(1080.)),
        ] {
            cx.simulate_window_resize(open.window, size);
            for locale in [neondojo_i18n::Locale::De, neondojo_i18n::Locale::En] {
                act(open.window, cx, |window, cx| {
                    crate::i18n::set_locale(locale, cx);
                    window.render_frame(cx);
                    let header = window.find("analysis-header-bar").bounds();
                    if names.is_some() {
                        let white = window.find("analysis-header-white-player");
                        assert_eq!(white.label(), Some(long), "the full name is read out");
                    }
                    assert!(header.size.height <= px(48.), "{header:?}");
                    let mut parts = vec![
                        "analysis-header-white-player",
                        "analysis-header-black-player",
                        "analysis-match-result",
                    ];
                    if !source_available {
                        parts.push("analysis-retained-badge");
                    }
                    if names.is_some() {
                        parts.push("analysis-import-notes-badge");
                    }
                    parts.extend(["analysis-tab-review", "analysis-tab-notes"]);
                    parts.push("analysis-match-menu");
                    let mut end = header.left();
                    for id in parts {
                        let part = window.find(id).bounds();
                        let case = format!("{id} {part:?} at {size:?} in {locale:?}");
                        assert!(part.left() >= end, "{case} starts before {end:?}");
                        assert!(part.size.width >= px(20.), "{case}");
                        assert!(
                            part.top() >= header.top() && part.bottom() <= header.bottom(),
                            "{case}"
                        );
                        end = part.right();
                    }
                    assert!(end <= size.width, "{end:?} of {size:?} in {locale:?}");
                });
            }
        }
    }
    act(open.window, cx, |_, cx| {
        crate::i18n::set_locale(neondojo_i18n::Locale::En, cx)
    });
    open.close(cx);
}

/// What left the header row is one click away, without empty lines for unknown facts.
#[gpui_kit::test]
async fn match_details_show_what_the_library_knows(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    open.update(cx, |ws, _, cx| {
        let meta = ws.match_meta.as_mut().unwrap();
        (meta.white_score, meta.black_score) = (Some(9), Some(11));
        (meta.tournament, meta.round) = (Some("World Championship".into()), Some(" ".into()));
        (meta.place, meta.white_pr, meta.black_pr) = (None, Some(4.3), None);
        cx.notify();
    });
    let detail = |window: &gpui_kit::Window, label: &str| {
        let row = window.try_find(format!("match-detail-{label}"))?;
        Some(row.label().unwrap().to_owned())
    };
    act(open.window, cx, |window, cx| {
        choose_in_match_menu(window, "Match details…", cx);
        for (label, value) in [
            ("Match length", Some("Match length: 11-point match")),
            ("Result", Some("Result: 9–11")),
            ("Event", Some("Event: World Championship")),
            ("Round", None),
            ("Location", None),
            ("PR White", Some("PR White: 4.3")),
            ("PR Black", None),
        ] {
            assert_eq!(detail(window, label).as_deref(), value, "{label}");
        }
        window.press("escape", cx);
    });
    act(open.window, cx, |window, _| {
        assert!(window.try_find("match-details").is_none());
    });
    open.close(cx);
}

/// The names in the header only tell who plays. The way to a player is in the details.
#[gpui_kit::test]
async fn match_details_lead_to_the_players(cx: &mut TestAppContext) {
    let open = ImportedMatch::open(cx);
    let black = open.update(cx, |ws, _, _| {
        ws.match_summary.as_ref().unwrap().black.clone()
    });
    let facade = open.rt.facade();
    let player = open
        .handle
        .block_on(crate::events::resolve_player_selection_by_name(
            &facade, &black, false,
        ));
    let player = player.expect("the import adds the player");
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = opened.clone();
    cx.update(|cx| {
        cx.subscribe(
            &open.workspace,
            move |_, event: &crate::events::WorkspaceEvent, _| {
                if let crate::events::WorkspaceEvent::OpenPlayer { selection, .. } = event {
                    seen.borrow_mut().push(*selection);
                }
            },
        )
        .detach();
    });
    act(open.window, cx, |window, cx| {
        let name = window.find("analysis-header-black-player");
        assert_ne!(name.role(), Some(Role::Button));
        choose_in_match_menu(window, "Match details…", cx);
        assert!(window.try_find("match-details-white-player").is_some());
        window.click("match-details-black-player", cx);
    });
    pump_until(cx, |_| !opened.borrow().is_empty()).await;
    act(open.window, cx, |window, _| {
        assert!(window.try_find("match-details").is_none());
    });
    assert_eq!(*opened.borrow(), [player]);
    open.close(cx);
}

/// A running analysis has one line below the header, with the way to stop it.
#[gpui_kit::test]
fn a_running_analysis_stays_visible(cx: &mut TestAppContext) {
    let (window, workspace) = open_analysis_with_position(cx);
    cx.simulate_window_resize(window, crate::window_size::minimum_content());
    let mut job = sample_job(Uuid::new_v4(), "running", None, None);
    let id = job.id;
    let line = format!("analysis-job-{id}");
    let mut before = None;
    act(window, cx, |window, cx| {
        before = Some(window.find("analysis-match-header").bounds());
        workspace.update(cx, |ws, cx| {
            job.match_uuid = ws.match_id;
            (job.completed_games, job.total_games) = (2, 10);
            ws.job_controller.update(cx, |jobs, cx| {
                jobs.active_match_jobs.insert(id, job);
                cx.notify();
            });
        });
    });
    act(window, cx, |window, cx| {
        assert_eq!(Some(window.find("analysis-match-header").bounds()), before);
        let row = window.find(line.clone());
        assert_eq!(
            row.label(),
            Some("Analysis running … GNUbg 2-ply · 2/10 Games · 40%")
        );
        assert!(row.bounds().size.height <= gpui_kit::px(36.));
        let cancel = window.find(format!("cancel-job-{id}")).bounds();
        assert!(cancel.right() <= row.bounds().right());
        workspace.update(cx, |ws, cx| {
            ws.job_controller.update(cx, |jobs, cx| {
                jobs.active_match_jobs.clear();
                cx.notify();
            });
        });
    });
    act(window, cx, |window, _| {
        assert!(window.try_find(line).is_none());
    });
}

/// **Start** closes the window, and what went wrong stays below the header.
#[gpui_kit::test]
fn the_analysis_window_closes_when_the_analysis_starts(cx: &mut TestAppContext) {
    let (window, workspace) = open_analysis_with_position(cx);
    act(window, cx, |_, cx| {
        workspace.update(cx, |ws, cx| {
            ws.job_controller.update(cx, |jobs, cx| {
                jobs.engines = vec![engine_info("gnubg", "GNUbg", vec![1, 2, 3])];
                cx.notify();
            });
        });
    });
    for start in ["click", "enter"] {
        act(window, cx, |window, cx| {
            choose_in_match_menu(window, "Analyze…", cx);
            if start == "click" {
                window.click("opt-start-now", cx);
            } else {
                window.press("enter", cx);
            }
        });
        act(window, cx, |window, cx| {
            assert!(window.try_find("analysis-options").is_none(), "{start}");
            // Nothing is connected here, so the start fails.
            assert!(window.find("analysis-job-error-bar").visible(), "{start}");
            let jobs = workspace.read(cx).job_controller.clone();
            jobs.update(cx, |jobs, cx| {
                assert!(jobs.last_error.take().is_some());
                cx.notify();
            });
        });
    }
}
