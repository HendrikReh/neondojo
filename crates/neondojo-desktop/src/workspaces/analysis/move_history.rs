//! Left-pane virtualized move history (`uniform_list`) interleaving cube
//! actions and checker moves (`crate::review::MoveHistoryRow`), severity
//! filters, keyboard Up/Down stepping, and `GameResultSummary` footer.

use super::state::{ActionCb, ActiveBoardTarget, InterleavedMoveRow, MoveHistoryFilter};
use crate::i18n::current_locale;
use crate::review::move_history_row::{AssessmentSource, MoveAssessmentBadge, MoveHistoryRow};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::{
    App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, UniformListScrollHandle,
    base::StyledExt,
    component::{
        Sizable,
        radio::{Radio, RadioGroup},
    },
    div,
    prelude::FluentBuilder,
    px, rgb, uniform_list,
};
use neondojo::model::{GameResult, GameResultReason, MatchGame};
use neondojo_i18n::{I18n, Param, format_decimal, localize_decision};
use std::rc::Rc;

/// Callbacks wired from `AnalysisWorkspace` into the move history pane.
#[derive(Clone)]
pub struct MoveHistoryCallbacks {
    pub on_select_filter: ActionCb<MoveHistoryFilter>,
    pub on_select_player_filter: ActionCb<Option<i32>>,
    pub on_select_row: ActionCb<ActiveBoardTarget>,
}

#[derive(PartialEq, Eq)]
pub(super) struct MoveHistoryInputs {
    pub active_target: Option<ActiveBoardTarget>,
    pub filter: MoveHistoryFilter,
    pub player_filter: Option<i32>,
    pub game: Option<MatchGame>,
    pub players: [SharedString; 2],
    pub empty_status: Option<&'static str>,
}

pub(super) struct AnalysisMoveHistoryView {
    pub inputs: MoveHistoryInputs,
    pub rows: Rc<[InterleavedMoveRow]>,
    scroll: UniformListScrollHandle,
    callbacks: MoveHistoryCallbacks,
    #[cfg(test)]
    pub renders: usize,
}

impl AnalysisMoveHistoryView {
    pub fn new(
        workspace: gpui_kit::WeakEntity<super::AnalysisWorkspace>,
        inputs: MoveHistoryInputs,
        rows: Rc<[InterleavedMoveRow]>,
        scroll: UniformListScrollHandle,
    ) -> Self {
        let select = workspace.clone();
        let player_ws = workspace.clone();
        let callbacks = MoveHistoryCallbacks {
            on_select_filter: Rc::new(move |filter, _, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    ws.move_filter = filter;
                    cx.notify();
                });
            }),
            on_select_player_filter: Rc::new(move |player, _, cx| {
                let _ = player_ws.update(cx, |ws, cx| {
                    ws.move_player_filter = player;
                    cx.notify();
                });
            }),
            on_select_row: Rc::new(move |target, window, cx| {
                let _ = select.update(cx, |ws, cx| {
                    // The selected row can be rebuilt or scrolled out of view on the next step.
                    ws.focus_handle.focus(window, cx);
                    ws.select_history_target(target, window, cx);
                });
            }),
        };
        Self {
            inputs,
            rows,
            scroll,
            callbacks,
            #[cfg(test)]
            renders: 0,
        }
    }
}

impl gpui_kit::Render for AnalysisMoveHistoryView {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        render_move_history_pane(
            self.rows.clone(),
            self.inputs.active_target.as_ref(),
            self.inputs.filter,
            self.inputs.player_filter,
            self.inputs.game.as_ref(),
            self.inputs.players.clone(),
            self.inputs.empty_status,
            &self.scroll,
            self.callbacks.clone(),
            crate::theme::NeonTheme::current_palette(cx),
            cx,
        )
        .into_any_element()
    }
}

/// Renders the left Move History pane including severity filters, `uniform_list`
/// of interleaved cube/checker rows, and `GameResultSummary` footer.
#[allow(clippy::too_many_arguments)]
pub fn render_move_history_pane(
    rows: Rc<[InterleavedMoveRow]>,
    active_target: Option<&ActiveBoardTarget>,
    filter: MoveHistoryFilter,
    player_filter: Option<i32>,
    current_game: Option<&MatchGame>,
    players: [SharedString; 2],
    empty_status: Option<&'static str>,
    scroll_handle: &UniformListScrollHandle,
    callbacks: MoveHistoryCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let total_rows = rows.len();
    let active_target = active_target.cloned();
    let rows_rc = rows;
    let list_rows = rows_rc.clone();
    let list_callbacks = callbacks.clone();
    let list_players = players.clone();

    let on_filter = callbacks.on_select_filter.clone();
    let filter_bar = RadioGroup::horizontal("analysis-move-filter-bar")
        .flex_none()
        .px(px(6.0))
        .py(px(3.0))
        .border_b_1()
        .border_color(p.border)
        .selected_index(
            MoveHistoryFilter::ALL
                .iter()
                .position(|&value| value == filter),
        )
        .children(MoveHistoryFilter::ALL.map(|value| {
            let label = filter_label(locale, value);
            let name = match value {
                MoveHistoryFilter::All => I18n::t(locale, "workspace", "all").into(),
                MoveHistoryFilter::Errors => label.clone(),
                _ => I18n::t(locale, "app", &format!("severity.{}", value.id())).into(),
            };
            Radio::new(value.id())
                .xsmall()
                .gap_x(px(4.0))
                .py(px(2.0))
                .label(label)
                .accessibility_label(name)
        }))
        .on_change(move |&index, window, cx| on_filter(MoveHistoryFilter::ALL[index], window, cx));

    let on_player = callbacks.on_select_player_filter.clone();
    let player_choices: [(Option<i32>, &'static str, SharedString); 3] = [
        (
            None,
            "all",
            SharedString::from(I18n::t(locale, "app", "moveHistory.allShort")),
        ),
        (Some(0), "white", players[0].clone()),
        (Some(1), "black", players[1].clone()),
    ];
    let player_bar = RadioGroup::horizontal("analysis-move-player-filter-bar")
        .flex_none()
        .px(px(6.0))
        .py(px(2.0))
        .border_b_1()
        .border_color(p.border)
        .selected_index(
            player_choices
                .iter()
                .position(|(val, _, _)| *val == player_filter),
        )
        .children(player_choices.iter().map(|(_, id, label)| {
            Radio::new(*id)
                .xsmall()
                .gap_x(px(4.0))
                .py(px(1.0))
                .label(label.clone())
        }))
        .on_change(move |&index, window, cx| {
            let value = match index {
                1 => Some(0),
                2 => Some(1),
                _ => None,
            };
            on_player(value, window, cx);
        });

    let header_title = current_game
        .map(|g| {
            I18n::format(
                locale,
                "app",
                "moveHistory.gameCount",
                &[
                    ("game", Param::from(g.game_no)),
                    ("moves", Param::from(total_rows as i64)),
                ],
            )
        })
        .unwrap_or_else(|| {
            format!(
                "{} ({total_rows})",
                I18n::t(locale, "app", "app.moveHistory")
            )
        });

    let list_body = if let Some(status) = empty_status.filter(|_| total_rows == 0) {
        div()
            .id("analysis-move-list-loading")
            .test_support()
            .flex_1()
            .p(px(12.0))
            .text_meta()
            .text_color(p.muted)
            .child(status)
            .into_any_element()
    } else if total_rows == 0 {
        let empty_msg = if current_game.is_some_and(|g| g.position_count == 0) {
            I18n::t(locale, "analysis-catalog", "cubeOnly")
        } else {
            I18n::t(locale, "app", "app.noPositions")
        };
        div()
            .id("analysis-move-list-empty")
            .test_support()
            .flex_1()
            .p(px(12.0))
            .text_meta()
            .text_color(p.muted)
            .child(empty_msg)
            .into_any_element()
    } else {
        uniform_list(
            "analysis-move-uniform-list",
            total_rows,
            move |range, _window, cx| {
                let locale = current_locale(cx);
                range
                    .filter_map(|ix| list_rows.get(ix).map(|row| (ix, row)))
                    .map(|(ix, row)| match row {
                        InterleavedMoveRow::Checker {
                            position,
                            assessment,
                        } => {
                            let pid = position.id;
                            let player = u8::try_from(position.player).unwrap_or(0).min(1);
                            let dice: Vec<u8> = position
                                .dice
                                .iter()
                                .filter_map(|&d| u8::try_from(d).ok())
                                .collect();
                            let badge = assessment.as_ref().map(|a| MoveAssessmentBadge {
                                equity_loss: a.equity_loss,
                                severity: a.severity,
                                source: if a.imported {
                                    AssessmentSource::Imported
                                } else {
                                    AssessmentSource::Engine
                                },
                                engine: SharedString::from(a.engine.clone()),
                                depth: a.depth.clone().map(SharedString::from),
                            });
                            let on_click = list_callbacks.on_select_row.clone();
                            let mut elem = MoveHistoryRow::new(
                                SharedString::from(format!("move-row-{pid}")),
                                format!("{}", position.ply),
                                player,
                                list_players[usize::from(player)].clone(),
                                position.notation.clone(),
                            )
                            .show_player_name(false)
                            .dice(dice)
                            .assessment(badge)
                            .selected(row.is_selected(active_target.as_ref()))
                            .palette(p)
                            .on_click(move |_, window, cx| {
                                on_click(
                                    ActiveBoardTarget::Checker { position_id: pid },
                                    window,
                                    cx,
                                )
                            });

                            if let Ok(board_arr) = <&[i32; 26]>::try_from(position.board.as_slice())
                            {
                                elem = elem.board_i32(board_arr);
                            }
                            div()
                                .w_full()
                                .h(px(48.0))
                                .h_flex()
                                .items_center()
                                .py(px(1.0))
                                .child(elem)
                                .into_any_element()
                        }
                        InterleavedMoveRow::CubeAction {
                            move_no,
                            player,
                            notation,
                            severity,
                            equity_loss,
                            evaluated,
                            review_id,
                            ..
                        } => {
                            let player_idx = usize::try_from(*player).unwrap_or(0).min(1);
                            let is_selected = row.is_selected(active_target.as_ref());
                            // The analysis holds this action without an
                            // evaluation. The row shows the dash of a move
                            // without one; the decision below the board says
                            // so in words.
                            let not_evaluated = review_id.is_some() && !*evaluated;
                            let unavailable = is_selected
                                && matches!(
                                    active_target,
                                    Some(ActiveBoardTarget::RecordedCube {
                                        unavailable: true,
                                        ..
                                    })
                                );
                            let sev_style = severity.map(|s| SeverityStyle::resolve(s, &p));
                            let action_label = localize_decision(locale, notation);
                            let select = list_callbacks.on_select_row.clone();
                            let target = row.board_target();

                            let dot_fill = if player_idx == 0 {
                                rgb(0xf4f4f0)
                            } else {
                                rgb(0x23272e)
                            };

                            div()
                                .w_full()
                                .h(px(48.0))
                                .h_flex()
                                .items_center()
                                .py(px(1.0))
                                .child(
                                    gpui_kit::base::Button::new(SharedString::from(format!(
                                        "cube-row-{ix}"
                                    )))
                                    .aria_selected(is_selected)
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .w_full()
                                    .h_full()
                                    .px(px(10.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(if is_selected {
                                        p.selected
                                    } else {
                                        p.surface_alt
                                    })
                                    .border_1()
                                    .border_color(if is_selected { p.accent } else { p.border })
                                    .cursor_pointer()
                                    .on_click(move |_ev: &ClickEvent, window, cx| {
                                        if let Some(target) = target.clone() {
                                            select(target, window, cx);
                                        }
                                    })
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .min_w(px(0.0))
                                            .child(
                                                div()
                                                    .text_micro()
                                                    .tabular_nums()
                                                    .text_color(p.muted)
                                                    .w(px(28.0))
                                                    .flex_shrink_0()
                                                    .child(format!("C{move_no}")),
                                            )
                                            .child(
                                                div()
                                                    .w(px(8.0))
                                                    .h(px(8.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(99.0))
                                                    .bg(dot_fill)
                                                    .border_1()
                                                    .border_color(p.control_border),
                                            )
                                            .child(
                                                div()
                                                    .text_table()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.text)
                                                    .truncate()
                                                    .child(format!(
                                                        "{}: {}",
                                                        list_players[player_idx], action_label
                                                    )),
                                            ),
                                    )
                                    .child(if *evaluated {
                                        let loss_text = equity_loss
                                            .filter(|l| *l > 0.0005)
                                            .map(|l| {
                                                format!("-{}", format_decimal(locale, l, 3, 3))
                                            })
                                            .unwrap_or_else(|| format_decimal(locale, 0.0, 3, 3));
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .text_table()
                                                    .tabular_nums()
                                                    .text_color(
                                                        sev_style
                                                            .as_ref()
                                                            .filter(|st| st.is_error())
                                                            .map_or(p.muted, |st| st.fg),
                                                    )
                                                    .child(loss_text),
                                            )
                                            .when_some(
                                                sev_style.filter(SeverityStyle::is_error),
                                                |el, st| {
                                                    el.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .border_1()
                                                            .border_color(st.border)
                                                            .bg(st.bg)
                                                            .text_micro()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(st.fg)
                                                            .child(st.label(locale)),
                                                    )
                                                },
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .text_micro()
                                            .text_color(p.muted)
                                            .when(not_evaluated, |el| el.child("—"))
                                            .when(unavailable, |el| {
                                                el.child(I18n::t(
                                                    locale,
                                                    "app",
                                                    "matchAnalysis.unavailable",
                                                ))
                                            })
                                            .into_any_element()
                                    }),
                                )
                                .into_any_element()
                        }
                    })
                    .collect()
            },
        )
        .flex_1()
        .h_full()
        .px(px(6.0))
        .py(px(4.0))
        .track_scroll(scroll_handle)
        .into_any_element()
    };

    let footer = current_game
        .and_then(|g| g.result.as_ref())
        .map(|res| render_game_result_footer(res, &players, p, cx));

    div()
        .id("analysis-move-history-pane")
        .test_support()
        .v_flex()
        .w(px(super::state::MOVE_LIST_PANE_WIDTH))
        .h_full()
        .flex_shrink_0()
        .bg(p.surface)
        .border_r_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .px(px(10.0))
                .py(px(7.0))
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(header_title),
                )
                .when(current_game.is_some_and(|g| g.crawford), |el| {
                    el.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(p.warning_bg)
                            .text_micro()
                            .text_color(p.warning_text)
                            .child(I18n::t(locale, "review-statistics", "crawford")),
                    )
                }),
        )
        .child(player_bar)
        .child(filter_bar)
        .child(list_body)
        .when_some(footer, |el, f| el.child(f))
}

fn render_game_result_footer(
    result: &GameResult,
    players: &[SharedString; 2],
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let winner_idx = usize::try_from(result.winner).unwrap_or(0).min(1);
    let winner_name = &players[winner_idx];
    let reason = match result.reason {
        GameResultReason::Single => I18n::t(locale, "game-result", "single"),
        GameResultReason::Gammon => I18n::t(locale, "game-result", "gammon"),
        GameResultReason::Backgammon => I18n::t(locale, "game-result", "backgammon"),
        GameResultReason::Drop => I18n::t(locale, "game-result", "drop"),
        GameResultReason::Resignation => I18n::t(locale, "game-result", "resignation"),
        GameResultReason::Recorded => I18n::t(locale, "game-result", "recorded"),
    };

    div()
        .id("analysis-game-result-summary")
        .test_support()
        .v_flex()
        .gap(px(2.0))
        .px(px(10.0))
        .py(px(8.0))
        .bg(p.surface_alt)
        .border_t_1()
        .border_color(p.border)
        .child(
            div()
                .text_label()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(format!("{winner_name} +{} ({reason})", result.points)),
        )
        .child(
            div()
                .text_micro()
                .tabular_nums()
                .text_color(p.muted)
                .child(format!(
                    "{}: {}–{} · {} {}",
                    I18n::t(locale, "library", "score"),
                    result.scores_after[0],
                    result.scores_after[1],
                    I18n::t(locale, "app", "common.cube"),
                    result.cube
                )),
        )
}

fn filter_label(locale: neondojo_i18n::Locale, filter: MoveHistoryFilter) -> SharedString {
    match filter {
        MoveHistoryFilter::All => {
            SharedString::from(I18n::t(locale, "app", "moveHistory.allShort"))
        }
        MoveHistoryFilter::Errors => {
            SharedString::from(I18n::t(locale, "review-statistics", "errors"))
        }
        MoveHistoryFilter::Doubtful => SharedString::from("?!"),
        MoveHistoryFilter::Bad => SharedString::from("?"),
        MoveHistoryFilter::Blunder => SharedString::from("??"),
        MoveHistoryFilter::VeryBad => SharedString::from("???"),
    }
}
