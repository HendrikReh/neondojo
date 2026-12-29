//! Every move of one game for the left pane: a virtualized `uniform_list` of cube
//! actions and checker moves (`crate::review::MoveHistoryRow`) and its result.

use super::candidate_data::in_order;
use super::state::{ActionCb, ActiveBoardTarget, InterleavedMoveRow};
use crate::i18n::current_locale;
use crate::review::move_history_row::{AssessmentSource, MoveAssessmentBadge, MoveHistoryRow};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTypographyExt};
use gpui_kit::{
    App, ClickEvent, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, UniformListScrollHandle, base::StyledExt,
    div, prelude::FluentBuilder, px, rgb, uniform_list,
};
use neondojo::model::{GameResult, GameResultReason, MatchGame};
use neondojo::move_catalog::HistoryMarks;
use neondojo_i18n::{I18n, format_decimal, localize_decision};
use std::{collections::HashMap, rc::Rc};
use uuid::Uuid;

/// Callbacks wired from `AnalysisWorkspace` into the move history pane.
#[derive(Clone)]
pub struct MoveHistoryCallbacks {
    pub on_select_row: ActionCb<ActiveBoardTarget>,
}

#[derive(PartialEq, Eq)]
pub(super) struct MoveHistoryInputs {
    pub active_target: Option<ActiveBoardTarget>,
    pub game: Option<MatchGame>,
    pub players: [SharedString; 2],
    /// A test asks for the selected decision, so its row must not tell it.
    pub hides_answer: bool,
}

pub(super) struct AnalysisMoveHistoryView {
    pub inputs: MoveHistoryInputs,
    pub rows: Rc<[InterleavedMoveRow]>,
    pub marks: Rc<HashMap<Uuid, HistoryMarks>>,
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
        marks: Rc<HashMap<Uuid, HistoryMarks>>,
        scroll: UniformListScrollHandle,
    ) -> Self {
        let callbacks = MoveHistoryCallbacks {
            on_select_row: Rc::new(move |target, window, cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    // The selected row can be rebuilt or scrolled out of view on the next step.
                    ws.focus_handle.focus(window, cx);
                    ws.select_history_target(target, window, cx);
                });
            }),
        };
        Self {
            inputs,
            rows,
            marks,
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
        render_move_history(
            self.rows.clone(),
            self.marks.clone(),
            &self.inputs,
            &self.scroll,
            self.callbacks.clone(),
            crate::theme::NeonTheme::current_palette(cx),
            cx,
        )
        .into_any_element()
    }
}

/// Renders the interleaved cube and checker rows of a game and its result.
fn render_move_history(
    rows: Rc<[InterleavedMoveRow]>,
    marks: Rc<HashMap<Uuid, HistoryMarks>>,
    inputs: &MoveHistoryInputs,
    scroll_handle: &UniformListScrollHandle,
    callbacks: MoveHistoryCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement + use<> {
    let locale = current_locale(cx);
    let current_game = inputs.game.as_ref();
    let active_target = inputs.active_target.clone();
    let list_players = inputs.players.clone();
    let hides_answer = inputs.hides_answer;
    let marks_of = move |id: Option<Uuid>| {
        id.and_then(|id| marks.get(&id))
            .and_then(|marks| super::mistakes::mark_texts(locale, marks))
    };

    let list_body = if rows.is_empty() {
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
            rows.len(),
            move |range, _window, cx| {
                let locale = current_locale(cx);
                range
                    .filter_map(|ix| rows.get(ix).map(|row| (ix, row)))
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
                            let is_selected = row.is_selected(active_target.as_ref());
                            let hidden = hides_answer && is_selected;
                            let badge = assessment.as_ref().filter(|_| !hidden).map(|a| {
                                MoveAssessmentBadge {
                                    equity_loss: a.equity_loss,
                                    severity: a.severity,
                                    source: if a.imported {
                                        AssessmentSource::Imported
                                    } else {
                                        AssessmentSource::Engine
                                    },
                                    engine: SharedString::from(a.engine.clone()),
                                    depth: a.depth.clone().map(SharedString::from),
                                }
                            });
                            let on_click = callbacks.on_select_row.clone();
                            let mut elem = MoveHistoryRow::new(
                                SharedString::from(format!("move-row-{pid}")),
                                format!("{}", position.ply),
                                player,
                                list_players[usize::from(player)].clone(),
                                if hidden {
                                    "?".to_owned()
                                } else {
                                    in_order(&position.notation)
                                },
                            )
                            .show_player_name(false)
                            .marks(marks_of(Some(pid)))
                            .dice(dice)
                            .assessment(badge)
                            .selected(is_selected)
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
                            move_id,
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
                            // without one; the answer says so in words.
                            let not_evaluated = review_id.is_some() && !*evaluated;
                            let sev_style = severity.map(|s| SeverityStyle::resolve(s, &p));
                            // The reply next to a double would give the double away.
                            let evaluated = *evaluated && !hides_answer;
                            let action_label = if hides_answer {
                                "?".to_owned()
                            } else {
                                localize_decision(locale, notation)
                            };
                            let select = callbacks.on_select_row.clone();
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
                                    .focus_visible(move |el| el.border_2().border_color(p.accent))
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
                                    .children(marks_of(*move_id).map(|marks| {
                                        div()
                                            .ml_auto()
                                            .flex_shrink_0()
                                            .text_micro()
                                            .text_color(p.muted)
                                            .child(marks.signs)
                                    }))
                                    .child(if evaluated {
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
        .map(|res| render_game_result_footer(res, &inputs.players, p, cx));

    div()
        .id("analysis-move-history")
        .test_support()
        .v_flex()
        .size_full()
        .child(list_body)
        .children(footer)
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
