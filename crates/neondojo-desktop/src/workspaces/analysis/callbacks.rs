//! What the controls of the Analysis page do to the workspace.

use super::*;
use crate::ui::wire::Wire;

/// Tabs, analysis versions and jobs.
pub(super) fn header_callbacks(workspace: &Entity<AnalysisWorkspace>) -> HeaderCallbacks {
    let wire = Wire(workspace);
    HeaderCallbacks {
        on_select_tab: wire.call(|ws, tab, w, cx| ws.select_detail_tab(tab, w, cx)),
        on_toggle_catalog_menu: wire.call(|ws, open, _, cx| {
            ws.catalog_menu_open = open;
            cx.notify();
        }),
        on_select_analysis: wire.call(|ws, aid, w, cx| ws.select_displayed_analysis(aid, w, cx)),
        on_load_more_catalog: wire.click(|ws, w, cx| {
            if let (Some(mid), Some(cur)) = (ws.match_id, ws.catalog_next_cursor.clone()) {
                ws.refresh_catalog(mid, Some(cur), w, cx);
            }
        }),
        on_delete_analysis: wire
            .call2(|ws, aid, rev, w, cx| ws.delete_catalog_entry(aid, rev, w, cx)),
        on_toggle_options_popover: wire.call(|ws, open, _, cx| {
            ws.options_popover_open = open;
            if ws.options_popover_open
                && let Some(mid) = ws.match_id
            {
                let gno = ws.current_game_no;
                ws.job_controller.update(cx, |jc, cx| {
                    let scope_g = if jc.options.scope_current_game {
                        gno
                    } else {
                        None
                    };
                    jc.refresh_estimate(mid, scope_g, cx);
                });
            }
            cx.notify();
        }),
        on_start_analysis: wire.call(|ws, scope_game, _, cx| {
            if let Some(mid) = ws.match_id {
                let gno = if scope_game { ws.current_game_no } else { None };
                ws.options_popover_open = false;
                ws.job_controller.update(cx, |jc, cx| {
                    jc.start_match_analysis(mid, gno, None, None, cx);
                });
                cx.notify();
            }
        }),
        on_cancel_job: wire.call(|ws, jid, _, cx| {
            ws.job_controller
                .update(cx, |jc, cx| jc.cancel_job(jid, cx));
        }),
        on_open_study_report: wire.call(|_ws, mid, _, cx| {
            cx.emit(WorkspaceEvent::OpenStudyReport { match_id: mid });
        }),
        on_open_player: wire.call(|_ws, name, _, cx| {
            crate::events::open_player_by_name(name, None, false, cx);
        }),
        on_open_welcome_drop: wire.click(|ws, _, cx| ws.open_welcome_drop(cx)),
    }
}

/// The controls around the board. `position_id` is the position to edit.
pub(super) fn board_callbacks(
    workspace: &Entity<AnalysisWorkspace>,
    position_id: Option<Uuid>,
) -> BoardPaneCallbacks {
    let wire = Wire(workspace);
    BoardPaneCallbacks {
        on_prev_move: wire.click(|ws, w, cx| ws.step_move(-1, w, cx)),
        on_next_move: wire.click(|ws, w, cx| ws.step_move(1, w, cx)),
        on_prev_error: wire.click(|ws, w, cx| ws.step_error(false, w, cx)),
        on_next_error: wire.click(|ws, w, cx| ws.step_error(true, w, cx)),
        on_view_mode: wire.call(|ws, mode, _, cx| {
            ws.preferred_mode = mode;
            ws.preview.mode = mode;
            ws.sync_board(cx);
            cx.notify();
        }),
        on_reset_preview: wire.click(|ws, _, cx| {
            ws.preview.reset();
            ws.preferred_mode = BoardViewMode::Before;
            ws.selected_dice_cell = None;
            ws.sync_board(cx);
            cx.notify();
        }),
        on_toggle_bookmark: wire.call(|ws, saved, _, cx| ws.set_bookmark(saved, cx)),
        on_edit_position: {
            let workspace = workspace.clone();
            Rc::new(move |_, window, cx| {
                let Some(id) = position_id else {
                    return;
                };
                let workspace = workspace.clone();
                crate::workspaces::position_editor::open(
                    Some(id),
                    move |position, cx| {
                        workspace.update(cx, |_, cx| {
                            cx.emit(WorkspaceEvent::OpenMatchInAnalysis {
                                match_id: position.match_uuid,
                                game_no: Some(position.game_no),
                                position_id: Some(position.id),
                                decision_no: None,
                            });
                        });
                    },
                    window,
                    cx,
                );
            })
        },
        on_search_position: wire.call(|_ws, pid_str, _, cx| {
            cx.emit(WorkspaceEvent::SearchPositionInLibrary {
                position_id: pid_str,
            });
        }),
        on_copy_position_id: wire.call(|ws, pid_str, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(pid_str));
            ws.mark_copied_feedback(cx);
        }),
        on_return_to_checker: wire.click(|ws, w, cx| {
            if let Some(pid) = ws.active_checker_position_id() {
                ws.active_tab = AnalysisDetailTab::Overview;
                ws.select_checker_position(pid, w, cx);
            }
        }),
        on_open_move_notes: wire.click(|ws, w, cx| {
            let mid = match ws.active_target {
                Some(ActiveBoardTarget::RecordedCube { move_id, .. }) => Some(move_id),
                _ => ws.active_cube_decision().and_then(|c| c.move_id),
            };
            ws.open_move_notes_for(mid, w, cx);
        }),
    }
}

/// The checker play inspector.
pub(super) fn checker_callbacks(workspace: &Entity<AnalysisWorkspace>) -> CheckerCallbacks {
    let wire = Wire(workspace);
    CheckerCallbacks {
        on_select_subtab: wire.call(|ws, st, window, cx| {
            ws.checker_subtab = st;
            match st {
                CheckerSubTab::Compare => ws.load_visible_comparison(window, cx),
                CheckerSubTab::Dice => ws.handle_dice_tab_selected(cx),
                CheckerSubTab::Observed => {
                    if let Some(mid) = ws.match_id {
                        ws.load_observed_rolls(mid, cx);
                    }
                }
                _ => {}
            }
            cx.notify();
        }),
        on_preview_candidate: wire.call(|ws, notation, _, cx| {
            ws.preview_candidate(CandidatePreview::move_only(notation), cx)
        }),
        on_compare_preview: wire.call(|ws, preview, _, cx| ws.preview_candidate(preview, cx)),
        on_recalculate_position: wire.click(|ws, w, cx| {
            if let Some(pid) = ws.active_checker_position_id() {
                let eng = ws.calculation_engine(cx);
                ws.job_controller.update(cx, |jc, cx| {
                    jc.open_recalculate_dialog(pid, PositionJobKind::Analysis, eng, w, cx);
                });
            }
        }),
        on_toggle_opening_book: wire.click(|ws, _, cx| {
            ws.opening_book_expanded = !ws.opening_book_expanded;
            cx.notify();
        }),
        on_toggle_compare_sort_delta: wire.call(|ws, slot: CompareEngineSlot, _, cx| {
            let table_sort = crate::ui::table::Layout::new("analysis-compare-matrix", cx).sort();
            let already_active = ws.compare_sort_delta == Some(slot) && table_sort.is_none();
            ws.compare_sort_delta = (!already_active).then_some(slot);
            let key = ws.compare_sort_delta.map(CompareEngineSlot::sort_column);
            crate::ui::table::update_preferences("analysis-compare-matrix", cx, |prefs| {
                prefs.sort = key.map(|key| crate::local_state::TableSort::new(key, true));
            });
            cx.notify();
        }),
        on_toggle_compare_precision: wire.click(|ws, _, cx| {
            ws.compare_full_precision = !ws.compare_full_precision;
            cx.notify();
        }),
        on_select_equity_display: wire.call(|ws, mode, _, cx| {
            ws.equity_display_mode = Some(mode);
            cx.notify();
        }),
        on_toggle_hover_preview: wire.call(|ws, enabled, _, cx| {
            ws.hover_preview_enabled = enabled;
            if !enabled && ws.preview.hover_candidate.take().is_some() {
                ws.sync_board(cx);
            }
            cx.notify();
        }),
        on_hover_candidate: wire.call(|ws, route: Option<String>, _, cx| {
            if !ws.hover_preview_enabled && route.is_some() {
                return;
            }
            if ws.preview.hover_candidate != route {
                ws.preview.hover_candidate = route;
                ws.sync_board(cx);
                cx.notify();
            }
        }),
        on_retry_comparison: wire.click(|ws, w, cx| ws.load_visible_comparison(w, cx)),
        on_dice_cell_click: wire.call2(|ws, dice, best_notation, _, cx| {
            ws.selected_dice_cell = Some(dice);
            ws.preview.candidate = None;
            if let Some(best_notation) = best_notation {
                ws.preview.hypothetical_dice = Some(HypotheticalDicePreview {
                    dice,
                    best_notation,
                });
                if ws.preview.mode == BoardViewMode::Before {
                    ws.preview.mode = BoardViewMode::Arrows;
                }
            } else {
                ws.preview.reset();
            }
            ws.sync_board(cx);
            cx.notify();
        }),
        on_dice_manual_retry: wire.click(|ws, _, cx| {
            if let Some(pid) = ws.active_checker_position_id() {
                let eng = ws.calculation_engine(cx);
                if let DiceTransitionAction::StartCalculation {
                    position_id,
                    engine,
                } = ws.dice_state.on_manual_retry(pid, eng)
                {
                    ws.job_controller.update(cx, |jc, cx| {
                        jc.start_position_job(position_id, PositionJobKind::Dice, engine, None, cx);
                    });
                }
                cx.notify();
            }
        }),
        on_dice_recalculate_dialog: wire.click(|ws, w, cx| {
            if let Some(pid) = ws.active_checker_position_id() {
                let eng = ws.calculation_engine(cx);
                ws.job_controller.update(cx, |jc, cx| {
                    jc.open_recalculate_dialog(pid, PositionJobKind::Dice, eng, w, cx);
                });
            }
        }),
        on_dice_delete: wire.call2(|ws, pid, jid, _, cx| ws.delete_dice_job(pid, jid, cx)),
        on_select_observed_scope: wire.call(|ws, game_only, _, cx| {
            let previous_game = ws.observed_rolls_game_no();
            ws.observed_rolls_game_only = game_only;
            if ws.observed_rolls_game_no() != previous_game {
                ws.observed_rolls = None;
                ws.observed_rolls_error = None;
                if let Some(mid) = ws.match_id {
                    ws.load_observed_rolls(mid, cx);
                }
            }
            cx.notify();
        }),
        on_retry_observed_rolls: wire.click(|ws, _, cx| {
            if let Some(mid) = ws.match_id {
                ws.load_observed_rolls(mid, cx);
            }
        }),
    }
}

/// The cube inspector.
pub(super) fn cube_callbacks(workspace: &Entity<AnalysisWorkspace>) -> CubeCallbacks {
    let wire = Wire(workspace);
    CubeCallbacks {
        on_select_decision: wire
            .call2(|ws, rid, dno, w, cx| ws.select_cube_decision(rid, dno, None, w, cx)),
        on_calculate_chances: wire.call(|ws, rid, _, cx| ws.calculate_cube_chances(rid, cx)),
        on_load_more: wire.click(|ws, w, cx| {
            if let Some(mid) = ws.match_id {
                ws.load_more_cube_decisions(mid, None, w, cx);
            }
        }),
        on_select_equity_display: wire.call(|ws, mode, _, cx| {
            ws.equity_display_mode = Some(mode);
            cx.notify();
        }),
    }
}

/// Match statistics.
pub(super) fn stats_callbacks(workspace: &Entity<AnalysisWorkspace>) -> StatsCallbacks {
    let wire = Wire(workspace);
    StatsCallbacks {
        on_open_game: wire.call(|ws, gno, w, cx| {
            ws.active_tab = AnalysisDetailTab::Overview;
            ws.select_game(gno, None, w, cx);
        }),
        on_open_drilldown: wire.call(|ws, dd, _, cx| {
            ws.stats_drilldown = dd;
            cx.notify();
        }),
        on_drill_checker: wire
            .call2(|ws, player, sev, w, cx| ws.drill_checker_error(player, sev, w, cx)),
        on_drill_cube: wire.call2(|ws, player, sev, w, cx| {
            ws.stats_drilldown = None;
            ws.cube_filter.errors_only = true;
            ws.cube_filter.player = Some(player);
            ws.cube_filter.severity = Some(sev);
            ws.select_detail_tab(AnalysisDetailTab::Cube, w, cx);
        }),
        on_calculate_luck: wire.click(|ws, _, cx| {
            if let Some(mid) = ws.match_id {
                ws.calculate_match_luck(mid, cx);
            }
        }),
    }
}

/// Notes and tags.
pub(super) fn notes_callbacks(workspace: &Entity<AnalysisWorkspace>) -> NotesCallbacks {
    let wire = Wire(workspace);
    NotesCallbacks {
        on_select_scope: wire.call(|ws, scope, w, cx| {
            ws.notes_scope = scope;
            ws.notes_validation_error = None;
            ws.notes_saved_feedback = false;
            ws.load_current_note(w, cx);
            cx.notify();
        }),
        on_add_tag: wire.click(|ws, w, cx| {
            let raw = ws.tag_input.read(cx).value().to_string();
            if ws.add_note_tag(&raw, cx) {
                ws.tag_input
                    .update(cx, |input, cx| input.set_value("", w, cx));
            }
        }),
        on_remove_tag: wire.call(|ws, tag: String, _, cx| {
            if let Some(key) = ws.current_note_target_key() {
                ws.notes_drafts
                    .as_mut(cx)
                    .ensure_entry(key)
                    .remove_tag(&tag);
            }
            cx.notify();
        }),
        on_save_note: wire.click(|ws, w, cx| ws.save_current_note(w, cx)),
        on_load_latest_conflict: wire.click(|ws, w, cx| ws.resolve_note_conflict(false, w, cx)),
        on_rebase_and_save_conflict: wire.click(|ws, w, cx| ws.resolve_note_conflict(true, w, cx)),
        on_open_move_notes_dialog: wire.click(|ws, w, cx| ws.open_move_notes_for(None, w, cx)),
    }
}

/// Study cards from this match.
pub(super) fn cards_callbacks(workspace: &Entity<AnalysisWorkspace>) -> CardsCallbacks {
    let wire = Wire(workspace);
    CardsCallbacks {
        on_create_deck: wire.click(|ws, w, cx| ws.create_new_deck(w, cx)),
        on_add_current_position: wire.click(|ws, _, cx| ws.add_cards_to_selected_deck(true, cx)),
        on_add_match_errors: wire.click(|ws, _, cx| ws.add_cards_to_selected_deck(false, cx)),
        on_refresh_suggestions: wire.click(|ws, _, cx| ws.refresh_card_suggestions(cx)),
        on_toggle_suggestion: wire.call(|ws, r, _, cx| {
            if !ws.selected_suggestions.remove(&r) {
                ws.selected_suggestions.insert(r);
            }
            cx.notify();
        }),
        on_save_selected_suggestions: wire.click(|ws, _, cx| ws.save_selected_card_suggestions(cx)),
        on_toggle_hide_in_deck: wire.call(|ws, hide, _, cx| {
            ws.hide_in_deck_suggestions = hide;
            cx.notify();
        }),
        on_open_suggestion: wire.call(|ws, reference, window, cx| {
            let Some(match_id) = ws.match_id else {
                return;
            };
            let target_info = ws
                .card_suggestions
                .as_ref()
                .and_then(|s| s.items.iter().find(|it| it.reference == reference))
                .map(|it| (it.mistake_kind, it.position.id));
            let Some((mistake_kind, pid)) = target_info else {
                return;
            };
            if mistake_kind == neondojo::recurring_mistakes::MistakeKind::Checker {
                ws.active_tab = AnalysisDetailTab::Overview;
                ws.open_match(
                    match_id,
                    Some(reference.game_no),
                    Some(pid),
                    None,
                    window,
                    cx,
                );
            } else {
                ws.open_match(
                    match_id,
                    Some(reference.game_no),
                    None,
                    Some(reference.decision_no),
                    window,
                    cx,
                );
            }
        }),
    }
}
