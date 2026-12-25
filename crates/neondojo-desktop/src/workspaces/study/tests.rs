use super::*;
use crate::configure_app;
use chrono::Utc;
use gpui_kit::{WindowOptions, test::TestWindowExt};
use neondojo::learning::{
    CardAnswer, CardQuestion, Deck, NextCard, Rating, RatingIntervals, RevealedCard, ReviewCounts,
    StudyDeck,
};
use neondojo::match_analysis::{AnalyzedGame, Decision};
use neondojo::match_assessment::{
    Assessment, AssessmentChoice, AssessmentJob, AssessmentState, AssessmentStatus, Availability,
    KeyDecision, Topic, TopicName, Training,
};
use neondojo::model::Position;
use neondojo::play::{PlayEngine, PlayMode, PlayPhase, PlayReview, PlaySession};
use neondojo::recurring_mistakes::{MistakeGroup, MistakeKind, MistakeRates};
use neondojo::study::StudyReportSummary;
use neondojo_board::BoardViewMode;
use neondojo_rules::backgammon::initial_board;
use std::sync::{Arc, Mutex};

use self::common::{
    CARD_SELECTION_LIMIT, CardSelectionSet, SelectedCardMeta, clamp_new_cards_per_day,
    parse_and_clamp_new_cards_per_day,
};
use self::flashcards::group_decks;
use self::fsrs_review::{ArrowComparisonTarget, FsrsIdempotencyTracker};
use self::overview::{
    OverviewCardsInput, OverviewMistakesInput, RecommendedStudyAction, default_study_player,
    rank_mistake_groups, recommend_study_action,
};
use self::reports::{
    StudyReportGroup, format_evidence_ref_chip, group_study_report_refs, parse_evidence_ref,
};

// Most tests use a closed pool, so the real facade finishes every read/write with
// a database error. The GPUI test decides exactly when each completion reaches the
// workspace. Tests that need stored data supply a disposable library.
pub(super) struct TestStudyBackend(pub(super) BackendFacade);
impl gpui_kit::Global for TestStudyBackend {}

#[gpui_kit::test]
fn finder_waits_until_the_active_deck_transfer_releases_the_picker(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| cx.background_executor().allow_parking());
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
    cx.update_window(window, |_, _, cx| {
        use crate::deck_documents::DeckDocuments;
        cx.set_global(TestStudyBackend(facade));
        cx.set_global(DeckDocuments {
            paths: vec![PathBuf::from("finder.apkg")],
            ..Default::default()
        });
        study.update(cx, |ws, cx| {
            assert!(ws.begin_deck_transfer(cx));
            assert!(!ws.begin_deck_transfer(cx));
            ws.import_pending_documents(cx);
            assert_eq!(cx.global::<DeckDocuments>().paths.len(), 1);
            ws.finish_deck_transfer(cx);
            assert!(cx.global::<DeckDocuments>().paths.is_empty());
            assert!(ws.flashcards.read(cx).transfer_busy);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
async fn restored_deck_must_belong_to_the_open_library(cx: &mut gpui_kit::TestAppContext) {
    use neondojo::runtime::{CoreConfig, CoreRuntime};

    let dir = tempfile::tempdir().unwrap();
    let handle = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
        cx.background_executor().allow_parking();
        TokioBridge::handle(cx)
    });
    let (library, previous, current) = handle.block_on(async {
        let open = |name| CoreRuntime::start(CoreConfig::on_library(dir.path().join(name)));
        let first = open("A.sqlite3").await.unwrap();
        let previous = first.facade().create_deck("Alpha".into()).await.unwrap();
        first.shutdown().await.unwrap();

        let second = open("B.sqlite3").await.unwrap();
        let current = second.facade().create_deck("Alpha".into()).await.unwrap();
        (second, previous.id.to_string(), current.id.to_string())
    });
    cx.update(|cx| cx.set_global(TestStudyBackend(library.facade())));

    // Deck names can match across libraries. Only the ID establishes membership.
    for (saved, expected) in [
        (previous.as_str(), ALL_CARDS_DECK),
        (current.as_str(), current.as_str()),
        (WITHOUT_DECK_ID, WITHOUT_DECK_ID),
    ] {
        let (_, study) = cx.update(|cx| {
            update_local_ui_state(cx, |s| s.study.deck_id = saved.into());
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
            .unwrap()
        });
        study
            .update(cx, |ws, _| ws.decks_load_task.take().unwrap())
            .await;
        study
            .update(cx, |ws, _| ws.cards_load_task.take().unwrap())
            .await;
        study.read_with(cx, |ws, cx| {
            let cards = ws.flashcards.read(cx);
            assert_eq!(cards.selected_deck, expected);
            assert_eq!(cx.global::<LocalUiState>().study.deck_id, expected);
            assert_eq!(cards.decks_error, None);
            assert_eq!(cards.cards_error, None);
            assert_eq!(cards.card_page.as_ref().unwrap().total, 0);
        });
    }
    handle.block_on(library.shutdown()).unwrap();
}

#[gpui_kit::test]
async fn filters_preserve_metadata_and_review_actions_release_the_card_on_failure(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| cx.background_executor().allow_parking());
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
    let (metadata, cards) = cx
        .update_window(window, |_, window, cx| {
            cx.set_global(TestStudyBackend(facade));
            study.update(cx, |ws, cx| {
                ws.initialized_backend = true;
                ws.select_tab(StudyTab::Flashcards, window, cx);
                ws.flashcards.as_mut(cx).filters.player = "Alice".into();
                ws.load_cards_only(cx);
                assert!(
                    ws.flashcards.read(cx).cards_loading && ws.flashcards.read(cx).decks_loading
                );
                (
                    ws.decks_load_task.take().unwrap(),
                    ws.cards_load_task.take().unwrap(),
                )
            })
        })
        .unwrap();
    metadata.await;
    cards.await;
    cx.update(|cx| {
        let ws = study.read(cx);
        let cards = ws.flashcards.read(cx);
        assert!(!cards.decks_loading && !cards.cards_loading);
        assert!(cards.decks_error.is_some() && cards.cards_error.is_some());
    });
    cx.update(|cx| {
        study.update(cx, |ws, cx| {
            ws.fsrs.update(cx, |review, cx| {
                review.active = true;
                review.deck_id = Some(Uuid::new_v4());
                review.apply_next_card(
                    NextCard {
                        home: None,
                        card: Some(study_card_question("cube_offer")),
                        counts: ReviewCounts {
                            total: 1,
                            due: 1,
                            new: 0,
                            new_available: 0,
                        },
                        active_attempt: None,
                    },
                    None,
                    cx,
                );
                review.selected_cube_offer = Some(CubeOfferAction::Double);
            });
        })
    });
    for reveal_first in [true, false] {
        let action = cx
            .update_window(window, |_, window, cx| {
                let generation = study.read(cx).fsrs_action_gen;
                window.focus(&study.read(cx).focus_handle.clone(), cx);
                window.render_frame(cx);
                let shortcuts = if reveal_first {
                    ["a", "enter"]
                } else {
                    ["enter", "a"]
                };
                for shortcut in shortcuts {
                    window.press(shortcut, cx);
                }
                study.update(cx, |ws, cx| {
                    assert!(ws.fsrs.read(cx).busy);
                    assert_eq!(ws.fsrs_action_gen, generation + 1);
                    ws.fsrs_action_task.take().unwrap()
                })
            })
            .unwrap();
        action.await;
        cx.update(|cx| {
            let review = study.read(cx).fsrs.read(cx);
            assert!(!review.busy && review.error.is_some());
            assert!(review.effective_revealed().is_none());
        });
    }
}

/// A review keeps running behind the other tabs. Its shortcuts must not
/// check, reveal or grade the card while it is off screen: a grade moves
/// the card's FSRS schedule and cannot be undone.
#[gpui_kit::test]
async fn review_shortcuts_reach_the_card_only_on_the_flashcards_tab(
    cx: &mut gpui_kit::TestAppContext,
) {
    const OTHER_TABS: [StudyTab; 4] = [
        StudyTab::Overview,
        StudyTab::Reports,
        StudyTab::Mistakes,
        StudyTab::History,
    ];
    cx.update(|cx| cx.background_executor().allow_parking());
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
    let grade = cx
        .update_window(window, |_, window, cx| {
            cx.set_global(TestStudyBackend(facade));
            let card_id = study.update(cx, |ws, cx| {
                ws.initialized_backend = true;
                ws.select_tab(StudyTab::Flashcards, window, cx);
                let card = study_card_question("cube_offer");
                let card_id = card.id;
                ws.fsrs.update(cx, |review, cx| {
                    review.active = true;
                    review.deck_id = Some(Uuid::new_v4());
                    review.apply_next_card(
                        NextCard {
                            home: None,
                            card: Some(card),
                            counts: ReviewCounts {
                                total: 1,
                                due: 1,
                                new: 0,
                                new_available: 0,
                            },
                            active_attempt: None,
                        },
                        None,
                        cx,
                    );
                    review.selected_cube_offer = Some(CubeOfferAction::Double);
                });
                card_id
            });
            let generation = study.read(cx).fsrs_action_gen;
            // Presses the keys on every other tab: first with the focus
            // where the click on the tab left it, then on the Study root.
            let press_off_screen = |keys: &[&str], window: &mut Window, cx: &mut App| {
                for tab in OTHER_TABS {
                    window.click(tab.element_id(), cx);
                    window.render_frame(cx);
                    assert_eq!(study.read(cx).active_tab, tab);
                    for on_root in [false, true] {
                        if on_root {
                            window.focus(&study.read(cx).focus_handle.clone(), cx);
                            window.render_frame(cx);
                        }
                        for key in keys {
                            window.press(key, cx);
                        }
                    }
                    let ws = study.read(cx);
                    let review = ws.fsrs.read(cx);
                    assert!(review.active && !review.busy, "{tab:?}");
                    assert_eq!(ws.fsrs_action_gen, generation, "{tab:?}");
                    assert!(ws.fsrs_action_task.is_none(), "{tab:?}");
                    assert!(
                        matches!(review.selected_cube_offer, Some(CubeOfferAction::Double)),
                        "{tab:?}"
                    );
                }
            };
            // An unanswered card: no check, no reveal, no changed answer.
            press_off_screen(&["a", "enter", "n"], window, cx);
            assert!(study.read(cx).fsrs.read(cx).effective_revealed().is_none());

            // A revealed card accepts a grade, but only where it is shown.
            study.update(cx, |ws, cx| {
                ws.fsrs.update(cx, |review, cx| {
                    review.apply_revealed(
                        RevealedCard {
                            card_id,
                            version: 1,
                            session_id: Uuid::new_v4(),
                            answer: CardAnswer {
                                solution: None,
                                notes: String::new(),
                                tags: vec![],
                                played: String::new(),
                            },
                            intervals: RatingIntervals {
                                again: 600,
                                hard: 3600,
                                good: 86400,
                                easy: 345600,
                            },
                        },
                        cx,
                    )
                });
            });
            assert!(study.read(cx).fsrs.read(cx).can_submit_rating());
            press_off_screen(&["1", "2", "3", "4", "enter", "a"], window, cx);

            window.click(StudyTab::Flashcards.element_id(), cx);
            window.focus(&study.read(cx).focus_handle.clone(), cx);
            window.render_frame(cx);
            window.press("3", cx);
            study.update(cx, |ws, cx| {
                assert!(ws.fsrs.read(cx).busy);
                assert_eq!(ws.fsrs_action_gen, generation + 1);
                ws.fsrs_action_task.take().unwrap()
            })
        })
        .unwrap();
    grade.await;
    cx.update(|cx| {
        let review = study.read(cx).fsrs.read(cx);
        assert!(!review.busy && review.error.is_some());
    });
}

#[gpui_kit::test]
fn study_reuses_the_visible_history_tab_when_flashcard_metadata_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let (history, initial) = cx
        .update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| ws.select_tab(StudyTab::History, window, cx));
            window.draw(cx).clear(cx);
            let history = study.read(cx).tab_views[StudyTab::History.index()]
                .as_ref()
                .unwrap()
                .clone();
            let initial = history.read(cx).renders;
            assert!(initial > 0);
            window.reset_layout_stats();
            (history, initial)
        })
        .unwrap();
    cx.update(|cx| {
        study.update(cx, |ws, cx| {
            ws.flashcards.as_mut(cx).decks_loading = true;
            cx.notify();
        })
    });
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(history.read(cx).renders, initial);
        assert!(window.layout_stats().views_reused > 0);
        study.update(cx, |ws, cx| {
            ws.history.as_mut(cx).loading = true;
            cx.notify();
        });
        window.draw(cx).clear(cx);
        assert!(history.read(cx).renders > initial);
    })
    .unwrap();
}

#[test]
fn clamps_new_cards_per_day_to_zero_through_1000() {
    assert_eq!(clamp_new_cards_per_day(-50), 0);
    assert_eq!(clamp_new_cards_per_day(0), 0);
    assert_eq!(clamp_new_cards_per_day(25), 25);
    assert_eq!(clamp_new_cards_per_day(1000), 1000);
    assert_eq!(clamp_new_cards_per_day(5000), 1000);

    assert_eq!(parse_and_clamp_new_cards_per_day(" -10 "), Some(0));
    assert_eq!(parse_and_clamp_new_cards_per_day("42"), Some(42));
    assert_eq!(parse_and_clamp_new_cards_per_day("9999"), Some(1000));
    assert_eq!(parse_and_clamp_new_cards_per_day(""), None);
    assert_eq!(parse_and_clamp_new_cards_per_day("abc"), None);
}

#[test]
fn overview_recommender_prioritizes_due_deck_then_significant_mistake_group() {
    let deck = StudyDeck {
        id: Uuid::new_v4(),
        name: "Endgames".into(),
    };
    assert_eq!(
        recommend_study_action(
            OverviewCardsInput::Ready { deck: Some(&deck) },
            OverviewMistakesInput::ChoosePlayer
        ),
        RecommendedStudyAction::Deck {
            deck_id: deck.id,
            deck_name: "Endgames".into(),
        }
    );

    let small = MistakeGroup {
        game_plan: GamePlan::Opening,
        mistake_kind: MistakeKind::Checker,
        count: 5,
        match_count: 3,
        total_loss: 1.5,
        rates: Some(MistakeRates {
            decision_count: 12,
            error_rate: 0.4,
            loss_per_100: 12.5,
            small_sample: true,
            trend: None,
        }),
    };
    let major = MistakeGroup {
        game_plan: GamePlan::Priming,
        mistake_kind: MistakeKind::MissedDouble,
        count: 14,
        match_count: 5,
        total_loss: 2.8,
        rates: Some(MistakeRates {
            decision_count: 45,
            error_rate: 0.31,
            loss_per_100: 6.2,
            small_sample: false,
            trend: None,
        }),
    };
    let groups = [small, major];
    let ranked = rank_mistake_groups(&groups);
    assert_eq!(ranked[0].game_plan, GamePlan::Priming);
    assert!(matches!(
        recommend_study_action(
            OverviewCardsInput::Ready { deck: None },
            OverviewMistakesInput::Ready {
                group: ranked.first().copied()
            }
        ),
        RecommendedStudyAction::Mistake {
            game_plan: GamePlan::Priming,
            mistake_kind: MistakeKind::MissedDouble,
            ..
        }
    ));

    assert_eq!(
        default_study_player("alice", &["Bob".into(), "Alice".into()]),
        "Alice"
    );
    assert_eq!(
        default_study_player("alice", &["Alice".into(), "alice".into()]),
        ""
    );
}

#[test]
fn enforces_200_card_cross_page_selection_cap() {
    let mut sel = CardSelectionSet::default();
    let make_meta = |n: u128| SelectedCardMeta {
        id: Uuid::from_u128(n),
        version: 1,
        tags_version: 1,
        deck_ids: Vec::new(),
    };

    let batch: Vec<_> = (1..=250).map(make_meta).collect();
    let added = sel.select_batch(batch);
    assert_eq!(added, CARD_SELECTION_LIMIT);
    assert_eq!(sel.len(), 200);
    assert!(sel.cap_hit());

    // Toggling a 201st card is rejected cleanly
    assert!(!sel.toggle(make_meta(999)));
    assert_eq!(sel.len(), 200);
    assert!(sel.cap_hit());

    // Deselecting one allows adding another
    assert!(!sel.toggle(make_meta(1)));
    assert_eq!(sel.len(), 199);
    assert!(!sel.cap_hit());
    assert!(sel.toggle(make_meta(999)));
    assert_eq!(sel.len(), 200);
}

#[test]
fn fsrs_idempotency_reuses_request_id_on_retry_and_rotates_on_change() {
    let mut tracker = FsrsIdempotencyTracker::default();
    let session_a = Uuid::new_v4();
    let session_b = Uuid::new_v4();

    let first = tracker.grade_request_id(session_a, Rating::Good);
    let retry_same = tracker.grade_request_id(session_a, Rating::Good);
    assert_eq!(
        first, retry_same,
        "retry for same session+rating reuses UUID"
    );

    let diff_rating = tracker.grade_request_id(session_a, Rating::Hard);
    assert_ne!(first, diff_rating, "changing rating mints new UUID");

    let diff_session = tracker.grade_request_id(session_b, Rating::Hard);
    assert_ne!(diff_rating, diff_session, "changing session mints new UUID");

    let card_id = Uuid::new_v4();
    let att1 = tracker.attempt_request_id(card_id, 2);
    let att2 = tracker.attempt_request_id(card_id, 2);
    let att3 = tracker.attempt_request_id(card_id, 3);
    assert_eq!(att1, att2);
    assert_ne!(att1, att3);

    tracker.reset();
    let after_reset = tracker.grade_request_id(session_b, Rating::Hard);
    assert_ne!(diff_session, after_reset);
}

#[test]
fn groups_decks_hierarchically_and_filters_preserving_active_deck() {
    let now = Utc::now();
    let mk = |name: &str| Deck {
        id: Uuid::new_v4(),
        name: name.into(),
        version: 1,
        card_count: 5,
        due_count: 2,
        review_due_count: 1,
        new_count: 1,
        today_due_count: 2,
        created_at: now,
    };
    let decks = vec![
        mk("Cube::Blitz"),
        mk("General"),
        mk("Cube::Holding"),
        mk("Endgame::Bearoff::2-checker"),
    ];
    let grouped = group_decks(&decks, "", None);
    assert_eq!(grouped[0].path, "");
    assert_eq!(grouped[0].decks[0].1, "General");
    assert_eq!(grouped[1].path, "Cube");
    assert_eq!(grouped[1].decks.len(), 2);
    assert_eq!(grouped[2].path, "Endgame › Bearoff");

    let filtered = group_decks(&decks, "bearoff", Some(decks[1].id));
    assert_eq!(
        filtered.len(),
        2,
        "kept deck + matching deck remain visible"
    );
}

#[test]
fn checked_review_uses_the_graded_best_even_when_the_saved_move_differs() {
    let mut decision = sample_review().games.remove(0).decisions.remove(0);
    decision.best = "13/7".into();
    let answer = CardAnswer {
        solution: Some(neondojo::learning::CardSolution {
            imported_best_action: None,
            engine: "GNUbg".into(),
            plies: Some(1),
            imported: None,
            candidates: vec![],
            decision: Some(decision),
        }),
        notes: String::new(),
        tags: vec![],
        played: "24/18".into(),
    };
    assert_eq!(fsrs_review::review_best(&answer, None), Some("13/7"));
    assert_eq!(
        fsrs_review::review_best(&answer, Some("24/23 13/8")),
        Some("24/23 13/8")
    );
}

fn sample_review() -> PlayReview {
    PlayReview {
        analysis_plies: 3,
        games: vec![AnalyzedGame {
            cube_enabled: true,
            engine: "gnubg".into(),
            game_no: 2,
            decisions: vec![Decision {
                decision_no: 14,
                checker_no: Some(1),
                player: 0,
                kind: "checker".into(),
                played: "13/10 24/23".into(),
                best: "8/5 6/5".into(),
                played_equity: Some(0.05),
                best_equity: Some(0.18),
                equity_loss: 0.13,
                severity: "blunder".into(),
                dice: Some([3, 1]),
                evaluation_status: "evaluated".into(),
                checker_candidates: Vec::new(),
                cube_evaluation: None,
            }],
            statistics: None,
        }],
        assisted: false,
        first_attempt_loss: 0.13,
        final_choice_loss: 0.13,
        first_attempt_count: 1,
        retry_count: 0,
        first_attempt_rating: Some(6.5),
        first_attempt_rating_decisions: 10,
        first_attempt_rating_method: "gnubg_emg_500_v1".into(),
        first_attempt_rating_profile: "gnubg; 3-ply".into(),
        independent_first_attempt_count: 1,
        assisted_first_attempt_count: 0,
    }
}

fn archived_match(games: i32, turns: i32) -> (PlaySession, neondojo::play::PlayHistorySnapshots) {
    use crate::workspaces::play::tests::make_session;
    use neondojo::play::{PlayHistorySnapshot, PlayHistorySnapshots};

    let mut session = make_session(PlayPhase::MatchOver, PlayMode::Coach);
    let mut review = sample_review();
    let template = review.games.pop().unwrap();
    let mut items = Vec::new();
    for game_no in 1..=games {
        let mut game = template.clone();
        game.game_no = game_no;
        game.decisions.clear();
        for turn in 1..=turns {
            let player = (turn - 1) % 2;
            let mut checker = template.decisions[0].clone();
            checker.player = player;
            checker.checker_no = Some(turn);
            checker.decision_no = 2 * turn;
            let mut cube = checker.clone();
            cube.decision_no -= 1;
            cube.kind = "cube".into();
            cube.played = "No Double".into();
            cube.dice = None;
            game.decisions.extend([cube, checker]);
            let mut before = session.position.clone();
            before.player = player;
            before.game_no = game_no;
            before.dice = vec![1, 3];
            items.push(PlayHistorySnapshot {
                index: items.len(),
                game_no,
                move_no: turn,
                kind: "checker".into(),
                after: before.clone(),
                before,
            });
        }
        review.games.push(game);
    }
    session.review = Some(review);
    let history = PlayHistorySnapshots {
        session_id: session.id,
        version: session.version,
        items,
    };
    (session, history)
}

#[test]
fn phase6_archived_positions_keep_ordinals_and_stop_only_the_mismatched_game() {
    let (session, mut history) = archived_match(2, 3);
    let review = session.review.as_ref().unwrap();
    history.items[1].before.dice = vec![4, 4];
    history.items[3].index = 42;
    let positions = build_learning_review_positions(review, &history);
    assert_eq!(positions.len(), 9);
    assert!(positions["1:1"].position.dice.is_empty());
    assert_eq!(positions["1:2"].position.dice, [1, 3]);
    assert_eq!(positions["1:3"].history_index, 1);
    assert!(!positions.contains_key("1:4"));
    assert!(!positions.contains_key("1:5"));
    assert_eq!(positions["2:1"].history_index, 42);
    assert_eq!(positions["2:2"].history_index, 42);
    assert_eq!(positions["2:6"].history_index, 5);
}

#[test]
fn phase6_human_review_keeps_game_order_and_borrows_decision_data() {
    let (mut session, _) = archived_match(2, 2);
    session.human_player = 1;
    let rows = reports::human_review_decisions(&session);
    assert_eq!(
        rows.iter().map(|row| row.key.as_str()).collect::<Vec<_>>(),
        ["1:3", "1:4", "2:3", "2:4"]
    );
    let source = &session.review.as_ref().unwrap().games[1].decisions[3];
    assert_eq!(rows[3].decision.played.as_ptr(), source.played.as_ptr());
}

fn attempted_move(game: i32, notation: &str) -> neondojo::play::PlayDecision {
    let mut decision =
        crate::workspaces::play::tests::make_pending_decision("move", false, "error");
    decision.game_no = game;
    if notation.eq_ignore_ascii_case("no double") {
        decision.action = Some("roll".into());
    }
    decision.notation = Some(notation.to_owned());
    decision.attempts.push(neondojo::play::PlayAttempt {
        rating_decisions: None,
        notation: notation.to_owned(),
        action: "move".into(),
        move_index: None,
        loss: Some(0.1),
        severity: None,
        assisted: false,
    });
    decision
}

#[test]
fn phase6_attempts_match_the_first_nonempty_record_by_game_and_ascii_notation() {
    let (mut session, _) = archived_match(2, 1);
    let mut empty = attempted_move(1, "no double");
    empty.attempts.clear();
    let first = attempted_move(1, "NO DOUBLE");
    let other = attempted_move(2, "no double");
    let expected = [Some(first.id), None, Some(other.id), None];
    session.decisions = vec![other, empty, first, attempted_move(1, "no double")];
    let entries = reports::human_review_decisions(&session);
    let attempts = reports::review_attempts(&session, &entries, &Default::default());
    assert_eq!(
        attempts
            .iter()
            .map(|d| d.map(|record| record.id))
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn phase6_attempts_prefer_archived_turns_and_consume_repeated_moves_once() {
    let (mut session, history) = archived_match(1, 5);
    let mut positions = build_learning_review_positions(session.review.as_ref().unwrap(), &history);
    // Only the first turn has resolved positions. Later rows must fall back
    // to the next unused occurrence of the same kind and notation.
    positions.retain(|_, pos| pos.history_index == 0);
    let mut later = attempted_move(1, "13/10 24/23");
    later.history_index = 2;
    let mut first = attempted_move(1, "13/10 24/23");
    first.history_index = 0;
    let mut cube = attempted_move(1, "no double");
    cube.history_index = 0;
    let expected = [
        Some(cube.id),
        Some(first.id),
        None,
        Some(later.id),
        None,
        None,
    ];
    session.decisions = vec![later, first, cube];
    let entries = reports::human_review_decisions(&session);
    let attempts = reports::review_attempts(&session, &entries, &positions);
    assert_eq!(
        attempts
            .iter()
            .map(|d| d.map(|record| record.id))
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
#[ignore = "requires a local timing run with a synthetic match"]
fn phase6_study_benchmark() {
    use crate::workspaces::measure_workspace;
    let (mut session, history) = archived_match(24, 80);
    for game in 1..=24 {
        for turn in (0..80).step_by(2) {
            for notation in ["no double", "13/10 24/23"] {
                let mut record = attempted_move(game, notation);
                record.history_index = (game as usize - 1) * 80 + turn;
                session.decisions.push(record);
            }
        }
    }
    let entries = reports::human_review_decisions(&session);
    let review = session.review.as_ref().unwrap();
    let positions = build_learning_review_positions(review, &history);
    assert_eq!(positions.len(), 3840);
    assert!(
        reports::review_attempts(&session, &entries, &positions)
            .iter()
            .all(Option::is_some)
    );
    measure_workspace("attempts", 10, || {
        reports::review_attempts(&session, &entries, &positions)
    });
    assert_eq!(reports::human_review_decisions(&session).len(), 1920);
    measure_workspace("archive", 12, || {
        build_learning_review_positions(review, &history)
    });
    measure_workspace("decisions", 40, || {
        reports::human_review_decisions(&session)
    });
}

fn study_report_summary(
    session_id: Uuid,
    match_length: i32,
    game_no: Option<i32>,
) -> StudyReportSummary {
    let now = Utc::now();
    StudyReportSummary {
        id: Uuid::new_v4(),
        session_id,
        session_scores: vec![3, 1],
        money_session_ended: false,
        library_match_id: None,
        game_no,
        name: "Alice · GNUbg".into(),
        engine_id: "gnubg".into(),
        bot_name: "GNUbg".into(),
        created_at: now,
        updated_at: now,
        human_player: 0,
        human_name: "Alice".into(),
        match_length,
        scores: vec![1, 0],
        play_mode: "coach".into(),
        first_attempt_rating: Some(5.2),
        assisted: false,
        analysis_plies: 3,
        has_assessment: false,
    }
}

#[gpui_kit::test]
async fn assessment_updates_preserve_a_pending_submission_and_mark_closed_reports(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| cx.background_executor().allow_parking());
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        TokioBridge::init(cx).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
    let session: PlaySession = serde_json::from_str(include_str!(
        "../../../../../backend/tests/fixtures/assessment-report.json"
    ))
    .unwrap();
    let id = session.id;
    let prompt = Uuid::new_v4();
    let submission = cx
        .update_window(window, |_, _, cx| {
            cx.set_global(TestStudyBackend(facade));
            study.update(cx, |ws, cx| {
                ws.visible = true;
                let mut row = study_report_summary(id, 5, None);
                row.id = id;
                ws.reports.as_mut(cx).reports.push(row);
                ws.reports.as_mut(cx).open_report_id = Some(id);
                ws.reports.as_mut(cx).open_session = Some(session);
                ws.start_assessment_for_open_report(prompt, cx);
                let seq = ws.assessment_gen;
                // Another prompt changed before GPUI received the write result.
                ws.assessment_updated(AssessmentUpdate::JobChanged(id), cx);
                assert_eq!(ws.assessment_gen, seq);
                assert_eq!(ws.reports.read(cx).selected_prompt_id, Some(prompt));
                assert!(ws.reports.read(cx).assessment_refresh_pending);
                ws.assessment_task.take().unwrap()
            })
        })
        .unwrap();
    submission.await;
    let refresh = cx.update(|cx| {
        study.update(cx, |ws, cx| {
            assert!(ws.reports.read(cx).assessment_error.is_some());
            assert!(!ws.reports.read(cx).assessment_refresh_pending);
            ws.assessment_task.take().unwrap()
        })
    });
    refresh.await;
    cx.update(|cx| {
        study.update(cx, |ws, cx| {
            ws.reports.as_mut(cx).close_open_report();
            ws.assessment_updated(AssessmentUpdate::JobChanged(id), cx);
            assert!(!ws.reports.read(cx).reports[0].has_assessment);
            ws.assessment_updated(AssessmentUpdate::Saved(id), cx);
            assert!(
                reports::ReportArchiveFilter::Assessed.matches(&ws.reports.read(cx).reports[0])
            );
            assert!(ws.reports.read(cx).open_report_id.is_none());
        })
    });
}

#[test]
fn parses_assessment_evidence_refs_and_groups_money_sessions() {
    assert_eq!(parse_evidence_ref("2:14"), Some((2, 14)));
    assert_eq!(parse_evidence_ref("3.7"), Some((3, 7)));
    assert_eq!(parse_evidence_ref("0:5"), None);
    assert_eq!(parse_evidence_ref("bad"), None);
    assert_eq!(format_evidence_ref_chip("2:14"), "2.14");

    let money_session = Uuid::new_v4();
    let list = [
        study_report_summary(money_session, 0, Some(2)),
        study_report_summary(Uuid::new_v4(), 7, None),
        study_report_summary(money_session, 0, Some(1)),
    ];
    let groups = group_study_report_refs(&list.iter().collect::<Vec<_>>());
    assert_eq!(groups.len(), 2);
    match &groups[0] {
        StudyReportGroup::MoneySession { reports, .. } => {
            assert_eq!(reports.len(), 2);
            assert_eq!(reports[0].game_no, Some(1));
            assert_eq!(reports[1].game_no, Some(2));
        }
        _ => panic!("expected grouped money session first"),
    }
}

fn study_card_question(kind: &str) -> CardQuestion {
    CardQuestion {
        id: Uuid::new_v4(),
        version: 1,
        kind: kind.into(),
        position: None,
        players: Default::default(),
        prompt: String::new(),
        source: None,
        due_at: Utc::now(),
        review_count: 0,
        tags_version: 1,
        stability: None,
        difficulty: None,
        last_review: None,
        game_plan: None,
    }
}

#[test]
fn study_analysis_links_distinguish_checker_and_cube_on_the_same_move() {
    let mut card = study_card_question("checker");
    let pid = Uuid::new_v4();
    card.source = Some(neondojo::learning::CardSource {
        xg2anki: None,
        kind: "native".into(),
        job_id: None,
        analysis_id: None,
        imported_analysis_id: None,
        match_id: Uuid::new_v4(),
        position_id: Some(pid),
        game_no: 3,
        decision_no: Some(5),
    });
    assert!(
        matches!(common::AnalysisLink::from_card(&card).unwrap().event(),
        WorkspaceEvent::OpenMatchInAnalysis {position_id:Some(id), decision_no:None, game_no:Some(3),..} if id == pid)
    );
    card.kind = "cube_offer".into();
    assert!(matches!(
        common::AnalysisLink::from_card(&card).unwrap().event(),
        WorkspaceEvent::OpenMatchInAnalysis {
            position_id: None,
            decision_no: Some(5),
            game_no: Some(3),
            ..
        }
    ));
}

fn cube_practice_round(kind: &str) -> neondojo::learning::PracticeRound {
    use neondojo::learning::{PracticeRound, RoundSummary};
    PracticeRound {
        id: Uuid::new_v4(),
        version: 1,
        pass: 1,
        index: 0,
        total: 1,
        transfer: false,
        missing: false,
        marked: false,
        card: Some(study_card_question(kind)),
        result: None,
        summary: RoundSummary {
            sure: [0, 0],
            unsure: [0, 0],
            errors: 0,
            correct: 0,
            revealed: 0,
            skipped: 0,
            retry_count: 0,
        },
    }
}

#[gpui_kit::test]
fn recurring_mistake_cube_radios_keep_the_answer_pending(cx: &mut gpui_kit::TestAppContext) {
    use neondojo::recurring_mistakes::{MistakePracticeQuestion, MistakeReference};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-mistakes", cx);
        let modal = study.update(cx, |ws, cx| {
            ws.launch_mistake_practice(GamePlan::Opening, MistakeKind::MissedDouble, window, cx)
        });
        for (kind, group, labels) in [
            ("cube_offer", "study-cube-offer", ["No double", "Double"]),
            ("cube_response", "study-cube-response", ["Take", "Pass"]),
        ] {
            modal.update(cx, |s, cx| {
                s.items = vec![MistakePracticeQuestion {
                    reference: MistakeReference {
                        job_id: Some(Uuid::new_v4()),
                        imported_analysis_id: None,
                        game_no: 1,
                        decision_no: 1,
                    },
                    kind: kind.into(),
                    position: Position {
                        cube_enabled: Some(true),
                        id: Uuid::new_v4(),
                        match_uuid: Uuid::new_v4(),
                        ordinal: 1,
                        game_no: 1,
                        ply: 1,
                        player: 0,
                        dice: vec![],
                        board: initial_board().to_vec(),
                        position_id: "4HPwATDgc/ABMA".into(),
                        gnubg_match_id: "cAgAAAAAAAAA".into(),
                        notation: String::new(),
                    },
                    players: ["White".into(), "Black".into()],
                    engine: "gnubg".into(),
                    plies: Some(2),
                    depth: None,
                    method: None,
                    source: None,
                }];
                s.load_current_question(None, cx);
                cx.notify();
            });
            window.render_frame(cx);
            assert!(modal.read(cx).build_pending_answer().is_none());
            for label in labels {
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(false)
                );
            }
            for (index, label) in labels.into_iter().enumerate() {
                window.within(group).click(index, cx);
                window.render_frame(cx);
                assert_eq!(
                    window.within(group).find_by_label(label).checked(),
                    Some(true)
                );
                let state = modal.read(cx);
                assert!(matches!(
                    (label, state.build_pending_answer()),
                    (
                        "No double",
                        Some(PracticeAnswer::CubeOffer {
                            action: CubeOfferAction::NoDouble
                        })
                    ) | (
                        "Double",
                        Some(PracticeAnswer::CubeOffer {
                            action: CubeOfferAction::Double
                        })
                    ) | (
                        "Take",
                        Some(PracticeAnswer::CubeResponse {
                            action: CubeResponseAction::Take
                        })
                    ) | (
                        "Pass",
                        Some(PracticeAnswer::CubeResponse {
                            action: CubeResponseAction::Drop
                        })
                    )
                ));
                assert!(state.attempt.is_none() && state.revealed.is_none());
            }
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn cube_answer_radios_follow_clicks_and_shortcuts_in_both_reviews(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-flashcards", cx);
        for fsrs in [true, false] {
            for (kind, group, labels, keys) in [
                (
                    "cube_offer",
                    "study-cube-offer",
                    ["No double", "Double"],
                    ["n", "d"],
                ),
                (
                    "cube_response",
                    "study-cube-response",
                    ["Take", "Pass"],
                    ["t", "p"],
                ),
            ] {
                study.update(cx, |ws, cx| {
                    let round = cube_practice_round(kind);
                    ws.fsrs.as_mut(cx).active = fsrs;
                    if fsrs {
                        ws.fsrs.update(cx, |state, cx| {
                            state.apply_next_card(
                                NextCard {
                                    home: None,
                                    card: round.card,
                                    counts: ReviewCounts {
                                        total: 1,
                                        due: 1,
                                        new: 0,
                                        new_available: 0,
                                    },
                                    active_attempt: None,
                                },
                                None,
                                cx,
                            )
                        });
                    } else {
                        ws.practice_round
                            .update(cx, |state, cx| state.apply_round(round, None, window, cx));
                    }
                    window.focus(&ws.focus_handle, cx);
                    cx.notify();
                });
                window.render_frame(cx);
                for label in labels {
                    assert_eq!(
                        window.within(group).find_by_label(label).checked(),
                        Some(false)
                    );
                }
                for (index, label) in labels.into_iter().enumerate() {
                    window.within(group).click(index, cx);
                    window.render_frame(cx);
                    assert_eq!(
                        window.within(group).find_by_label(label).checked(),
                        Some(true)
                    );
                }
                for (key, label) in keys.into_iter().zip(labels) {
                    window.press(key, cx);
                    assert_eq!(
                        window.within(group).find_by_label(label).checked(),
                        Some(true)
                    );
                }
                let ws = study.read(cx);
                let answer = if fsrs {
                    assert!(ws.fsrs.read(cx).effective_revealed().is_none());
                    ws.fsrs.read(cx).build_pending_answer()
                } else {
                    assert!(
                        ws.practice_round
                            .read(cx)
                            .round
                            .as_ref()
                            .unwrap()
                            .result
                            .is_none()
                    );
                    ws.practice_round.read(cx).build_pending_answer()
                };
                assert!(matches!(
                    (kind, answer),
                    (
                        "cube_offer",
                        Some(PracticeAnswer::CubeOffer {
                            action: CubeOfferAction::Double
                        })
                    ) | (
                        "cube_response",
                        Some(PracticeAnswer::CubeResponse {
                            action: CubeResponseAction::Drop
                        })
                    )
                ));
            }
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn practice_round_confidence_and_diagnosis_are_optional(cx: &mut gpui_kit::TestAppContext) {
    use super::fsrs_review::RoundDiagnosis;
    use neondojo::learning::RoundResult;

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-flashcards", cx);
        study.update(cx, |ws, cx| {
            ws.practice_round.as_mut(cx).round = Some(cube_practice_round("cube_offer"));
            cx.notify();
        });
        window.render_frame(cx);
        for (index, label) in ["Sure", "Unsure"].into_iter().enumerate() {
            assert_eq!(
                window
                    .within("round-confidence")
                    .find_by_label(label)
                    .checked(),
                Some(false)
            );
            window.within("round-confidence").click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .within("round-confidence")
                    .find_by_label(label)
                    .checked(),
                Some(true)
            );
            assert_eq!(
                study.read(cx).practice_round.read(cx).confidence,
                Some(index == 0)
            );
        }
        study.update(cx, |ws, cx| {
            let mut practice = ws.practice_round.as_mut(cx);
            let confidence = practice.confidence;
            let round = practice.round.as_mut().unwrap();
            assert!(round.result.is_none());
            round.result = Some(RoundResult {
                answer: CardAnswer {
                    solution: None,
                    notes: String::new(),
                    tags: vec![],
                    played: String::new(),
                },
                evaluation: None,
                submitted: None,
                confidence,
            });
            drop(practice);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window
                .within("round-diagnosis")
                .find_by_label("No diagnosis")
                .checked(),
            Some(true)
        );
        for (index, label, diagnosis) in [
            (1usize, "Missed pattern", Some(RoundDiagnosis::Pattern)),
            (2, "Unclear principle", Some(RoundDiagnosis::Principle)),
            (3, "Calculation", Some(RoundDiagnosis::Calculation)),
            (0, "No diagnosis", None),
        ] {
            window.within("round-diagnosis").click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window
                    .within("round-diagnosis")
                    .find_by_label(label)
                    .checked(),
                Some(true)
            );
            assert_eq!(study.read(cx).practice_round.read(cx).diagnosis, diagnosis);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn manage_deck_picker_updates_rename_and_disarms_delete(cx: &mut gpui_kit::TestAppContext) {
    let picker = "manage-deck-picker";
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        study.update(cx, |ws, cx| {
            ws.flashcards.as_mut(cx).decks = ["Blitz", "Holding", "Race", "Opening", "Bearoff"]
                .map(|name| Deck {
                    id: Uuid::new_v4(),
                    name: name.into(),
                    version: 1,
                    card_count: 1,
                    due_count: 0,
                    review_due_count: 0,
                    new_count: 0,
                    today_due_count: 0,
                    created_at: Utc::now(),
                })
                .into();
            ws.open_deck_management(window, cx);
        });
        window.render_frame(cx);
        assert_eq!(window.find("deck-rename-input").value(), Some("Blitz"));
        window.click("deck-delete-arm", cx);
        assert!(window.find("deck-delete-confirm").visible());
        window.click(picker, cx);
        window.input("bear", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find(picker).value(),
            Some("Bearoff (1 card in deck)")
        );
        assert_eq!(window.find("deck-rename-input").value(), Some("Bearoff"));
        assert!(window.try_find("deck-delete-confirm").is_none());
        assert!(window.find("deck-delete-arm").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
async fn batch_deck_picker_uses_eligible_destinations(cx: &mut gpui_kit::TestAppContext) {
    let picker = "batch-deck-picker";
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-flashcards", cx);
        study.read(cx).flashcards.clone().update(cx, |cards, cx| {
            cards.decks = ["Source", "Holding", "Race", "Opening", "Bearoff"]
                .map(|name| Deck {
                    id: Uuid::new_v4(),
                    name: name.into(),
                    version: 1,
                    card_count: 1,
                    due_count: 0,
                    review_due_count: 0,
                    new_count: 0,
                    today_due_count: 0,
                    created_at: Utc::now(),
                })
                .into();
            let source = cards.decks[0].id;
            cards.selected_deck = source.to_string();
            cards.selection.toggle(common::SelectedCardMeta {
                id: Uuid::new_v4(),
                version: 1,
                tags_version: 1,
                deck_ids: vec![source],
            });
            cx.notify();
        });
        window.render_frame(cx);
        window.click("cards-batch-move", cx);
        let radios = window
            .within(picker)
            .find_all_by_role(gpui_kit::Role::RadioButton);
        assert_eq!(radios.len(), 4);
        assert!(
            radios
                .iter()
                .all(|radio| radio.label() != Some("Source (1 card in deck)"))
        );
        assert_eq!(
            window
                .within(picker)
                .find_by_label("Holding (1 card in deck)")
                .checked(),
            Some(true)
        );
        window.within(picker).click(3usize, cx);
        assert_eq!(
            window
                .within(picker)
                .find_by_label("Bearoff (1 card in deck)")
                .checked(),
            Some(true)
        );
        window.click("batch-cancel", cx);
        window.click("cards-batch-add", cx);
        assert_eq!(window.find(picker).value(), Some("Source (1 card in deck)"));
        window.click(picker, cx);
        window.input("race", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(picker).value(), Some("Race (1 card in deck)"));
        assert_eq!(study.read(cx).flashcards.read(cx).selection.len(), 1);
        window.click("batch-cancel", cx);
        study.read(cx).flashcards.clone().update(cx, |cards, cx| {
            cards.decks.clear();
            cards.selected_deck = ALL_CARDS_DECK.into();
            cx.notify();
        });
        window.render_frame(cx);
        window.click("cards-batch-add", cx);
        assert_eq!(window.find("batch-confirm").disabled(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn transfer_radios_set_up_a_round_without_starting_it(cx: &mut gpui_kit::TestAppContext) {
    use neondojo::learning::CardKind;

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-flashcards", cx);
        window.click("flashcards-study-tools", cx);
        window.render_frame(cx);
        let groups = [
            ("transfer-stage-group", "Baseline", 1usize, "Follow-up"),
            ("transfer-plan-group", "Opening", 5, "Anchoring"),
            ("transfer-kind-group", "Checker play", 2, "Take / pass"),
        ];
        for (group, initial, index, _) in groups {
            assert_eq!(
                window.within(group).find_by_label(initial).checked(),
                Some(true)
            );
            window.within(group).click(index, cx);
            window.render_frame(cx);
        }
        window.within("transfer-stage-group").click(1usize, cx);
        window.click("flashcards-study-tools", cx);
        window.click("flashcards-study-tools", cx);
        window.render_frame(cx);
        for (group, initial, _, selected) in groups {
            assert_eq!(
                window.within(group).find_by_label(initial).checked(),
                Some(false)
            );
            assert_eq!(
                window.within(group).find_by_label(selected).checked(),
                Some(true)
            );
        }
        let practice = study.read(cx).practice_round.read(cx);
        assert!(practice.transfer_follow_up);
        assert_eq!(practice.transfer_game_plan, GamePlan::Anchoring);
        assert_eq!(practice.transfer_kind, CardKind::CubeResponse);
        assert!(!practice.loading);
        assert!(practice.round.is_none());
        window.within("transfer-stage-group").click(0usize, cx);
        assert!(!study.read(cx).practice_round.read(cx).transfer_follow_up);
    })
    .unwrap();
}

#[gpui_kit::test]
fn anki_deck_sync_switch_reflects_the_selected_decks_profile(cx: &mut gpui_kit::TestAppContext) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("study-tab-flashcards", cx);
        let switch = "deck-auto-sync-toggle";
        assert!(window.try_find(switch).is_none());
        let deck_id = Uuid::new_v4();
        for linked in [false, true] {
            study.update(cx, |ws, cx| {
                ws.flashcards.update(cx, |state, _| {
                    state.selected_deck = deck_id.to_string();
                    state.deck_auto_sync = Some(neondojo::learning::AutoSyncSettings {
                        profile: linked.then(|| "Practice".into()),
                        ..Default::default()
                    });
                });
                cx.notify();
            });
            window.render_frame(cx);
            let control = window.find(switch);
            assert_eq!(control.checked(), Some(linked));
            assert_eq!(control.label(), Some("Sync reviews automatically"));
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn flashcard_filter_radios_combine_and_clear_independently(cx: &mut gpui_kit::TestAppContext) {
    use neondojo::learning::{CardKind, CardReviewState};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-flashcards", cx);
        window.click("card-filter-advanced-toggle", cx);
        window.render_frame(cx);
        let groups = [
            ("card-kind-group", "All card types", 3usize, "Take / pass"),
            ("card-status-group", "Any review status", 2, "Due"),
            ("card-plan-group", "Any", 6, "Anchoring"),
        ];
        for (group, initial, index, selected) in groups {
            assert_eq!(
                window.within(group).find_by_label(initial).checked(),
                Some(true)
            );
            study.update(cx, |ws, cx| ws.flashcards.as_mut(cx).page = 3);
            window.within(group).click(index, cx);
            window.render_frame(cx);
            assert_eq!(
                window.within(group).find_by_label(selected).checked(),
                Some(true)
            );
            assert_eq!(study.read(cx).flashcards.read(cx).page, 1);
        }
        let cards = study.read(cx).flashcards.read(cx);
        let query = cards.filters.to_query(
            &cards.selected_deck,
            cards.page,
            Some(cards.page_size as i64),
        );
        assert_eq!(query.kind, Some(CardKind::CubeResponse));
        assert_eq!(query.status, Some(CardReviewState::Due));
        assert_eq!(query.game_plan, Some(GamePlan::Anchoring));

        window.click("card-filter-advanced-toggle", cx);
        window.click("filter-chip-remove-status", cx);
        window.click("card-filter-advanced-toggle", cx);
        window.render_frame(cx);
        for (group, checked) in [
            ("card-kind-group", "Take / pass"),
            ("card-status-group", "Any review status"),
            ("card-plan-group", "Anchoring"),
        ] {
            assert_eq!(
                window.within(group).find_by_label(checked).checked(),
                Some(true)
            );
        }
        window.click(
            gpui_kit::ElementId::NamedChild(
                std::sync::Arc::new("card-applied-filters".into()),
                "filter-chips-clear-all".into(),
            ),
            cx,
        );
        window.render_frame(cx);
        for (group, initial, _, _) in groups {
            assert_eq!(
                window.within(group).find_by_label(initial).checked(),
                Some(true)
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn recurring_mistake_game_plan_radios_follow_filter_and_chip(cx: &mut gpui_kit::TestAppContext) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-mistakes", cx);
        window.render_frame(cx);
        let group = "mistakes-plan-group";
        let chip = "filter-chip-remove-plan";
        assert_eq!(
            window.within(group).find_by_label("Any").checked(),
            Some(true)
        );
        for (index, &plan) in common::ALL_GAME_PLANS.iter().enumerate() {
            window.within(group).click(index + 1, cx);
            window.render_frame(cx);
            let label = game_plan_label(current_locale(cx), plan);
            assert_eq!(
                window.within(group).find_by_label(label).checked(),
                Some(true)
            );
            assert_eq!(study.read(cx).mistakes.read(cx).game_plan, Some(plan));
            assert!(window.find(chip).visible());
        }
        window.within(group).click(0usize, cx);
        window.render_frame(cx);
        assert_eq!(study.read(cx).mistakes.read(cx).game_plan, None);
        assert!(window.try_find(chip).is_none());
        window.within(group).click(1usize, cx);
        window.click(chip, cx);
        window.render_frame(cx);
        assert_eq!(
            window.within(group).find_by_label("Any").checked(),
            Some(true)
        );
        assert_eq!(study.read(cx).mistakes.read(cx).game_plan, None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn independent_only_checkboxes_share_the_saved_study_filter(cx: &mut gpui_kit::TestAppContext) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        let mut state = LocalUiState::default();
        state.study.independent_only = true;
        configure_app(state, false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let overview = "study-overview-independent-toggle";
        let mistakes = "mistakes-independent-toggle";
        let remove = "filter-chip-remove-independent";
        window.render_frame(cx);
        assert_eq!(window.find(overview).checked(), Some(true));
        window.click(overview, cx);
        assert!(!cx.global::<LocalUiState>().study.independent_only);
        window.click("study-tab-mistakes", cx);
        window.render_frame(cx);
        assert_eq!(window.find(mistakes).checked(), Some(false));
        assert!(window.try_find(remove).is_none());
        window.click(mistakes, cx);
        window.render_frame(cx);
        assert!(window.find(remove).visible());
        assert!(cx.global::<LocalUiState>().study.independent_only);
        assert_eq!(
            study
                .read(cx)
                .mistake_group_query(GamePlan::Opening, MistakeKind::Checker, cx)
                .independent_only,
            Some(true)
        );
        window.click("study-tab-overview", cx);
        window.render_frame(cx);
        assert_eq!(window.find(overview).checked(), Some(true));
        window.click("study-tab-mistakes", cx);
        window.click(remove, cx);
        window.render_frame(cx);
        assert_eq!(window.find(mistakes).checked(), Some(false));
        assert!(!study.read(cx).independent_only);
        assert!(!cx.global::<LocalUiState>().study.independent_only);
    })
    .unwrap();
}

#[gpui_kit::test]
fn mistakes_tab_follows_my_player_profile_until_a_player_is_picked(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mistakes = |resolved: Option<&str>| neondojo::recurring_mistakes::Mistakes {
        players: vec!["Alex".into(), "Alex Rivera".into(), "Sam".into()],
        groups: Vec::new(),
        analyzed_decisions: 0,
        analyzed_matches: 0,
        resolved_player: resolved.map(str::to_owned),
        player_matches: 0,
        unanalyzed_matches: 0,
    };
    let (_, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update(|cx| {
        study.update(cx, |ws, cx| {
            ws.active_tab = StudyTab::Mistakes;
            ws.apply_mistakes(Ok(mistakes(None)), cx);
            assert_eq!(ws.selected_player, "");

            ws.apply_mistakes(Ok(mistakes(Some("Alex Rivera"))), cx);
            assert_eq!(ws.selected_player, "Alex Rivera");
            // The database filter can hide the profile. The selection stays.
            ws.apply_mistakes(Ok(mistakes(None)), cx);
            assert_eq!(ws.selected_player, "Alex Rivera");
            ws.apply_mistakes(Ok(mistakes(Some("Sam"))), cx);
            assert_eq!(ws.selected_player, "Sam");

            ws.set_selected_player("Alex".into(), cx);
            ws.apply_mistakes(Ok(mistakes(Some("Sam"))), cx);
            assert_eq!(ws.selected_player, "Alex");
        });
    });
}

#[gpui_kit::test]
async fn headless_study_searches_all_players_and_databases(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Bounds, WindowBounds, point, size};
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1000.), px(680.)),
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut ws = StudyWorkspace::new(window, cx);
                let players: Vec<_> = (1..=20).map(|i| format!("Player {i:02}")).collect();
                ws.mistakes.as_mut(cx).databases = (1..=16)
                    .map(|n| neondojo::databases::Database {
                        id: Uuid::from_u128(n),
                        name: format!("Study DB {n:02}"),
                        description: String::new(),
                        version: 1,
                        is_default: false,
                        is_system: false,
                        created_at: Utc::now(),
                        updated_at: Utc::now(),
                        match_count: 0,
                        analyzed_count: 0,
                        eligible_count: 0,
                    })
                    .collect();
                ws.selected_player = players[0].clone();
                ws.overview_player_picker
                    .as_mut(cx)
                    .set_players(players.clone());
                ws.mistakes_player_picker.as_mut(cx).set_players(players);
                ws
            })
        })
        .unwrap()
    });

    for (tab_id, picker_id) in [
        ("study-tab-overview", "study-overview-player"),
        ("study-tab-mistakes", "mistakes-player"),
    ] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(tab_id, cx);
            window.render_frame(cx);
            window.click(picker_id, cx);
            assert_eq!(window.find(picker_id).expanded(), Some(true));
            window.input("Player 01", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update_window(window, |_, window, cx| window.press("enter", cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(picker_id).value(), Some("Player 01"));
            window.click(picker_id, cx);
            // The last option is below the initial popup viewport.
            for _ in 1..20 {
                window.press("down", cx);
            }
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(picker_id).expanded(), Some(false));
            assert_eq!(window.find(picker_id).value(), Some("Player 20"));
            let workspace = study.read(cx);
            assert_eq!(workspace.selected_player, "Player 20");
            if workspace.active_tab == StudyTab::Mistakes {
                let query = workspace.mistakes.read(cx).build_query(
                    &workspace.selected_player,
                    workspace.independent_only,
                    None,
                    cx,
                );
                assert_eq!(query.player.as_deref(), Some("Player 20"));
            }
        })
        .unwrap();
    }
    cx.update_window(window, |_, window, cx| {
        window.click("mistakes-database", cx);
        window.input("Study DB 16", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.update_window(window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("mistakes-database").value(),
            Some("Study DB 16")
        );
        assert_eq!(
            study.read(cx).mistakes.read(cx).database_id,
            Some(Uuid::from_u128(16))
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn study_history_charts_the_full_page_and_updates_details_on_hover(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::workspaces::positions::practice_chart::{inner_plot_bounds, map_norm_point};
    use gpui_kit::{InputEvent, MouseMoveEvent};
    use neondojo::similar_positions::{SimilarPracticeHistory, SimilarPracticeSummary};

    let round = |n: u128| {
        let loss = n as f64 / 1000.0;
        SimilarPracticeSummary {
            id: Uuid::from_u128(n),
            completed_at: chrono::DateTime::from_timestamp(1_700_000_000 + n as i64 * 60, 0)
                .unwrap(),
            total_positions: 1,
            scored_moves: 1,
            missed_moves: 0,
            total_equity_loss: loss,
            average_equity_loss: loss,
            is_retry: n.is_multiple_of(2),
        }
    };
    let (window, study) = cx
        .update(|cx| {
            gpui_kit::init(cx);
            configure_app(LocalUiState::default(), false, cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| StudyWorkspace::new(window, cx))
            })
        })
        .unwrap();

    cx.update_window(window, |_, window, cx| {
        study.update(cx, |ws, cx| {
            ws.active_tab = StudyTab::History;
            ws.history.update(cx, |state, cx| {
                state.apply_similar_page(
                    SimilarPracticeHistory {
                        items: (6..=30).rev().map(round).collect(),
                        next_cursor: Some(Uuid::from_u128(6)),
                    },
                    false,
                    cx,
                )
            });
            cx.notify();
        });
        window.render_frame(cx);

        let chart = study.read(cx).history.read(cx).similar_chart.clone();
        let header = window
            .within("history-similar-table")
            .find("heading")
            .bounds();
        let row = window.find("history-similar-row-0").bounds();
        assert_eq!(row.size.width, header.size.width);
        let layout = chart.read(cx).layout().unwrap();
        assert_eq!(layout.points.len(), 25);
        assert_eq!(
            chart.read(cx).selected_round_id(),
            Some(Uuid::from_u128(30))
        );
        assert!(window.find("similar-practice-chart-callout").visible());

        let first = &layout.points[0];
        let bounds = window.find("similar-practice-chart-canvas").bounds();
        let position = map_norm_point(inner_plot_bounds(bounds), first.norm_x, first.norm_y);
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(chart.read(cx).selected_round_id(), Some(Uuid::from_u128(6)));

        study.update(cx, |ws, cx| {
            ws.history.update(cx, |state, cx| {
                state.apply_similar_page(
                    SimilarPracticeHistory {
                        items: (1..=5).rev().map(round).collect(),
                        next_cursor: None,
                    },
                    true,
                    cx,
                )
            });
        });
        let layout = chart.read(cx).layout().unwrap();
        assert_eq!(layout.points.len(), 30);
        assert_eq!(layout.points[0].id, Uuid::from_u128(1));
        assert_eq!(layout.points[29].id, Uuid::from_u128(30));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn headless_study_renders_all_5_tabs_anki_scoping_and_assessment_ref_chips(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
    });

    let emitted_events: Arc<Mutex<Vec<WorkspaceEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let emitted_clone = Arc::clone(&emitted_events);

    let (window, study) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                let entity = cx.new(|cx| StudyWorkspace::new(window, cx));
                cx.subscribe(&entity, move |_, event: &WorkspaceEvent, _| {
                    emitted_clone.lock().unwrap().push(event.clone());
                })
                .detach();
                entity
            })
        })
        .expect("open headless Study window");

    let match_id = Uuid::new_v4();
    let report_id = Uuid::new_v4();
    let anki_card_id = Uuid::new_v4();

    cx.update_window(window, |_, window, cx| {
        // 1. Overview tab renders cleanly by default
        window.render_frame(cx);
        assert_eq!(study.read(cx).active_tab(), StudyTab::Overview);
        assert!(window.find("study-overview-panel").visible());
        assert!(window.find("study-overview-next-action").visible());
        assert!(window.find("study-overview-due-card").visible());
        assert!(window.find("study-overview-mistakes-card").visible());

        // 2. Switch to Flashcards with >12 decks to verify deck filter input appears
        window.click("study-tab-flashcards", cx);
        study.update(cx, |ws, cx| {
            let now = Utc::now();
            ws.flashcards.as_mut(cx).decks = (1..=14)
                .map(|i| Deck {
                    id: Uuid::new_v4(),
                    name: format!("Group::Deck {i}"),
                    version: 1,
                    card_count: 10,
                    due_count: 2,
                    review_due_count: 2,
                    new_count: 0,
                    today_due_count: 2,
                    created_at: now,
                })
                .collect();
            let deck = &ws.flashcards.read(cx).decks[5];
            ws.overview.as_mut(cx).summary = Some(neondojo::learning::LearningSummary {
                card_count: 2,
                due_count: 1,
                review_due_count: 1,
                new_count: 0,
                new_cards_per_day: 10,
                new_available_today: 0,
                today_count: 1,
                next_due_at: None,
                next_deck: Some(neondojo::learning::StudyDeck {
                    id: deck.id,
                    name: deck.name.clone(),
                }),
                reviews_today: 0,
                retention_7d: None,
                streak_days: 0,
                activity: Default::default(),
                upcoming_7d: [0; 7],
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(study.read(cx).active_tab(), StudyTab::Flashcards);
        assert!(window.find("study-flashcards-panel").visible());
        assert!(
            window.find("deck-filter-wrapper").visible(),
            "deck filter input must appear when decks > 12"
        );

        let recommended_deck = study.read(cx).flashcards.read(cx).decks[5].id;
        window.click("flashcards-study-now", cx);
        assert_eq!(study.read(cx).fsrs.read(cx).deck_id, Some(recommended_deck));
        assert!(study.read(cx).fsrs.read(cx).active);

        // 3. FSRS Review: check answer vs rating separation + scoped AnkiCardFaceView
        study.update(cx, |ws, cx| {
            ws.fsrs.as_mut(cx).active = true;
            ws.fsrs.as_mut(cx).deck_id = Some(ws.flashcards.read(cx).decks[0].id);
            ws.fsrs.as_mut(cx).deck_name = "Anki Deck".into();
            ws.fsrs.update(cx, |state, cx| {
                state.apply_next_card(
                    NextCard {
                        home: None,
                        card: Some(CardQuestion {
                            id: anki_card_id,
                            version: 1,
                            kind: "anki".into(),
                            position: None,
                            players: [String::new(), String::new()],
                            prompt: "Third-party Anki card".into(),
                            source: None,
                            due_at: Utc::now(),
                            review_count: 0,
                            tags_version: 1,
                            stability: None,
                            difficulty: None,
                            last_review: None,
                            game_plan: None,
                        }),
                        counts: ReviewCounts {
                            total: 1,
                            due: 1,
                            new: 0,
                            new_available: 0,
                        },
                        active_attempt: None,
                    },
                    None,
                    cx,
                )
            });
            assert!(
                !ws.fsrs.read(cx).can_submit_rating(),
                "rating must stay blocked before reveal/check"
            );
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("study-fsrs-review").visible());
        assert!(
            window.find("anki-card-face-view").visible(),
            "AnkiCardFaceView must mount when card.kind == 'anki'"
        );

        // Reveal card -> rating bar appears and can_submit_rating() flips true
        study.update(cx, |ws, cx| {
            ws.fsrs.update(cx, |state, cx| {
                state.apply_revealed(
                    RevealedCard {
                        card_id: anki_card_id,
                        version: 1,
                        answer: CardAnswer {
                            solution: None,
                            notes: String::new(),
                            tags: Vec::new(),
                            played: String::new(),
                        },
                        intervals: RatingIntervals {
                            again: 600,
                            hard: 3600,
                            good: 86_400,
                            easy: 345_600,
                        },
                        session_id: Uuid::new_v4(),
                    },
                    cx,
                )
            });
            assert!(ws.fsrs.read(cx).can_submit_rating());
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("fsrs-rating-bar").visible());
        study.update(cx, |ws, cx| ws.fsrs.update(cx, |state, cx| state.stop(cx)));

        // 4. Reports + Structured JSON AI Assessment with clickable game.decision ref chips
        study.update(cx, |ws, cx| {
            ws.open_report_for_match(match_id, cx);
            {
                let mut reports = ws.reports.as_mut(cx);
                reports.open_report_id = Some(report_id);
                reports.open_loading = false;
                reports.detail_tab = ReportDetailTab::Assessment;
            }
            ws.reports.as_mut(cx).open_session = Some(PlaySession {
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
                library_match_id: Some(match_id),
                learning_used: false,
                game_learning_used: false,
                money_session_ended: false,
                match_forfeited: false,
                study_report_id: Some(report_id),
                study_report_version: Some(1),
                review_game_no: None,
                review: Some(sample_review()),
                play_mode: PlayMode::Coach,
                tutor_threshold: 0.04,
                error_thresholds: Default::default(),
                training_auto_analysis: true,
                analysis_plies: 3,
                pending_decision: None,
                decisions: Vec::new(),
                id: report_id,
                version: 1,
                human_player: 0,
                human_name: "Alice".into(),
                match_length: 7,
                bearoff_direction: "right".into(),
                engine: PlayEngine {
                    id: "gnubg".into(),
                    version: "1.08".into(),
                    plies: 3,
                    top_two: false,
                    difficulty: None,
                },
                position: Position {
                    cube_enabled: Some(true),
                    id: Uuid::new_v4(),
                    match_uuid: match_id,
                    ordinal: 0,
                    game_no: 2,
                    ply: 1,
                    player: 0,
                    dice: vec![3, 1],
                    board: initial_board().to_vec(),
                    position_id: "4HPwATDgc/ABMA".into(),
                    gnubg_match_id: "MAAAAAAAAAAA".into(),
                    notation: String::new(),
                },
                phase: PlayPhase::MatchOver,
                can_double: false,
                legal_moves: Vec::new(),
                legal_turns: None,
                history: Vec::new(),
                scores: [7, 4],
                game_no: 2,
                winner: Some(0),
                opening: None,
            });
            ws.reports.as_mut(cx).set_assessments(AssessmentState {
                availability: Availability::Ready,
                abbreviated_match: false,
                prompts: vec![
                    AssessmentChoice {
                        id: Uuid::from_u128(1),
                        name: "Match coach".into(),
                        is_default: true,
                    },
                    AssessmentChoice {
                        id: Uuid::from_u128(2),
                        name: "Quick review".into(),
                        is_default: false,
                    },
                    AssessmentChoice {
                        id: Uuid::from_u128(3),
                        name: "Practice plan".into(),
                        is_default: false,
                    },
                ],
                jobs: vec![
                    AssessmentJob {
                        prompt_id: Uuid::from_u128(1),
                        prompt_name: Some("Match coach".into()),
                        status: AssessmentStatus::Completed,
                        model: "gpt-5".into(),
                        reasoning_effort: None,
                        error: None,
                        result: Some(Assessment {
                            summary: "Solid race, missed key opening point.".into(),
                            next_match_focus: "Prioritize 5-point anchor and inner points.".into(),
                            topics: vec![Topic {
                                topic: TopicName::Opening,
                                observation: "Missed making the 5-point on 3-1.".into(),
                                evidence_refs: vec!["2:14".into()],
                            }],
                            key_decisions: vec![KeyDecision {
                                evidence_ref: "2:14".into(),
                                explanation: "8/5 6/5 dominates 13/10 24/23.".into(),
                                next_question: "Which point builds the strongest prime?".into(),
                            }],
                            training: vec![Training {
                                focus: "Opening 3-1".into(),
                                exercise: "Drill opening replies".into(),
                                success_criterion: "0 blunders".into(),
                                evidence_refs: vec!["2:14".into()],
                            }],
                            limitations: vec!["Single match sample".into()],
                        }),
                    },
                    AssessmentJob {
                        prompt_id: Uuid::from_u128(2),
                        prompt_name: Some("Quick review".into()),
                        status: AssessmentStatus::Running,
                        model: "test".into(),
                        reasoning_effort: None,
                        error: None,
                        result: None,
                    },
                ],
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(study.read(cx).active_tab(), StudyTab::Reports);
        assert!(window.find("study-match-assessment-panel").visible());
        assert!(window.find("assessment-summary").visible());
        assert!(window.find("assessment-topics").visible());
        assert!(window.find("assessment-key-decisions").visible());
        assert!(window.find("assessment-training").visible());
        assert!(window.find("assessment-limitations").visible());

        // The menu remains available with one saved and another running. Opening
        // or dismissing it leaves the current result alone.
        window.click("assessment-create-btn", cx);
        window.render_frame(cx);
        assert!(window.find("popup-menu").visible());
        for label in [
            "Match coach · Saved",
            "Quick review · Running",
            "Practice plan",
        ] {
            assert!(window.within("popup-menu").find_by_label(label).visible());
        }
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.find("assessment-summary").visible());
        window.click("assessment-view-00000000-0000-0000-0000-000000000002", cx);
        window.render_frame(cx);
        assert!(window.find("assessment-active-status").visible());
        assert!(window.try_find("assessment-summary").is_none());
        assert!(window.find("assessment-cancel-btn").visible());
        study.update(cx, |ws, cx| {
            let mut reports = ws.reports.as_mut(cx);
            let mut update = reports.assessment.take().unwrap();
            // The original prompt was renamed and its old name reused.
            update.jobs[0].prompt_name = Some("My coach".into());
            update.jobs[1].prompt_name = Some("My coach".into());
            reports.set_assessments(update);
            assert_eq!(reports.selected_prompt_id, Some(Uuid::from_u128(2)));
        });
        window.render_frame(cx);
        assert!(
            window
                .within("study-match-assessment-panel")
                .find_by_label("My coach (2)")
                .visible()
        );
        assert!(
            window
                .within("study-match-assessment-panel")
                .find_by_label("My coach · Running")
                .visible()
        );
        // A cancelled job says so and offers nothing more to cancel.
        study.update(cx, |ws, cx| {
            let mut reports = ws.reports.as_mut(cx);
            let mut update = reports.assessment.take().unwrap();
            update.jobs[1].status = AssessmentStatus::Failed;
            update.jobs[1].error = Some(neondojo::match_assessment::Failure::Cancelled);
            reports.set_assessments(update);
        });
        window.render_frame(cx);
        assert!(window.find("assessment-failed-banner").visible());
        assert!(window.try_find("assessment-cancel-btn").is_none());
        assert!(
            window
                .within("study-match-assessment-panel")
                .find_by_label("My coach · Cancelled")
                .visible()
        );
        window.click("assessment-view-00000000-0000-0000-0000-000000000001", cx);
        window.render_frame(cx);
        assert!(window.find("assessment-summary").visible());

        // Find must stay in the archived assessment, including matches in later sections.
        study.update(cx, |ws, cx| {
            ws.focus_search(window, cx);
            ws.report_find_input
                .update(cx, |input, cx| input.set_value("5-point", window, cx));
        });
        window.render_frame(cx);
        assert_eq!(study.read(cx).active_tab(), StudyTab::Reports);
        assert!(study.read(cx).report_find_open);
        assert!(window.find("close-report-find").visible());
        window.click("close-report-find", cx);
        window.render_frame(cx);

        // Click `2.14` ref chip -> opens preview + click `Open in Analysis` emits event
        window.click("assessment-topic-ref-0-0", cx);
        window.render_frame(cx);
        assert!(window.find("study-report-decision-preview").visible());

        window.click("preview-open-in-analysis", cx);
        window.render_frame(cx);

        // Switch to Decisions & Attempts tab
        window.click("report-tab-decisions", cx);
        window.render_frame(cx);
        assert!(window.find("study-play-learning-review").visible());
        assert_eq!(
            window.find("play-learning-review-decisions").role(),
            Some(gpui_kit::accesskit::Role::Table),
        );
        assert_eq!(
            window.find("learning-review-row-0").role(),
            Some(gpui_kit::accesskit::Role::Row),
        );

        // 5. Switch to Recurring Mistakes tab
        window.click("study-tab-mistakes", cx);
        window.render_frame(cx);
        assert_eq!(study.read(cx).active_tab(), StudyTab::Mistakes);
        assert!(window.find("study-mistakes-panel").visible());

        // 6. Switch to Practice History tab
        window.click("study-tab-history", cx);
        window.render_frame(cx);
        assert_eq!(study.read(cx).active_tab(), StudyTab::History);
        assert!(window.find("study-history-panel").visible());

        // 7. Visibility toggle hides cleanly (renders 0-size hidden sentinel)
        study.update(cx, |ws, cx| ws.set_visible(false, cx));
        window.render_frame(cx);
        assert!(!study.read(cx).visible);
        assert!(!window.find("study-workspace-hidden").visible());
    })
    .expect("render all 5 Study sub-tabs in headless mode");

    let events = emitted_events.lock().unwrap();
    assert!(
        events.iter().any(|ev| matches!(
            ev,
            WorkspaceEvent::OpenMatchInAnalysis {
                match_id: mid,
                game_no: Some(2),
                decision_no: Some(14),
                ..
            } if *mid == match_id
        )),
        "clicking Open in Analysis on ref chip must emit OpenMatchInAnalysis(match_id, game=2, decision=14)"
    );
}

fn opening_checker_position() -> Position {
    Position {
        cube_enabled: Some(true),
        id: Uuid::new_v4(),
        match_uuid: Uuid::new_v4(),
        ordinal: 1,
        game_no: 1,
        ply: 1,
        player: 0,
        dice: vec![3, 1],
        board: neondojo::backgammon::initial_board().to_vec(),
        position_id: "4HPwATDgc/ABMA".into(),
        gnubg_match_id: "cAgAAAAAAAAA".into(),
        notation: String::new(),
    }
}

#[test]
fn checker_exercise_controller_plays_opening_31_and_undoes() {
    let pos = opening_checker_position();
    let mut ctrl = common::CheckerExerciseController::from_position(&pos, None);
    assert!(!ctrl.is_complete());
    // Single-click 8 advances with preferred first die (3) -> 8/5
    assert!(ctrl.handle_point_click(8));
    assert!(!ctrl.is_complete());
    assert_eq!(ctrl.play_steps().len(), 1);
    // With only the 1-die remaining, clicking 6 plays 6/5
    assert!(ctrl.handle_point_click(6));
    assert!(ctrl.is_complete());
    assert_eq!(ctrl.play_steps().len(), 2);
    assert!(ctrl.undo_step());
    assert!(!ctrl.is_complete());
    assert_eq!(ctrl.play_steps().len(), 1);
}

#[gpui_kit::test]
fn flashcard_move_preview_radios_follow_reveal(cx: &mut gpui_kit::TestAppContext) {
    use crate::review::preview_controls::ArrowComparisonTarget;

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.click("study-tab-flashcards", cx);
        let card_id = study.update(cx, |ws, cx| {
            let mut card = study_card_question("checker");
            card.position = Some(opening_checker_position());
            let id = card.id;
            ws.fsrs.as_mut(cx).active = true;
            ws.fsrs.update(cx, |state, cx| {
                state.apply_next_card(
                    NextCard {
                        home: None,
                        card: Some(card),
                        counts: ReviewCounts {
                            total: 1,
                            due: 1,
                            new: 0,
                            new_available: 0,
                        },
                        active_attempt: None,
                    },
                    None,
                    cx,
                )
            });
            cx.notify();
            id
        });
        let group = "fsrs-arrow-target";
        window.render_frame(cx);
        assert!(window.try_find(group).is_none());
        study.update(cx, |ws, cx| {
            ws.fsrs.update(cx, |state, cx| {
                state.apply_revealed(
                    RevealedCard {
                        card_id,
                        version: 1,
                        session_id: Uuid::new_v4(),
                        answer: CardAnswer {
                            solution: None,
                            notes: String::new(),
                            tags: vec![],
                            played: "13/10 24/23".into(),
                        },
                        intervals: RatingIntervals {
                            again: 600,
                            hard: 3600,
                            good: 86400,
                            easy: 345600,
                        },
                    },
                    cx,
                )
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            window
                .within(group)
                .find_by_label("Best decision")
                .checked(),
            Some(true)
        );
        for (index, label, target) in [
            (1usize, "Your answer", ArrowComparisonTarget::YourMove),
            (0, "Best decision", ArrowComparisonTarget::BestPlay),
        ] {
            window.within(group).click(index, cx);
            window.render_frame(cx);
            assert_eq!(study.read(cx).fsrs.read(cx).arrow_target, target);
            assert_eq!(
                window.within(group).find_by_label(label).checked(),
                Some(true)
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
async fn fsrs_conflict_reload_clears_active_card_and_switches_anki_scoping(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);

        let atlas = Arc::new(Mutex::new(ThemeAtlasCache::new(None, 0)));
        let board_view = cx.new(|_| BoardView::new("test-fsrs-board", atlas));
        let mut fsrs = FsrsReviewState::new(board_view, cx);

        let anki_id = Uuid::new_v4();
        fsrs.apply_next_card(
            NextCard {
                home: None,
                card: Some(CardQuestion {
                    id: anki_id,
                    version: 1,
                    kind: "anki".into(),
                    position: None,
                    players: [String::new(), String::new()],
                    prompt: "Anki card".into(),
                    source: None,
                    due_at: Utc::now(),
                    review_count: 0,
                    tags_version: 1,
                    stability: None,
                    difficulty: None,
                    last_review: None,
                    game_plan: None,
                }),
                counts: ReviewCounts {
                    total: 1,
                    due: 1,
                    new: 1,
                    new_available: 1,
                },
                active_attempt: None,
            },
            None,
            cx,
        );
        assert!(fsrs.anki_face_view.read(cx).request().is_some());

        // 409 Conflict reload clears active card, records conflict notice, and clears AnkiCardFaceView
        fsrs.handle_conflict_reload("409 revision conflict".into(), cx);
        assert!(fsrs.current_card().is_none());
        assert_eq!(
            fsrs.conflict_notice.as_deref(),
            Some("409 revision conflict")
        );
        assert!(fsrs.anki_face_view.read(cx).request().is_none());

        // Native checker card must keep AnkiCardFaceView strictly cleared
        let checker_id = Uuid::new_v4();
        fsrs.apply_next_card(
            NextCard {
                home: None,
                card: Some(CardQuestion {
                    id: checker_id,
                    version: 1,
                    kind: "checker".into(),
                    position: Some(Position {
                        cube_enabled: Some(true),
                        id: Uuid::new_v4(),
                        match_uuid: Uuid::new_v4(),
                        ordinal: 1,
                        game_no: 1,
                        ply: 1,
                        player: 0,
                        dice: vec![3, 1],
                        board: neondojo::backgammon::initial_board().to_vec(),
                        position_id: "4HPwATDgc/ABMA".into(),
                        gnubg_match_id: "cAgAAAAAAAAA".into(),
                        notation: String::new(),
                    }),
                    players: ["Alice".into(), "Bob".into()],
                    prompt: "Checker card".into(),
                    source: None,
                    due_at: Utc::now(),
                    review_count: 2,
                    tags_version: 1,
                    stability: None,
                    difficulty: None,
                    last_review: None,
                    game_plan: None,
                }),
                counts: ReviewCounts {
                    total: 1,
                    due: 1,
                    new: 0,
                    new_available: 0,
                },
                active_attempt: None,
            },
            None,
            cx,
        );
        assert!(fsrs.anki_face_view.read(cx).request().is_none());
        assert!(!fsrs.can_submit_rating());
    });
}

#[gpui_kit::test]
fn wrapped_german_controls_and_a_notice_leave_room_for_the_card_pager(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, point, size};
    use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardPage};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        crate::i18n::set_locale(neondojo_i18n::Locale::De, cx);
        // Space available to Study after the laptop window's shell and status bar.
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1240.), px(650.)),
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        study.update(cx, |ws, cx| {
            ws.select_tab(StudyTab::Flashcards, window, cx);
            ws.flashcards.update(cx, |cards, cx| {
                cards.transfer_status = Some("Import abgeschlossen".into());
                cards.set_page(CardPage {
                    items: vec![CardBrowseItem {
                        card: study_card_question("checker"),
                        browse: CardBrowseContext::default(),
                    }],
                    next_cursor: None,
                    total: 120,
                });
                cx.notify();
            });
            cx.notify();
        });
        window.render_frame(cx);
        let pager = window.find("study-card-pager").bounds();
        let list = window.find("study-card-browser-scroll").bounds();
        assert!(list.size.height >= px(144.));
        assert!(pager.top() >= list.bottom());
        // The workspace keeps 14 px of padding below its content.
        assert!(pager.bottom() <= window.viewport_size().height - px(13.));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn flashcards_preview_splitter_drag_grows_board_proportionally_and_persists(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Bounds, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        WindowBounds, WindowOptions, point, size, test::TestWindowExt,
    };
    use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardPage, CardQuestion};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(1440.0), px(900.0)),
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .expect("open study window")
    });

    let card_id = Uuid::new_v4();
    cx.update_window(window, |_, window, cx| {
        study.update(cx, |ws, cx| {
            ws.select_tab(StudyTab::Flashcards, window, cx);
            ws.flashcards.update(cx, |fc, cx| {
                fc.card_page = Some(CardPage {
                    items: vec![CardBrowseItem {
                        card: CardQuestion {
                            id: card_id,
                            version: 1,
                            kind: "checker".into(),
                            position: Some(Position {
                                cube_enabled: Some(true),
                                id: Uuid::new_v4(),
                                match_uuid: Uuid::new_v4(),
                                ordinal: 1,
                                game_no: 1,
                                ply: 1,
                                player: 0,
                                dice: vec![3, 1],
                                board: neondojo::backgammon::initial_board().to_vec(),
                                position_id: "4HPwATDgc/ABMA".into(),
                                gnubg_match_id: "cAgAAAAAAAAA".into(),
                                notation: String::new(),
                            }),
                            players: ["Alice".into(), "Bob".into()],
                            prompt: "Opening 3-1".into(),
                            source: None,
                            due_at: Utc::now(),
                            review_count: 0,
                            tags_version: 1,
                            stability: None,
                            difficulty: None,
                            last_review: None,
                            game_plan: None,
                        },
                        browse: CardBrowseContext::default(),
                    }],
                    next_cursor: None,
                    total: 1,
                });
                fc.preview_card_id = Some(card_id);
                fc.sync_preview_visuals(true, cx);
            });
            cx.notify();
        });
        window.render_frame(cx);

        let initial_pane = window.find("study-card-preview-pane").bounds();
        let initial_board = window.find("study-preview-board-frame").bounds();
        assert_eq!(initial_pane.size.width, px(DEFAULT_CARD_PREVIEW_WIDTH as f32));

        let start = window.find("card-preview-splitter").bounds().center();
        let finish = point(start.x - px(240.0), start.y);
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
        window.dispatch_event(
            MouseMoveEvent {
                pressed_button: Some(MouseButton::Left),
                position: finish,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);

        let grown_pane = window.find("study-card-preview-pane").bounds();
        let grown_board = window.find("study-preview-board-frame").bounds();
        assert!(
            grown_pane.size.width >= initial_pane.size.width + px(230.0),
            "preview pane should widen on splitter drag: initial={:?}, grown={:?}",
            initial_pane.size.width,
            grown_pane.size.width
        );
        assert!(
            grown_board.size.height >= initial_board.size.height + px(150.0),
            "preview board height must scale with preview width instead of staying fixed: initial={:?}, grown={:?}",
            initial_board.size.height,
            grown_board.size.height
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
            cx.global::<LocalUiState>().card_preview_width,
            Some(DEFAULT_CARD_PREVIEW_WIDTH + 240)
        );
    })
    .expect("flashcards preview splitter drag test");
}

#[gpui_kit::test]
async fn fsrs_and_practice_round_board_splitter_drag_grows_board_and_resets(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Bounds, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        WindowBounds, WindowOptions, point, size, test::TestWindowExt,
    };
    use neondojo::learning::{CardQuestion, NextCard, ReviewCounts};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(1440.0), px(900.0)),
            ))),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .expect("open study window")
    });

    let sample_card = || CardQuestion {
        id: Uuid::new_v4(),
        version: 1,
        kind: "checker".into(),
        position: Some(Position {
            cube_enabled: Some(true),
            id: Uuid::new_v4(),
            match_uuid: Uuid::new_v4(),
            ordinal: 1,
            game_no: 1,
            ply: 1,
            player: 0,
            dice: vec![3, 1],
            board: neondojo::backgammon::initial_board().to_vec(),
            position_id: "4HPwATDgc/ABMA".into(),
            gnubg_match_id: "cAgAAAAAAAAA".into(),
            notation: String::new(),
        }),
        players: ["Alice".into(), "Bob".into()],
        prompt: "Opening 3-1".into(),
        source: None,
        due_at: Utc::now(),
        review_count: 1,
        tags_version: 1,
        stability: None,
        difficulty: None,
        last_review: None,
        game_plan: None,
    };

    cx.update_window(window, |_, window, cx| {
        study.update(cx, |ws, cx| {
            ws.select_tab(StudyTab::Flashcards, window, cx);
            ws.fsrs.update(cx, |fsrs, cx| {
                fsrs.active = true;
                fsrs.deck_id = None;
                fsrs.deck_name = "All cards".into();
                fsrs.apply_next_card(
                    NextCard {
                        home: None,
                        card: Some(sample_card()),
                        counts: ReviewCounts {
                            total: 1,
                            due: 1,
                            new: 0,
                            new_available: 0,
                        },
                        active_attempt: None,
                    },
                    None,
                    cx,
                );
            });
            cx.notify();
        });
        window.render_frame(cx);

        let initial_pane = window.find("fsrs-board-pane").bounds();
        let initial_board = window.find("fsrs-board-canvas-frame").bounds();
        assert_eq!(initial_pane.size.width, px(DEFAULT_STUDY_BOARD_WIDTH as f32));

        let start = window.find("fsrs-board-splitter").bounds().center();
        let finish = point(start.x + px(200.0), start.y);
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
        window.dispatch_event(
            MouseMoveEvent {
                pressed_button: Some(MouseButton::Left),
                position: finish,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);

        let grown_pane = window.find("fsrs-board-pane").bounds();
        let grown_board = window.find("fsrs-board-canvas-frame").bounds();
        assert_eq!(
            grown_pane.size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
        );
        assert!(
            grown_board.size.height >= initial_board.size.height + px(130.0),
            "FSRS board height must grow proportionally with dragged width: initial={:?}, grown={:?}",
            initial_board.size.height,
            grown_board.size.height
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
            cx.global::<LocalUiState>().study_board_width,
            Some(DEFAULT_STUDY_BOARD_WIDTH + 200)
        );

        // Double-clicking the splitter resets to default width.
        let splitter_center = window.find("fsrs-board-splitter").bounds().center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: splitter_center,
                modifiers: Default::default(),
                click_count: 2,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(
            window.find("fsrs-board-pane").bounds().size.width,
            px(DEFAULT_STUDY_BOARD_WIDTH as f32)
        );
        assert_eq!(
            cx.global::<LocalUiState>().study_board_width,
            Some(DEFAULT_STUDY_BOARD_WIDTH)
        );

        // Practice Round shares the same resizable board pane and splitter.
        study.update(cx, |ws, cx| {
            ws.fsrs.update(cx, |fsrs, cx| fsrs.stop(cx));
            ws.practice_round.update(cx, |pr, cx| {
                pr.apply_round(cube_practice_round("checker"), None, window, cx);
            });
            ws.set_study_board_width(DEFAULT_STUDY_BOARD_WIDTH + 160, cx);
        });
        window.render_frame(cx);

        let round_pane = window.find("round-board-pane").bounds();
        let round_board = window.find("round-board-canvas-frame").bounds();
        assert!(window.find("round-board-splitter").visible());
        assert_eq!(
            round_pane.size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 160) as f32)
        );
        assert!(
            round_board.size.height > initial_board.size.height + px(100.0),
            "Practice Round board height must scale with study_board_width"
        );
    })
    .expect("FSRS and Practice Round board splitter drag test");
}

#[test]
fn mistake_practice_board_width_clamps_to_viewport_width_and_height() {
    use super::common::{
        MISTAKE_PRACTICE_MODAL_CHROME_W, clamp_mistake_practice_board_width_for_viewport,
        mistake_practice_modal_width_px, study_board_height_px,
    };

    // Large 2560×1440 monitor supports the full study board width range.
    assert_eq!(
        clamp_mistake_practice_board_width_for_viewport(1680, 2560.0, 1440.0),
        MAX_STUDY_BOARD_WIDTH
    );
    assert_eq!(
        clamp_mistake_practice_board_width_for_viewport(200, 2560.0, 1440.0),
        MIN_STUDY_BOARD_WIDTH
    );

    // Short wide window clamps by vertical height so the centered modal never clips.
    let short_w = clamp_mistake_practice_board_width_for_viewport(1680, 2560.0, 800.0);
    assert!(short_w < 900 && short_w > MIN_STUDY_BOARD_WIDTH);
    assert!(study_board_height_px(short_w as f32) <= 800.0 - 240.0);

    // Narrow tall window clamps by horizontal width while preserving controls + margins.
    let narrow_w = clamp_mistake_practice_board_width_for_viewport(1680, 1024.0, 1200.0);
    assert!(mistake_practice_modal_width_px(narrow_w) <= 1024.0 - 48.0);
    assert_eq!(
        mistake_practice_modal_width_px(680),
        680.0 + MISTAKE_PRACTICE_MODAL_CHROME_W
    );
}

#[gpui_kit::test]
async fn recurring_mistake_practice_modal_board_resizes_smoothly_and_persists(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Bounds, InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        WindowBounds, WindowOptions, component::WindowExt, point, size, test::TestWindowExt,
    };
    use neondojo::recurring_mistakes::{MistakePracticeQuestion, MistakeReference};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::configure_app(LocalUiState::default(), false, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(1920.0), px(1080.0)),
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .expect("open study window")
    });

    cx.update_window(window, |_, window, cx| {
        let modal = study.update(cx, |ws, cx| {
            ws.launch_mistake_practice(GamePlan::Opening, MistakeKind::Checker, window, cx)
        });
        modal.update(cx, |s, cx| {
            s.loading = false;
            s.items = vec![MistakePracticeQuestion {
                reference: MistakeReference {
                    job_id: Some(Uuid::new_v4()),
                    imported_analysis_id: None,
                    game_no: 1,
                    decision_no: 1,
                },
                kind: "checker".into(),
                position: Position {
                    cube_enabled: Some(true),
                    id: Uuid::new_v4(),
                    match_uuid: Uuid::new_v4(),
                    ordinal: 1,
                    game_no: 1,
                    ply: 1,
                    player: 0,
                    dice: vec![3, 1],
                    board: initial_board().to_vec(),
                    position_id: "4HPwATDgc/ABMA".into(),
                    gnubg_match_id: "cAgAAAAAAAAA".into(),
                    notation: String::new(),
                },
                players: ["Alice".into(), "Bob".into()],
                engine: "gnubg".into(),
                plies: Some(2),
                depth: None,
                method: None,
                source: None,
            }];
            s.load_current_question(None, cx);
            cx.notify();
        });
        window.render_frame(cx);

        let initial_pane = window.find("mistake-practice-board-pane").bounds();
        let initial_board = window.find("mistake-practice-board-canvas-frame").bounds();
        assert_eq!(initial_pane.size.width, px(DEFAULT_STUDY_BOARD_WIDTH as f32));

        // Drag the vertical splitter right by +100px: centered dialog expands symmetrically
        // by +200px so the splitter stays 1:1 under the pointer and the board grows taller.
        let start = window
            .find("mistake-practice-board-splitter")
            .bounds()
            .center();
        let finish = point(start.x + px(100.0), start.y);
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
        window.dispatch_event(
            MouseMoveEvent {
                pressed_button: Some(MouseButton::Left),
                position: finish,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);

        let grown_pane = window.find("mistake-practice-board-pane").bounds();
        let grown_board = window.find("mistake-practice-board-canvas-frame").bounds();
        let moved_splitter = window
            .find("mistake-practice-board-splitter")
            .bounds()
            .center();
        assert_eq!(
            grown_pane.size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
        );
        assert!(
            (f32::from(moved_splitter.x) - f32::from(finish.x)).abs() <= 2.0,
            "splitter handle should track pointer 1:1 while centered modal expands: splitter={:?}, pointer={:?}",
            moved_splitter.x,
            finish.x
        );
        assert!(
            grown_board.size.height >= initial_board.size.height + px(130.0),
            "practice modal board height must scale proportionally with width: initial={:?}, grown={:?}",
            initial_board.size.height,
            grown_board.size.height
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
            cx.global::<LocalUiState>().study_board_width,
            Some(DEFAULT_STUDY_BOARD_WIDTH + 200)
        );
        assert_eq!(
            study.read(cx).study_board_width,
            DEFAULT_STUDY_BOARD_WIDTH + 200
        );

        // Pressing Escape mid-drag cancels the drag and restores width without closing the modal.
        let mid_start = window
            .find("mistake-practice-board-splitter")
            .bounds()
            .center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: mid_start,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                pressed_button: Some(MouseButton::Left),
                position: point(mid_start.x + px(60.0), mid_start.y),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(
            window.find("mistake-practice-board-pane").bounds().size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 320) as f32)
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            window.has_active_dialog(cx),
            "Escape during splitter drag must cancel the drag without dismissing the modal"
        );
        assert_eq!(
            window.find("mistake-practice-board-pane").bounds().size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 200) as f32)
        );

        // Keyboard arrows resize when the splitter is focused, and Enter resets to default.
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("mistake-practice-board-pane").bounds().size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 224) as f32)
        );
        assert_eq!(
            cx.global::<LocalUiState>().study_board_width,
            Some(DEFAULT_STUDY_BOARD_WIDTH + 224)
        );
        window.press("shift-right", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("mistake-practice-board-pane").bounds().size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 304) as f32)
        );

        // Double-clicking the splitter resets back to the default width.
        let reset_center = window
            .find("mistake-practice-board-splitter")
            .bounds()
            .center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: reset_center,
                modifiers: Default::default(),
                click_count: 2,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert_eq!(
            window.find("mistake-practice-board-pane").bounds().size.width,
            px(DEFAULT_STUDY_BOARD_WIDTH as f32)
        );
        assert_eq!(
            cx.global::<LocalUiState>().study_board_width,
            Some(DEFAULT_STUDY_BOARD_WIDTH)
        );

        // Dispatch the same action as the native View menu while the modal owns focus.
        window.press("shift-right", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("mistake-practice-board-pane").bounds().size.width,
            px((DEFAULT_STUDY_BOARD_WIDTH + 80) as f32)
        );
        assert!(window.is_action_available(&crate::keybindings::ResetPaneWidths, cx));
        window.dispatch_action(Box::new(crate::keybindings::ResetPaneWidths), cx);
    }).unwrap();
    // GPUI defers native actions until this window update returns.
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window
                .find("mistake-practice-board-pane")
                .bounds()
                .size
                .width,
            px(DEFAULT_STUDY_BOARD_WIDTH as f32)
        );
    })
    .expect("recurring mistake practice modal resize test");
}

fn saved_topic(name: &str) -> neondojo::learning::CardTopic {
    neondojo::learning::CardTopic {
        id: Uuid::new_v4(),
        name: name.into(),
        filter: Default::default(),
    }
}

#[gpui_kit::test]
async fn cancelled_study_tasks_release_their_controls(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| cx.background_executor().allow_parking());
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        let mut local = LocalUiState::default();
        local.study.active_tab = Some(StudyTab::Reports.id().into());
        configure_app(local, false, cx);
        TokioBridge::init(cx).unwrap();
        let facade = crate::app_context::closed_test_facade(cx);
        cx.set_global(TestStudyBackend(facade));
        TokioBridge::use_shutdown_runtime_for_test(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let reads = cx
        .update_window(window, |_, window, cx| {
            study.update(cx, |ws, cx| {
                ws.load_overview(cx);
                ws.load_cards_only(cx);
                assert!(
                    ws.reports_load_task.is_some(),
                    "restored Reports must load on startup"
                );
                ws.open_report_by_id(Uuid::new_v4(), cx);
                ws.load_assessment_for_open_report(cx);
                ws.save_new_cards_per_day(10, window, cx);
                ws.start_practice_round(10, window, cx);
                ws.practice_round.as_mut(cx).round = Some(cube_practice_round("cube_offer"));
                ws.retry_practice_round(window, cx);
                ws.send_deck_to_anki(Uuid::new_v4(), cx);
                [
                    ws.overview_read.take().unwrap(),
                    ws.cards_load_task.take().unwrap(),
                    ws.reports_load_task.take().unwrap(),
                    ws.open_report_task.take().unwrap(),
                    ws.assessment_task.take().unwrap(),
                ]
            })
        })
        .unwrap();
    for read in reads {
        read.await;
    }
    cx.run_until_parked();
    study.read_with(cx, |ws, cx| {
        let overview = ws.overview.read(cx);
        assert!(!overview.summary_loading && overview.summary_error.is_some());
        assert!(!overview.mistakes_loading && overview.mistakes_error.is_some());
        assert!(!overview.saving_preferences);
        let cards = ws.flashcards.read(cx);
        assert!(!cards.cards_loading && cards.cards_error.is_some());
        assert!(!cards.transfer_busy && cards.transfer_status.is_none());
        assert!(cards.transfer_error.is_some());
        let practice = ws.practice_round.read(cx);
        assert!(!practice.loading);
        assert!(!practice.busy && practice.error.is_some());
        let reports = ws.reports.read(cx);
        assert!(!reports.loading && !reports.loading_more && reports.error.is_some());
        assert!(!reports.open_loading && reports.open_error.is_some());
        assert!(!reports.assessment_loading && reports.assessment_error.is_some());
    });
}

#[gpui_kit::test]
async fn failed_study_loads_report_errors_and_keep_what_was_shown(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(|cx| cx.background_executor().allow_parking());
    let saved_deck = Uuid::new_v4().to_string();
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        let mut local = LocalUiState::default();
        local.study.deck_id = saved_deck.clone();
        configure_app(local, false, cx);
        TokioBridge::init(cx).unwrap();
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let facade = cx.update(|cx| crate::app_context::closed_test_facade(cx));
    let topic = saved_topic("Prime vs prime");
    let (decks, history) = cx
        .update_window(window, |_, window, cx| {
            cx.set_global(TestStudyBackend(facade));
            study.update(cx, |ws, cx| {
                ws.initialized_backend = true;
                ws.select_tab(StudyTab::Flashcards, window, cx);
                {
                    let mut cards = ws.flashcards.as_mut(cx);
                    cards.saved_topics = vec![saved_topic("Prime vs prime")];
                    cards.saved_topics[0].id = topic.id;
                    cards.suggested_tags = vec!["blitz".into()];
                }
                ws.load_decks_and_cards(cx);
                let decks = ws.decks_load_task.take().unwrap();
                ws.load_history(cx);
                (decks, ws.history_load_task.take().unwrap())
            })
        })
        .unwrap();
    decks.await;
    history.await;
    cx.update(|cx| {
        let ws = study.read(cx);
        let cards = ws.flashcards.read(cx);
        // Saved topics and tags that fail to reload stay visible instead of vanishing.
        assert!(cards.decks_error.is_some());
        assert_eq!(cards.saved_topics.len(), 1);
        // Without a deck list nothing proves the saved deck is missing.
        assert_eq!(cards.selected_deck, saved_deck);
        assert_eq!(cx.global::<LocalUiState>().study.deck_id, saved_deck);
        assert!(!cards.cards_loading && !cards.decks_loading);
        assert_eq!(cards.suggested_tags, vec!["blitz".to_string()]);
        let history = ws.history.read(cx);
        assert!(!history.loading && history.error.is_some());
    });

    cx.update(|cx| {
        study.update(cx, |ws, cx| {
            let locale = current_locale(cx);
            let round = Uuid::new_v4();
            ws.resumable_round_id = Some(round);

            // Only a round the backend no longer has is forgotten.
            for failure in [
                Ok(DomainError::unavailable("database is busy")),
                Ok(DomainError::new(ErrorKind::Internal, "boom")),
                Err(crate::tokio_bridge::TaskInterrupted::for_test()),
            ] {
                ws.practice_round.as_mut(cx).loading = true;
                ws.flashcards.as_mut(cx).transfer_error = None;
                ws.resume_failed(failure, locale, cx);
                assert!(!ws.practice_round.read(cx).loading);
                assert!(ws.flashcards.read(cx).transfer_error.is_some());
                assert_eq!(ws.resumable_round_id, Some(round));
            }
            ws.resume_failed(Ok(DomainError::missing()), locale, cx);
            assert_eq!(ws.resumable_round_id, None);

            // A failed "More" frees the button and keeps the cursor for another try.
            let cursor = Uuid::new_v4();
            {
                let mut history = ws.history.as_mut(cx);
                history.similar_next_cursor = Some(cursor);
                history.loading = true;
                assert_eq!(history.next_similar_page(), None, "refresh owns the list");
                history.loading = false;
                assert_eq!(history.next_similar_page(), Some(cursor));
                history.loading_more_similar = true;
                assert_eq!(history.next_similar_page(), None, "one append at a time");
            }
            ws.history.update(cx, |history, cx| {
                history.finish_more_similar(history.generation, Err("offline".into()), cx)
            });
            let history = ws.history.read(cx);
            assert!(!history.loading_more_similar);
            assert_eq!(history.similar_more_error.as_deref(), Some("offline"));
            assert_eq!(history.similar_next_cursor, Some(cursor));

            // Unanalyzed matches report their failure instead of an empty list.
            ws.mistakes.update(cx, |mistakes, _| {
                mistakes.unanalyzed_loading = true;
                mistakes.finish_unanalyzed(Err("offline".into()));
            });
            let mistakes = ws.mistakes.read(cx);
            assert!(!mistakes.unanalyzed_loading);
            assert_eq!(mistakes.unanalyzed_error.as_deref(), Some("offline"));

            // A failed topic deletion keeps the chip; a successful one removes it.
            ws.finish_delete_topic(topic.id, Err("locked".into()), cx);
            assert_eq!(ws.flashcards.read(cx).saved_topics.len(), 1);
            assert_eq!(
                ws.flashcards.read(cx).transfer_error.as_deref(),
                Some("locked")
            );
            ws.finish_delete_topic(topic.id, Ok(()), cx);
            assert!(ws.flashcards.read(cx).saved_topics.is_empty());
        });
    });
}

#[test]
fn anki_history_failures_end_loading_and_ignore_other_decks() {
    let deck = Uuid::new_v4();
    let mut state = AnkiSyncOverviewModalState {
        decks: Vec::new(),
        loading: false,
        busy: false,
        error: None,
        status_notice: None,
        only_open_errors: false,
        history_generation: 0,
        expanded_history_deck: None,
        history_rows: Vec::new(),
        history_loading: true,
        history_error: None,
        history_open_only: false,
        retry_progress: None,
    };
    let stale = state.toggle_history(deck).unwrap();
    assert_eq!(state.toggle_history(deck), None);
    let current = state.toggle_history(deck).unwrap();
    state.finish_history_load(stale, Err("stale".into()));
    assert!(state.history_loading && state.history_error.is_none());
    state.finish_history_load(current, Err("offline".into()));
    assert!(!state.history_loading);
    assert_eq!(state.history_error.as_deref(), Some("offline"));
    assert_eq!(state.toggle_history(deck), None);
    let retry = state.toggle_history(deck).unwrap();
    state.finish_history_load(retry, Ok(Vec::new()));
    state.finish_history_load(current, Err("stale failure".into()));
    assert!(!state.history_loading && state.history_error.is_none());
}

#[test]
fn native_match_context_decodes_match_score_crawford_money_cube_and_dice() {
    use neondojo::backgammon::ids::{Field, MatchId};

    // 7-point match, 2-away vs 3-away, Crawford, 2-cube owned by player 0, dice 6-1
    let mut match_bits = MatchId::decode("AAAAAAAAAAAA").unwrap();
    match_bits.set(Field::LENGTH, 7);
    match_bits.set(Field::SCORE_0, 5); // 2-away
    match_bits.set(Field::SCORE_1, 4); // 3-away
    match_bits.set(Field::CRAWFORD, 1);
    match_bits.set(Field::CUBE_LOG2, 1); // 2-cube
    match_bits.set(Field::CUBE_OWNER, 0);
    match_bits.set(Field::TURN, 0);
    match_bits.set(Field::DIE_0, 6);
    match_bits.set(Field::DIE_1, 1);

    let pos = Position {
        cube_enabled: Some(true),
        id: Uuid::new_v4(),
        match_uuid: Uuid::new_v4(),
        ordinal: 1,
        game_no: 1,
        ply: 1,
        player: 0,
        dice: vec![6, 1],
        board: initial_board().to_vec(),
        position_id: "4HPwATDgc/ABMA".into(),
        gnubg_match_id: match_bits.encode(),
        notation: String::new(),
    };
    let ctx = common::decode_match_context(&pos, None).expect("decoded point match");
    assert_eq!(ctx.match_length, 7);
    assert_eq!(ctx.away, Some([2, 3]));
    assert!(ctx.crawford);
    assert_eq!(ctx.cube_value, 2);
    assert_eq!(ctx.cube_owner, Some(0));
    assert_eq!(ctx.dice, Some([6, 1]));

    let badges = common::format_match_context_badges(
        &ctx,
        &["Alice".into(), "Bob".into()],
        "checker",
        Locale::En,
    );
    let joined = badges.join(" | ");
    assert!(joined.contains("7-point"), "missing match length: {joined}");
    assert!(joined.contains("2a / 3a"), "missing away scores: {joined}");
    assert!(joined.contains("Crawford"), "missing Crawford: {joined}");
    assert!(joined.contains("Cube 2"), "missing cube: {joined}");
    assert!(joined.contains("6-1"), "missing roll: {joined}");

    // Money game (match_length == 0), centered 1-cube, cube offer
    let mut money_bits = MatchId::decode("AAAAAAAAAAAA").unwrap();
    money_bits.set(Field::LENGTH, 0);
    money_bits.set(Field::CUBE_LOG2, 0);
    money_bits.set(Field::CUBE_OWNER, 3);
    let money_pos = Position {
        dice: vec![],
        gnubg_match_id: money_bits.encode(),
        ..pos
    };
    let money_ctx = common::decode_match_context(&money_pos, None).expect("decoded money");
    assert_eq!(money_ctx.match_length, 0);
    assert_eq!(money_ctx.away, None);
    assert_eq!(money_ctx.cube_owner, None);
    let money_badges = common::format_match_context_badges(
        &money_ctx,
        &["Alice".into(), "Bob".into()],
        "cube_offer",
        Locale::En,
    );
    let money_joined = money_badges.join(" | ");
    assert!(
        money_joined.contains("Money"),
        "expected Money label: {money_joined}"
    );
    assert!(
        !money_joined.contains("0 pt") && !money_joined.contains("0-point"),
        "must never render 0-point: {money_joined}"
    );
}

#[test]
fn engine_display_name_maps_puretd_and_tachiai_cleanly() {
    assert_eq!(common::engine_display_name("neongammon"), "NeonGammon");
    assert_eq!(common::engine_display_name("gnubg"), "GNUbg");
    assert_eq!(common::engine_display_name("puretd"), "PureTD");
    assert_eq!(common::engine_display_name("tachiai"), "TachiAI");
}

#[gpui_kit::test]
fn flashcards_table_keeps_long_tags_inside_their_row(cx: &mut gpui_kit::TestAppContext) {
    use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardPage};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let card = study_card_question("checker");
        let row_id = gpui_kit::SharedString::from(format!("card-row-{}", card.id));
        let browse = CardBrowseContext {
            tags: (1..=5)
                .map(|n| format!("x2a::bestmovedistinct::candidate-{n}"))
                .collect(),
            ..Default::default()
        };
        study.update(cx, |ws, cx| {
            ws.select_tab(StudyTab::Flashcards, window, cx);
            ws.flashcards.update(cx, |cards, cx| {
                cards.set_page(CardPage {
                    items: vec![CardBrowseItem { card, browse }],
                    next_cursor: None,
                    total: 1,
                });
                cx.notify();
            });
            cx.notify();
        });
        for width in [130, 64] {
            cx.global_mut::<LocalUiState>()
                .tables
                .entry("study-card-browser-table".into())
                .or_default()
                .widths
                .insert("4".into(), width);
            window.render_frame(cx);
            let row = window.find(row_id.clone()).bounds();
            let tags = window
                .within(row_id.clone())
                .find(("cell", 5usize))
                .bounds();
            assert_eq!(tags.size.width, px(width as f32));
            assert!(tags.size.height > px(0.));
            assert!(
                tags.top() > row.top() && tags.bottom() < row.bottom(),
                "tags {tags:?} must clear both edges of {row:?}"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn flashcards_table_and_preview_render_merged_user_card_tags_and_match_context(
    cx: &mut gpui_kit::TestAppContext,
) {
    use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardDeck, CardPage};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });

    let card_id = Uuid::new_v4();
    cx.update_window(window, |_, window, cx| {
        study.update(cx, |ws, cx| {
            ws.select_tab(StudyTab::Flashcards, window, cx);
            ws.flashcards.update(cx, |fc, cx| {
                let browse = CardBrowseContext {
                    decks: vec![CardDeck {
                        id: Uuid::new_v4(),
                        name: "Opening Drills".into(),
                    }],
                    tags: vec!["opening".into()],
                    card_tags: vec!["user-blitz".into(), "opening".into()],
                    comment_excerpt: "Remember to slot the 5-point".into(),
                    ..Default::default()
                };
                let mut card = study_card_question("checker");
                card.id = card_id;
                card.position = Some(opening_checker_position());
                card.players = ["Alice".into(), "Bob".into()];
                let item = CardBrowseItem { card, browse };
                assert_eq!(
                    common::merged_card_tags(&item),
                    vec!["opening".to_string(), "user-blitz".to_string()]
                );
                fc.card_page = Some(CardPage {
                    items: vec![item],
                    next_cursor: None,
                    total: 1,
                });
                fc.preview_card_id = Some(card_id);
                fc.sync_preview_visuals(true, cx);
            });
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("study-card-preview-pane").visible());
        assert!(
            window.find("study-preview-match-context").visible(),
            "native card preview must render match context badge strip"
        );
        assert!(
            window.find("study-preview-tags").visible(),
            "native card preview must render merged user card_tags + tags"
        );
        assert!(
            window.find("study-preview-metadata").visible(),
            "native card preview must render metadata including browse.decks"
        );
        assert!(
            window.find("study-preview-comment-excerpt").visible(),
            "native card preview must render browse.comment_excerpt"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn overview_syncs_new_card_limit_and_keeps_forecast_clear_of_summary(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });

    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            study
                .read(cx)
                .overview
                .read(cx)
                .new_cards_input
                .read(cx)
                .value()
                .as_ref(),
            "10",
            "default new_cards_per_day input must match backend default (10)"
        );
        // Simulate backend returning new_cards_per_day = 25
        study.update(cx, |ws, cx| {
            {
                let mut ov = ws.overview.as_mut(cx);
                let mut activity = neondojo::learning::ReviewActivity::default();
                activity.upcoming[0] = 10;
                ov.summary = Some(neondojo::learning::LearningSummary {
                    card_count: 11,
                    due_count: 11,
                    review_due_count: 10,
                    new_count: 1,
                    new_cards_per_day: 25,
                    new_available_today: 1,
                    today_count: 11,
                    next_due_at: None,
                    next_deck: None,
                    reviews_today: 4,
                    retention_7d: Some(0.85),
                    streak_days: 3,
                    activity,
                    upcoming_7d: [10, 0, 0, 0, 0, 0, 0],
                });
                ov.pending_input_sync = Some(25);
            }
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            study
                .read(cx)
                .overview
                .read(cx)
                .new_cards_input
                .read(cx)
                .value()
                .as_ref(),
            "25",
            "new_cards_input must sync to backend summary value on render"
        );
        assert_eq!(
            window.find("study-save-new-cards-per-day").disabled(),
            Some(true),
            "Save limit must remain disabled once input matches backend value"
        );
        assert!(
            window.find("study-overview-retention-strip").visible(),
            "FSRS retention & forecast strip must render when summary has retention/upcoming data"
        );
        for (index, horizon) in [7, 14, 30].into_iter().enumerate() {
            window.within("forecast-horizon").click(index, cx);
            window.render_frame(cx);
            assert_eq!(study.read(cx).overview.read(cx).horizon, horizon);
            let count = window.find("study-overview-forecast-count").bounds();
            let today = window.find("study-overview-forecast-0").bounds();
            assert!(
                count.bottom() + px(4.0) <= today.top(),
                "{horizon} days: forecast must clear the review count, {count:?}, {today:?}"
            );
        }
        window.click("study-accuracy-goal", cx);
        window.render_frame(cx);
        assert_eq!(cx.global::<LocalUiState>().study.accuracy_goal, Some(80));
        window.click("study-loss-goal", cx);
        window.render_frame(cx);
        assert_eq!(cx.global::<LocalUiState>().study.loss_goal_milli, Some(80));
    })
    .unwrap();
}

#[test]
fn transfer_reminders_observe_age_player_and_full_scope() {
    use super::overview::due_transfer;
    use neondojo::learning::{CardKind, TransferRequest, TransferSummary};
    let now = chrono::Utc::now();
    let baseline = TransferSummary {
        id: Uuid::new_v4(),
        scope: TransferRequest {
            player: "Alice".into(),
            database_id: Some(Uuid::new_v4()),
            game_plan: neondojo::game_plan::GamePlan::Opening,
            kind: CardKind::Checker,
            follow_up: false,
        },
        completed_at: now - chrono::Duration::days(7),
        scored: 4,
        correct: 2,
        revealed: 1,
        mean_loss: Some(0.06),
        duration_seconds: 60,
        unsure: 1,
        lessons: vec![],
    };
    let mut tests = vec![baseline.clone()];
    assert!(due_transfer(&tests, "Alice", now - chrono::Duration::minutes(1)).is_none());
    assert!(due_transfer(&tests, "Bob", now).is_none());
    let mut follow = baseline.clone();
    follow.scope.follow_up = true;
    follow.completed_at = now;
    follow.scope.database_id = None;
    tests.push(follow.clone());
    assert_eq!(due_transfer(&tests, "Alice", now).unwrap().id, baseline.id);
    follow.scope.database_id = baseline.scope.database_id;
    tests.push(follow);
    assert!(due_transfer(&tests, "Alice", now).is_none());
}

#[gpui_kit::test]
fn starting_a_review_moves_focus_off_the_disappearing_launcher(cx: &mut gpui_kit::TestAppContext) {
    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        study.update(cx, |ws, cx| {
            window.focus(&ws.flashcards.read(cx).splitter_focus.clone(), cx);
            ws.start_fsrs_study(Uuid::new_v4(), window, cx);
        });
        window.render_frame(cx);
        assert!(study.read(cx).focus_handle.is_focused(window));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn interrupted_batch_card_action_shows_an_error(cx: &mut gpui_kit::TestAppContext) {
    let (_window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        let facade = crate::app_context::connect_interrupted_test_backend(cx);
        cx.set_global(TestStudyBackend(facade));
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.run_until_parked();
    cx.update(|cx| {
        study.update(cx, |ws, cx| {
            let mut cards = ws.flashcards.as_mut(cx);
            cards.transfer_error = None;
            cards.selection.toggle(common::SelectedCardMeta {
                id: Uuid::new_v4(),
                version: 1,
                tags_version: 1,
                deck_ids: Vec::new(),
            });
            drop(cards);
            ws.execute_batch_card_action(BatchCardAction::DeletePermanently, None, None, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let cards = study.read(cx).flashcards.read(cx);
        assert_eq!(
            cards.transfer_error.as_deref(),
            Some(I18n::t(Locale::En, "app", "error.taskInterrupted"))
        );
        assert_eq!(
            cards.selection.len(),
            1,
            "the selection is kept for a retry"
        );
    });
}

const BEST_PLAY: &str = "8/5 6/5";
const CHOSEN_PLAY: &str = "24/23 13/10";
const PLAYED_BEFORE: &str = "13/10 6/5";

fn practice_evaluation(chosen: &str) -> neondojo::practice::evaluation::PracticeEvaluation {
    serde_json::from_value(serde_json::json!({
        "verdict": "error",
        "chosen": chosen,
        "best": BEST_PLAY,
        "chosen_equity": null,
        "best_equity": null,
        "equity_loss": 0.1,
        "provenance": {"kind": "stored", "engine": "gnubg", "plies": 2},
    }))
    .unwrap()
}

fn saved_answer() -> CardAnswer {
    let mut decision = sample_review().games.remove(0).decisions.remove(0);
    decision.best = BEST_PLAY.into();
    CardAnswer {
        solution: Some(neondojo::learning::CardSolution {
            imported_best_action: None,
            engine: "GNUbg".into(),
            plies: Some(1),
            imported: None,
            candidates: vec![],
            decision: Some(decision),
        }),
        notes: String::new(),
        tags: vec![],
        played: PLAYED_BEFORE.into(),
    }
}

/// The play `board` shows with arrows, whether it takes a turn, and whether a double is offered.
#[track_caller]
fn assert_board(
    board: &Entity<BoardView>,
    position: &Position,
    play: Option<&str>,
    entry: bool,
    cx: &App,
) {
    let board = board.read(cx);
    let expected = play.map(|play| common::preview_for_notation(position, play).unwrap());
    let mode = if play.is_some() {
        BoardViewMode::Arrows
    } else {
        BoardViewMode::Before
    };
    assert_eq!(board.preview(), (expected.as_ref(), mode));
    assert_eq!(board.interaction().is_some(), entry);
    assert_eq!(
        board.position(),
        &common::position_to_board_position(position)
    );
}

#[gpui_kit::test]
fn every_study_board_shows_the_open_question_and_then_the_chosen_and_best_play(
    cx: &mut gpui_kit::TestAppContext,
) {
    use neondojo::learning::{AttemptedCard, RoundResult};
    use neondojo::practice::evaluation::PracticeAnswer;
    use neondojo::recurring_mistakes::{
        MistakeAnswer, MistakeAttempt, MistakePracticeQuestion, MistakeReference,
    };

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        let position = opening_checker_position();
        let mut card = study_card_question("checker");
        card.position = Some(position.clone());
        let revealed = |card: &CardQuestion| RevealedCard {
            card_id: card.id,
            version: card.version,
            answer: saved_answer(),
            intervals: RatingIntervals {
                again: 1,
                hard: 2,
                good: 3,
                easy: 4,
            },
            session_id: Uuid::new_v4(),
        };
        let submitted = || PracticeAnswer::Checker { steps: vec![] };
        let targets = |best, yours| {
            [
                (ArrowComparisonTarget::BestPlay, best),
                (ArrowComparisonTarget::YourMove, yours),
            ]
        };

        // FSRS review: open, revealed, then checked.
        let fsrs = study.read(cx).fsrs.clone();
        fsrs.update(cx, |s, cx| {
            let next = NextCard {
                home: None,
                card: Some(card.clone()),
                counts: ReviewCounts {
                    total: 1,
                    due: 1,
                    new: 0,
                    new_available: 0,
                },
                active_attempt: None,
            };
            s.apply_next_card(next, None, cx);
            assert_board(&s.board_view, &position, None, true, cx);
            s.apply_revealed(revealed(&card), cx);
            for (target, play) in targets(BEST_PLAY, PLAYED_BEFORE) {
                s.arrow_target = target;
                s.sync_visuals(cx);
                assert_board(&s.board_view, &position, Some(play), false, cx);
            }
            s.revealed = None;
            let attempt = AttemptedCard {
                revealed: revealed(&card),
                submitted: submitted(),
                evaluation: practice_evaluation(CHOSEN_PLAY),
            };
            s.apply_attempt(attempt, cx);
            for (target, play) in targets(BEST_PLAY, CHOSEN_PLAY) {
                s.arrow_target = target;
                s.sync_visuals(cx);
                assert_board(&s.board_view, &position, Some(play), false, cx);
            }
        });

        // A practice round falls back to the best play without a chosen one.
        let round_state = study.read(cx).practice_round.clone();
        round_state.update(cx, |s, cx| {
            let mut round = cube_practice_round("checker");
            round.card = Some(card.clone());
            s.apply_round(round, None, window, cx);
            assert_board(&s.board_view, &position, None, true, cx);
            for (chosen, yours) in [(CHOSEN_PLAY, CHOSEN_PLAY), ("", BEST_PLAY)] {
                s.round.as_mut().unwrap().result = Some(RoundResult {
                    answer: saved_answer(),
                    evaluation: Some(practice_evaluation(chosen)),
                    submitted: Some(submitted()),
                    confidence: None,
                });
                for (target, play) in targets(BEST_PLAY, yours) {
                    s.arrow_target = target;
                    s.sync_visuals(cx);
                    assert_board(&s.board_view, &position, Some(play), false, cx);
                }
            }
        });

        // Mistake practice.
        let modal = study.update(cx, |ws, cx| {
            ws.launch_mistake_practice(GamePlan::Opening, MistakeKind::MissedDouble, window, cx)
        });
        modal.update(cx, |s, cx| {
            let original = || MistakeAnswer {
                best: BEST_PLAY.into(),
                played: PLAYED_BEFORE.into(),
                equity_loss: 0.1,
                engine: "gnubg".into(),
                plies: Some(2),
                depth: None,
                method: None,
                source: None,
            };
            s.items = vec![MistakePracticeQuestion {
                reference: MistakeReference {
                    job_id: Some(Uuid::new_v4()),
                    imported_analysis_id: None,
                    game_no: 1,
                    decision_no: 1,
                },
                kind: "checker".into(),
                position: position.clone(),
                players: ["White".into(), "Black".into()],
                engine: "gnubg".into(),
                plies: Some(2),
                depth: None,
                method: None,
                source: None,
            }];
            s.load_current_question(None, cx);
            assert_board(&s.board_view, &position, None, true, cx);
            s.revealed = Some(original());
            for (target, play) in targets(BEST_PLAY, PLAYED_BEFORE) {
                s.arrow_target = target;
                s.sync_board(cx);
                assert_board(&s.board_view, &position, Some(play), false, cx);
            }
            s.revealed = None;
            s.attempt = Some(MistakeAttempt {
                evaluation: practice_evaluation(CHOSEN_PLAY),
                original: original(),
            });
            for (target, play) in targets(BEST_PLAY, CHOSEN_PLAY) {
                s.arrow_target = target;
                s.sync_board(cx);
                assert_board(&s.board_view, &position, Some(play), false, cx);
            }
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn card_previews_show_the_side_of_the_card_and_the_offered_double(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::anki_webview::{AnkiCardFaceView, AnkiCardSide};
    use fsrs_review::TimedPreviewModalState;
    use neondojo::learning::{CardBrowseContext, CardBrowseItem, CardPage};

    let (window, study) = cx.update(|cx| {
        gpui_kit::init(cx);
        configure_app(LocalUiState::default(), false, cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| StudyWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(window, |_, _, cx| {
        let position = opening_checker_position();
        let items = || {
            ["checker", "cube_response", "anki"].map(|kind| {
                let mut card = study_card_question(kind);
                card.position = (kind != "anki").then(|| position.clone());
                CardBrowseItem {
                    card,
                    browse: CardBrowseContext::default(),
                }
            })
        };
        let side = |view: &Entity<AnkiCardFaceView>, cx: &App| {
            view.read(cx).request().and_then(|r| r.side_enum())
        };

        let cards = study.read(cx).flashcards.clone();
        cards.update(cx, |s, cx| {
            let items = items();
            let [checker, response, anki] = items.each_ref().map(|i| i.card.id);
            s.set_page(CardPage {
                items: items.into(),
                next_cursor: None,
                total: 3,
            });
            s.preview_card_id = Some(checker);
            s.sync_preview_visuals(true, cx);
            assert_board(&s.preview_board_view, &position, None, false, cx);
            s.preview_answer = Some(saved_answer());
            s.sync_preview_visuals(true, cx);
            assert_board(&s.preview_board_view, &position, Some(BEST_PLAY), false, cx);
            s.preview_card_id = Some(response);
            s.sync_preview_visuals(true, cx);
            assert_board(&s.preview_board_view, &position, None, false, cx);
            assert!(s.preview_board_view.read(cx).cube_offer_pending());
            assert_eq!(side(&s.preview_anki_view, cx), None);
            s.preview_card_id = Some(anki);
            s.sync_preview_visuals(false, cx);
            assert_eq!(side(&s.preview_anki_view, cx), Some(AnkiCardSide::Back));
            assert!(!s.preview_anki_view.read(cx).is_visible());
            s.preview_answer = None;
            s.sync_preview_visuals(true, cx);
            assert_eq!(side(&s.preview_anki_view, cx), Some(AnkiCardSide::Front));
            assert!(s.preview_anki_view.read(cx).is_visible());
        });

        let board_view = cx.new(|cx| themed_board("test-timed-preview", cx));
        let anki_face_view = cx.new(|cx| AnkiCardFaceView::new(None, cx));
        let mut timed = TimedPreviewModalState {
            cards: items().into(),
            index: 0,
            showing_answer: false,
            running: false,
            viewed_count: 1,
            question_seconds: 8,
            answer_seconds: 4,
            current_answer: None,
            board_view,
            anki_face_view,
            timer_task: None,
            preview_task: None,
            preview_gen: 0,
        };
        timed.sync_visuals(cx);
        assert_board(&timed.board_view, &position, None, false, cx);
        timed.showing_answer = true;
        timed.sync_visuals(cx);
        assert_board(&timed.board_view, &position, None, false, cx);
        timed.current_answer = Some(saved_answer());
        timed.sync_visuals(cx);
        assert_board(&timed.board_view, &position, Some(BEST_PLAY), false, cx);
        timed.index = 2;
        timed.current_answer = None;
        timed.sync_visuals(cx);
        assert_eq!(side(&timed.anki_face_view, cx), Some(AnkiCardSide::Back));
        timed.index = 1;
        timed.showing_answer = false;
        timed.sync_visuals(cx);
        assert_eq!(side(&timed.anki_face_view, cx), None);
        assert_board(&timed.board_view, &position, None, false, cx);
        assert!(timed.board_view.read(cx).cube_offer_pending());
    })
    .unwrap();
}
