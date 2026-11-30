//! Cube and Statistics Inspector sub-views:
//! - **Cube tab**: `crate::review::CubeDecisionDetailsView`, filter bar
//!   (`Inaccuracies only`, Player, Severity, Game scope, `Reset filters`),
//!   clickable cube decision list, and on-demand `Calculate winning chances`.
//! - **Statistics tab**: Per-player cards, Total / Checker / Cube grade matrix
//!   with interactive drill-down popover (jumping to filtered Checker or Cube
//!   review), per-game breakdown table (`Open game`, `needs_cube_rule_reanalysis`),
//!   `MatchAnalysisComparison` side-by-side comparison of 2 catalog entries, and
//!   responsive `≥ 1050px` 2-column layout switch.

use super::AnalysisWorkspace;
use super::state::{
    Action2Cb, ActionCb, ClickCb, CubeFilterState, STATS_TWO_COLUMN_MIN_WIDTH, parse_severity,
};
use crate::i18n::current_locale;
use crate::review::cube_details::{CubeDecisionDetailsView, CubeEquityUnit, CubeEvaluationData};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::icons::ActionIconName;
use crate::ui::table::{
    self,
    ColumnWidth::{Fill, Fixed},
};
use gpui_kit::{
    App, Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    base::StyledExt,
    component::{
        searchable_list::SearchableListItem,
        select::{Select, SelectEvent, SelectState},
    },
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};
use neondojo::{
    analysis_catalog::AnalysisCatalogEntry,
    analysis_statistics::{
        ErrorSeverityCounts, PlayerErrorBreakdown,
        catalog::{CatalogGameStatistics, MatchAnalysisStatistics},
    },
    match_analysis::CubeEquityUnit as BackendCubeUnit,
    model::MoveSeverity,
    review_decisions::ReviewDecision,
};
use neondojo_i18n::{I18n, Locale, format_decimal, format_pr, localize_decision};

// ── Cube Inspector Tab ───────────────────────────────────────────────────────

#[derive(Clone)]
pub struct CubeCallbacks {
    pub on_select_decision: Action2Cb<String, i32>,
    pub on_toggle_errors_only: ClickCb,
    pub on_cycle_player: ClickCb,
    pub on_cycle_severity: ClickCb,
    pub on_reset_filters: ClickCb,
    pub on_calculate_chances: ActionCb<String>,
}

pub struct CubeViewProps<'a> {
    pub decisions: &'a [ReviewDecision],
    pub selected: Option<&'a ReviewDecision>,
    pub filter: &'a CubeFilterState,
    pub game_filter: Div,
    pub players: [SharedString; 2],
    pub loading: bool,
    pub calculating_chances_for: Option<&'a str>,
    pub override_chances: Option<([f64; 6], String, i32)>,
    pub callbacks: CubeCallbacks,
    pub palette: NeonPalette,
}

#[derive(Clone)]
struct CubeGameOption {
    number: Option<i32>,
    label: SharedString,
}

impl SearchableListItem for CubeGameOption {
    type Value = Option<i32>;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.number
    }
}

impl AnalysisWorkspace {
    pub(super) fn render_cube_game_filter(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let locale = current_locale(cx);
        // Games arrive together after opening a match. Rebuild the menu when they arrive
        // or when the match or language changes, preserving keyboard focus on ordinary renders.
        let key = SharedString::from(format!(
            "cube-games-{}-{}-{}",
            self.match_epoch,
            self.games.len(),
            locale.code()
        ));
        let workspace = cx.weak_entity();
        let select = window.use_keyed_state(key, cx, |window, cx| {
            let mut items = vec![CubeGameOption {
                number: None,
                label: format!(
                    "{} ({})",
                    I18n::t(locale, "review-statistics", "allGames"),
                    self.games.len(),
                )
                .into(),
            }];
            items.extend(self.games.iter().map(|game| {
                CubeGameOption {
                    number: Some(game.game_no),
                    label: I18n::format(
                        locale,
                        "review-statistics",
                        "game",
                        &[("game", game.game_no.into())],
                    )
                    .into(),
                }
            }));
            window
                .subscribe(&cx.entity(), cx, move |_, event, window, cx| {
                    if let SelectEvent::Confirm(Some(number)) = event {
                        let _ = workspace.update(cx, |ws, cx| {
                            if ws.cube_filter.game_no != *number {
                                ws.cube_filter.game_no = *number;
                                if let Some(match_id) = ws.match_id {
                                    ws.load_cube_decisions(match_id, window, cx);
                                }
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            SelectState::new(items, None, window, cx)
        });
        if select.read(cx).selected_value() != Some(&self.cube_filter.game_no) {
            select.update(cx, |state, cx| {
                state.set_selected_value(&self.cube_filter.game_no, window, cx);
            });
        }
        div().w(px(224.)).max_w_full().h_8().child(
            Select::new(&select)
                .id("cube-filter-game")
                .accessibility_label(I18n::t(locale, "review-statistics", "filterGame"))
                .disabled(self.games.is_empty()),
        )
    }
}

/// Converts a backend `ReviewDecision` cube evaluation into `CubeEvaluationData`.
pub fn to_cube_evaluation_data(
    decision: &ReviewDecision,
    override_probs: Option<[f64; 6]>,
) -> Option<CubeEvaluationData> {
    let ev = decision.decision.cube_evaluation.as_ref()?;
    Some(CubeEvaluationData {
        no_double: ev.no_double,
        double_take: ev.double_take,
        double_pass: ev.double_pass,
        unit: match ev.unit {
            BackendCubeUnit::Cubeful => CubeEquityUnit::NormalizedCubeful,
            BackendCubeUnit::Mwc => CubeEquityUnit::MatchWinningChance,
        },
        probabilities: override_probs.or(ev.probabilities),
    })
}

/// Renders the Cube review inspector tab.
pub fn render_cube_inspector(props: CubeViewProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;

    let on_err = props.callbacks.on_toggle_errors_only.clone();
    let on_pl = props.callbacks.on_cycle_player.clone();
    let on_sev = props.callbacks.on_cycle_severity.clone();
    let on_reset = props.callbacks.on_reset_filters.clone();

    let player_prefix = I18n::t(locale, "library", "player");
    let player_lbl = match props.filter.player {
        Some(0) => format!("{player_prefix}: {}", props.players[0]),
        Some(1) => format!("{player_prefix}: {}", props.players[1]),
        _ => format!("{player_prefix}: {}", I18n::t(locale, "workspace", "all")),
    };
    let sev_prefix = I18n::t(locale, "review-statistics", "filterSeverity");
    let sev_lbl = match props.filter.severity {
        Some(MoveSeverity::Doubtful) => format!("{sev_prefix}: ?!"),
        Some(MoveSeverity::Bad) => format!("{sev_prefix}: ?"),
        Some(MoveSeverity::Blunder) => format!("{sev_prefix}: ??"),
        Some(MoveSeverity::VeryBad) => format!("{sev_prefix}: ???"),
        _ => I18n::t(locale, "review-statistics", "allSeverities").to_string(),
    };

    let filter_bar = div()
        .id("analysis-cube-filter-bar")
        .test_support()
        .h_flex()
        .items_center()
        .flex_wrap()
        .gap(px(6.0))
        .pb(px(8.0))
        .border_b_1()
        .border_color(p.border)
        .child(
            ActionButton::new("cube-filter-errors-only")
                .label(I18n::t(locale, "review-statistics", "inaccuracies"))
                .active(props.filter.errors_only)
                .palette(p)
                .on_click(move |ev, w, cx| on_err(ev, w, cx)),
        )
        .child(
            ActionButton::new("cube-filter-player")
                .label(player_lbl)
                .active(props.filter.player.is_some())
                .palette(p)
                .on_click(move |ev, w, cx| on_pl(ev, w, cx)),
        )
        .child(
            ActionButton::new("cube-filter-severity")
                .label(sev_lbl)
                .active(props.filter.severity.is_some())
                .palette(p)
                .on_click(move |ev, w, cx| on_sev(ev, w, cx)),
        )
        .child(props.game_filter)
        .when(props.filter.has_active_filters(), |el| {
            el.child(
                ActionButton::new("cube-filter-reset")
                    .label(I18n::t(locale, "review-statistics", "resetFilters"))
                    .ghost()
                    .palette(p)
                    .on_click(move |ev, w, cx| on_reset(ev, w, cx)),
            )
        });

    let details_panel = if let Some(dec) = props.selected {
        let response = matches!(dec.decision.played.as_str(), "take" | "drop");
        let player_idx = usize::try_from(dec.decision.player).unwrap_or(0).min(1);
        let override_probs = props.override_chances.as_ref().map(|(probs, _, _)| *probs);
        let eval_data = to_cube_evaluation_data(dec, override_probs);
        let match_id_str = dec
            .review_position
            .as_ref()
            .map(|rp| rp.gnubg_match_id.clone());
        let dec_id = dec.id.clone();
        let calc_cb = props.callbacks.on_calculate_chances.clone();
        let calculating = props.calculating_chances_for == Some(dec.id.as_str());

        let mut view = CubeDecisionDetailsView::new(
            "analysis-cube-details",
            player_idx,
            response,
            props.players.clone(),
        )
        .evaluation(eval_data)
        .calculating_chances(calculating)
        .palette(p)
        .on_calculate_chances(move |_, w, cx| calc_cb(dec_id.clone(), w, cx));

        if let Some(mid) = match_id_str {
            view = view.match_id(mid);
        }

        div()
            .p(px(10.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(view)
            .when_some(dec.imported_rollout_id, |el, id| {
                el.child(super::rollouts::imported_button(
                    id,
                    None,
                    localize_decision(locale, &dec.decision.played),
                    locale,
                ))
            })
            .when_some(dec.move_id, |el, id| {
                el.child(super::rollouts::cube_button(
                    id,
                    dec.review_position.as_ref(),
                    locale,
                ))
            })
            .into_any_element()
    } else {
        div()
            .p(px(10.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "board-review", "cubeUnselected"))
            .into_any_element()
    };

    let list_section = if props.loading && props.decisions.is_empty() {
        div()
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "library", "loading"))
            .into_any_element()
    } else if props.decisions.is_empty() {
        div()
            .id("analysis-cube-empty")
            .test_support()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "review-statistics", "missing"))
            .into_any_element()
    } else {
        let decision_count = props.decisions.len();
        let decisions = std::sync::Arc::new(props.decisions.to_vec());
        let selected_id = props.selected.map(|selected| selected.id.clone());
        let players = [props.players[0].to_string(), props.players[1].to_string()];
        let on_pick_cb = props.callbacks.on_select_decision.clone();
        let list_height = px((decision_count as f32 * 38.0).clamp(76.0, 460.0));
        div()
            .id("analysis-cube-list")
            .test_support()
            .v_flex()
            .w_full()
            .child(
                uniform_list(
                    "analysis-cube-virtual-list",
                    decision_count,
                    move |range, _window, _cx| {
                        let mut out = Vec::with_capacity(range.len());
                        for ix in range {
                            let Some(dec) = decisions.get(ix) else {
                                continue;
                            };
                            let is_sel = selected_id.as_deref() == Some(dec.id.as_str());
                            let pidx = usize::try_from(dec.decision.player).unwrap_or(0).min(1);
                            let sev = parse_severity(&dec.decision.severity)
                                .unwrap_or(MoveSeverity::None);
                            let st = SeverityStyle::resolve(sev, &p);
                            let on_pick = on_pick_cb.clone();
                            let rid = dec.id.clone();
                            let dno = dec.decision.decision_no;

                            out.push(
                                div()
                                    .id(SharedString::from(format!("cube-list-row-{ix}")))
                                    .test_support()
                                    .w_full()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .mb(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(if is_sel { p.selected } else { p.surface })
                                    .border_1()
                                    .border_color(if is_sel { p.accent } else { p.border })
                                    .cursor_pointer()
                                    .on_click(move |_, w, cx| on_pick(rid.clone(), dno, w, cx))
                                    .child(div().text_table().text_color(p.text).child(format!(
                                        "G{} #{} · {} · {} ({}: {})",
                                        dec.game_no,
                                        dec.decision.decision_no,
                                        players[pidx],
                                        localize_decision(locale, &dec.decision.played),
                                        I18n::t(locale, "cube-context", "best"),
                                        localize_decision(locale, &dec.decision.best),
                                    )))
                                    .child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(st.bg)
                                            .text_micro()
                                            .tabular_nums()
                                            .text_color(st.fg)
                                            .child(format!(
                                                "-{}",
                                                format_decimal(
                                                    locale,
                                                    dec.decision.equity_loss,
                                                    3,
                                                    3
                                                )
                                            )),
                                    ),
                            );
                        }
                        out
                    },
                )
                .w_full()
                .h(list_height),
            )
            .into_any_element()
    };

    div()
        .id("analysis-cube-inspector")
        .test_support()
        .v_flex()
        .gap(px(10.0))
        .child(filter_bar)
        .child(details_panel)
        .child(list_section)
}

// ── Statistics Inspector Tab ─────────────────────────────────────────────────

/// Active drill-down popover target inside the Statistics grade matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsDrilldownTarget {
    pub player: i32,
    pub severity: MoveSeverity,
    pub checker_count: i32,
    pub cube_count: i32,
}

#[derive(Clone)]
pub struct StatsCallbacks {
    pub on_open_game: ActionCb<i32>,
    pub on_open_drilldown: ActionCb<Option<StatsDrilldownTarget>>,
    pub on_drill_checker: Action2Cb<i32, MoveSeverity>,
    pub on_drill_cube: Action2Cb<i32, MoveSeverity>,
    pub on_select_compare_a: ActionCb<Option<String>>,
    pub on_select_compare_b: ActionCb<Option<String>>,
}

pub struct StatsViewProps<'a> {
    pub statistics: Option<&'a MatchAnalysisStatistics>,
    pub(super) compare: &'a [super::ComparisonStatistics; 2],
    pub catalog_items: &'a [AnalysisCatalogEntry],
    pub players: [SharedString; 2],
    pub inspector_width_px: f32,
    pub loading: bool,
    pub active_drilldown: Option<StatsDrilldownTarget>,
    pub callbacks: StatsCallbacks,
    pub palette: NeonPalette,
}

/// Returns true when the Statistics inspector should switch to its responsive 2-column layout.
pub fn stats_uses_two_columns(inspector_width_px: f32) -> bool {
    inspector_width_px >= STATS_TWO_COLUMN_MIN_WIDTH
}

/// Renders the Statistics inspector tab with grade matrix, drill-down popover,
/// per-game table, `MatchAnalysisComparison`, and responsive ≥1050px 2-column switch.
pub fn render_statistics_inspector(props: StatsViewProps<'_>, cx: &App) -> impl IntoElement {
    let locale = current_locale(cx);
    let p = props.palette;
    let two_col = stats_uses_two_columns(props.inspector_width_px);

    if props.loading && props.statistics.is_none() {
        return div()
            .id("analysis-stats-loading")
            .test_support()
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "review-statistics", "loading"))
            .into_any_element();
    }

    let Some(stats) = props.statistics else {
        return div()
            .id("analysis-stats-empty")
            .test_support()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "review-statistics", "noSummary"))
            .into_any_element();
    };

    let Some(summary) = stats.summary.as_ref() else {
        return div()
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .text_meta()
            .text_color(p.muted)
            .child(I18n::t(locale, "review-statistics", "noSummary"))
            .into_any_element();
    };

    let mut top_section =
        div()
            .v_flex()
            .gap(px(10.0))
            .when(stats.needs_cube_rule_reanalysis, |el| {
                el.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(p.warning_bg)
                        .text_meta()
                        .text_color(p.warning_text)
                        .child(I18n::t(locale, "review-statistics", "reanalyzeCubeless")),
                )
            });

    // Player summary cards (Total / Checker / Cube + grade matrix)
    let player_cards = (0..2usize).map(|idx| {
        let ps = &summary.players[idx];
        let pr_val = summary
            .performance_rating
            .as_ref()
            .and_then(|r| r.players.get(idx))
            .and_then(|p| p.value);
        let breakdown: Option<&PlayerErrorBreakdown> =
            stats.error_breakdown.as_ref().and_then(|arr| arr.get(idx));

        render_player_stats_card(
            idx as i32,
            &props.players[idx],
            ps,
            pr_val,
            breakdown,
            props.active_drilldown,
            &props.callbacks,
            p,
            cx,
        )
    });

    if two_col {
        top_section = top_section.child(
            div()
                .id("analysis-stats-two-col-grid")
                .test_support()
                .h_flex()
                .items_start()
                .gap(px(10.0))
                .children(player_cards.map(|card| div().flex_1().child(card))),
        );
    } else {
        top_section = top_section.child(
            div()
                .id("analysis-stats-single-col")
                .test_support()
                .v_flex()
                .gap(px(10.0))
                .children(player_cards),
        );
    }

    // Active drill-down popover
    if let Some(dd) = props.active_drilldown {
        let on_checker = props.callbacks.on_drill_checker.clone();
        let on_cube = props.callbacks.on_drill_cube.clone();
        let on_close = props.callbacks.on_open_drilldown.clone();
        let pname = props.players[usize::try_from(dd.player).unwrap_or(0).min(1)].clone();

        top_section = top_section.child(
            div()
                .id("analysis-stats-drilldown-popover")
                .test_support()
                .h_flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(6.0))
                .bg(p.selected)
                .border_1()
                .border_color(p.accent)
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(format!(
                            "{pname} · {}",
                            SeverityStyle::resolve(dd.severity, &p).label(locale)
                        )),
                )
                .child(
                    div()
                        .h_flex()
                        .gap(px(6.0))
                        .child(
                            ActionButton::new("drill-checker-btn")
                                .label(format!(
                                    "{} ({})",
                                    I18n::t(locale, "review-statistics", "checker"),
                                    dd.checker_count
                                ))
                                .disabled(dd.checker_count == 0)
                                .palette(p)
                                .on_click(move |_, w, cx| {
                                    on_checker(dd.player, dd.severity, w, cx)
                                }),
                        )
                        .child(
                            ActionButton::new("drill-cube-btn")
                                .label(format!(
                                    "{} ({})",
                                    I18n::t(locale, "review-statistics", "cube"),
                                    dd.cube_count
                                ))
                                .disabled(dd.cube_count == 0)
                                .palette(p)
                                .on_click(move |_, w, cx| on_cube(dd.player, dd.severity, w, cx)),
                        )
                        .child(
                            ActionButton::new("drill-close-btn")
                                .icon(ActionIconName::Close)
                                .dense_nav()
                                .palette(p)
                                .on_click(move |_, w, cx| on_close(None, w, cx)),
                        ),
                ),
        );
    }

    // Per-game statistics table
    let games_table = render_per_game_table(&stats.games, &props.callbacks, p, cx);

    // MatchAnalysisComparison (compare 2 catalog entries)
    let comparison_section = render_match_analysis_comparison(
        props.catalog_items,
        props.compare,
        &props.players,
        &props.callbacks,
        p,
        cx,
    );

    div()
        .id("analysis-statistics-inspector")
        .test_support()
        .v_flex()
        .gap(px(12.0))
        .child(top_section)
        .child(games_table)
        .child(comparison_section)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_player_stats_card(
    player_idx: i32,
    player_name: &SharedString,
    summary: &neondojo::model::PlayerAnalysisSummary,
    pr_val: Option<f64>,
    breakdown: Option<&PlayerErrorBreakdown>,
    active_drilldown: Option<StatsDrilldownTarget>,
    callbacks: &StatsCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let total_loss = summary.checker_equity_loss + summary.cube_equity_loss;

    let sev_rows: [(MoveSeverity, &str, i32, i32, i32); 4] = [
        (
            MoveSeverity::Doubtful,
            "?!",
            summary.doubtful,
            breakdown.map(|b| b.checker.doubtful).unwrap_or(0),
            breakdown.map(|b| b.cube.doubtful).unwrap_or(0),
        ),
        (
            MoveSeverity::Bad,
            "?",
            summary.bad,
            breakdown.map(|b| b.checker.bad).unwrap_or(0),
            breakdown.map(|b| b.cube.bad).unwrap_or(0),
        ),
        (
            MoveSeverity::Blunder,
            "??",
            summary.blunder,
            breakdown.map(|b| b.checker.blunder).unwrap_or(0),
            breakdown.map(|b| b.cube.blunder).unwrap_or(0),
        ),
        (
            MoveSeverity::VeryBad,
            "???",
            summary.very_bad,
            breakdown.map(|b| b.checker.very_bad).unwrap_or(0),
            breakdown.map(|b| b.cube.very_bad).unwrap_or(0),
        ),
    ];

    div()
        .id(SharedString::from(format!(
            "stats-player-card-{player_idx}"
        )))
        .test_support()
        .v_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_panel()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(player_name.clone()),
                )
                .child(
                    div()
                        .text_label()
                        .tabular_nums()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent)
                        .child(
                            pr_val
                                .map(|v| format!("PR {}", format_pr(locale, v)))
                                .unwrap_or_else(|| "PR —".to_string()),
                        ),
                ),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .text_micro()
                .tabular_nums()
                .text_color(p.muted)
                .child(format!(
                    "{}: {} (-{})",
                    I18n::t(locale, "review-statistics", "checker"),
                    summary.checker_decisions,
                    format_decimal(locale, summary.checker_equity_loss, 3, 3)
                ))
                .child(format!(
                    "{}: {} (-{})",
                    I18n::t(locale, "review-statistics", "cube"),
                    summary.cube_decisions,
                    format_decimal(locale, summary.cube_equity_loss, 3, 3)
                ))
                .child(format!(
                    "{}: -{}",
                    I18n::t(locale, "review-statistics", "total"),
                    format_decimal(locale, total_loss, 3, 3)
                )),
        )
        .child(
            // Grade matrix: Severity | Total | Checker | Cube
            {
                let widths = [Fixed(52.), Fill(0.), Fill(0.), Fill(0.)];
                table::root(("stats-grades", player_idx as usize), p)
                    .child(
                        table::header("headings", p)
                            .child(widths[0].apply(table::head(1)).child(I18n::t(
                                locale,
                                "review-statistics",
                                "errors",
                            )))
                            .child(widths[1].apply(table::head(2)).text_right().child(I18n::t(
                                locale,
                                "review-statistics",
                                "total",
                            )))
                            .child(widths[2].apply(table::head(3)).text_right().child(I18n::t(
                                locale,
                                "review-statistics",
                                "checker",
                            )))
                            .child(widths[3].apply(table::head(4)).text_right().child(I18n::t(
                                locale,
                                "review-statistics",
                                "cube",
                            ))),
                    )
                    .children(sev_rows.into_iter().enumerate().map(
                        |(i, (sev, glyph, tot, chk, cub))| {
                            let st = SeverityStyle::resolve(sev, &p);
                            let target = StatsDrilldownTarget {
                                player: player_idx,
                                severity: sev,
                                checker_count: chk,
                                cube_count: cub,
                            };
                            let is_active = active_drilldown == Some(target);
                            let on_dd = callbacks.on_open_drilldown.clone();
                            table::row(
                                SharedString::from(format!(
                                    "stats-grade-{player_idx}-{}",
                                    sev.as_str()
                                )),
                                i + 2,
                                p,
                            )
                            .py(px(3.))
                            .bg(if is_active { p.selected } else { p.surface_alt })
                            .cursor_pointer()
                            .text_table()
                            .tabular_nums()
                            .on_click(move |_, w, cx| {
                                on_dd(if is_active { None } else { Some(target) }, w, cx);
                            })
                            .child(
                                widths[0]
                                    .apply(table::cell(1))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(st.fg)
                                    .child(glyph),
                            )
                            .child(
                                widths[1]
                                    .apply(table::cell(2))
                                    .text_right()
                                    .text_color(p.text)
                                    .child(format!("{tot}")),
                            )
                            .child(
                                widths[2]
                                    .apply(table::cell(3))
                                    .text_right()
                                    .text_color(p.muted)
                                    .child(format!("{chk}")),
                            )
                            .child(
                                widths[3]
                                    .apply(table::cell(4))
                                    .text_right()
                                    .text_color(p.muted)
                                    .child(format!("{cub}")),
                            )
                        },
                    ))
            },
        )
}

pub(super) fn statistics_game_labels(locale: Locale, game_no: i32) -> (String, String) {
    let game = &[("game", game_no.into())];
    (
        I18n::format(locale, "review-statistics", "game", game),
        I18n::format(locale, "review-statistics", "openGame", game),
    )
}

fn render_per_game_table(
    games: &[CatalogGameStatistics],
    callbacks: &StatsCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    if games.is_empty() {
        return div().into_any_element();
    }

    let widths = [Fixed(95.), Fixed(60.), Fill(0.), Fill(0.)];
    let mut table = table::root("analysis-stats-games-table", p).child(
        table::header("headings", p)
            .child(widths[0].apply(table::head(1)).child(I18n::t(
                locale,
                "review-statistics",
                "games",
            )))
            .child(
                widths[1]
                    .apply(table::head(2))
                    .child(I18n::t(locale, "library", "score")),
            )
            .child(widths[2].apply(table::head(3)).text_right().child(I18n::t(
                locale,
                "analysis-match-header",
                "whitePr",
            )))
            .child(widths[3].apply(table::head(4)).text_right().child(I18n::t(
                locale,
                "analysis-match-header",
                "blackPr",
            ))),
    );

    for (index, g) in games.iter().enumerate() {
        let gno = g.game_no;
        let (game_label, open_label) = statistics_game_labels(locale, gno);
        let on_open = callbacks.on_open_game.clone();
        let (wpr, bpr) = g
            .summary
            .as_ref()
            .and_then(|s| s.performance_rating.as_ref())
            .map(|r| (r.players[0].value, r.players[1].value))
            .unwrap_or((None, None));

        table = table.child(
            table::row(("game", index), index + 2, p)
                .tabular_nums()
                .child(
                    widths[0]
                        .apply(table::cell(1))
                        .h_flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_color(p.text)
                        .child(
                            ActionButton::new(SharedString::from(format!("stats-open-game-{gno}")))
                                .label(game_label)
                                .tooltip(open_label)
                                .tab_stop()
                                .palette(p)
                                .on_click(move |_, w, cx| on_open(gno, w, cx)),
                        )
                        .when(g.needs_cube_rule_reanalysis, |el| {
                            el.child(div().text_micro().text_color(p.warning_text).child("!"))
                        }),
                )
                .child(
                    widths[1]
                        .apply(table::cell(2))
                        .text_color(p.muted)
                        .child(format!(
                            "{}–{}{}",
                            g.white_score,
                            g.black_score,
                            if g.crawford { " Cr" } else { "" }
                        )),
                )
                .child(
                    widths[2]
                        .apply(table::cell(3))
                        .text_right()
                        .text_color(p.text)
                        .child(wpr.map(|v| format_pr(locale, v)).unwrap_or_else(|| {
                            if g.analyzed {
                                "—"
                            } else {
                                I18n::t(locale, "review-statistics", "notAnalyzed")
                            }
                            .to_string()
                        })),
                )
                .child(
                    widths[3]
                        .apply(table::cell(4))
                        .text_right()
                        .text_color(p.text)
                        .child(
                            bpr.map(|v| format_pr(locale, v))
                                .unwrap_or_else(|| "—".to_string()),
                        ),
                ),
        );
    }

    table.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_match_analysis_comparison(
    catalog_items: &[AnalysisCatalogEntry],
    compare: &[super::ComparisonStatistics; 2],
    players: &[SharedString; 2],
    callbacks: &StatsCallbacks,
    p: NeonPalette,
    cx: &App,
) -> impl IntoElement {
    let locale = current_locale(cx);
    let comparable: Vec<&AnalysisCatalogEntry> = catalog_items
        .iter()
        .filter(|e| e.scope == "match" || e.scope == "game")
        .collect();
    if comparable.len() < 2 {
        return div().into_any_element();
    }

    let next_for = |current: Option<&str>| -> Option<String> {
        let idx = current
            .and_then(|id| comparable.iter().position(|e| e.id == id))
            .unwrap_or(0);
        Some(comparable[(idx + 1) % comparable.len()].id.clone())
    };
    let label_for = |current: Option<&str>| -> String {
        current
            .and_then(|id| comparable.iter().find(|e| e.id == id))
            .map(|e| format!("{} ({})", e.engine, e.depth.as_deref().unwrap_or("—")))
            .unwrap_or_else(|| I18n::t(locale, "analysis-catalog", "analysis").to_string())
    };

    let [compare_a_id, compare_b_id] = compare.each_ref().map(|s| s.analysis_id.as_deref());
    let next_a = next_for(compare_a_id);
    let next_b = next_for(compare_b_id);
    let on_a = callbacks.on_select_compare_a.clone();
    let on_b = callbacks.on_select_compare_b.clone();

    let mut card = div()
        .id("analysis-match-comparison")
        .test_support()
        .v_flex()
        .gap(px(8.0))
        .p(px(10.0))
        .rounded(px(6.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(8.0))
                .child(
                    div()
                        .text_label()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(I18n::t(locale, "analysis-catalog", "compare")),
                )
                .child(
                    div()
                        .h_flex()
                        .gap(px(6.0))
                        .child(
                            ActionButton::new("stats-compare-pick-a")
                                .label(format!("A: {}", label_for(compare_a_id)))
                                .palette(p)
                                .on_click(move |_, w, cx| on_a(next_a.clone(), w, cx)),
                        )
                        .child(
                            ActionButton::new("stats-compare-pick-b")
                                .label(format!("B: {}", label_for(compare_b_id)))
                                .palette(p)
                                .on_click(move |_, w, cx| on_b(next_b.clone(), w, cx)),
                        ),
                ),
        );

    for (side, slot) in ["A", "B"].into_iter().zip(compare) {
        if let Some(Err(message)) = &slot.result {
            card = card.child(
                div()
                    .id(SharedString::from(format!("stats-compare-error-{side}")))
                    .test_support()
                    .text_meta()
                    .text_color(p.danger_text)
                    .child(format!("{side}: {message}")),
            );
        }
    }
    if let [Some(sa), Some(sb)] = compare
        .each_ref()
        .map(|slot| slot.result.as_ref()?.as_ref().ok()?.summary.as_ref())
    {
        let chk_label = I18n::t(locale, "review-statistics", "checker");
        let cube_label = I18n::t(locale, "review-statistics", "cube");
        let table = table::summary(
            I18n::t(locale, "analysis-catalog", "compare"),
            p,
            [(Fill(0.), ""), (Fill(0.), "A"), (Fill(0.), "B")],
            (0..2).map(|idx| {
                let pa = &sa.players[idx];
                let pb = &sb.players[idx];
                let pra = sa
                    .performance_rating
                    .as_ref()
                    .and_then(|r| r.players[idx].value)
                    .map(|v| format_pr(locale, v))
                    .unwrap_or_else(|| "—".to_string());
                let prb = sb
                    .performance_rating
                    .as_ref()
                    .and_then(|r| r.players[idx].value)
                    .map(|v| format_pr(locale, v))
                    .unwrap_or_else(|| "—".to_string());
                [
                    div().child(players[idx].clone()),
                    div().tabular_nums().child(format!(
                        "A: PR {pra} ({chk_label} -{}, {cube_label} -{})",
                        format_decimal(locale, pa.checker_equity_loss, 3, 3),
                        format_decimal(locale, pa.cube_equity_loss, 3, 3)
                    )),
                    div().tabular_nums().child(format!(
                        "B: PR {prb} ({chk_label} -{}, {cube_label} -{})",
                        format_decimal(locale, pb.checker_equity_loss, 3, 3),
                        format_decimal(locale, pb.cube_equity_loss, 3, 3)
                    )),
                ]
            }),
        );
        card = card.child(table);
    }

    card.into_any_element()
}

/// Helper summing total errors in an `ErrorSeverityCounts`.
#[allow(dead_code)]
pub fn total_severity_errors(counts: &ErrorSeverityCounts) -> i32 {
    counts.doubtful + counts.bad + counts.blunder + counts.very_bad
}
