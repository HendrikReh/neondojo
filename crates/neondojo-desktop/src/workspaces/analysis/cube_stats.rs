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
use super::state::{Action2Cb, ActionCb, STATS_TWO_COLUMN_MIN_WIDTH, parse_severity};
use crate::i18n::current_locale;
use crate::review::cube_details::{CubeDecisionDetailsView, CubeEquityUnit, CubeEvaluationData};
use crate::review::severity::SeverityStyle;
use crate::theme::{NeonPalette, NeonTypographyExt};
use crate::ui::action_button::ActionButton;
use crate::ui::filter_radios;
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
        switch::Switch,
    },
    div,
    prelude::FluentBuilder,
    px, uniform_list,
};
use neondojo::{
    analysis_catalog::AnalysisCatalogEntry,
    analysis_statistics::{
        PlayerErrorBreakdown,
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
    pub on_calculate_chances: ActionCb<String>,
}

pub struct CubeViewProps<'a> {
    pub decisions: &'a [ReviewDecision],
    pub selected: Option<&'a ReviewDecision>,
    pub filter_bar: gpui_kit::AnyElement,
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
    fn refresh_cube_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(match_id) = self.match_id {
            self.load_cube_decisions(match_id, window, cx);
        }
        cx.notify();
    }

    pub(super) fn render_cube_filters(
        &self,
        players: &[SharedString; 2],
        p: NeonPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = current_locale(cx);
        let player = filter_radios(
            "cube-filter-player",
            &[0, 1],
            self.cube_filter.player,
            I18n::t(locale, "workspace", "all"),
            |side| players[side as usize].clone(),
            cx.listener(|ws, &side, window, cx| {
                ws.cube_filter.player = side;
                ws.refresh_cube_filters(window, cx);
            }),
        );
        let severity = filter_radios(
            "cube-filter-severity",
            &[
                MoveSeverity::Doubtful,
                MoveSeverity::Bad,
                MoveSeverity::Blunder,
                MoveSeverity::VeryBad,
            ],
            self.cube_filter.severity,
            I18n::t(locale, "review-statistics", "allSeverities"),
            |severity| {
                let style = SeverityStyle::resolve(severity, &p);
                format!("{} ({})", style.label(locale), style.symbol).into()
            },
            cx.listener(|ws, &severity, window, cx| {
                ws.cube_filter.severity = severity;
                ws.refresh_cube_filters(window, cx);
            }),
        );
        let labeled = |label: &'static str, radios: gpui_kit::component::radio::RadioGroup| {
            div()
                .v_flex()
                .min_w_0()
                .gap(px(4.))
                .child(div().text_meta().text_color(p.muted).child(label))
                .child(radios)
        };
        div()
            .id("analysis-cube-filter-bar")
            .test_support()
            .v_flex()
            .w_full()
            .gap(px(6.))
            .pb(px(8.))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        Switch::new("cube-filter-errors-only")
                            .label(I18n::t(locale, "review-statistics", "inaccuracies"))
                            .checked(self.cube_filter.errors_only)
                            .on_change(cx.listener(|ws, &checked, window, cx| {
                                ws.cube_filter.errors_only = checked;
                                ws.refresh_cube_filters(window, cx);
                            })),
                    )
                    .child(self.render_cube_game_filter(window, cx))
                    .when(self.cube_filter.has_active_filters(), |row| {
                        row.child(
                            ActionButton::new("cube-filter-reset")
                                .label(I18n::t(locale, "review-statistics", "resetFilters"))
                                .ghost()
                                .palette(p)
                                .on_click(cx.listener(|ws, _, window, cx| {
                                    ws.cube_filter.reset();
                                    ws.refresh_cube_filters(window, cx);
                                })),
                        )
                    }),
            )
            .child(labeled(I18n::t(locale, "library", "player"), player))
            .child(labeled(
                I18n::t(locale, "review-statistics", "filterSeverity"),
                severity,
            ))
    }

    fn render_cube_game_filter(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
                                ws.refresh_cube_filters(window, cx);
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
                let doubler = if response { 1 - player_idx } else { player_idx };
                el.child(super::rollouts::cube_button(
                    id,
                    dec.review_position.as_ref().map(|pos| (pos, doubler)),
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
                            // An unevaluated decision has no best action and
                            // no loss to show.
                            let unavailable = super::state::review_unavailable(dec);
                            let outcome = if unavailable {
                                format!("· {}", I18n::t(locale, "app", "matchAnalysis.unavailable"))
                            } else {
                                format!(
                                    "({}: {})",
                                    I18n::t(locale, "cube-context", "best"),
                                    localize_decision(locale, &dec.decision.best),
                                )
                            };

                            out.push(
                                gpui_kit::base::Button::new(SharedString::from(format!(
                                    "cube-list-row-{ix}"
                                )))
                                .aria_selected(is_sel)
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
                                    "G{} #{} · {} · {} {outcome}",
                                    dec.game_no,
                                    dec.decision.decision_no,
                                    players[pidx],
                                    localize_decision(locale, &dec.decision.played),
                                )))
                                .when(!unavailable, |row| {
                                    row.child(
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
                                    )
                                }),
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
        .child(props.filter_bar)
        .child(details_panel)
        .child(list_section)
}

// ── Statistics Inspector Tab ─────────────────────────────────────────────────

/// Active drill-down popover target inside the Statistics grade matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsDrilldownTarget {
    pub player: i32,
    pub severity: MoveSeverity,
    pub checker_count: Option<i32>,
    pub cube_count: Option<i32>,
}

#[derive(Clone)]
pub struct StatsCallbacks {
    pub on_open_game: ActionCb<i32>,
    pub on_open_drilldown: ActionCb<Option<StatsDrilldownTarget>>,
    pub on_drill_checker: Action2Cb<i32, MoveSeverity>,
    pub on_drill_cube: Action2Cb<i32, MoveSeverity>,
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

/// Decisions of both players the analysis holds without an evaluation, such
/// as TachiAI's or PureTD's double with a dead cube and its answer.
fn unavailable_decisions(
    summary: &neondojo::analysis_statistics::catalog::CatalogAnalysisSummary,
) -> i32 {
    summary
        .players
        .iter()
        .map(|player| player.unavailable)
        .sum()
}

/// Whether the analysis leaves a game, a checker move or any decision
/// without an evaluation.
fn is_partial_coverage(
    summary: &neondojo::analysis_statistics::catalog::CatalogAnalysisSummary,
) -> bool {
    summary.completed_games < summary.total_games
        || summary.analyzed_moves < summary.total_moves
        || unavailable_decisions(summary) > 0
}

fn format_partial_coverage_caption(
    locale: Locale,
    summary: &neondojo::analysis_statistics::catalog::CatalogAnalysisSummary,
) -> String {
    let mut details = Vec::new();
    if summary.completed_games < summary.total_games {
        details.push(I18n::format(
            locale,
            "review-statistics",
            "coverage",
            &[
                ("completed", summary.completed_games.into()),
                ("total", summary.total_games.into()),
            ],
        ));
    }
    if summary.analyzed_moves < summary.total_moves {
        details.push(I18n::format(
            locale,
            "review-statistics",
            "decisionsCoverage",
            &[
                ("analyzed", summary.analyzed_moves.into()),
                ("total", summary.total_moves.into()),
            ],
        ));
    }
    let unavailable = unavailable_decisions(summary);
    if unavailable > 0 {
        details.push(I18n::format(
            locale,
            "review-statistics",
            "unavailableDecisions",
            &[("count", unavailable.into())],
        ));
    }
    let badge = I18n::t(locale, "review-statistics", "partialCoverage");
    if details.is_empty() {
        badge.to_string()
    } else {
        format!("{badge} · {}", details.join(" · "))
    }
}

/// Renders the Statistics inspector tab with grade matrix, drill-down popover,
/// per-game table, `MatchAnalysisComparison`, and responsive ≥1050px 2-column switch.
pub fn render_statistics_inspector(
    props: StatsViewProps<'_>,
    window: &mut Window,
    cx: &mut Context<AnalysisWorkspace>,
) -> impl IntoElement {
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

    // MatchAnalysisComparison (compare 2 catalog entries) renders whenever >= 2 comparable
    // entries exist, even if `stats` or `stats.summary` is `None`.
    let has_comparison = props
        .catalog_items
        .iter()
        .filter(|e| e.scope == "match" || e.scope == "game")
        .count()
        >= 2;
    let comparison_section = render_match_analysis_comparison(
        props.catalog_items,
        props.compare,
        &props.players,
        p,
        window,
        cx,
    );

    let no_summary_banner = || {
        div()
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
    };

    let Some(stats) = props.statistics else {
        if has_comparison {
            return div()
                .id("analysis-statistics-inspector")
                .test_support()
                .v_flex()
                .gap(px(12.0))
                .child(no_summary_banner())
                .child(comparison_section)
                .into_any_element();
        }
        return no_summary_banner().into_any_element();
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

    if let Some(summary) = stats.summary.as_ref() {
        if is_partial_coverage(summary) {
            let caption = format_partial_coverage_caption(locale, summary);
            top_section = top_section.child(
                div()
                    .id("analysis-stats-partial-coverage")
                    .test_support()
                    .aria_label(caption.clone())
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(p.warning_bg)
                    .text_meta()
                    .text_color(p.warning_text)
                    .child(caption),
            );
        }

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
            let checker_label = match dd.checker_count {
                Some(n) => format!("{} ({n})", I18n::t(locale, "review-statistics", "checker")),
                None => format!("{} (—)", I18n::t(locale, "review-statistics", "checker")),
            };
            let cube_label = match dd.cube_count {
                Some(n) => format!("{} ({n})", I18n::t(locale, "review-statistics", "cube")),
                None => format!("{} (—)", I18n::t(locale, "review-statistics", "cube")),
            };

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
                                    .label(checker_label)
                                    .disabled(dd.checker_count == Some(0))
                                    .palette(p)
                                    .on_click(move |_, w, cx| {
                                        on_checker(dd.player, dd.severity, w, cx)
                                    }),
                            )
                            .child(
                                ActionButton::new("drill-cube-btn")
                                    .label(cube_label)
                                    .disabled(dd.cube_count == Some(0))
                                    .palette(p)
                                    .on_click(move |_, w, cx| {
                                        on_cube(dd.player, dd.severity, w, cx)
                                    }),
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
    } else {
        top_section = top_section.child(no_summary_banner());
    }

    // Per-game statistics table
    let games_table = render_per_game_table(&stats.games, &props.callbacks, p, cx);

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

    struct GradeRow {
        severity: MoveSeverity,
        glyph: &'static str,
        total: i32,
        checker: Option<i32>,
        cube: Option<i32>,
    }

    let sev_rows = [
        GradeRow {
            severity: MoveSeverity::Doubtful,
            glyph: "?!",
            total: summary.doubtful,
            checker: breakdown.map(|b| b.checker.doubtful),
            cube: breakdown.map(|b| b.cube.doubtful),
        },
        GradeRow {
            severity: MoveSeverity::Bad,
            glyph: "?",
            total: summary.bad,
            checker: breakdown.map(|b| b.checker.bad),
            cube: breakdown.map(|b| b.cube.bad),
        },
        GradeRow {
            severity: MoveSeverity::Blunder,
            glyph: "??",
            total: summary.blunder,
            checker: breakdown.map(|b| b.checker.blunder),
            cube: breakdown.map(|b| b.cube.blunder),
        },
        GradeRow {
            severity: MoveSeverity::VeryBad,
            glyph: "???",
            total: summary.very_bad,
            checker: breakdown.map(|b| b.checker.very_bad),
            cube: breakdown.map(|b| b.cube.very_bad),
        },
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
                let id = if player_idx == 0 {
                    "analysis-stats-grades-white"
                } else {
                    "analysis-stats-grades-black"
                };
                let layout = table::Layout::new(id, cx);
                let columns = layout.columns([
                    (Fixed(52.), I18n::t(locale, "review-statistics", "errors")),
                    (Fill(0.), I18n::t(locale, "review-statistics", "total")),
                    (Fill(0.), I18n::t(locale, "review-statistics", "checker")),
                    (Fill(0.), I18n::t(locale, "review-statistics", "cube")),
                ]);
                let widths = columns.map(|(width, _)| width);
                let sev_rows = layout.sorted(
                    sev_rows.into_iter().enumerate(),
                    |(severity, row), col| match col {
                        0 => table::SortKey::number(*severity as i32),
                        1 => table::SortKey::number(row.total),
                        2 => table::SortKey::optional(row.checker.map(f64::from)),
                        _ => table::SortKey::optional(row.cube.map(f64::from)),
                    },
                );
                let grid = table::sized(("stats-grades", player_idx as usize), p, widths, 6.)
                    .child(layout.aligned_text_header("headings", p, &columns, |i| i > 0))
                    .children(sev_rows.into_iter().map(|(_, row)| row).enumerate().map(
                        |(i, row)| {
                            let GradeRow {
                                severity: sev,
                                glyph,
                                total: tot,
                                checker: chk,
                                cube: cub,
                            } = row;
                            let st = SeverityStyle::resolve(sev, &p);
                            let target = StatsDrilldownTarget {
                                player: player_idx,
                                severity: sev,
                                checker_count: chk,
                                cube_count: cub,
                            };
                            let is_active = active_drilldown == Some(target);
                            let on_dd = callbacks.on_open_drilldown.clone();
                            let checker_text = chk
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| "—".to_string());
                            let cube_text = cub
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| "—".to_string());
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
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "stats-grade-{player_idx}-{}-checker",
                                                sev.as_str()
                                            )))
                                            .test_support()
                                            .aria_value(checker_text.clone())
                                            .child(checker_text),
                                    ),
                            )
                            .child(
                                widths[3]
                                    .apply(table::cell(4))
                                    .text_right()
                                    .text_color(p.muted)
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "stats-grade-{player_idx}-{}-cube",
                                                sev.as_str()
                                            )))
                                            .test_support()
                                            .aria_value(cube_text.clone())
                                            .child(cube_text),
                                    ),
                            )
                        },
                    ));
                table::scroll("stats-grades-scroll", grid)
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
) -> impl IntoElement + use<> {
    let locale = current_locale(cx);
    if games.is_empty() {
        return div().into_any_element();
    }

    let layout = table::Layout::new("analysis-stats-games-table", cx);
    let columns = layout.columns([
        (Fixed(95.), I18n::t(locale, "review-statistics", "games")),
        (Fixed(60.), I18n::t(locale, "library", "score")),
        (
            Fill(0.),
            I18n::t(locale, "analysis-match-header", "whitePr"),
        ),
        (
            Fill(0.),
            I18n::t(locale, "analysis-match-header", "blackPr"),
        ),
    ]);
    let widths = columns.map(|(width, _)| width);
    let mut table = table::sized("analysis-stats-games-table", p, widths, 6.)
        .child(layout.aligned_text_header("headings", p, &columns, |i| i >= 2));
    let games = layout.sorted(games, |game, col| match col {
        0 => table::SortKey::number(game.game_no),
        1 => table::SortKey::Pair(game.white_score, game.black_score),
        2..=3 => table::SortKey::optional(
            game.summary
                .as_ref()
                .and_then(|summary| summary.performance_rating.as_ref())
                .and_then(|rating| rating.players[col - 2].value),
        ),
        _ => table::SortKey::Missing,
    });
    for (index, g) in games.into_iter().enumerate() {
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

    table::scroll("analysis-stats-games-scroll", table).into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_match_analysis_comparison(
    catalog_items: &[AnalysisCatalogEntry],
    compare: &[super::ComparisonStatistics; 2],
    players: &[SharedString; 2],
    p: NeonPalette,
    window: &mut Window,
    cx: &mut Context<AnalysisWorkspace>,
) -> impl IntoElement + use<> {
    let locale = current_locale(cx);
    let comparable: Vec<&AnalysisCatalogEntry> = catalog_items
        .iter()
        .filter(|e| e.scope == "match" || e.scope == "game")
        .collect();
    if comparable.len() < 2 {
        return div().into_any_element();
    }

    let pickers = ["A", "B"].into_iter().zip(compare).map(|(side, slot)| {
        let is_a = side == "A";
        super::comparison_picker::comparison_picker(
            if is_a {
                "stats-compare-pick-a"
            } else {
                "stats-compare-pick-b"
            },
            side,
            &comparable,
            slot.analysis_id.as_deref(),
            move |ws, id, _, cx| ws.load_compare_statistics(is_a, id, cx),
            window,
            cx,
        )
    });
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
                .child(div().h_flex().gap(px(6.0)).flex_wrap().children(pickers)),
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
            table::Layout::new("analysis-statistics-comparison", cx),
            I18n::t(locale, "analysis-catalog", "compare"),
            p,
            [
                (Fill(0.), I18n::t(locale, "learning", "player")),
                (Fill(0.), "A"),
                (Fill(0.), "B"),
            ],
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
                (
                    [
                        table::SortKey::text(&players[idx]),
                        table::SortKey::optional(
                            sa.performance_rating
                                .as_ref()
                                .and_then(|r| r.players[idx].value),
                        ),
                        table::SortKey::optional(
                            sb.performance_rating
                                .as_ref()
                                .and_then(|r| r.players[idx].value),
                        ),
                    ],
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
                    ],
                )
            }),
        );
        card = card.child(table);
    }

    card.into_any_element()
}
