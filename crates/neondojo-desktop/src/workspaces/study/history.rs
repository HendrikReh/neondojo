//! Study → Practice History sub-tab:
//! - Mistake Practice History table (`MistakePracticeDay`)
//! - Similar Positions Practice History table (`SimilarPracticeSummary`) with
//!   cursor pagination and native GPUI `canvas()` trend chart
//! - Transfer Practice History (`TransferSummary`)
//! - Clickable drill-down detail view inspecting any selected entry.

use super::common::{
    UiAction, UiCallback, UiCallback3, card_kind_label, format_interval, game_plan_from_str,
    game_plan_label, mistake_kind_from_str, mistake_kind_label,
};
use crate::i18n::current_locale;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::{ActionButton, ActionButtonVariant};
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
    canvas,
    component::tooltip::Tooltip,
    div, fill, point,
    prelude::FluentBuilder,
    px, quad, size, uniform_list,
};
use neondojo::game_plan::GamePlan;
use neondojo::learning::TransferSummary;
use neondojo::recurring_mistakes::{MistakeKind, MistakePracticeDay};
use neondojo::similar_positions::SimilarPracticeHistory;
use neondojo_i18n::{
    I18n, Locale, Param, format_datetime_short_local, format_decimal, format_int,
    format_naive_date_medium, format_percent,
};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Active trend chart mode in Study → Practice History.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum HistoryChartMode {
    #[default]
    Mistakes,
    Similar,
    Transfer,
}

impl HistoryChartMode {
    pub const ALL: [Self; 3] = [Self::Mistakes, Self::Similar, Self::Transfer];
}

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
    pub chart_mode: HistoryChartMode,
    pub mistake_player_filter: Option<String>,
    pub mistake_group_filter: Option<String>,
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
            chart_mode: HistoryChartMode::Mistakes,
            mistake_player_filter: None,
            mistake_group_filter: None,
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
    pub on_set_chart_mode: UiCallback<HistoryChartMode>,
    pub on_set_player_filter: UiCallback<Option<String>>,
    pub on_set_group_filter: UiCallback<Option<String>>,
    pub on_practice_again: UiCallback3<String, GamePlan, MistakeKind>,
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

    // Left column: Trend Chart Switcher + Tables
    let mut left_col = div().v_flex().gap(px(14.0)).flex_1().min_w(px(380.0));

    let unique_players: Vec<String> = state
        .mistake_days
        .iter()
        .map(|d| d.player.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let unique_groups: Vec<String> = state
        .mistake_days
        .iter()
        .filter(|d| {
            state
                .mistake_player_filter
                .as_deref()
                .is_none_or(|p| d.player == p)
        })
        .map(|d| format!("{}:{}", d.game_plan, d.mistake_kind))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let filtered_mistakes: Vec<(usize, &MistakePracticeDay)> = state
        .mistake_days
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            state
                .mistake_player_filter
                .as_deref()
                .is_none_or(|p| d.player == p)
                && state
                    .mistake_group_filter
                    .as_deref()
                    .is_none_or(|g| format!("{}:{}", d.game_plan, d.mistake_kind) == g)
        })
        .collect();

    // Auto-select the first chart that has data when the chosen mode is empty
    // so users (and headless tests) immediately see available trend data.
    let has_data = |mode: HistoryChartMode| match mode {
        HistoryChartMode::Mistakes => !filtered_mistakes.is_empty(),
        HistoryChartMode::Similar => !similar_rounds.is_empty(),
        HistoryChartMode::Transfer => state.transfer_rounds.iter().any(|t| t.mean_loss.is_some()),
    };
    let active_chart_mode = if has_data(state.chart_mode) {
        state.chart_mode
    } else if has_data(HistoryChartMode::Mistakes) {
        HistoryChartMode::Mistakes
    } else if has_data(HistoryChartMode::Similar) {
        HistoryChartMode::Similar
    } else if has_data(HistoryChartMode::Transfer) {
        HistoryChartMode::Transfer
    } else {
        state.chart_mode
    };

    // Segmented chart switcher (never suppresses mistake chart when similar rounds exist!)
    let mut chart_switcher = div()
        .id("history-chart-switcher")
        .test_support()
        .h_flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.0));
    for mode in HistoryChartMode::ALL {
        let active = active_chart_mode == mode;
        let on_mode = cb.on_set_chart_mode.clone();
        let (label, count) = match mode {
            HistoryChartMode::Mistakes => (
                I18n::t(locale, "study", "mistakes"),
                filtered_mistakes.len(),
            ),
            HistoryChartMode::Similar => (
                I18n::t(locale, "position-browser", "practiceSimilar"),
                similar_rounds.len(),
            ),
            HistoryChartMode::Transfer => (
                I18n::t(locale, "card-practice", "transfer"),
                state.transfer_rounds.len(),
            ),
        };
        chart_switcher = chart_switcher.child(
            gpui_kit::base::Button::new(SharedString::from(format!("history-chart-mode-{mode:?}")))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(if active {
                    palette.accent
                } else {
                    palette.border
                })
                .bg(if active {
                    palette.selected
                } else {
                    palette.surface
                })
                .text_meta()
                .tabular_nums()
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { palette.accent } else { palette.text })
                .cursor_pointer()
                .on_click(move |_, window, cx| on_mode(mode, window, cx))
                .child(format!("{label} ({count})")),
        );
    }
    left_col = left_col.child(chart_switcher);

    // Mistake player / group filter strip when mistake history has multiple slices
    if unique_players.len() > 1 || unique_groups.len() > 1 {
        let mut filter_row = div()
            .id("history-mistake-filters")
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        if unique_players.len() > 1 {
            let on_all_p = cb.on_set_player_filter.clone();
            let all_p_active = state.mistake_player_filter.is_none();
            filter_row = filter_row.child(filter_pill(
                "history-filter-player-all",
                I18n::t(locale, "recurring-mistakes", "any"),
                all_p_active,
                palette,
                move |window, cx| on_all_p(None, window, cx),
            ));
            for (i, player) in unique_players.iter().enumerate() {
                let active = state.mistake_player_filter.as_deref() == Some(player.as_str());
                let p_val = player.clone();
                let on_p = cb.on_set_player_filter.clone();
                filter_row = filter_row.child(filter_pill(
                    SharedString::from(format!("history-filter-player-{i}")),
                    player,
                    active,
                    palette,
                    move |window, cx| on_p(Some(p_val.clone()), window, cx),
                ));
            }
        }
        if unique_groups.len() > 1 {
            let on_all_g = cb.on_set_group_filter.clone();
            let all_g_active = state.mistake_group_filter.is_none();
            filter_row = filter_row.child(filter_pill(
                "history-filter-group-all",
                I18n::t(locale, "study", "allGroups"),
                all_g_active,
                palette,
                move |window, cx| on_all_g(None, window, cx),
            ));
            for (i, key) in unique_groups.iter().enumerate() {
                let active = state.mistake_group_filter.as_deref() == Some(key.as_str());
                let g_val = key.clone();
                let (plan_s, kind_s) = key.split_once(':').unwrap_or((key.as_str(), ""));
                let plan_lbl = game_plan_from_str(plan_s)
                    .map(|p| game_plan_label(locale, p))
                    .unwrap_or(plan_s);
                let kind_lbl = mistake_kind_from_str(kind_s)
                    .map(|k| mistake_kind_label(locale, k))
                    .unwrap_or(kind_s);
                let label = format!("{plan_lbl} · {kind_lbl}");
                let on_g = cb.on_set_group_filter.clone();
                filter_row = filter_row.child(filter_pill(
                    SharedString::from(format!("history-filter-group-{i}")),
                    &label,
                    active,
                    palette,
                    move |window, cx| on_g(Some(g_val.clone()), window, cx),
                ));
            }
        }
        left_col = left_col.child(filter_row);
    }

    match active_chart_mode {
        HistoryChartMode::Mistakes => {
            let chart_points = day_points(&filtered_mistakes, locale);
            if chart_points.len() >= 2 {
                left_col = left_col.child(render_loss_trend_chart(
                    "history-loss-trend-chart",
                    I18n::t(locale, "position-browser", "practiceLossOverTime"),
                    chart_points,
                    palette,
                    locale,
                ));
            }
        }
        HistoryChartMode::Similar => {
            if !similar_rounds.is_empty() {
                left_col = left_col.child(state.similar_chart.clone());
            }
        }
        HistoryChartMode::Transfer => {
            let mut chart_points: Vec<TrendChartPoint> = state
                .transfer_rounds
                .iter()
                .filter_map(|tr| {
                    let loss = tr.mean_loss?;
                    let date_txt = format_datetime_short_local(locale, tr.completed_at);
                    Some(TrendChartPoint {
                        date_label: date_txt.clone(),
                        value: loss.max(0.0),
                        tooltip: format!(
                            "{date_txt} · {} · {} · {}",
                            tr.scope.player,
                            game_plan_label(locale, tr.scope.game_plan),
                            format_decimal(locale, loss, 3, 3)
                        ),
                    })
                })
                .take(24)
                .collect();
            chart_points.reverse();
            if chart_points.len() >= 2 {
                left_col = left_col.child(render_loss_trend_chart(
                    "history-transfer-trend-chart",
                    I18n::t(locale, "card-practice", "transfer"),
                    chart_points,
                    palette,
                    locale,
                ));
            }
        }
    }

    // 1. Recurring Mistake Practice History Table
    if !filtered_mistakes.is_empty() {
        let layout = table::Layout::new("history-mistakes-table", cx);
        let columns = layout.columns([
            (Fixed(96.), I18n::t(locale, "study", "date")),
            (Fill(70.), I18n::t(locale, "recurring-mistakes", "kind")),
            (Fixed(92.), I18n::t(locale, "card-practice", "correct")),
            (
                Fixed(136.),
                I18n::t(locale, "position-browser", "practiceAverageLoss"),
            ),
        ]);
        let day_rows: Vec<_> = layout
            .sorted(filtered_mistakes.into_iter().take(50), |(_, day), col| {
                use table::SortKey as Key;
                match col {
                    0 => Key::number(
                        day.day
                            .and_hms_opt(0, 0, 0)
                            .map_or(0, |date| date.and_utc().timestamp())
                            as f64,
                    ),
                    1 => {
                        let plan_txt = game_plan_from_str(&day.game_plan)
                            .map(|p| game_plan_label(locale, p))
                            .unwrap_or(&day.game_plan);
                        let kind_txt = mistake_kind_from_str(&day.mistake_kind)
                            .map(|k| mistake_kind_label(locale, k))
                            .unwrap_or(&day.mistake_kind);
                        Key::text(format!("{} · {plan_txt} · {kind_txt}", day.player))
                    }
                    2 if day.attempts > 0 => Key::number(day.best as f64 / day.attempts as f64),
                    3 => Key::number(day.average_equity_loss),
                    _ => Key::Missing,
                }
            })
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
                    format_decimal(locale, day.average_equity_loss, 3, 3),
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
                Fixed(136.),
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
                        "{}/{} · {}",
                        round.scored_moves,
                        round.total_positions,
                        I18n::format(
                            locale,
                            "study",
                            "missedShort",
                            &[("count", Param::from(round.missed_moves as i64))],
                        )
                    ),
                    format_decimal(locale, round.average_equity_loss, 3, 3),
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
            (Fixed(116.), I18n::t(locale, "study", "date")),
            (Fill(60.), I18n::t(locale, "learning", "player")),
            (Fixed(108.), I18n::t(locale, "game-plan", "title")),
            (Fixed(108.), I18n::t(locale, "card-search", "kind")),
            (Fixed(88.), I18n::t(locale, "card-practice", "correct")),
            (
                Fixed(136.),
                I18n::t(locale, "position-browser", "practiceAverageLoss"),
            ),
        ]);
        let transfer_rows: Vec<_> = layout
            .sorted(&state.transfer_rounds, |round, col| match col {
                0 => table::SortKey::number(round.completed_at.timestamp_millis() as f64),
                1 => table::SortKey::text(&round.scope.player),
                2 => table::SortKey::text(game_plan_label(locale, round.scope.game_plan)),
                3 => table::SortKey::text(card_kind_label(locale, round.scope.kind)),
                4 if round.scored > 0 => {
                    table::SortKey::number(round.correct as f64 / round.scored as f64)
                }
                5 => table::SortKey::optional(round.mean_loss),
                _ => table::SortKey::Missing,
            })
            .into_iter()
            .map(|tr| {
                let acc = if tr.scored > 0 {
                    format!(
                        "{}/{} ({})",
                        tr.correct,
                        tr.scored,
                        format_percent(locale, tr.correct as f64 / tr.scored as f64, 0)
                    )
                } else {
                    format!("{}/{}", tr.correct, tr.scored)
                };
                let loss = tr
                    .mean_loss
                    .map(|l| format_decimal(locale, l, 3, 3))
                    .unwrap_or_else(|| "—".to_string());
                (
                    tr.id,
                    format_datetime_short_local(locale, tr.completed_at),
                    tr.scope.player.clone(),
                    game_plan_label(locale, tr.scope.game_plan).to_string(),
                    card_kind_label(locale, tr.scope.kind).to_string(),
                    acc,
                    loss,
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
            |i| i == 5,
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
                    let Some((tid, date_txt, player_txt, plan_txt, kind_txt, score_txt, loss_txt)) =
                        transfers.get(idx)
                    else {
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
                        .child(cell(1).text_color(palette.muted).child(date_txt.clone()))
                        .child(
                            cell(2)
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(palette.text)
                                .child(player_txt.clone()),
                        )
                        .child(
                            cell(3)
                                .truncate()
                                .text_color(palette.muted)
                                .child(plan_txt.clone()),
                        )
                        .child(
                            cell(4)
                                .truncate()
                                .text_color(palette.muted)
                                .child(kind_txt.clone()),
                        )
                        .child(cell(5).text_color(palette.muted).child(score_txt.clone()))
                        .child(
                            cell(6)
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
        left_col = left_col.child(table::scroll("history-transfer-scroll", table));
    }

    // Right column: Drill-down detail panel
    let detail_panel = state.selected.as_ref().map(|sel| {
        render_history_detail_panel(
            state,
            sel,
            palette,
            cb.on_select.clone(),
            cb.on_practice_again.clone(),
            cx,
        )
    });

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

fn filter_pill(
    id: impl Into<SharedString>,
    label: &str,
    active: bool,
    palette: NeonPalette,
    on_click: impl Fn(&mut gpui_kit::Window, &mut App) + 'static,
) -> impl IntoElement {
    gpui_kit::base::Button::new(id.into())
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(if active {
            palette.accent
        } else {
            palette.border
        })
        .bg(if active {
            palette.selected
        } else {
            palette.surface
        })
        .text_micro()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active {
            palette.accent
        } else {
            palette.muted
        })
        .cursor_pointer()
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label.to_string())
}

#[derive(Clone)]
struct TrendChartPoint {
    date_label: String,
    value: f64,
    tooltip: String,
}

// Aggregate after filtering and before limiting to the last 24 practice days.
// The backend returns one row per day, player, game plan and mistake type.
fn day_points(rows: &[(usize, &MistakePracticeDay)], locale: Locale) -> Vec<TrendChartPoint> {
    let mut days = std::collections::BTreeMap::new();
    for (_, d) in rows {
        if d.attempts <= 0 {
            continue;
        }
        let (loss, n) = days.entry(d.day).or_insert((0.0, 0_i64));
        *loss += d.average_equity_loss * d.attempts as f64;
        *n += d.attempts;
    }
    let skip = days.len().saturating_sub(24);
    days.into_iter()
        .skip(skip)
        .map(|(day, (loss, n))| {
            let date_label = format_naive_date_medium(locale, day);
            let value = loss / n as f64;
            let tooltip = format!(
                "{date_label} · {} · n = {}",
                format_decimal(locale, value, 3, 3),
                format_int(locale, n)
            );
            TrendChartPoint {
                date_label,
                value,
                tooltip,
            }
        })
        .collect()
}

fn render_loss_trend_chart(
    id: &'static str,
    title: &'static str,
    points: Vec<TrendChartPoint>,
    palette: NeonPalette,
    locale: Locale,
) -> impl IntoElement {
    let max_val = points.iter().map(|p| p.value).fold(0.05_f64, f64::max);
    let mid_val = max_val * 0.5;
    let first_date = points
        .first()
        .map(|p| p.date_label.clone())
        .unwrap_or_default();
    let mid_date = points
        .get(points.len() / 2)
        .map(|p| p.date_label.clone())
        .unwrap_or_default();
    let last_date = points
        .last()
        .map(|p| p.date_label.clone())
        .unwrap_or_default();
    let values: Vec<f64> = points.iter().map(|p| p.value).collect();
    let accent = palette.accent;
    let border = palette.border;

    let mut hover_strip = div()
        .h_flex()
        .items_center()
        .gap(px(2.0))
        .w_full()
        .h(px(16.0));
    for (idx, pt) in points.iter().enumerate() {
        let tip = pt.tooltip.clone();
        hover_strip = hover_strip.child(
            div()
                .id(SharedString::from(format!("{id}-pt-{idx}")))
                .flex_1()
                .h_full()
                .h_flex()
                .items_center()
                .justify_center()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(
                    div()
                        .w(px(5.0))
                        .h(px(5.0))
                        .rounded(px(3.0))
                        .bg(palette.accent),
                ),
        );
    }

    div()
        .id(id)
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
                .child(div().text_label().text_color(palette.text).child(title))
                .child(
                    div()
                        .text_micro()
                        .tabular_nums()
                        .text_color(palette.muted)
                        .child(I18n::format(
                            locale,
                            "study",
                            "chartMax",
                            &[("value", Param::from(format_decimal(locale, max_val, 3, 3)))],
                        )),
                ),
        )
        .child(
            div()
                .h_flex()
                .gap(px(8.0))
                .items_stretch()
                .child(
                    div()
                        .v_flex()
                        .justify_between()
                        .w(px(44.0))
                        .flex_shrink_0()
                        .text_micro()
                        .tabular_nums()
                        .text_color(palette.muted)
                        .child(format_decimal(locale, max_val, 3, 3))
                        .child(format_decimal(locale, mid_val, 3, 3))
                        .child(format_decimal(locale, 0.0, 3, 3)),
                )
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .gap(px(4.0))
                        .child(
                            div().h(px(110.0)).w_full().child(
                                canvas(
                                    move |bounds, _window, _cx| (bounds, values.clone()),
                                    move |_bounds, (bounds, pts), window, _cx| {
                                        if pts.len() < 2 {
                                            return;
                                        }
                                        let pad = 10.0_f32;
                                        let w = (f32::from(bounds.size.width) - pad * 2.0).max(1.0);
                                        let h =
                                            (f32::from(bounds.size.height) - pad * 2.0).max(1.0);
                                        let ox = f32::from(bounds.origin.x) + pad;
                                        let oy = f32::from(bounds.origin.y) + pad;

                                        // Midline + Baseline rules
                                        for frac in [0.5_f32, 1.0_f32] {
                                            window.paint_quad(quad(
                                                gpui_kit::Bounds::new(
                                                    point(px(ox), px(oy + h * frac)),
                                                    size(px(w), px(1.0)),
                                                ),
                                                gpui_kit::Corners::default(),
                                                border,
                                                gpui_kit::Edges::default(),
                                                border,
                                                gpui_kit::BorderStyle::Solid,
                                            ));
                                        }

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
                                        for pt in coords {
                                            let dot_bounds = gpui_kit::Bounds::new(
                                                point(pt.x - px(3.0), pt.y - px(3.0)),
                                                size(px(6.0), px(6.0)),
                                            );
                                            window.paint_quad(
                                                fill(dot_bounds, accent).corner_radii(px(3.0)),
                                            );
                                        }
                                        let _ = PathStyle::Stroke(StrokeOptions::default());
                                    },
                                )
                                .size_full(),
                            ),
                        )
                        .child(hover_strip)
                        .child(
                            div()
                                .h_flex()
                                .justify_between()
                                .text_micro()
                                .tabular_nums()
                                .text_color(palette.muted)
                                .child(first_date)
                                .when(points.len() >= 3, |this| this.child(mid_date))
                                .child(last_date),
                        ),
                ),
        )
}

fn render_history_detail_panel(
    state: &PracticeHistoryState,
    selected: &SelectedHistoryEntry,
    palette: NeonPalette,
    on_select: UiCallback<Option<SelectedHistoryEntry>>,
    on_practice_again: UiCallback3<String, GamePlan, MistakeKind>,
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
                        .variant(ActionButtonVariant::Ghost)
                        .dense_nav()
                        .palette(palette)
                        .on_click(move |_, window, cx| on_select(None, window, cx)),
                ),
        );

    match selected {
        SelectedHistoryEntry::MistakeDay(idx) => {
            if let Some(day) = state.mistake_days.get(*idx) {
                let parsed_plan = game_plan_from_str(&day.game_plan);
                let parsed_kind = mistake_kind_from_str(&day.mistake_kind);
                let plan_txt = parsed_plan
                    .map(|p| game_plan_label(locale, p))
                    .unwrap_or(&day.game_plan);
                let kind_txt = parsed_kind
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
                if let (Some(gp), Some(mk)) = (parsed_plan, parsed_kind) {
                    let player = day.player.clone();
                    card = card.child(
                        ActionButton::new("history-detail-practice-again")
                            .icon(ActionIconName::Play)
                            .label(I18n::t(locale, "study", "practiceAgain"))
                            .primary()
                            .palette(palette)
                            .on_click(move |_, window, cx| {
                                on_practice_again(player.clone(), gp, mk, window, cx)
                            }),
                    );
                }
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
                        I18n::t(locale, "position-browser", "practiceScoredMoves"),
                        format!("{} / {}", round.scored_moves, round.total_positions),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "study", "missedMoves"),
                        format_int(locale, round.missed_moves as i64),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "recurring-mistakes", "totalLoss"),
                        format_decimal(locale, round.total_equity_loss, 3, 3),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "position-browser", "practiceAverageLoss"),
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
                        I18n::t(locale, "study", "score"),
                        I18n::format(
                            locale,
                            "study",
                            "transferScoreDetail",
                            &[
                                ("correct", Param::from(tr.correct)),
                                ("scored", Param::from(tr.scored)),
                                ("revealed", Param::from(tr.revealed)),
                            ],
                        ),
                        palette,
                    ))
                    .child(detail_kv(
                        I18n::t(locale, "study", "duration"),
                        format_interval(locale, tr.duration_seconds),
                        palette,
                    ));
                if let Some(loss) = tr.mean_loss {
                    card = card.child(detail_kv(
                        I18n::t(locale, "position-browser", "practiceAverageLoss"),
                        format_decimal(locale, loss, 3, 3),
                        palette,
                    ));
                }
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

#[cfg(test)]
mod daily_trend_tests {
    use super::*;
    #[test]
    fn trend_weights_checked_decisions_and_skips_empty_groups() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let group = |attempts, average_equity_loss| MistakePracticeDay {
            day,
            player: "A".into(),
            game_plan: "race".into(),
            mistake_kind: "checker".into(),
            attempts,
            best: 0,
            average_equity_loss,
        };
        let (one, three, empty) = (group(1, 0.12), group(3, 0.04), group(0, 0.5));
        let points = day_points(&[(0, &one), (1, &three), (2, &empty)], Locale::En);
        assert_eq!(points.len(), 1);
        assert!((points[0].value - 0.06).abs() < 1e-10);
        assert!(points[0].tooltip.contains("n = 4"));
    }
}
