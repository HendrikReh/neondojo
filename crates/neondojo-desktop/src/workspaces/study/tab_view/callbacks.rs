//! What the controls of each Study tab do to the workspace.

use super::*;
use crate::ui::wire::Wire;

/// Study → Overview.
pub(super) fn overview_callbacks(ws: &Entity<StudyWorkspace>) -> OverviewCallbacks {
    let wire = Wire(ws);
    OverviewCallbacks {
        on_horizon: wire.call(|w, days, _, cx| {
            w.overview.as_mut(cx).horizon = days;
            cx.notify();
        }),
        on_goal: wire.call2(|w, accuracy, loss, _, cx| {
            update_local_ui_state(cx, |state| {
                state.study.accuracy_goal = accuracy;
                state.study.loss_goal_milli = loss;
            });
            w.overview.update(cx, |_, cx| cx.notify());
        }),
        on_mixed: wire.action(|w, window, cx| {
            w.select_tab(StudyTab::Flashcards, window, cx);
            w.launch_practice(10, None, true, window, cx);
        }),
        on_follow_up: wire.call(|w, scope, window, cx| {
            w.select_tab(StudyTab::Flashcards, window, cx);
            w.launch_transfer(scope, window, cx);
        }),
        on_study_deck: wire.call(|w, deck_id, window, cx| w.start_fsrs_study(deck_id, window, cx)),
        on_open_flashcards: wire
            .action(|w, window, cx| w.select_tab(StudyTab::Flashcards, window, cx)),
        on_open_mistakes: wire.action(|w, window, cx| w.select_tab(StudyTab::Mistakes, window, cx)),
        on_practice_mistake: wire.call2(|w, gp, mk, window, cx| {
            w.launch_mistake_practice_scoped(
                gp,
                mk,
                MistakePracticeScope::overview_default(&w.selected_player),
                window,
                cx,
            );
        }),
        on_save_new_cards_per_day: wire
            .call(|w, val, window, cx| w.save_new_cards_per_day(val, window, cx)),
        on_set_independent: wire.call(|w, checked, _, cx| w.set_independent_only(checked, cx)),
        on_refresh: wire.action(|w, _, cx| w.load_overview(cx)),
        on_open_player_insights: wire.call(|_, name, _, cx| {
            crate::events::open_player_by_name(name, None, true, cx);
        }),
        on_open_report: wire.call(|w, id, window, cx| {
            w.select_tab(StudyTab::Reports, window, cx);
            w.open_report_by_id(id, cx);
        }),
        on_open_reports_tab: wire
            .action(|w, window, cx| w.select_tab(StudyTab::Reports, window, cx)),
        on_open_history_tab: wire
            .action(|w, window, cx| w.select_tab(StudyTab::History, window, cx)),
    }
}

/// The card shown in an FSRS review.
pub(super) fn fsrs_review_callbacks(ws: &Entity<StudyWorkspace>) -> FsrsReviewCallbacks {
    let wire = Wire(ws);
    FsrsReviewCallbacks {
        on_focus: wire.action(|w, window, cx| {
            w.focus_handle.focus(window, cx);
            w.fsrs.as_mut(cx).session.focus ^= true;
            cx.notify();
        }),
        on_undo_rating: wire.action(|w, window, cx| {
            w.focus_handle.focus(window, cx);
            w.undo_last_rating(cx)
        }),
        on_retry_missed: wire.call(|w, ids, window, cx| {
            w.practice_cards(ids, window, cx);
            w.load_decks_and_cards(cx);
            w.refresh_study_counts(cx);
        }),
        on_toggle_original: wire.action(|w, _, cx| {
            w.fsrs.update(cx, |s, cx| {
                s.show_original = !s.show_original;
                s.sync_visuals(cx);
            });
            w.sync_anki_webview_visibility(cx);
            cx.notify();
        }),
        on_back: wire.action(|w, window, cx| {
            w.focus_handle.focus(window, cx);
            w.fsrs.update(cx, |state, cx| state.stop(cx));
            w.load_decks_and_cards(cx);
            w.refresh_study_counts(cx);
            w.sync_anki_webview_visibility(cx);
            cx.notify();
        }),
        on_reveal: wire.action(|w, window, cx| {
            w.focus_handle.focus(window, cx);
            w.reveal_fsrs_card(cx)
        }),
        on_check_answer: wire.action(|w, window, cx| {
            w.focus_handle.focus(window, cx);
            w.check_fsrs_answer(cx)
        }),
        on_undo_checker: wire.action(|w, _, cx| {
            if let Some(c) = w.fsrs.as_mut(cx).checker.as_mut() {
                c.undo_step();
            }
            w.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }),
        on_select_cube_offer: wire.call(|w, act, _, cx| {
            w.fsrs.as_mut(cx).selected_cube_offer = Some(act);
            cx.notify();
        }),
        on_select_cube_response: wire.call(|w, act, _, cx| {
            w.fsrs.as_mut(cx).selected_cube_response = Some(act);
            cx.notify();
        }),
        on_rate: wire.call(|w, rating, window, cx| {
            w.focus_handle.focus(window, cx);
            w.submit_fsrs_rating(rating, cx)
        }),
        on_arrow_target: wire.call(|w, target, _, cx| {
            w.fsrs.as_mut(cx).arrow_target = target;
            w.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }),
        on_preview_mode: wire.call(|w, mode, _, cx| {
            w.fsrs.as_mut(cx).preview_mode = mode;
            w.fsrs.update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }),
        on_reload: wire.action(|w, _, cx| w.load_next_fsrs_card(cx)),
        on_open_in_analysis: StudyWorkspace::analysis_link_callback(ws.downgrade()),
        on_edit_card_tags: wire.call2(|w, card_id, tags_version, window, cx| {
            w.open_single_card_tags_modal(card_id, tags_version, window, cx)
        }),
    }
}

/// A round of practice questions.
pub(super) fn practice_round_callbacks(ws: &Entity<StudyWorkspace>) -> PracticeRoundCallbacks {
    let wire = Wire(ws);
    PracticeRoundCallbacks {
        on_close: wire.action(|w, window, cx| {
            w.focus_handle.focus(window, cx);
            w.practice_round.as_mut(cx).round = None;
            w.practice_round
                .read(cx)
                .anki_face_view
                .clone()
                .update(cx, |v, cx| v.set_request(None, cx));
            w.sync_anki_webview_visibility(cx);
            cx.notify();
        }),
        on_set_confidence: wire.call(|w, sure, _, cx| {
            w.practice_round.as_mut(cx).confidence = Some(sure);
            cx.notify();
        }),
        on_set_diagnosis: wire.call(|w, diag, _, cx| {
            w.practice_round.as_mut(cx).diagnosis = diag;
            cx.notify();
        }),
        on_submit: wire
            .call(|w, check, window, cx| w.submit_practice_round_item(check, window, cx)),
        on_toggle_mark: wire.action(|w, window, cx| w.advance_or_mark_round(false, window, cx)),
        on_advance: wire.action(|w, window, cx| w.advance_or_mark_round(true, window, cx)),
        on_retry_pass2: wire.action(|w, window, cx| w.retry_practice_round(window, cx)),
        on_select_cube_offer: wire.call(|w, act, _, cx| {
            w.practice_round.as_mut(cx).selected_cube_offer = Some(act);
            cx.notify();
        }),
        on_select_cube_response: wire.call(|w, act, _, cx| {
            w.practice_round.as_mut(cx).selected_cube_response = Some(act);
            cx.notify();
        }),
        on_undo_checker: wire.action(|w, _, cx| {
            if let Some(c) = w.practice_round.as_mut(cx).checker.as_mut() {
                c.undo_step();
            }
            w.practice_round
                .update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }),
        on_arrow_target: wire.call(|w, target, _, cx| {
            w.practice_round.as_mut(cx).arrow_target = target;
            w.practice_round
                .update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }),
        on_preview_mode: wire.call(|w, mode, _, cx| {
            w.practice_round.as_mut(cx).preview_mode = mode;
            w.practice_round
                .update(cx, |state, cx| state.sync_visuals(cx));
            cx.notify();
        }),
        on_open_in_analysis: StudyWorkspace::analysis_link_callback(ws.downgrade()),
    }
}

/// Transfer practice in the study tools.
pub(super) fn transfer_practice_callbacks(
    ws: &Entity<StudyWorkspace>,
) -> TransferPracticeCallbacks {
    let wire = Wire(ws);
    TransferPracticeCallbacks {
        on_set_plan: wire.call(|w, plan, _, cx| {
            w.practice_round.as_mut(cx).transfer_game_plan = plan;
            cx.notify();
        }),
        on_set_kind: wire.call(|w, kind, _, cx| {
            w.practice_round.as_mut(cx).transfer_kind = kind;
            cx.notify();
        }),
        on_set_follow_up: wire.call(|w, follow_up, _, cx| {
            w.practice_round.as_mut(cx).transfer_follow_up = follow_up;
            cx.notify();
        }),
        on_start: wire.action(|w, window, cx| w.start_transfer_practice(window, cx)),
    }
}

/// The Flashcards browser.
pub(super) fn flashcards_callbacks(ws: &Entity<StudyWorkspace>) -> FlashcardsCallbacks {
    let wire = Wire(ws);
    FlashcardsCallbacks {
        on_select_deck: wire.call(|w, deck_id: String, _, cx| {
            {
                let mut flashcards = w.flashcards.as_mut(cx);
                flashcards.selected_deck = deck_id.clone();
                flashcards.deck_auto_sync = None;
                flashcards.page = 1;
                flashcards.preview_card_id = None;
                flashcards.preview_answer = None;
            }
            update_local_ui_state(cx, |s| s.study.deck_id = deck_id);
            w.load_cards_only(cx);
            let deck = w.flashcards.read(cx).selected_deck_uuid();
            if let Some(id) = deck {
                w.load_deck_auto_sync(id, cx);
            }
            cx.notify();
        }),
        on_toggle_create_deck: wire.action(|w, _, cx| {
            w.flashcards.as_mut(cx).show_create_deck ^= true;
            cx.notify();
        }),
        on_create_deck: wire.call(|w, name, window, cx| w.create_deck(name, window, cx)),
        on_study_deck: wire.call(|w, id, window, cx| w.start_fsrs_study(id, window, cx)),
        on_round_size: wire.call(|w, n, _, cx| {
            w.flashcards.as_mut(cx).round_size = n;
            cx.notify();
        }),
        on_practice_cards: wire.call(|w, ids, window, cx| w.practice_cards(ids, window, cx)),
        on_family: wire.call(|w, id, window, cx| {
            let mut cards = w.flashcards.as_mut(cx);
            cards.selected_deck = common::ALL_CARDS_DECK.into();
            cards.deck_auto_sync = None;
            cards.page = 1;
            cards.filters.clear();
            cards.filters.position_id = id;
            drop(cards);
            w.flashcards
                .update(cx, |fc, cx| fc.push_filters_to_inputs(window, cx));
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_start_round: wire.call(|w, limit, window, cx| w.start_practice_round(limit, window, cx)),
        on_resume_round: wire.call(|w, rid, window, cx| w.resume_practice_round(rid, window, cx)),
        on_open_manage_decks: wire.action(|w, window, cx| w.open_deck_management(window, cx)),
        on_open_duplicates: wire.action(|w, window, cx| w.open_duplicates_modal(window, cx)),
        on_open_anki_sync_overview: wire
            .action(|w, window, cx| w.open_anki_sync_overview(window, cx)),
        on_export: wire.call2(|w, id, format, _, cx| w.prompt_and_export_deck(id, format, cx)),
        on_import_deck_apkg: wire
            .call(|w, id, _, cx| w.prompt_and_import_apkg(Some(id), false, cx)),
        on_set_reimport_policy: wire.call(|w, policy, _, cx| {
            w.flashcards.as_mut(cx).reimport_policy = policy;
            cx.notify();
        }),
        on_import_external_apkg: wire
            .call(|w, progress, _, cx| w.prompt_and_import_apkg(None, progress, cx)),
        on_send_to_anki: wire.call(|w, id, _, cx| w.send_deck_to_anki(id, cx)),
        on_sync_with_anki: wire.call(|w, id, _, cx| w.sync_deck_with_anki(id, cx)),
        on_toggle_auto_sync: wire.call2(|w, id, en, _, cx| w.toggle_deck_auto_sync(id, en, cx)),
        on_apply_filters: wire.action(|w, _, cx| {
            w.flashcards
                .update(cx, |state, cx| state.sync_filters_from_inputs(cx));
            w.flashcards.as_mut(cx).page = 1;
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_toggle_advanced: wire.action(|w, _, cx| {
            w.flashcards.as_mut(cx).show_advanced_filters ^= true;
            cx.notify();
        }),
        on_set_kind: wire.call(|w, kind, _, cx| {
            w.flashcards.as_mut(cx).filters.kind = kind;
            w.flashcards.as_mut(cx).page = 1;
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_set_status: wire.call(|w, st, _, cx| {
            w.flashcards.as_mut(cx).filters.status = st;
            w.flashcards.as_mut(cx).page = 1;
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_set_game_plan: wire.call(|w, gp, _, cx| {
            w.flashcards.as_mut(cx).filters.game_plan = gp;
            w.flashcards.as_mut(cx).page = 1;
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_remove_chip: wire.call(|w, chip_id: String, window, cx| {
            match chip_id.as_str() {
                "q" => w.flashcards.as_mut(cx).filters.q.clear(),
                "player" => w.flashcards.as_mut(cx).filters.player.clear(),
                "kind" => w.flashcards.as_mut(cx).filters.kind = None,
                "status" => w.flashcards.as_mut(cx).filters.status = None,
                "game_plan" => w.flashcards.as_mut(cx).filters.game_plan = None,
                "tag" => w.flashcards.as_mut(cx).filters.tag.clear(),
                "topics" => w.flashcards.as_mut(cx).filters.topics.clear(),
                "comment" => w.flashcards.as_mut(cx).filters.comment.clear(),
                "position_id" => w.flashcards.as_mut(cx).filters.position_id.clear(),
                _ => {}
            }
            w.flashcards
                .update(cx, |state, cx| state.push_filters_to_inputs(window, cx));
            w.flashcards.as_mut(cx).page = 1;
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_clear_filters: wire.action(|w, window, cx| {
            w.flashcards.as_mut(cx).filters.clear();
            w.flashcards
                .update(cx, |state, cx| state.push_filters_to_inputs(window, cx));
            w.flashcards.as_mut(cx).page = 1;
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_save_topic: wire.call(|w, name, window, cx| w.save_topic(name, window, cx)),
        on_apply_topic: wire.call(|w, query: neondojo::learning::CardQuery, window, cx| {
            let restored_deck = if query.without_deck == Some(true) {
                WITHOUT_DECK_ID.to_string()
            } else if let Some(deck_id) = query.deck_id {
                deck_id.to_string()
            } else {
                ALL_CARDS_DECK.to_string()
            };
            {
                let mut fc = w.flashcards.as_mut(cx);
                fc.selected_deck = restored_deck.clone();
                fc.deck_auto_sync = None;
                fc.filters = flashcards::CardFilterState::from_topic_filter(&query);
                fc.page = 1;
                fc.preview_card_id = None;
                fc.preview_answer = None;
            }
            update_local_ui_state(cx, |s| s.study.deck_id = restored_deck);
            w.flashcards
                .update(cx, |state, cx| state.push_filters_to_inputs(window, cx));
            w.load_decks_and_cards(cx);
            cx.notify();
        }),
        on_delete_topic: wire.call(|w, id, window, cx| w.confirm_delete_topic(id, window, cx)),
        on_select_page: wire.call(|w, pg, _, cx| {
            w.flashcards.as_mut(cx).page = pg;
            w.load_card_page(true, cx);
            cx.notify();
        }),
        on_page_size: wire.call(|w, size, _, cx| {
            {
                let mut cards = w.flashcards.as_mut(cx);
                cards.page_size = size;
                cards.page = 1;
            }
            crate::ui::pagination::save_page_size("study-card-browser-table", size, cx);
            w.load_cards_only(cx);
            cx.notify();
        }),
        on_toggle_card_select: wire.call(|w, meta, _, cx| {
            w.flashcards.as_mut(cx).selection.toggle(meta);
            cx.notify();
        }),
        on_select_all_page: wire.action(|w, _, cx| {
            let mut cards = w.flashcards.as_mut(cx);
            let FlashcardsState {
                selection,
                card_page,
                ..
            } = &mut *cards;
            if let Some(page) = card_page {
                let batch = page.items.iter().map(|i| common::SelectedCardMeta {
                    id: i.card.id,
                    version: i.card.version,
                    tags_version: i.browse.tags_version,
                    deck_ids: i.browse.decks.iter().map(|d| d.id).collect(),
                });
                selection.select_batch(batch);
            }
        }),
        on_clear_selection: wire.action(|w, _, cx| {
            w.flashcards.as_mut(cx).selection.clear();
            cx.notify();
        }),
        on_preview_card: wire.call(|w, id, window, cx| {
            w.focus_handle.focus(window, cx);
            {
                let mut flashcards = w.flashcards.as_mut(cx);
                flashcards.preview_card_id = Some(id);
                flashcards.preview_answer = None;
            }
            w.flashcards.update(cx, |state, cx| {
                state.sync_preview_visuals(w.visible && w.active_tab == StudyTab::Flashcards, cx)
            });
            cx.notify();
        }),
        on_reveal_preview: wire.call(|w, id, _, cx| w.toggle_preview_answer(id, cx)),
        on_open_in_analysis: StudyWorkspace::analysis_link_callback(ws.downgrade()),
        on_open_pips_modal: wire.call(|w, card, window, cx| w.open_pips_modal(card, window, cx)),
        on_open_score_variants: wire
            .call(|w, id, window, cx| w.open_score_variants(id, window, cx)),
        on_open_timed_preview: wire.action(|w, window, cx| w.open_timed_preview(window, cx)),
        on_open_batch_action: wire
            .call(|w, action, window, cx| w.open_batch_card_dialog(action, window, cx)),
        on_apply_tags: wire
            .call2(|w, add, tag, window, cx| w.edit_selection_tag(add, tag, window, cx)),
        on_adjust_preview_width: wire.call(|w, delta, _, cx| w.adjust_preview_width(delta, cx)),
        on_start_preview_drag: wire.call(|w, start_x, _, cx| {
            w.dragging_preview_splitter = true;
            w.preview_drag_start_x = start_x;
            w.preview_drag_start_width = clamp_preview_width_for_viewport(
                w.flashcards.read(cx).preview_width,
                w.last_viewport_width,
            );
            cx.notify();
        }),
        on_reset_preview_width: wire
            .action(|w, _, cx| w.set_preview_width(DEFAULT_CARD_PREVIEW_WIDTH, cx)),
        on_toggle_tools: wire.action(|w, _, cx| {
            w.flashcards.as_mut(cx).show_tools_drawer ^= true;
            cx.notify();
        }),
        on_retry_decks: wire.action(|w, _, cx| w.load_decks_and_cards(cx)),
    }
}

/// Study → Reports.
pub(super) fn reports_callbacks(ws: &Entity<StudyWorkspace>) -> ReportsCallbacks {
    let wire = Wire(ws);
    ReportsCallbacks {
        on_refresh: wire.action(|w, _, cx| w.load_reports(false, cx)),
        on_load_more: wire.action(|w, _, cx| w.load_reports(true, cx)),
        on_set_filter: wire.call(|w, filter, _, cx| {
            w.reports.as_mut(cx).archive_filter = filter;
            cx.notify();
        }),
        on_open_report: wire.call(|w, id, _, cx| w.open_report_by_id(id, cx)),
        on_close_report: wire.action(|w, _, cx| {
            w.reports.as_mut(cx).close_open_report();
            cx.notify();
        }),
        on_select_detail_tab: wire.call(|w, tab, _, cx| {
            w.reports.as_mut(cx).detail_tab = tab;
            if tab == ReportDetailTab::Decisions {
                w.ensure_report_history_positions(cx);
            }
            cx.notify();
        }),
        on_start_assessment: wire.call(|w, id, _, cx| w.start_assessment_for_open_report(id, cx)),
        on_cancel_assessment: wire.call(|w, id, _, cx| w.cancel_assessment_for_open_report(id, cx)),
        on_select_assessment: wire.call(|w, id, _, cx| {
            w.reports.as_mut(cx).select_assessment(id);
            w.report_find_current = 0;
            cx.notify();
        }),
        on_retry_assessment: wire.action(|w, _, cx| w.load_assessment_for_open_report(cx)),
        on_select_ref: wire.call(|w, ref_str: String, _, cx| {
            w.reports
                .update(cx, |state, cx| state.select_evidence_ref(&ref_str, cx));
            w.ensure_report_history_positions(cx);
            cx.notify();
        }),
        on_clear_ref: wire.action(|w, _, cx| {
            w.reports.as_mut(cx).selected_ref_key = None;
            cx.notify();
        }),
        on_preview_mode: wire.call(|w, mode, _, cx| {
            w.reports.as_mut(cx).preview_mode = mode;
            w.reports
                .update(cx, |state, cx| state.sync_preview_board(cx));
            cx.notify();
        }),
        on_toggle_attempts: wire.call(|w, key: String, _, cx| {
            if w.reports.read(cx).expanded_attempt_key.as_deref() == Some(key.as_str()) {
                w.reports.as_mut(cx).expanded_attempt_key = None;
            } else {
                w.reports.as_mut(cx).expanded_attempt_key = Some(key);
            }
            cx.notify();
        }),
        on_open_in_analysis: wire.call3(|_, match_id, game_no, decision_no, _, cx| {
            cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                match_id,
                game_no,
                position_id: None,
                decision_no,
            });
        }),
    }
}

/// Study → Recurring mistakes.
pub(super) fn mistakes_callbacks(ws: &Entity<StudyWorkspace>) -> MistakesCallbacks {
    let wire = Wire(ws);
    MistakesCallbacks {
        on_select_database: wire.call(|w, db, _, cx| {
            w.set_mistake_database(db, cx);
        }),
        on_select_game_plan: wire.call(|w, gp, _, cx| w.set_mistake_game_plan(gp, cx)),
        on_select_theme: wire.call(|w, theme, _, cx| {
            w.mistakes.as_mut(cx).theme = theme;
            w.load_mistakes(cx);
            w.reload_mistake_inspector_if_open(cx);
            cx.notify();
        }),
        on_select_score_situation: wire.call(|w, sit, _, cx| {
            w.mistakes.as_mut(cx).score_situation = sit;
            w.load_mistakes(cx);
            w.reload_mistake_inspector_if_open(cx);
            cx.notify();
        }),
        on_reset_min_loss: wire.action(|w, window, cx| w.reset_mistake_min_loss(window, cx)),
        on_set_rank_mode: wire.call(|w, mode, _, cx| {
            w.mistakes.as_mut(cx).rank_mode = mode;
            cx.notify();
        }),
        on_set_independent: wire.call(|w, checked, _, cx| w.set_independent_only(checked, cx)),
        on_refresh: wire.action(|w, _, cx| w.load_mistakes(cx)),
        on_select_group: wire.call2(|w, gp, mk, _, cx| w.select_mistake_group(gp, mk, cx)),
        on_clear_selected_group: wire.action(|w, _, cx| {
            {
                let mut m = w.mistakes.as_mut(cx);
                m.selected_group = None;
                m.inspector_hits.clear();
                m.inspector_error = None;
            }
            cx.notify();
        }),
        on_practice_group: wire.call2(|w, gp, mk, window, cx| {
            let scope = w.current_mistakes_practice_scope(cx);
            w.launch_mistake_practice_scoped(gp, mk, scope, window, cx);
        }),
        on_explore_group: wire
            .call2(|w, gp, mk, _, cx| w.explore_mistake_group_in_positions(gp, mk, cx)),
        on_add_group_to_deck: wire
            .call2(|w, gp, mk, window, cx| w.add_mistake_group_to_deck(gp, mk, window, cx)),
        on_select_inspector_hit: wire.call(|w, idx, _, cx| {
            w.mistakes.as_mut(cx).inspector_hit_index = idx;
            w.mistakes
                .update(cx, |state, cx| state.sync_inspector_board(cx));
            cx.notify();
        }),
        on_toggle_inspector_arrow: wire.action(|w, _, cx| {
            w.mistakes.as_mut(cx).inspector_show_best ^= true;
            w.mistakes
                .update(cx, |state, cx| state.sync_inspector_board(cx));
            cx.notify();
        }),
        on_add_references_to_deck: wire
            .call(|w, refs, window, cx| w.open_add_decisions_to_deck_modal(refs, window, cx)),
        on_open_in_analysis: StudyWorkspace::analysis_link_callback(ws.downgrade()),
        on_toggle_unanalyzed: wire.action(|w, _, cx| {
            w.mistakes.as_mut(cx).unanalyzed_open ^= true;
            if w.mistakes.read(cx).unanalyzed_open {
                w.load_unanalyzed_matches(cx);
            }
            cx.notify();
        }),
        on_open_match: wire.call(|_, match_id, _, cx| {
            cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                match_id,
                game_no: None,
                position_id: None,
                decision_no: None,
            });
        }),
        on_open_player: wire.call(|_, name, _, cx| {
            crate::events::open_player_by_name(name, None, true, cx);
        }),
        on_analyze_matches: wire.call(|_, match_ids, _, cx| {
            cx.emit(WorkspaceEvent::StartBulkAnalysis { match_ids });
        }),
    }
}

/// Study → Practice history.
pub(super) fn history_callbacks(ws: &Entity<StudyWorkspace>) -> HistoryCallbacks {
    let wire = Wire(ws);
    HistoryCallbacks {
        on_refresh: wire.action(|w, _, cx| w.load_history(cx)),
        on_load_more_similar: wire.action(|w, _, cx| w.load_more_similar_history(cx)),
        on_select: wire.call(|w, sel: Option<SelectedHistoryEntry>, _, cx| {
            w.history.as_mut(cx).selected = sel;
            cx.notify();
        }),
        on_set_chart_mode: wire.call(|w, mode, _, cx| {
            w.history.as_mut(cx).chart_mode = mode;
            cx.notify();
        }),
        on_set_player_filter: wire.call(|w, player, _, cx| {
            {
                let mut h = w.history.as_mut(cx);
                h.mistake_player_filter = player;
                h.mistake_group_filter = None;
            }
            cx.notify();
        }),
        on_set_group_filter: wire.call(|w, group, _, cx| {
            w.history.as_mut(cx).mistake_group_filter = group;
            cx.notify();
        }),
        on_practice_again: wire.call3(|w, player: String, gp, mk, window, cx| {
            w.launch_mistake_practice_scoped(
                gp,
                mk,
                MistakePracticeScope::overview_default(&player),
                window,
                cx,
            );
        }),
    }
}

/// The board beside a question and the handle that resizes it.
pub(super) fn board_resize(
    ws: &Entity<StudyWorkspace>,
    board_width: u32,
    viewport_width: f32,
    dragging: bool,
    cx: &App,
) -> StudyBoardResizeProps {
    let wire = Wire(ws);
    StudyBoardResizeProps {
        board_width,
        viewport_width,
        dragging,
        splitter_focus: ws.read(cx).board_splitter_focus.clone(),
        on_start_drag: wire.call2(|w, start_x, start_width, _, cx| {
            w.dragging_board_splitter = true;
            w.board_drag_start_x = start_x;
            w.board_drag_start_width = start_width;
            cx.notify();
        }),
        on_reset_width: wire
            .action(|w, _, cx| w.set_study_board_width(DEFAULT_STUDY_BOARD_WIDTH, cx)),
    }
}
