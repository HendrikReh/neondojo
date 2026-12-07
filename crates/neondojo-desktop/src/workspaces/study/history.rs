//! Study → Practice History sub-tab:
//! - Mistake Practice History table (`MistakePracticeDay`)
//! - Similar Positions Practice History table (`SimilarPracticeSummary`) with
//!   cursor pagination and native GPUI `canvas()` trend chart
//! - Transfer Practice History (`TransferSummary`)
//! - Clickable drill-down detail view inspecting any selected entry.

use super::common::{
    UiAction, UiCallback, game_plan_from_str, game_plan_label, mistake_kind_from_str,
    mistake_kind_label,
};
use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::banners::{BannerKind, EmptyState, StatusBanner};
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use crate::workspaces::positions::practice_chart::SimilarPracticeChartView;
use gpui_kit::{
    App, AppContext, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    PathBuilder, PathStyle, SharedString, StatefulInteractiveElement, StrokeOptions, Styled,
    TestSupportExt,
    base::{StyledExt, Table, TableCaption},
    canvas, div, fill, point,
    prelude::FluentBuilder,
    px, quad, size, uniform_list,
};
use neondojo::learning::TransferSummary;
use neondojo::recurring_mistakes::MistakePracticeDay;
use neondojo::similar_positions::SimilarPracticeHistory;
use neondojo_i18n::{
    I18n, format_datetime_short_local, format_decimal, format_int, format_naive_date_medium,
    format_percent,
};
use uuid::Uuid;

/// Identifies the currently inspected history entry in the drill-down detail pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedHistoryEntry {
    MistakeDay(usize),
    SimilarRound(Uuid),
    TransferRound(Uuid),
}

/// Interactive state for Study → Practice History.
pub struct PracticeHistoryState {
    pub(super) generation: u64,
    pub mistake_days: Vec<MistakePracticeDay>,
    pub similar_chart: Entity<SimilarPracticeChartView>,
    pub similar_next_cursor: Option<Uuid>,
    pub transfer_rounds: Vec<TransferSummary>,
    pub loading: bool,
    pub loading_more_similar: bool,
    pub similar_more_error: Option<String>,
    pub error: Option<String>,
    pub selected: Option<SelectedHistoryEntry>,
}

impl PracticeHistoryState {
    pub fn new(cx: &mut App) -> Self {
        Self {
            generation: 0,
            mistake_days: Vec::new(),
            similar_chart: cx.new(SimilarPracticeChartView::new),
            similar_next_cursor: None,
            transfer_rounds: Vec::new(),
            loading: false,
            loading_more_similar: false,
            similar_more_error: None,
            error: None,
            selected: None,
        }
    }

    pub(super) fn begin_refresh(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.loading = true;
        self.error = None;
        self.loading_more_similar = false;
        self.similar_more_error = None;
        self.generation
    }

    pub fn next_similar_page(&self) -> Option<Uuid> {
        self.similar_next_cursor
            .filter(|_| !self.loading && !self.loading_more_similar)
    }

    pub fn apply_similar_page(&mut self, page: SimilarPracticeHistory, append: bool, cx: &mut App) {
        self.similar_next_cursor = page.next_cursor;
        self.similar_chart.update(cx, |chart, cx| {
            if append {
                chart.append_items(page.items, cx);
            } else {
                chart.set_items(page.items, cx);
            }
        });
    }
}

impl PracticeHistoryState {
    /// Ends a **More** request. A failure keeps the rows and cursor already shown so **More**
    /// can try the same page again.
    pub fn finish_more_similar(
        &mut self,
        generation: u64,
        result: Result<SimilarPracticeHistory, String>,
        cx: &mut App,
    ) {
        if self.generation != generation {
            return;
        }
        self.loading_more_similar = false;
        match result {
            Ok(page) => {
                self.similar_more_error = None;
                self.apply_similar_page(page, true, cx);
            }
            Err(message) => self.similar_more_error = Some(message),
        }
    }
}

pub struct HistoryCallbacks {
    pub on_refresh: UiAction,
    pub on_load_more_similar: UiAction,
    pub on_select: UiCallback<Option<SelectedHistoryEntry>>,
}

fn history_table(
    id: &'static str,
    layout: &table::Layout,
    title: &'static str,
    columns: &[(table::ColumnWidth, &'static str)],
    rows: usize,
    palette: NeonPalette,
    end: impl Fn(usize) -> bool,
) -> Table {
    table::sized(id, palette, columns.iter().map(|(width, _)| *width), 6.)
        .accessibility_label(title)
        .row_count(rows + 1)
        .column_count(columns.len())
        .child(
            TableCaption::new("caption")
                .px(px(12.))
                .py(px(8.))
                .text_panel()
                .text_color(palette.text)
                .child(title),
        )
        .child(layout.aligned_text_header("heading", palette, columns, end))
}

/// Renders Study → Practice History (trend chart + session/day tables + drill-down detail view).
pub fn render_practice_history(
    state: &PracticeHistoryState,
    palette: NeonPalette,
    cb: HistoryCallbacks,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let on_ref = cb.on_refresh.clone();

    let header_title = I18n::t(locale, "position-browser", "practiceHistory");
    let similar_rounds = state.similar_chart.read(cx).items();

    let mut root = div()
        .id("study-history-panel")
        .test_support()
        .v_flex()
        .gap(px(14.0))
        .w_full()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_panel()
                        .text_color(palette.text)
                        .child(header_title),
                )
                .child(
                    ActionButton::new("study-history-refresh")
                        .icon(ActionIconName::Refresh)
                        .label(I18n::t(locale, "study", "refreshHistory"))
                        .disabled(state.loading)
                        .palette(palette)
                        .on_click(move |_, window, cx| on_ref(window, cx)),
                ),
        );

    if let Some(err) = &state.error {
        let on_retry = cb.on_refresh.clone();
        root = root.child(
            StatusBanner::new("study-history-err", BannerKind::Error, err.clone())
                .palette(palette)
                .on_retry(I18n::t(locale, "study", "retry"), move |_, window, cx| {
                    on_retry(window, cx)
                }),
        );
    }

    if state.loading
        && state.mistake_days.is_empty()
        && similar_rounds.is_empty()
        && state.transfer_rounds.is_empty()
    {
        return root.child(
            div()
                .p(px(20.0))
                .text_body()
                .text_color(palette.muted)
                .child(I18n::t(locale, "study", "loading")),
        );
    }

    let empty_all = state.mistake_days.is_empty()
        && similar_rounds.is_empty()
        && state.transfer_rounds.is_empty();

    if empty_all {
        let empty_desc = I18n::t(locale, "position-browser", "practiceHistoryEmpty");
        return root.child(
            EmptyState::new("study-history-empty", header_title, empty_desc)
                .icon(ActionIconName::Cards)
                .palette(palette),
        );
    }

    // Left column: Trend Chart + Tables
    let mut left_col = div().v_flex().gap(px(14.0)).flex_1().min_w(px(380.0));

    if !similar_rounds.is_empty() {
        left_col = left_col.child(state.similar_chart.clone());
    } else {
        let chart_points: Vec<f64> = state
            .mistake_days
            .iter()
            .take(20)
            .rev()
            .map(|d| d.average_equity_loss.max(0.0))
            .collect();
        if chart_points.len() >= 2 {
            left_col = left_col.child(render_mistake_loss_trend_chart(chart_points, palette, cx));
        }
    }

    // 1. Recurring Mistake Practice History Table
    if !state.mistake_days.is_empty() {
        let layout = table::Layout::new("history-mistakes-table", cx);
        let columns = layout.columns([
            (Fixed(96.), I18n::t(locale, "study", "date")),
            (Fill(70.), I18n::t(locale, "recurring-mistakes", "kind")),
            (Fixed(85.), I18n::t(locale, "card-practice", "correct")),
            (
                Fixed(80.),
                I18n::t(locale, "position-browser", "practiceAverageLoss"),
            ),
        ]);
        let day_rows: Vec<_> = layout
            .sorted(
                state.mistake_days.iter().take(50).enumerate(),
                |(_, day), col| {
                    use table::SortKey as Key;
                    match col {
                        0 => Key::number(
                            day.day
                                .and_hms_opt(0, 0, 0)
                                .map_or(0, |date| date.and_utc().timestamp())
                                as f64,
                        ),
                        1 => Key::text(
                            mistake_kind_from_str(&day.mistake_kind)
                                .map(|kind| mistake_kind_label(locale, kind))
                                .unwrap_or(&day.mistake_kind),
                        ),
                        2 if day.attempts > 0 => Key::number(day.best as f64 / day.attempts as f64),
                        3 => Key::number(day.average_equity_loss),
                        _ => Key::Missing,
                    }
                },
            )
            .into_iter()
            .map(|(source_index, day)| {
                let plan_txt = game_plan_from_str(&day.game_plan)
                    .map(|p| game_plan_label(locale, p))
                    .unwrap_or(&day.game_plan);
                let kind_txt = mistake_kind_from_str(&day.mistake_kind)
                    .map(|k| mistake_kind_label(locale, k))
                    .unwrap_or(&day.mistake_kind);
                let acc = if day.attempts > 0 {
                    day.best as f64 / day.attempts as f64
                } else {
                    0.0
                };
                (
                    source_index,
                    format_naive_date_medium(locale, day.day),
                    format!("{} · {plan_txt} · {kind_txt}", day.player),
                    format!(
                        "{}/{} ({})",
                        day.best,
                        day.attempts,
                        format_percent(locale, acc, 0)
                    ),
                    format!(
                        "Ø {}",
                        format_decimal(locale, day.average_equity_loss, 3, 3)
                    ),
                )
            })
            .collect();
        let day_count = day_rows.len();
        let table = history_table(
            "history-mistakes-table",
            &layout,
            I18n::t(locale, "study", "mistakes"),
            &columns,
            day_count,
            palette,
            |i| i == 3,
        );
        let days = std::sync::Arc::new(day_rows);
        let selected = state.selected.clone();
        let on_sel_cb = cb.on_select.clone();
        let list_height = px((day_count as f32 * 36.0).clamp(80.0, 360.0));
        let rows_list = uniform_list(
            "history-mistakes-list",
            day_count,
            move |range, _window, _cx| {
                let cell = table::cells(&columns);
                let mut out = Vec::with_capacity(range.len());
                for idx in range {
                    let Some(&(
                        source_index,
                        ref date_txt,
                        ref label_txt,
                        ref acc_txt,
                        ref loss_txt,
                    )) = days.get(idx)
                    else {
                        continue;
                    };
                    let active = selected == Some(SelectedHistoryEntry::MistakeDay(source_index));
                    let on_sel = on_sel_cb.clone();
                    let hover_bg = palette.surface_alt;

                    out.push(
                        table::activatable(
                            table::row(
                                SharedString::from(format!("history-mistake-row-{idx}")),
                                idx + 2,
                                palette,
                            ),
                            palette,
                        )
                        .aria_selected(active)
                        .bg(if active {
                            palette.selected
                        } else {
                            palette.surface
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_sel(
                                Some(SelectedHistoryEntry::MistakeDay(source_index)),
                                window,
                                cx,
                            )
                        })
                        .tabular_nums()
                        .child(cell(1).text_color(palette.muted).child(date_txt.clone()))
                        .child(
                            cell(2)
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text)
                                .child(label_txt.clone()),
                        )
                        .child(cell(3).text_color(palette.muted).child(acc_txt.clone()))
                        .child(
                            cell(4)
                                .text_right()
                                .text_color(palette.text)
                                .child(loss_txt.clone()),
                        ),
                    );
                }
                out
            },
        )
        .w_full()
        .h(list_height);
        let table = table.child(rows_list);
        left_col = left_col.child(table::scroll("history-mistakes-scroll", table));
    }

    // 2. Similar Positions Practice History Table
    if !similar_rounds.is_empty() {
        let layout = table::Layout::new("history-similar-table", cx);
        let columns = layout.columns([
            (
                Fill(70.),
                I18n::t(locale, "position-browser", "practiceCompletedAt"),
            ),
            (
                Fixed(105.),
                I18n::t(locale, "position-browser", "practiceScoredMoves"),
            ),
            (
                Fixed(90.),
                I18n::t(locale, "position-browser", "practiceAverageLoss"),
            ),
        ]);
        let round_rows: Vec<_> = layout
            .sorted(similar_rounds, |round, col| match col {
                0 => table::SortKey::number(round.completed_at.timestamp_millis() as f64),
                1 => table::SortKey::number(round.scored_moves),
                2 => table::SortKey::number(round.average_equity_loss),
                _ => table::SortKey::Missing,
            })
            .into_iter()
            .map(|round| {
                (
                    round.id,
                    format_datetime_short_local(locale, round.completed_at),
                    format!(
                        "{}/{} · {} err",
                        round.scored_moves, round.total_positions, round.missed_moves
                    ),
                    format!(
                        "Ø {}",
                        format_decimal(locale, round.average_equity_loss, 3, 3)
                    ),
                )
            })
            .collect();
        let round_count = round_rows.len();
        let table = history_table(
            "history-similar-table",
            &layout,
            I18n::t(locale, "position-browser", "practiceSimilar"),
            &columns,
            round_count,
            palette,
            |i| i == 2,
        );
        let rounds = std::sync::Arc::new(round_rows);
        let selected = state.selected.clone();
        let on_sel_cb = cb.on_select.clone();
        let list_height = px((round_count as f32 * 36.0).clamp(80.0, 360.0));
        let rows_list = uniform_list(
            "history-similar-list",
            round_count,
            move |range, _window, _cx| {
                let cell = table::cells(&columns);
                let mut out = Vec::with_capacity(range.len());
                for idx in range {
                    let Some((rid, date_txt, score_txt, loss_txt)) = rounds.get(idx) else {
                        continue;
                    };
                    let rid = *rid;
                    let active = selected == Some(SelectedHistoryEntry::SimilarRound(rid));
                    let on_sel = on_sel_cb.clone();
                    let hover_bg = palette.surface_alt;
                    out.push(
                        table::activatable(
                            table::row(
                                SharedString::from(format!("history-similar-row-{idx}")),
                                idx + 2,
                                palette,
                            ),
                            palette,
                        )
                        .aria_selected(active)
                        .bg(if active {
                            palette.selected
                        } else {
                            palette.surface
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_sel(Some(SelectedHistoryEntry::SimilarRound(rid)), window, cx)
                        })
                        .tabular_nums()
                        .child(cell(1).text_color(palette.text).child(date_txt.clone()))
                        .child(cell(2).text_color(palette.muted).child(score_txt.clone()))
                        .child(
                            cell(3)
                                .text_right()
                                .text_color(palette.text)
                                .child(loss_txt.clone()),
                        ),
                    );
                }
                out
            },
        )
        .w_full()
        .h(list_height);
        let table = table.child(rows_list);

        left_col = left_col.child(table::scroll("history-similar-scroll", table));
        if let Some(err) = &state.similar_more_error {
            left_col = left_col.child(
                StatusBanner::new("history-similar-more-err", BannerKind::Error, err.clone())
                    .palette(palette),
            );
        }
        if state.similar_next_cursor.is_some() {
            let on_more = cb.on_load_more_similar.clone();
            left_col = left_col.child(
                div().p(px(8.0)).h_flex().justify_center().child(
                    ActionButton::new("history-similar-load-more")
                        .label(I18n::t(locale, "study", "more"))
                        .disabled(state.next_similar_page().is_none())
                        .palette(palette)
                        .on_click(move |_, window, cx| on_more(window, cx)),
                ),
            );
        }
    }

    // 3. Transfer Practice History Table
    if !state.transfer_rounds.is_empty() {
        let layout = table::Layout::new("history-transfer-table", cx);
        let columns = layout.columns([
            (Fill(70.), I18n::t(locale, "learning", "player")),
            (Fixed(68.), I18n::t(locale, "card-practice", "correct")),
        ]);
        let transfer_rows: Vec<_> = layout
            .sorted(&state.transfer_rounds, |round, col| match col {
                0 => table::SortKey::text(&round.scope.player),
                1 => table::SortKey::number(round.correct as f64),
                _ => table::SortKey::Missing,
            })
            .into_iter()
            .map(|tr| {
                (
                    tr.id,
                    format!(
                        "{} · {}",
                        tr.scope.player,
                        game_plan_label(locale, tr.scope.game_plan)
                    ),
                    format!("{}/{}", tr.correct, tr.scored),
                )
            })
            .collect();
        let transfer_count = transfer_rows.len();
        let table = history_table(
            "history-transfer-table",
            &layout,
            I18n::t(locale, "card-practice", "transfer"),
            &columns,
            transfer_count,
            palette,
            |_| false,
        );
        let transfers = std::sync::Arc::new(transfer_rows);
        let selected = state.selected.clone();
        let on_sel_cb = cb.on_select.clone();
        let list_height = px((transfer_count as f32 * 36.0).clamp(80.0, 360.0));
        let rows_list = uniform_list(
            "history-transfer-list",
            transfer_count,
            move |range, _window, _cx| {
                let cell = table::cells(&columns);
                let mut out = Vec::with_capacity(range.len());
                for idx in range {
                    let Some((tid, label_txt, score_txt)) = transfers.get(idx) else {
                        continue;
                    };
                    let tid = *tid;
                    let active = selected == Some(SelectedHistoryEntry::TransferRound(tid));
                    let on_sel = on_sel_cb.clone();
                    let hover_bg = palette.surface_alt;
                    out.push(
                        table::activatable(
                            table::row(
                                SharedString::from(format!("history-transfer-row-{idx}")),
                                idx + 2,
                                palette,
                            ),
                            palette,
                        )
                        .aria_selected(active)
                        .bg(if active {
                            palette.selected
                        } else {
                            palette.surface
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_click(move |_, window, cx| {
                            on_sel(Some(SelectedHistoryEntry::TransferRound(tid)), window, cx)
                        })
                        .tabular_nums()
                        .child(cell(1).text_color(palette.text).child(label_txt.clone()))
                        .child(cell(2).text_color(palette.muted).child(score_txt.clone())),
                    );
                }
                out
            },
        )
        .w_full()
        .h(list_height);
        let table = table.child(rows_list);
        left_col = left_col.child(table::scroll("history-transfer-scroll", table));
    }

    // Right column: Drill-down detail panel
    let detail_panel = state
        .selected
        .as_ref()
        .map(|sel| render_history_detail_panel(state, sel, palette, cb.on_select.clone(), cx));

    root.child(
        div()
            .h_flex()
            .items_start()
            .gap(px(16.0))
            .w_full()
            .child(left_col)
            .when_some(detail_panel, |this, panel| this.child(panel)),
    )
}

fn render_mistake_loss_trend_chart(
    points: Vec<f64>,
    palette: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let max_val = points.iter().copied().fold(0.05_f64, f64::max);
    let accent = palette.accent;
    let border = palette.border;

    div()
        .id("history-loss-trend-chart")
        .test_support()
        .v_flex()
        .gap(px(6.0))
        .p(px(12.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
            div()
                .h_flex()
                .justify_between()
                .child(div().text_label().text_color(palette.text).child(I18n::t(
                    locale,
                    "position-browser",
                    "practiceLossOverTime",
                )))
                .child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(palette.muted)
                        .child(format!("max {}", format_decimal(locale, max_val, 3, 3))),
                ),
        )
        .child(
            div().h(px(110.0)).w_full().child(
                canvas(
                    move |bounds, _window, _cx| (bounds, points.clone()),
                    move |_bounds, (bounds, pts), window, _cx| {
                        if pts.len() < 2 {
                            return;
                        }
                        let pad = 10.0_f32;
                        let w = (f32::from(bounds.size.width) - pad * 2.0).max(1.0);
                        let h = (f32::from(bounds.size.height) - pad * 2.0).max(1.0);
                        let ox = f32::from(bounds.origin.x) + pad;
                        let oy = f32::from(bounds.origin.y) + pad;

                        // Baseline rule
                        window.paint_quad(quad(
                            gpui_kit::Bounds::new(point(px(ox), px(oy + h)), size(px(w), px(1.0))),
                            gpui_kit::Corners::default(),
                            border,
                            gpui_kit::Edges::default(),
                            border,
                            gpui_kit::BorderStyle::Solid,
                        ));

                        let mut builder = PathBuilder::stroke(px(2.0));
                        let denom = (pts.len() - 1) as f32;
                        let mut coords = Vec::with_capacity(pts.len());
                        for (i, &val) in pts.iter().enumerate() {
                            let x = ox + (i as f32 / denom) * w;
                            let norm = (val / max_val).clamp(0.0, 1.0) as f32;
                            let y = oy + h * (1.0 - norm);
                            let pt = point(px(x), px(y));
                            coords.push(pt);
                            if i == 0 {
                                builder.move_to(pt);
                            } else {
                                builder.line_to(pt);
                            }
                        }
                        if let Ok(path) = builder.build() {
                            window.paint_path(path, accent);
                        }
                        // Data point dots
                        for pt in coords {
                            let dot_bounds = gpui_kit::Bounds::new(
                                point(pt.x - px(3.0), pt.y - px(3.0)),
                                size(px(6.0), px(6.0)),
                            );
                            window.paint_quad(fill(dot_bounds, accent).corner_radii(px(3.0)));
                        }
                        let _ = PathStyle::Stroke(StrokeOptions::default());
                    },
                )
                .size_full(),
            ),
        )
}

fn render_history_detail_panel(
    state: &PracticeHistoryState,
    selected: &SelectedHistoryEntry,
    palette: NeonPalette,
    on_select: UiCallback<Option<SelectedHistoryEntry>>,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let mut card = div()
        .id("study-history-detail-pane")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .w(px(340.0))
        .flex_shrink_0()
        .p(px(14.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(palette.border)
        .bg(palette.surface)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(div().text_panel().text_color(palette.text).child(I18n::t(
                    locale,
                    "play-mode",
                    "details",
                )))
                .child(
                    ActionButton::new("history-detail-close")
                        .icon(ActionIconName::Close)
                        .variant(crate::ui::action_button::ActionButtonVariant::Ghost)
                        .dense_nav()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_select(None, window, cx)),
                ),
        );

    match selected {
        SelectedHistoryEntry::MistakeDay(idx) => {
            if let Some(day) = state.mistake_days.get(*idx) {
                let plan_txt = game_plan_from_str(&day.game_plan)
                    .map(|p| game_plan_label(locale, p))
                    .unwrap_or(&day.game_plan);
                let kind_txt = mistake_kind_from_str(&day.mistake_kind)
                    .map(|k| mistake_kind_label(locale, k))
                    .unwrap_or(&day.mistake_kind);
                let acc = if day.attempts > 0 {
                    day.best as f64 / day.attempts as f64
                } else {
                    0.0
                };
                card = card
                    .child(
                        div()
                            .text_subject()
                            .text_color(palette.text)
                            .child(format!("{plan_txt} · {kind_txt}")),
                    )
                    .child(detail_kv(
                        I18n::t(locale, "study", "date"),
                        format_naive_date_medium(locale, day.day),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "recurring-mistakes", "player"),
                        day.player.clone(),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "play-mode", "attempts"),
                        format_int(locale, day.attempts),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "recurring-mistakes", "best"),
                        format!(
                            "{} ({})",
                            format_int(locale, day.best),
                            format_percent(locale, acc, 1)
                        ),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "recurring-mistakes", "loss"),
                        format_decimal(locale, day.average_equity_loss, 3, 3),
                        palette,
                    ));
            }
        }
        SelectedHistoryEntry::SimilarRound(id) => {
            if let Some(round) = state
                .similar_chart
                .read(cx)
                .items()
                .iter()
                .find(|r| r.id == *id)
            {
                card = card
                    .child(detail_kv(
                        I18n::t(locale, "study", "date"),
                        format_datetime_short_local(locale, round.completed_at),
                        palette,
                    ))
                    .child(detail_kv(
                        "Scored / Total",
                        format!("{} / {}", round.scored_moves, round.total_positions),
                        palette,
                    ))
                    .child(detail_kv("Missed", round.missed_moves.to_string(), palette))
                    .child(detail_kv(
                        I18n::t(locale, "recurring-mistakes", "totalLoss"),
                        format_decimal(locale, round.total_equity_loss, 3, 3),
                        palette,
                    ))
                    .child(detail_kv(
                        "Average loss",
                        format_decimal(locale, round.average_equity_loss, 3, 3),
                        palette,
                    ));
            }
        }
        SelectedHistoryEntry::TransferRound(id) => {
            if let Some(tr) = state.transfer_rounds.iter().find(|r| r.id == *id) {
                card = card
                    .child(div().text_subject().text_color(palette.text).child(format!(
                        "{} · {}",
                        tr.scope.player,
                        game_plan_label(locale, tr.scope.game_plan)
                    )))
                    .child(detail_kv(
                        I18n::t(locale, "study", "date"),
                        format_datetime_short_local(locale, tr.completed_at),
                        palette,
                    ))
                    .child(detail_kv(
                        "Score",
                        format!("{} / {} ({} revealed)", tr.correct, tr.scored, tr.revealed),
                        palette,
                    ))
                    .child(detail_kv(
                        "Duration",
                        format!("{}s", tr.duration_seconds),
                        palette,
                    ));
                if !tr.lessons.is_empty() {
                    let mut lessons = div()
                        .v_flex()
                        .gap(px(4.0))
                        .pt(px(6.0))
                        .border_t_1()
                        .border_color(palette.border)
                        .child(div().text_label().text_color(palette.muted).child(I18n::t(
                            locale,
                            "card-practice",
                            "lesson",
                        )));
                    for l in &tr.lessons {
                        lessons = lessons.child(
                            div()
                                .text_meta()
                                .text_color(palette.text)
                                .child(format!("• {l}")),
                        );
                    }
                    card = card.child(lessons);
                }
            }
        }
    }

    card
}

fn detail_kv(label: &str, value: String, palette: NeonPalette) -> impl IntoElement {
    div()
        .h_flex()
        .items_center()
        .justify_between()
        .text_table()
        .tabular_nums()
        .child(div().text_color(palette.muted).child(label.to_string()))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.text)
                .child(value),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use neondojo::similar_positions::SimilarPracticeSummary;

    #[gpui_kit::test]
    fn refresh_excludes_stale_pages_in_either_completion_order(cx: &mut gpui_kit::TestAppContext) {
        let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
        let page = |index: usize| SimilarPracticeHistory {
            items: vec![SimilarPracticeSummary {
                id: ids[index],
                completed_at: chrono::Utc::now(),
                total_positions: 1,
                scored_moves: 1,
                missed_moves: 0,
                total_equity_loss: 0.0,
                average_equity_loss: 0.0,
                is_retry: false,
            }],
            next_cursor: (index < 2).then_some(ids[index]),
        };
        cx.update(|cx| {
            for stale_first in [true, false] {
                let mut history = PracticeHistoryState::new(cx);
                history.apply_similar_page(page(0), false, cx);
                history.apply_similar_page(page(1), true, cx);
                let stale = history.generation;
                history.loading_more_similar = true;
                history.begin_refresh();
                assert!(history.next_similar_page().is_none());
                if stale_first {
                    history.finish_more_similar(stale, Ok(page(2)), cx);
                }
                history.apply_similar_page(page(0), false, cx);
                history.loading = false;
                if !stale_first {
                    history.finish_more_similar(stale, Ok(page(2)), cx);
                }
                assert_eq!(history.next_similar_page(), Some(ids[0]));
                history.finish_more_similar(history.generation, Ok(page(1)), cx);
                history.finish_more_similar(history.generation, Ok(page(2)), cx);
                let rows = history.similar_chart.read(cx).items();
                assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), ids);
            }
        });
    }
}
