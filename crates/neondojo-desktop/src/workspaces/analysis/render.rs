//! The Analysis page: header, move history, board and the inspector of the selected tab.

use super::*;
use crate::theme::NeonPalette;
use callbacks::*;
use neondojo::game_plan::GamePlans;
use neondojo_i18n::Locale;

type Players = [SharedString; 2];

impl Render for AnalysisWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div()
                .id("analysis-workspace-hidden")
                .test_support()
                .into_any_element();
        }

        let p = NeonTheme::current_palette(cx);
        if self.variations.visible && self.shows_match() {
            return self.variation_view(p, cx);
        }
        if self.session.testing && self.shows_match() {
            return self.test_view(p, cx);
        }
        let viewport_w = f32::from(window.viewport_size().width);
        self.last_viewport_width = viewport_w;

        // Welcome drop screen when no match is open or user requested quick import.
        // Its absence of action handlers keeps the Analysis menu disabled there.
        if !self.shows_match() {
            return self.welcome_screen(p, cx);
        }
        // A match that could not be read stays selected with its error, so
        // the user can try again or close it.
        if let Some(failure) = self.match_load_failure.as_ref() {
            return self.load_failure(failure, p, cx);
        }

        let decision_tab = matches!(
            self.active_tab,
            AnalysisDetailTab::Overview | AnalysisDetailTab::Cube
        );
        let review_tools = decision_tab.then(|| self.review_tools(p, cx).into_any_element());
        let review_panel = if decision_tab {
            self.review_panel(f32::from(window.viewport_size().height), p, cx)
        } else {
            None
        };
        let header = self.header(review_tools, p, window, cx);
        if let Some(nav) = self.game_navigation {
            return self.game_navigation_view(nav, header, p, cx);
        }

        let board_width = self
            .board_widths
            .effective_width(self.active_tab, viewport_w);
        let inspector_width =
            (viewport_w - MOVE_LIST_PANE_WIDTH - board_width - BOARD_SPLITTER_WIDTH).max(300.0);
        let players = self.player_names(cx);
        let history = self.move_history(players.clone(), cx);
        let board = self.board(board_width, players.clone(), p, cx);
        let splitter = self.board_splitter(board_width, p, cx);
        let inspector = self.inspector(players, inspector_width, p, window, cx);

        self.frame(p, cx)
            .child(header)
            .children(review_panel)
            .children(self.read_error(p, cx))
            .child(
                div()
                    .id("analysis-three-pane-body")
                    .test_support()
                    .h_flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .when(
                        !decision_tab || (!self.session.focus && !self.session.compact),
                        |el| el.child(history),
                    )
                    .when(
                        decision_tab && !self.session.focus && self.session.compact,
                        |el| el.child(self.compact_history(p, cx)),
                    )
                    .child(board)
                    .child(splitter)
                    .child(inspector),
            )
            .into_any_element()
    }
}

impl AnalysisWorkspace {
    fn welcome_screen(&self, p: NeonPalette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let entity = cx.entity();
        let entity_browse = entity.clone();
        div()
            .id("analysis-welcome-drop-screen")
            .test_support()
            .track_focus(&self.focus_handle)
            .v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .p(px(32.0))
            .bg(p.bg)
            .child(
                div().w_full().max_w(px(640.0)).child(
                    MatchDropZone::new("analysis-welcome-dropzone")
                        .palette(p)
                        .on_browse(move |_, _, cx| {
                            let ent = entity_browse.clone();
                            let prompt = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                files: true,
                                directories: false,
                                multiple: true,
                                prompt: None,
                            });
                            cx.spawn(async move |cx| {
                                if let Ok(Ok(Some(paths))) = prompt.await
                                    && !paths.is_empty()
                                {
                                    let batch = cx
                                        .update(|cx| collect_match_files_in_background(paths, cx))
                                        .await;
                                    ent.update(cx, |_, cx| {
                                        cx.emit(WorkspaceEvent::ImportMatchFiles(batch));
                                    });
                                }
                            })
                            .detach();
                        })
                        .on_drop_batch(move |batch, _, cx| {
                            entity.update(cx, |_, cx| {
                                cx.emit(WorkspaceEvent::ImportMatchFiles(batch))
                            });
                        }),
                ),
            )
            .into_any_element()
    }

    fn load_failure(
        &self,
        failure: &MatchLoadFailure,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let locale = crate::i18n::current_locale(cx);
        let retry = cx.entity().downgrade();
        let close = retry.clone();
        div()
            .id("analysis-match-load-failure")
            .test_support()
            .track_focus(&self.focus_handle)
            .v_flex()
            .flex_1()
            .size_full()
            .items_center()
            .justify_center()
            .p(px(32.0))
            .bg(p.bg)
            .child(
                div().w_full().max_w(px(640.0)).child(
                    StatusBanner::new(
                        "analysis-match-load-error",
                        BannerKind::Error,
                        failure.message.clone(),
                    )
                    .title(neondojo_i18n::I18n::t(
                        locale,
                        "workspace",
                        "matchLoadFailed",
                    ))
                    .palette(p)
                    .on_retry(
                        neondojo_i18n::I18n::t(locale, "workspace", "retry"),
                        move |_, window, cx| {
                            let _ = retry.update(cx, |ws, cx| ws.retry_match_load(window, cx));
                        },
                    )
                    .on_dismiss(move |_, _, cx| {
                        let _ = close.update(cx, |ws, cx| ws.close_failed_match(cx));
                    }),
                ),
            )
            .into_any_element()
    }

    fn header(
        &self,
        review_tools: Option<gpui_kit::AnyElement>,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        render_analysis_header(
            HeaderProps {
                match_summary: self.match_summary.as_ref(),
                match_meta: self.match_meta.as_ref(),
                game_selector: self.render_game_selector(window, cx).into_any_element(),
                review_tools,
                current_game_no: self.current_game_no,
                active_tab: self.active_tab,
                catalog_items: &self.catalog_items,
                catalog_selected: self.catalog_selected.as_ref(),
                catalog_selected_id: self.catalog_selected_id.as_deref(),
                catalog_source_revision: self.catalog_source_revision,
                catalog_next_cursor: self.catalog_next_cursor.as_deref(),
                catalog_loading: self.catalog_loading,
                catalog_menu_open: self.catalog_menu_open,
                options_popover_open: self.options_popover_open,
                job_controller: &self.job_controller,
                callbacks: header_callbacks(&cx.entity()),
                palette: p,
            },
            cx,
        )
        .into_any_element()
    }

    /// Stands in for the panes while another game loads or failed to load.
    fn game_navigation_view(
        &self,
        nav: GameNavigation,
        header: gpui_kit::AnyElement,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let ent = cx.entity();
        let locale = crate::i18n::current_locale(cx);
        let content = if self.loading_game {
            div()
                .id("analysis-game-loading")
                .test_support()
                .child(neondojo_i18n::I18n::t(
                    locale,
                    "analysis-match-header",
                    "loadingGame",
                ))
                .into_any_element()
        } else {
            StatusBanner::new(
                "analysis-game-error",
                BannerKind::Error,
                neondojo_i18n::I18n::t(locale, "analysis-match-header", "gameLoadError"),
            )
            .palette(p)
            .on_retry(
                neondojo_i18n::I18n::t(locale, "analysis-match-header", "retry"),
                move |_, window, cx| {
                    ent.update(cx, |ws, cx| {
                        ws.select_game(nav.game_no, nav.target, window, cx)
                    });
                },
            )
            .into_any_element()
        };
        div()
            .v_flex()
            .size_full()
            .bg(p.bg)
            .child(header)
            .child(div().p(px(12.)).child(content))
            .into_any_element()
    }

    /// The move list, rebuilt only when its rows or inputs change.
    fn move_history(
        &mut self,
        players: Players,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows = self.interleaved_rows();
        let locale = crate::i18n::current_locale(cx);
        let filtered = self.move_filter != MoveHistoryFilter::All;
        let empty_status = if self.loading_game
            || (filtered && self.assessment_status == AssessmentStatus::Loading)
        {
            Some(neondojo_i18n::I18n::t(locale, "workspace", "loading"))
        } else if filtered && self.assessment_status == AssessmentStatus::Unavailable {
            Some(neondojo_i18n::I18n::t(
                locale,
                "analysis-catalog",
                "unavailable",
            ))
        } else if filtered && self.session.coverage == session::ErrorCoverage::NotAnalyzed {
            self.errors_unknown(locale)
        } else {
            None
        };
        let inputs = MoveHistoryInputs {
            active_target: self.active_target.clone(),
            filter: self.move_filter,
            player_filter: self.move_player_filter,
            game: self.current_game().cloned(),
            players,
            empty_status,
        };
        if self.move_history_view.as_ref().is_none_or(|view| {
            let view = view.read(cx);
            !Rc::ptr_eq(&view.rows, &rows) || view.inputs != inputs
        }) {
            let workspace = cx.weak_entity();
            self.move_history_view = Some(cx.new(|_| {
                AnalysisMoveHistoryView::new(workspace, inputs, rows, self.move_scroll.clone())
            }));
        }
        let view = self.move_history_view.clone();
        view.expect("created above when missing").cached(
            gpui_kit::StyleRefinement::default()
                .w(px(MOVE_LIST_PANE_WIDTH))
                .h_full()
                .flex_shrink_0(),
        )
    }

    /// The position on the board, unless a recorded cube action is shown instead.
    fn shown_position(&self) -> Option<&Position> {
        self.active_position()
            .filter(|_| self.active_recorded_move().is_none())
    }

    fn board(
        &self,
        board_width: f32,
        players: Players,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let recorded_move = self.active_recorded_move();
        let current_pos = self.shown_position();
        let active_cube = self.active_cube_decision();
        let (error_total, error_caption) = self.error_position(current_locale(cx));
        render_board_pane(
            BoardPaneProps {
                width_px: board_width,
                board_view: self.board_view.clone(),
                active_target: self.active_target.as_ref(),
                position: current_pos,
                recorded_move,
                cube_decision: active_cube,
                preview: &self.preview,
                players,
                bookmarked: self.bookmarked,
                bookmark_busy: self.bookmark_busy || self.opening_book_loading,
                can_prev_move: !self.positions.is_empty() || !self.source_moves.is_empty(),
                can_next_move: !self.positions.is_empty() || !self.source_moves.is_empty(),
                error_total,
                error_caption,
                copied_feedback: self.copied_feedback,
                game_plans: self.game_plans(cx),
                callbacks: board_callbacks(&cx.entity(), current_pos.map(|position| position.id)),
                palette: p,
            },
            cx,
        )
        .into_any_element()
    }

    /// The game plans of the checkers as the board shows them.
    fn game_plans(&self, cx: &App) -> Option<GamePlans> {
        let recorded_move = self.active_recorded_move();
        let current_pos = self.shown_position();
        let active_cube = self.active_cube_decision();
        let facade_opt = cx
            .try_global::<DesktopAppContext>()
            .and_then(|ctx| ctx.facade());
        let final_board = current_pos
            .filter(|_| active_cube.is_none())
            .and_then(|pos| self.preview.final_board(pos));
        final_board
            .as_ref()
            .map(|board| board.as_slice())
            .or_else(|| {
                recorded_move.map(|mv| mv.board.as_slice()).or_else(|| {
                    active_cube
                        .and_then(|c| c.review_position.as_ref())
                        .or(current_pos)
                        .map(|pos| pos.board.as_slice())
                })
            })
            .and_then(|board| compute_game_plans(board, facade_opt.as_ref()))
    }

    /// Number of errors or decisions to step through, if known, and the caption between the
    /// two buttons.
    fn error_position(&self, locale: Locale) -> (Option<usize>, String) {
        let caption = |keys: [&'static str; 2], index: Option<usize>, total: usize| {
            let total = neondojo_i18n::Param::from(total as i64);
            match index {
                Some(i) => neondojo_i18n::I18n::format(
                    locale,
                    "board-review",
                    keys[0],
                    &[
                        ("index", neondojo_i18n::Param::from((i + 1) as i64)),
                        ("total", total),
                    ],
                ),
                None => neondojo_i18n::I18n::format(
                    locale,
                    "board-review",
                    keys[1],
                    &[("total", total)],
                ),
            }
        };
        let unknown = self.errors_unknown(locale);
        if !self.session.mixed && self.active_tab == AnalysisDetailTab::Cube {
            let total = self.cube_decision_count();
            let index = match &self.active_target {
                Some(ActiveBoardTarget::Cube { review_id, .. }) => {
                    self.cube_decisions.iter().position(|d| &d.id == review_id)
                }
                _ => None,
            };
            let caption = match total {
                0 => unknown.unwrap_or("—").to_owned(),
                _ => caption(["decisionOrdinal", "decisionTotal"], index, total),
            };
            return (Some(total), caption);
        }

        let match_errors = self.filtered_match_errors();
        let game_errors = self.filtered_game_error_positions();
        let selected = self.active_checker_position_id();
        let (total, mut caption) = if self.session.mixed && unknown.is_none() {
            self.queue_caption()
        } else if !self.session.mixed && !match_errors.is_empty() {
            let index = match_errors
                .iter()
                .position(|e| Some(e.position_id) == selected);
            let total = match_errors.len();
            (
                Some(total),
                caption(["matchErrorOrdinal", "matchErrorTotal"], index, total),
            )
        } else if let Some(reason) =
            unknown.filter(|_| self.session.mixed || game_errors.is_empty())
        {
            return (None, reason.to_owned());
        } else {
            let index = game_errors.iter().position(|id| Some(*id) == selected);
            let total = game_errors.len();
            (
                Some(total),
                caption(["errorOrdinal", "errorTotal"], index, total),
            )
        };
        if self.session.coverage == session::ErrorCoverage::Partial {
            caption.push_str(" · ");
            caption.push_str(neondojo_i18n::I18n::t(locale, "library", "partial"));
        }
        (total, caption)
    }

    /// Focusable divider that resizes the board by keyboard and pointer (`CTX_SPLITTER`).
    fn board_splitter(
        &self,
        board_width: f32,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let locale = crate::i18n::current_locale(cx);
        div()
            .w(px(BOARD_SPLITTER_WIDTH))
            .h_full()
            .flex_shrink_0()
            .relative()
            .h_flex()
            .items_center()
            .justify_center()
            .child(
                crate::ui::splitter::vertical_splitter(
                    "analysis-board-splitter",
                    &self.splitter_focus,
                    neondojo_i18n::I18n::t(locale, "card-search", "resizePreview"),
                    BOARD_SPLITTER_WIDTH,
                    self.dragging_splitter,
                    p,
                )
                .on_action(cx.listener(Self::on_splitter_shrink))
                .on_action(cx.listener(Self::on_splitter_grow))
                .on_action(cx.listener(Self::on_splitter_shrink_fast))
                .on_action(cx.listener(Self::on_splitter_grow_fast))
                .on_action(cx.listener(Self::on_splitter_min))
                .on_action(cx.listener(Self::on_splitter_max))
                .on_action(cx.listener(Self::on_splitter_reset))
                .on_key_down(cx.listener(|ws, ev: &KeyDownEvent, _w, cx| {
                    if ev.keystroke.key == "escape" && ws.board_widths.cancel_edit(ws.active_tab) {
                        ws.dragging_splitter = false;
                        ws.persist_board_widths(cx);
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, ev: &MouseDownEvent, window, cx| {
                        ws.splitter_focus.focus(window, cx);
                        if ev.click_count >= 2 {
                            ws.on_splitter_reset(&SplitterReset, window, cx);
                            return;
                        }
                        ws.board_widths.begin_edit(ws.active_tab);
                        ws.dragging_splitter = true;
                        ws.drag_start_x = f32::from(ev.position.x);
                        ws.drag_start_width = board_width;
                        cx.notify();
                    }),
                ),
            )
    }

    fn inspector(
        &self,
        players: Players,
        width: f32,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let body = match self.active_tab {
            AnalysisDetailTab::Overview => self.checker_inspector(players, p, window, cx),
            AnalysisDetailTab::Cube => self.cube_inspector(players, p, window, cx),
            AnalysisDetailTab::Statistics => {
                self.statistics_inspector(players, width, p, window, cx)
            }
            AnalysisDetailTab::Notes => self.notes_inspector(p, window, cx),
            AnalysisDetailTab::Cards => self.cards_inspector(p, window, cx),
        };
        div()
            .id("analysis-inspector-pane")
            .v_flex()
            .flex_1()
            .min_w(px(300.0))
            .h_full()
            .p(px(10.0))
            .bg(p.bg)
            .overflow_y_scroll()
            .test_support()
            .child(body)
    }

    fn checker_inspector(
        &self,
        players: Players,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        render_checker_inspector(
            CheckerViewProps {
                panel: &self.candidate_panel,
                revision: self.catalog_source_revision,
                committed: self.preview.candidate.as_ref(),
                active_subtab: self.checker_subtab,
                card_action: self.candidate_card_action(cx),
                card_feedback: self.checker_card_feedback(),
                position: self.shown_position(),
                position_result: self.active_position_result(),
                position_result_loading: self.position_result_loading,
                preview: self.preview.effective_candidate().as_ref(),
                active_engine: self.calculation_engine(cx),
                opening_book: self.opening_book.as_ref(),
                opening_book_expanded: self.opening_book_expanded,
                opening_book_loading: self.opening_book_loading,
                compare_slots: self.compare_slots.each_ref().map(Vec::as_slice),
                compare_slot_ids: self.compare_slot_ids.each_ref(),
                catalog_items: &self.catalog_items,
                catalog_selected: self.catalog_selected.as_ref(),
                compare_sort_delta: self.compare_sort_delta,
                compare_full_precision: self.compare_full_precision,
                equity_display_mode: self.equity_display_mode,
                hover_preview_enabled: self.hover_preview_enabled,
                checker_rollout_count: self.checker_rollouts.count,
                latest_gap: self.checker_rollouts.latest.as_ref(),
                comparison_loading: self.position_result_loading
                    || self.catalog_loading
                    || self.comparison.task.is_some(),
                comparison_error: self.comparison.error.as_deref(),
                dice_state: &self.dice_state,
                selected_dice_cell: self.selected_dice_cell,
                observed_rolls: self.observed_rolls.as_ref(),
                observed_rolls_game_only: self.observed_rolls_game_no().is_some(),
                has_current_game: self.current_game_no.is_some(),
                observed_rolls_error: self.observed_rolls_error.as_deref(),
                players,
                callbacks: checker_callbacks(&cx.entity()),
                palette: p,
            },
            window,
            cx,
        )
        .into_any_element()
    }

    fn cube_inspector(
        &self,
        players: Players,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let override_chances = self
            .active_cube_decision()
            .and_then(|review| self.calculated_chances.get(review.id.as_str()))
            .cloned();
        let cube_has_more = self.cube_next_cursor.is_some()
            || self
                .cube_total
                .is_some_and(|total| (self.cube_decisions.len() as i64) < total);
        render_cube_inspector(
            CubeViewProps {
                recorded_reply: self
                    .active_cube_decision()
                    .and_then(|d| d.move_id)
                    .and_then(|id| {
                        cube_stats::recorded_reply(&self.source_moves, id).or_else(|| {
                            self.recorded_reply
                                .filter(|(offer, _)| *offer == id)
                                .map(|(_, action)| action)
                        })
                    }),
                decisions: &self.cube_decisions,
                total_count: self.cube_total,
                has_more: cube_has_more,
                loading_more: self.cube_loading_more,
                selected: self.active_cube_decision(),
                filter_bar: self
                    .render_cube_filters(&players, p, window, cx)
                    .into_any_element(),
                players,
                loading: self.cube_loading,
                calculating_chances_for: self.calculating_chances_for.as_deref(),
                override_chances,
                equity_display_mode: self.equity_display_mode,
                cube_rollout_count: self.cube_rollout_count,
                callbacks: cube_callbacks(&cx.entity()),
                palette: p,
            },
            cx,
        )
        .into_any_element()
    }

    fn statistics_inspector(
        &self,
        players: Players,
        width: f32,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        render_statistics_inspector(
            StatsViewProps {
                statistics: self.statistics.as_ref(),
                games_meta: &self.games,
                match_luck: self.match_luck.as_ref(),
                match_luck_loading: self.match_luck_loading,
                match_luck_calculating: self.match_luck_calculating,
                match_luck_error: self.match_luck_error.as_deref(),
                compare: &self.compare_stats,
                catalog_items: &self.catalog_items,
                players,
                inspector_width_px: width,
                loading: self.statistics_loading,
                active_drilldown: self.stats_drilldown,
                callbacks: stats_callbacks(&cx.entity()),
                palette: p,
            },
            window,
            cx,
        )
        .into_any_element()
    }

    /// Names the decision that a position note belongs to.
    pub(super) fn note_target_caption(&self, cx: &App) -> Option<String> {
        if self.notes_scope != AnnotationKind::Position {
            return None;
        }
        let key = self.decision_note_key()?;
        self.positions
            .iter()
            .find(|pos| key.kind == AnnotationKind::Position && pos.id == key.target_id)
            .map(|pos| position_caption(pos, cx))
            .or_else(|| {
                self.active_recorded_move()
                    .map(|mv| cube_caption(mv.game_no, &mv.notation, cx))
            })
            .or_else(|| {
                self.active_cube_decision()
                    .map(|cube| cube_caption(cube.game_no, &cube.decision.played, cx))
            })
    }

    fn notes_inspector(
        &self,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let target_key = self.current_note_target_key();

        let selected = target_key
            .and_then(|key| self.notes_drafts.read(cx).get(key))
            .map(|draft| draft.tags.clone())
            .unwrap_or_default();
        let tag_query = self.tag_input.read(cx).value().to_string();
        let tag_cloud = crate::ui::tags::edit_tag_cloud_with_filter(
            "analysis-note-tag-cloud",
            &self.note_tag_styles,
            &selected,
            target_key.is_none() || self.notes_saving,
            Some(tag_query.as_str()),
            |view, tag, _, cx| {
                if let Some(key) = view.current_note_target_key() {
                    view.notes_validation_error = view
                        .notes_drafts
                        .as_mut(cx)
                        .ensure_entry(key)
                        .toggle_tag(tag)
                        .err();
                }
            },
            window,
            cx,
        )
        .into_any_element();
        let draft = target_key.and_then(|k| self.notes_drafts.read(cx).get(k));
        render_notes_inspector(
            NotesViewProps {
                tag_cloud,
                tag_styles: &self.note_tag_styles,
                scope: self.notes_scope,
                target_key,
                draft,
                saving: self.notes_saving,
                saved_feedback: self.notes_saved_feedback,
                validation_error: self.notes_validation_error.as_ref(),
                tag_input: &self.tag_input,
                comment_input: &self.comment_input,
                import_warnings: &self.import_warnings,
                has_game_target: self.current_game_id.is_some(),
                has_position_target: self.decision_note_key().is_some(),
                target_caption: self.note_target_caption(cx),
                source_available: self.source_available(),
                callbacks: notes_callbacks(&cx.entity()),
                palette: p,
            },
            cx,
        )
        .into_any_element()
    }

    fn cards_inspector(
        &self,
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let picker = crate::ui::deck_picker::deck_picker(
            "analysis-cards-deck-picker",
            &self.decks,
            self.selected_deck_id,
            false,
            |ws, id, _, cx| {
                ws.select_card_deck(id);
                ws.refresh_card_suggestions(cx);
            },
            window,
            cx,
        );
        render_cards_inspector(
            CardsViewProps {
                deck_picker: picker.into_any_element(),
                selected_deck_id: self.selected_deck_id,
                new_deck_input: &self.new_deck_input,
                can_add_cube: self
                    .active_cube_decision()
                    .and_then(ReviewDecision::cube_card_reference)
                    .is_some(),
                position: self
                    .active_position()
                    .filter(|pos| Some(pos.id) == self.selected_checker_decision()),
                source_available: self.source_available(),
                busy: self.cards_busy,
                status_message: self
                    .cards_status
                    .as_ref()
                    .or_else(|| self.checker_card_feedback()),
                suggestions: self.card_suggestions.as_ref(),
                suggestions_loading: self.card_suggestions_loading,
                selected_suggestions: &self.selected_suggestions,
                suggestion_boards: &self.suggestion_boards,
                hide_in_deck: self.hide_in_deck_suggestions,
                callbacks: cards_callbacks(&cx.entity()),
                palette: p,
            },
            cx,
        )
        .into_any_element()
    }

    fn source_available(&self) -> bool {
        self.match_summary
            .as_ref()
            .is_none_or(|m| m.source_available)
    }

    /// The page with its actions, arrow keys and the pointer drag of the splitter.
    fn frame(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> impl ParentElement + IntoElement + use<> {
        // Analysis keeps Left/Right unconditionally for Prev/Next Decision;
        // board view mode uses V / Space and [ / ].
        let mut key_ctx = KeyContext::default();
        key_ctx.add(CTX_ANALYSIS);
        div()
            .id("analysis-workspace")
            .test_support()
            .key_context(key_ctx)
            .track_focus(&self.focus_handle)
            .v_flex()
            .flex_1()
            .size_full()
            .bg(p.bg)
            .on_action(cx.listener(Self::on_prev_position))
            .on_action(cx.listener(Self::on_next_position))
            .on_action(cx.listener(Self::on_next_error))
            .on_action(cx.listener(Self::on_prev_error))
            .on_action(cx.listener(Self::on_show_initial_board))
            .on_action(cx.listener(Self::on_show_final_board))
            .on_action(cx.listener(Self::on_cycle_board_view_mode))
            .on_action(cx.listener(Self::on_toggle_bookmark))
            .on_action(cx.listener(Self::on_save_note_shortcut))
            .on_action(cx.listener(Self::on_tab_checker))
            .on_action(cx.listener(Self::on_tab_cube))
            .on_action(cx.listener(Self::on_tab_statistics))
            .on_action(cx.listener(Self::on_tab_notes))
            .on_action(cx.listener(Self::on_tab_cards))
            .on_action(cx.listener(Self::on_copy_position_id))
            .on_action(cx.listener(Self::on_toggle_dice_equity))
            .on_action(cx.listener(Self::on_analyze_game))
            .on_action(cx.listener(Self::on_analyze_match))
            .on_action(cx.listener(Self::on_reset_pane_widths))
            .on_key_down(cx.listener(Self::on_navigation_key))
            .on_mouse_move(cx.listener(Self::on_splitter_drag))
            // The resize handle occludes the workspace hitbox, so a release
            // right over the divider counts as outside the workspace.
            .capture_any_mouse_up(cx.listener(|ws, ev: &MouseUpEvent, _, cx| {
                if ev.button == MouseButton::Left {
                    ws.finish_splitter_drag(cx);
                }
            }))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|ws, _: &MouseUpEvent, _, cx| ws.finish_splitter_drag(cx)),
            )
    }

    fn on_navigation_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev.keystroke.key.as_str() {
            "b" if ev.keystroke.modifiers.alt
                && self.active_tab == AnalysisDetailTab::Overview
                && self.checker_subtab == CheckerSubTab::Candidates =>
            {
                self.toggle_played_best(cx)
            }
            "up" => {
                if self.active_tab == AnalysisDetailTab::Overview
                    && self.checker_subtab == CheckerSubTab::Candidates
                    && self.active_position_result().is_some()
                    && ev.keystroke.modifiers.alt
                {
                    self.step_candidate_preview(-1, cx);
                } else {
                    self.step_move(-1, window, cx);
                }
            }
            "down" => {
                if self.active_tab == AnalysisDetailTab::Overview
                    && self.checker_subtab == CheckerSubTab::Candidates
                    && self.active_position_result().is_some()
                    && ev.keystroke.modifiers.alt
                {
                    self.step_candidate_preview(1, cx);
                } else {
                    self.step_move(1, window, cx);
                }
            }
            _ => {}
        }
    }

    fn on_splitter_drag(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.dragging_splitter {
            return;
        }
        if !ev.dragging() {
            // A release can be lost when the window loses focus.
            self.finish_splitter_drag(cx);
            return;
        }
        let dx = f32::from(ev.position.x) - self.drag_start_x;
        let target = (self.drag_start_width + dx).round() as i32;
        self.board_widths
            .set_width(self.active_tab, target, self.last_viewport_width);
        cx.notify();
    }

    fn read_error(
        &self,
        p: NeonPalette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let locale = crate::i18n::current_locale(cx);
        let reason = self.game_error.as_ref().or_else(|| {
            self.active_checker_position_id()
                .and(self.position_error.as_ref())
        })?;
        Some(
            div()
                .id("analysis-read-error")
                .test_support()
                .h_flex()
                .items_center()
                .gap(px(8.))
                .bg(p.danger_bg)
                .text_color(p.danger_text)
                .child(reason.clone())
                .child(
                    crate::ui::action_button::ActionButton::new("analysis-retry-read")
                        .label(neondojo_i18n::I18n::t(locale, "candidate", "retryRead"))
                        .palette(p)
                        .on_click(cx.listener(|ws, _, window, cx| ws.retry_read(window, cx))),
                ),
        )
    }

    /// Reads the game or position again whose error the page shows.
    fn retry_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.game_error.is_some() {
            if let (Some(mid), Some(game)) = (self.match_id, self.current_game_no) {
                self.load_game_data(
                    mid,
                    game,
                    self.game_navigation.and_then(|nav| nav.target),
                    window,
                    cx,
                );
            }
        } else if let Some(pid) = self.active_checker_position_id() {
            self.load_position_details(pid, window, cx);
        }
        cx.notify();
    }
}
